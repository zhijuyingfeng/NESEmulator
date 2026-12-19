//! PPU: Ricoh 2C02.
//!
//! C2 implements the CPU-visible registers, Loopy scrolling, nametable/palette
//! memory, background and sprite rendering, VBlank/NMI, sprite 0 hit, OAM DMA
//! and the frame loop. Each `tick` advances exactly one PPU dot.

mod palette;
mod render;
#[cfg(test)]
mod tests;

use crate::address::PpuAddr;
use crate::cartridge::{Cartridge, Mirroring};
use crate::frame::Frame;
use crate::mapper::{Mapper, MapperImpl};
use crate::region::Region;
use serde::{Deserialize, Serialize};

const OAM_SIZE: usize = 256;
const PALETTE_SIZE: usize = 32;
const VRAM_SIZE: usize = 0x1000;

/// A sprite selected for the current scanline.
#[derive(Copy, Clone, Debug, Default, Serialize, Deserialize)]
struct SpriteSlot {
    x: u8,
    attr: u8,
    low: u8,
    high: u8,
    sprite_zero: bool,
}

/// One pixel of a precomputed sprite line.
#[derive(Copy, Clone, Debug, Default)]
struct SpritePixel {
    pixel: u8,
    palette: u8,
    priority: bool,
    zero: bool,
}

fn default_bg_line() -> [u8; 256] {
    [0; 256]
}

fn default_sprite_line() -> [SpritePixel; 256] {
    [SpritePixel::default(); 256]
}

/// Ricoh 2C02 PPU state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ppu {
    control: u8,
    mask: u8,
    status: u8,
    oam_addr: u8,
    oam: Box<[u8]>,
    palette: [u8; PALETTE_SIZE],
    vram: Box<[u8]>,
    v: u16,
    t: u16,
    fine_x: u8,
    write_toggle: bool,
    read_buffer: u8,
    io_bus: u8,
    scanline: u16,
    dot: u16,
    odd_frame: bool,
    frame_complete: bool,
    suppress_vblank: bool,
    nmi_pending: bool,
    nmi_line: bool,
    #[serde(skip, default = "Frame::new")]
    frame: Frame,
    line_v: u16,
    line_fine_x: u8,
    sprites: [SpriteSlot; 8],
    sprite_count: usize,
    sprite_a12: [bool; 8],
    cycle: u64,
    a12: bool,
    scanlines_per_frame: u16,
    odd_frame_skip: bool,
    vblank_scanline: u16,
    /// Per-line background output (`palette * 4 + pixel`, 0 = transparent).
    /// Derived from the line-start scroll snapshot; rebuilt after load.
    #[serde(skip, default = "default_bg_line")]
    bg_line: [u8; 256],
    #[serde(skip, default = "default_sprite_line")]
    sprite_line: [SpritePixel; 256],
    #[serde(skip)]
    bg_line_valid: bool,
    #[serde(skip)]
    sprite_line_valid: bool,
}

impl Ppu {
    /// Create a powered-on PPU at scanline 0, dot 0.
    pub fn new() -> Self {
        Self {
            control: 0,
            mask: 0,
            status: 0,
            oam_addr: 0,
            oam: vec![0; OAM_SIZE].into_boxed_slice(),
            palette: [0; PALETTE_SIZE],
            vram: vec![0; VRAM_SIZE].into_boxed_slice(),
            v: 0,
            t: 0,
            fine_x: 0,
            write_toggle: false,
            read_buffer: 0,
            io_bus: 0,
            scanline: 0,
            dot: 0,
            odd_frame: false,
            frame_complete: false,
            suppress_vblank: false,
            nmi_pending: false,
            nmi_line: false,
            frame: Frame::new(),
            line_v: 0,
            line_fine_x: 0,
            sprites: [SpriteSlot::default(); 8],
            sprite_count: 0,
            sprite_a12: [false; 8],
            cycle: 0,
            a12: false,
            scanlines_per_frame: 262,
            odd_frame_skip: true,
            vblank_scanline: 241,
            bg_line: [0; 256],
            sprite_line: [SpritePixel::default(); 256],
            bg_line_valid: false,
            sprite_line_valid: false,
        }
    }

    /// Reset all PPU state.
    pub fn reset(&mut self) {
        let scanlines = self.scanlines_per_frame;
        let odd_frame_skip = self.odd_frame_skip;
        let vblank_scanline = self.vblank_scanline;
        *self = Self::new();
        self.scanlines_per_frame = scanlines;
        self.odd_frame_skip = odd_frame_skip;
        self.vblank_scanline = vblank_scanline;
    }

    /// Configure the number of scanlines per frame (262 NTSC, 312 PAL/Dendy).
    pub(crate) fn configure_scanlines(
        &mut self,
        scanlines: u16,
        odd_frame_skip: bool,
        vblank_scanline: u16,
    ) {
        self.scanlines_per_frame = scanlines.max(240);
        self.odd_frame_skip = odd_frame_skip;
        self.vblank_scanline = vblank_scanline;
    }

    fn pre_render_scanline(&self) -> u16 {
        self.scanlines_per_frame.saturating_sub(1)
    }

    pub(crate) fn is_valid_state(&self) -> bool {
        self.oam.len() == OAM_SIZE
            && self.vram.len() == VRAM_SIZE
            && self.frame.pixels().len() == Frame::BYTE_LEN
            && self.scanlines_per_frame >= 240
            && self.vblank_scanline > 240
            && self.vblank_scanline < self.scanlines_per_frame
            && self.scanline < self.scanlines_per_frame
            && self.dot <= 340
            && self.sprite_count <= self.sprites.len()
            && self.fine_x <= 7
            && self.line_fine_x <= 7
    }

    /// Test-only view of the per-line cache validity flags.
    #[cfg(test)]
    pub(crate) fn line_cache_valid(&self) -> (bool, bool) {
        (self.bg_line_valid, self.sprite_line_valid)
    }

    pub(crate) fn timing_matches(&self, region: Region) -> bool {
        self.scanlines_per_frame == region.scanlines_per_frame()
            && self.odd_frame_skip == region.odd_frame_skip()
            && self.vblank_scanline == region.vblank_scanline()
    }

    /// Advance one PPU dot.
    #[inline]
    pub(crate) fn tick(&mut self, mapper: &mut Mapper, cart: &mut Cartridge) {
        let track_a12 = mapper.uses_ppu_a12();
        // Fast path 1: invisible scanlines other than the pre-render line.
        // Rendering is idle; only the VBlank flag at dot 1 and mapper A12
        // observation of v remain.
        if self.scanline >= 240 && self.scanline != self.pre_render_scanline() {
            if self.scanline == self.vblank_scanline && self.dot == 1 {
                self.frame_complete = true;
                if self.suppress_vblank {
                    self.suppress_vblank = false;
                } else {
                    self.status |= 0x80;
                    self.update_nmi();
                }
            }
            if track_a12 {
                let a12 = self.v & 0x1000 != 0;
                if a12 != self.a12 {
                    self.a12 = a12;
                    mapper.on_ppu_a12(a12, self.cycle);
                }
            }
            self.cycle = self.cycle.wrapping_add(1);
            self.dot += 1;
            if self.dot >= 341 {
                self.dot = 0;
                self.scanline += 1;
            }
            return;
        }

        // Fast path 2: horizontal blanking of a visible line. Pixels are done
        // (dots 1-256), so only OAMADDR forcing (257-320), mapper A12 sampling
        // at fetch phases and the dot advance remain.
        if self.scanline < 240 && self.dot > 257 {
            let rendering_enabled = self.mask & 0x18 != 0;
            if rendering_enabled {
                if self.dot <= 320 {
                    self.oam_addr = 0;
                }
                if track_a12 {
                    let phase = self.dot.wrapping_sub(1) & 7;
                    let a12 = if phase == 0 || phase == 4 {
                        self.a12_level()
                    } else {
                        self.a12
                    };
                    if a12 != self.a12 {
                        self.a12 = a12;
                        mapper.on_ppu_a12(a12, self.cycle);
                    }
                }
            } else if track_a12 {
                let a12 = self.v & 0x1000 != 0;
                if a12 != self.a12 {
                    self.a12 = a12;
                    mapper.on_ppu_a12(a12, self.cycle);
                }
            }
            self.cycle = self.cycle.wrapping_add(1);
            self.dot += 1;
            if self.dot >= 341 {
                self.dot = 0;
                self.scanline += 1;
            }
            return;
        }

        let rendering_enabled = self.mask & 0x18 != 0;

        if self.scanline < 240 {
            // Visible line, dots 0..=257 (dot > 257 is the HBlank fast path).
            if self.dot == 0 {
                self.begin_line(mapper, cart);
            } else if self.dot <= 256 {
                self.render_pixel(mapper, cart);
            }
            if rendering_enabled {
                if self.dot == 256 {
                    self.increment_y();
                } else if self.dot == 257 {
                    self.copy_horizontal();
                    self.oam_addr = 0;
                    if track_a12 {
                        self.sprite_a12 = self.sprite_tables_for_line((self.scanline + 1) as i16);
                    }
                }
            }
            if track_a12 {
                let a12 = if rendering_enabled {
                    let phase = self.dot.wrapping_sub(1) & 7;
                    if phase == 0 || phase == 4 || self.dot == 0 {
                        self.a12_level()
                    } else {
                        self.a12
                    }
                } else {
                    self.a12_level()
                };
                if a12 != self.a12 {
                    self.a12 = a12;
                    mapper.on_ppu_a12(a12, self.cycle);
                }
            }
            self.cycle = self.cycle.wrapping_add(1);
            self.dot += 1;
            return;
        }

        // Pre-render line: status clear at dot 1, vertical copy at 280-304,
        // OAMADDR forcing at 257-320 and the odd-frame dot skip.
        if self.dot == 1 {
            self.status &= !0xE0;
            self.update_nmi();
        }
        if rendering_enabled {
            if self.dot == 256 {
                self.increment_y();
            } else if self.dot == 257 {
                self.copy_horizontal();
            } else if (280..=304).contains(&self.dot) {
                self.copy_vertical();
            }
            if (257..=320).contains(&self.dot) {
                self.oam_addr = 0;
            }
        }
        if track_a12 && rendering_enabled && self.dot == 257 {
            self.sprite_a12 = self.sprite_tables_for_line(0);
        }
        if track_a12 {
            let a12 = if rendering_enabled {
                let phase = self.dot.wrapping_sub(1) & 7;
                if phase == 0 || phase == 4 || self.dot == 0 {
                    self.a12_level()
                } else {
                    self.a12
                }
            } else {
                self.a12_level()
            };
            if a12 != self.a12 {
                self.a12 = a12;
                mapper.on_ppu_a12(a12, self.cycle);
            }
        }
        self.cycle = self.cycle.wrapping_add(1);
        self.advance_dot(rendering_enabled);
    }

    #[inline]
    fn a12_level(&self) -> bool {
        let rendering_enabled = self.mask & 0x18 != 0;
        if !rendering_enabled
            || !(self.scanline < 240 || self.scanline == self.pre_render_scanline())
        {
            // Outside active rendering the PPU address is driven by v, which
            // is how MMC3 test ROMs manually clock A12 via $2006/$2007.
            return self.v & 0x1000 != 0;
        }
        let (phase, table_high) = if (1..=256).contains(&self.dot) {
            ((self.dot - 1) % 8, self.control & 0x10 != 0)
        } else if (321..=336).contains(&self.dot) {
            ((self.dot - 321) % 8, self.control & 0x10 != 0)
        } else if (257..=320).contains(&self.dot) {
            let slot = usize::from((self.dot - 257) / 8);
            ((self.dot - 257) % 8, self.sprite_a12[slot])
        } else {
            return false;
        };
        phase >= 4 && table_high
    }

    fn sprite_tables_for_line(&self, line: i16) -> [bool; 8] {
        let height: i16 = if self.control & 0x20 != 0 { 16 } else { 8 };
        let default_table = if height == 16 {
            // Unused secondary-OAM slots fetch tile $FF; in 8x16 mode its LSB
            // selects pattern table $1000.
            true
        } else {
            self.control & 0x08 != 0
        };
        let mut tables = [default_table; 8];
        let first_sprite = usize::from(self.oam_addr) >> 2;
        let mut count = 0usize;
        for offset in 0..64usize {
            let sprite_index = (first_sprite + offset) & 63;
            let base = sprite_index * 4;
            let y = i16::from(self.oam[base]);
            let row = line - y - 1;
            if row < 0 || row >= height {
                continue;
            }
            if count >= 8 {
                break;
            }
            let tile = self.oam[base + 1];
            tables[count] = if height == 16 {
                tile & 0x01 != 0
            } else {
                self.control & 0x08 != 0
            };
            count += 1;
        }
        tables
    }

    #[inline]
    #[inline]
    fn advance_dot(&mut self, rendering_enabled: bool) {
        // On odd frames the pre-render scanline is one dot shorter when
        // rendering is enabled (dot 340 is skipped).
        if self.scanline == self.pre_render_scanline()
            && self.dot == 339
            && self.odd_frame
            && rendering_enabled
            && self.odd_frame_skip
        {
            self.dot = 0;
            self.scanline = 0;
            self.odd_frame = !self.odd_frame;
            return;
        }

        self.dot += 1;
        if self.dot >= 341 {
            self.dot = 0;
            if self.scanline >= self.pre_render_scanline() {
                self.scanline = 0;
                self.odd_frame = !self.odd_frame;
            } else {
                self.scanline += 1;
            }
        }
    }

    /// Current `(scanline, dot)` position.
    pub fn position(&self) -> (u16, u16) {
        (self.scanline, self.dot)
    }

    /// Monotonic PPU dot counter (used by mapper A12/IRQ timing).
    pub(crate) fn cycle(&self) -> u64 {
        self.cycle
    }

    /// Whether the visible part of a frame has completed.
    pub fn frame_complete(&self) -> bool {
        self.frame_complete
    }

    /// Consume the frame-complete flag.
    pub fn clear_frame_complete(&mut self) {
        self.frame_complete = false;
    }

    /// The framebuffer most recently rendered.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Consume a pending NMI request.
    pub fn take_nmi(&mut self) -> bool {
        std::mem::take(&mut self.nmi_pending)
    }

    /// Write one byte to OAM during OAM DMA (increments OAMADDR).
    pub(crate) fn oam_dma_write(&mut self, value: u8) {
        let value = if self.oam_addr & 0x03 == 2 {
            value & 0xE3
        } else {
            value
        };
        self.oam[usize::from(self.oam_addr)] = value;
        self.oam_addr = self.oam_addr.wrapping_add(1);
        self.io_bus = value;
    }

    pub(crate) fn cpu_read(&mut self, reg: u8, mapper: &mut Mapper, cart: &mut Cartridge) -> u8 {
        match reg & 0x07 {
            2 => {
                let result = (self.status & 0xE0) | (self.io_bus & 0x1F);
                if self.scanline == self.vblank_scanline && self.dot == 1 {
                    // Reading $2002 on the clock VBL would be set suppresses it
                    // for this frame (including NMI).
                    self.suppress_vblank = true;
                }
                self.status &= !0x80;
                self.write_toggle = false;
                self.io_bus = result;
                self.update_nmi();
                result
            }
            4 => {
                let mut value = self.oam[usize::from(self.oam_addr)];
                if self.oam_addr & 0x03 == 2 {
                    value &= 0xE3;
                }
                self.io_bus = value;
                value
            }
            7 => {
                let addr = self.v & 0x3FFF;
                let mirroring = mapper.mirroring();
                let result = if addr >= 0x3F00 {
                    // Palette reads return the 6-bit palette entry (masked by
                    // grayscale) with the high two bits from the PPU I/O bus.
                    let gray_mask = if self.mask & 0x01 != 0 { 0x30 } else { 0x3F };
                    let palette_value =
                        (self.read_palette(addr) & gray_mask) | (self.io_bus & 0xC0);
                    self.read_buffer = self.ppu_bus_read(self.v & 0x2FFF, mirroring, mapper, cart);
                    palette_value
                } else {
                    let buffered = self.read_buffer;
                    self.read_buffer = self.ppu_bus_read(addr, mirroring, mapper, cart);
                    buffered
                };
                self.increment_vram_addr();
                self.invalidate_line_cache();
                self.io_bus = result;
                result
            }
            _ => self.io_bus,
        }
    }

    pub(crate) fn cpu_write(
        &mut self,
        reg: u8,
        value: u8,
        mapper: &mut Mapper,
        cart: &mut Cartridge,
    ) {
        match reg & 0x07 {
            0 => {
                self.control = value;
                self.t = (self.t & !0x0C00) | ((u16::from(value) & 0x03) << 10);
                self.update_nmi();
            }
            1 => self.mask = value,
            2 => {}
            3 => self.oam_addr = value,
            4 => {
                let masked = if self.oam_addr & 0x03 == 2 {
                    value & 0xE3
                } else {
                    value
                };
                self.oam[usize::from(self.oam_addr)] = masked;
                self.oam_addr = self.oam_addr.wrapping_add(1);
            }
            5 => {
                if self.write_toggle {
                    self.t = (self.t & !0x73E0)
                        | ((u16::from(value) & 0x07) << 12)
                        | ((u16::from(value) & 0xF8) << 2);
                    self.write_toggle = false;
                } else {
                    self.t = (self.t & !0x001F) | (u16::from(value) >> 3);
                    self.fine_x = value & 0x07;
                    self.write_toggle = true;
                }
            }
            6 => {
                if self.write_toggle {
                    self.t = (self.t & 0xFF00) | u16::from(value);
                    self.v = self.t;
                    self.write_toggle = false;
                } else {
                    self.t = (self.t & 0x00FF) | ((u16::from(value) & 0x3F) << 8);
                    self.write_toggle = true;
                }
            }
            7 => {
                let addr = self.v & 0x3FFF;
                let mirroring = mapper.mirroring();
                self.ppu_bus_write(addr, value, mirroring, mapper, cart);
                self.increment_vram_addr();
            }
            _ => unreachable!("PPU register index is masked to 3 bits"),
        }
        // Mid-line writes to PPUCTRL/PPUMASK/PPUSCROLL/PPUADDR/PPUDATA change
        // what the rest of the line should look like; drop the line caches so
        // the per-pixel path sees the new registers and CHR/mirroring state.
        if matches!(reg & 0x07, 0 | 1 | 5 | 6 | 7) {
            self.invalidate_line_cache();
        }
        self.io_bus = value;
    }

    fn increment_vram_addr(&mut self) {
        let increment = if self.control & 0x04 != 0 { 32 } else { 1 };
        self.v = self.v.wrapping_add(increment) & 0x7FFF;
    }

    fn increment_y(&mut self) {
        if self.v & 0x7000 != 0x7000 {
            self.v = self.v.wrapping_add(0x1000) & 0x7FFF;
        } else {
            self.v &= !0x7000;
            let mut y = (self.v & 0x03E0) >> 5;
            if y == 29 {
                y = 0;
                self.v ^= 0x0800;
            } else if y == 31 {
                y = 0;
            } else {
                y += 1;
            }
            self.v = (self.v & !0x03E0) | (y << 5);
        }
    }

    fn copy_horizontal(&mut self) {
        self.v = (self.v & !0x041F) | (self.t & 0x041F);
    }

    fn copy_vertical(&mut self) {
        self.v = (self.v & !0x7BE0) | (self.t & 0x7BE0);
    }

    fn update_nmi(&mut self) {
        let line = (self.status & 0x80 != 0) && (self.control & 0x80 != 0);
        if line && !self.nmi_line {
            self.nmi_pending = true;
        }
        self.nmi_line = line;
    }

    fn ppu_bus_read(
        &mut self,
        addr: u16,
        mirroring: Mirroring,
        mapper: &mut Mapper,
        cart: &mut Cartridge,
    ) -> u8 {
        let addr = addr & 0x3FFF;
        match addr {
            0x0000..=0x1FFF => mapper.ppu_read(PpuAddr::new(addr), cart),
            0x2000..=0x3EFF => {
                let offset = (addr - 0x2000) & 0x0FFF;
                self.vram[Self::nametable_index(offset, mirroring)]
            }
            0x3F00..=0x3FFF => self.read_palette(addr),
            _ => 0,
        }
    }

    fn ppu_bus_write(
        &mut self,
        addr: u16,
        value: u8,
        mirroring: Mirroring,
        mapper: &mut Mapper,
        cart: &mut Cartridge,
    ) {
        let addr = addr & 0x3FFF;
        match addr {
            0x0000..=0x1FFF => mapper.ppu_write(PpuAddr::new(addr), value, cart),
            0x2000..=0x3EFF => {
                let offset = (addr - 0x2000) & 0x0FFF;
                let index = Self::nametable_index(offset, mirroring);
                self.vram[index] = value;
            }
            0x3F00..=0x3FFF => self.write_palette(addr, value),
            _ => {}
        }
    }

    fn nametable_index(offset: u16, mirroring: Mirroring) -> usize {
        let index = match mirroring {
            Mirroring::Horizontal => (offset & 0x03FF) | ((offset >> 1) & 0x0400),
            Mirroring::Vertical => offset & 0x07FF,
            Mirroring::FourScreen => offset & 0x0FFF,
            Mirroring::OneScreenLower => offset & 0x03FF,
            Mirroring::OneScreenUpper => 0x0400 | (offset & 0x03FF),
        };
        usize::from(index)
    }

    fn palette_index(addr: u16) -> usize {
        let mut index = usize::from(addr & 0x001F);
        if index & 0x13 == 0x10 {
            index -= 0x10;
        }
        index
    }

    pub(super) fn read_palette(&self, addr: u16) -> u8 {
        self.palette[Self::palette_index(addr)] & 0x3F
    }

    fn write_palette(&mut self, addr: u16, value: u8) {
        self.palette[Self::palette_index(addr)] = value & 0x3F;
    }

    pub(super) fn nametable_read(&self, addr: u16, mirroring: Mirroring) -> u8 {
        let offset = (addr.wrapping_sub(0x2000)) & 0x0FFF;
        self.vram[Self::nametable_index(offset, mirroring)]
    }
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl From<crate::state::legacy_v3::SpriteSlot> for SpriteSlot {
    fn from(value: crate::state::legacy_v3::SpriteSlot) -> Self {
        Self {
            x: value.x,
            attr: value.attr,
            low: value.low,
            high: value.high,
            sprite_zero: value.sprite_zero,
        }
    }
}

impl From<crate::state::legacy_v3::Ppu> for Ppu {
    fn from(value: crate::state::legacy_v3::Ppu) -> Self {
        Self {
            control: value.control,
            mask: value.mask,
            status: value.status,
            oam_addr: value.oam_addr,
            oam: value.oam,
            palette: value.palette,
            vram: value.vram,
            v: value.v,
            t: value.t,
            fine_x: value.fine_x,
            write_toggle: value.write_toggle,
            read_buffer: value.read_buffer,
            io_bus: value.io_bus,
            scanline: value.scanline,
            dot: value.dot,
            odd_frame: value.odd_frame,
            frame_complete: value.frame_complete,
            suppress_vblank: value.suppress_vblank,
            nmi_pending: value.nmi_pending,
            nmi_line: value.nmi_line,
            frame: value.frame.into(),
            line_v: value.line_v,
            line_fine_x: value.line_fine_x,
            sprites: value.sprites.map(SpriteSlot::from),
            sprite_count: value.sprite_count,
            sprite_a12: value.sprite_a12,
            cycle: value.cycle,
            a12: value.a12,
            scanlines_per_frame: value.scanlines_per_frame,
            odd_frame_skip: value.odd_frame_skip,
            vblank_scanline: value.vblank_scanline,
            bg_line: [0; 256],
            sprite_line: [SpritePixel::default(); 256],
            bg_line_valid: false,
            sprite_line_valid: false,
        }
    }
}
