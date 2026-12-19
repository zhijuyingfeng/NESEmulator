//! CPU/PPU bus and memory map.
//!
//! Implements the CPU address map, 2 KiB WRAM, controller strobe/shift
//! registers, an open-bus latch, cartridge/mapper routing and the PPU register
//! window, plus the APU register/IRQ and DMC DMA hooks.

use crate::address::{CpuAddr, PpuAddr};
use crate::apu::Apu;
use crate::buttons::Buttons;
use crate::cartridge::Cartridge;
use crate::error::{RomError, StateError};
use crate::frame::Frame;
use crate::mapper::{self, Mapper, MapperImpl};
use crate::ppu::Ppu;
use crate::region::Region;
use serde::{Deserialize, Serialize};

/// Size of the NES internal CPU RAM.
pub const RAM_SIZE: usize = 0x800;
/// Mask for the 11-bit internal RAM address.
const RAM_MASK: usize = RAM_SIZE - 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Controller {
    buttons: Buttons,
    strobe: bool,
    shift: u8,
}

impl Controller {
    fn new() -> Self {
        Self {
            buttons: Buttons::empty(),
            strobe: false,
            shift: 0,
        }
    }

    fn reset(&mut self) {
        self.strobe = false;
        self.shift = self.buttons.bits();
    }

    fn write(&mut self, value: u8) {
        self.strobe = value & 1 != 0;
        if self.strobe {
            self.shift = self.buttons.bits();
        }
    }

    fn read(&mut self) -> u8 {
        if self.strobe {
            self.shift = self.buttons.bits();
        }
        let bit = self.shift & 1;
        if !self.strobe {
            self.shift = (self.shift >> 1) | 0x80;
        }
        bit
    }
}

/// CPU/PPU bus state: memory, cartridge, mapper, controllers and open bus.
#[derive(Debug)]
pub struct Bus {
    ram: [u8; RAM_SIZE],
    cartridge: Cartridge,
    mapper: Mapper,
    controllers: [Controller; 2],
    open_bus: u8,
    ppu: Ppu,
    apu: Apu,
    oam_dma: Option<u8>,
    ppu_rate_num: u32,
    ppu_rate_den: u32,
    ppu_dot_accumulator: u32,
    #[cfg(test)]
    pub(crate) read_log: Vec<CpuAddr>,
    #[cfg(test)]
    pub(crate) write_log: Vec<(CpuAddr, u8)>,
}

/// Serializable snapshot of all bus-owned state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BusState {
    pub(crate) ram: Vec<u8>,
    pub(crate) controllers: [Controller; 2],
    pub(crate) open_bus: u8,
    pub(crate) ppu: Ppu,
    pub(crate) apu: Apu,
    pub(crate) oam_dma: Option<u8>,
    pub(crate) mapper_state: MapperState,
    pub(crate) prg_ram: Vec<u8>,
    /// CHR RAM contents; `None` for CHR ROM cartridges (ROM is not stored).
    pub(crate) chr_mem: Option<Vec<u8>>,
    pub(crate) ppu_rate_num: u32,
    pub(crate) ppu_rate_den: u32,
    pub(crate) ppu_dot_accumulator: u32,
    pub(crate) cartridge_fingerprint: u64,
}

/// Versioned mapper-owned state inside a save state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MapperState {
    pub(crate) kind: u16,
    pub(crate) version: u8,
    pub(crate) bytes: Vec<u8>,
}

/// Mapper state version used by format-3 states. All five mapper layouts were
/// unchanged between the introduction of v3 (`6c6d46d`) and v4 (`8c3c464`).
const LEGACY_V3_MAPPER_STATE_VERSION: u8 = 1;

/// Bus fields other than PPU, APU, mapper state and cartridge memories.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BusCoreState {
    pub(crate) ram: Vec<u8>,
    pub(crate) controllers: [Controller; 2],
    pub(crate) open_bus: u8,
    pub(crate) oam_dma: Option<u8>,
    pub(crate) ppu_rate_num: u32,
    pub(crate) ppu_rate_den: u32,
    pub(crate) ppu_dot_accumulator: u32,
    pub(crate) cartridge_fingerprint: u64,
}

impl Bus {
    /// Build a bus for a cartridge, constructing the mapper it declares.
    pub fn new(cartridge: Cartridge) -> Result<Self, RomError> {
        let mapper = mapper::create(&cartridge)?;
        Ok(Self {
            ram: [0; RAM_SIZE],
            cartridge,
            mapper,
            controllers: [Controller::new(), Controller::new()],
            open_bus: 0,
            ppu: Ppu::new(),
            apu: Apu::default(),
            oam_dma: None,
            ppu_rate_num: 3,
            ppu_rate_den: 1,
            ppu_dot_accumulator: 0,
            #[cfg(test)]
            read_log: Vec::new(),
            #[cfg(test)]
            write_log: Vec::new(),
        })
    }

    /// Perform a CPU read and update the open-bus latch.
    #[inline]
    pub fn cpu_read(&mut self, addr: CpuAddr) -> u8 {
        #[cfg(test)]
        self.read_log.push(addr);
        if addr.get() == 0x4015 {
            // $4015 is internal to the 2A03: the returned status does not drive
            // the external data bus, so the open-bus latch keeps its old value
            // (bit 5 of the result comes from it).
            return (self.open_bus & 0x20) | self.apu.read_status();
        }
        let value = match addr.get() {
            0x0000..=0x1FFF => self.ram[usize::from(addr.get()) & RAM_MASK],
            0x2000..=0x3FFF => self.ppu_register_read(addr),
            0x4000..=0x401F => match addr.get() {
                0x4014 => self.open_bus,
                0x4016 => (self.open_bus & 0xFE) | self.controllers[0].read(),
                0x4017 => (self.open_bus & 0xFE) | self.controllers[1].read(),
                _ => self.open_bus,
            },
            0x4020..=0xFFFF => self
                .mapper
                .cpu_read(addr, &mut self.cartridge)
                .unwrap_or(self.open_bus),
        };
        self.open_bus = value;
        value
    }

    /// Perform a CPU write and update the open-bus latch.
    #[inline]
    pub fn cpu_write(&mut self, addr: CpuAddr, value: u8) {
        #[cfg(test)]
        self.write_log.push((addr, value));
        match addr.get() {
            0x0000..=0x1FFF => {
                self.ram[usize::from(addr.get()) & RAM_MASK] = value;
            }
            0x2000..=0x3FFF => self.ppu_register_write(addr, value),
            0x4000..=0x401F => match addr.get() {
                0x4014 => self.oam_dma = Some(value),
                0x4016 => {
                    self.controllers[0].write(value);
                    self.controllers[1].write(value);
                }
                _ => self.apu_register_write(addr, value),
            },
            0x4020..=0xFFFF => {
                self.mapper.cpu_write(addr, value, &mut self.cartridge);
                // A mapper write can change CHR banking or mirroring, which
                // invalidates the PPU's per-line caches for the current line.
                self.ppu.invalidate_line_cache();
            }
        }
        self.open_bus = value;
    }

    /// Perform a PPU bus read (pattern tables are routed to the mapper).
    pub fn ppu_read(&mut self, addr: PpuAddr) -> u8 {
        if addr.get() <= 0x1FFF {
            self.mapper.ppu_read(addr, &mut self.cartridge)
        } else {
            0
        }
    }

    /// Perform a PPU bus write (CHR RAM is routed to the mapper).
    pub fn ppu_write(&mut self, addr: PpuAddr, value: u8) {
        if addr.get() <= 0x1FFF {
            self.mapper.ppu_write(addr, value, &mut self.cartridge);
        }
    }

    /// Set the pressed buttons for controller `port` (0 or 1).
    pub fn set_buttons(&mut self, port: u8, buttons: Buttons) {
        if let Some(controller) = self.controllers.get_mut(usize::from(port)) {
            controller.buttons = buttons;
        }
    }

    /// The cartridge owned by this bus.
    pub fn cartridge(&self) -> &Cartridge {
        &self.cartridge
    }

    /// Current value of the CPU data-bus open-bus latch.
    pub fn open_bus(&self) -> u8 {
        self.open_bus
    }

    /// Advance PPU/APU timing by one CPU cycle.
    #[inline]
    pub(crate) fn tick_cpu_cycle(&mut self) {
        let Bus {
            ppu,
            apu,
            mapper,
            cartridge,
            ppu_rate_num,
            ppu_rate_den,
            ppu_dot_accumulator,
            ..
        } = self;
        if *ppu_rate_den == 1 {
            // NTSC/Dendy: exactly 3 PPU dots per CPU cycle. Skip the
            // accumulator loop entirely.
            for _ in 0..*ppu_rate_num {
                ppu.tick(mapper, cartridge);
            }
        } else {
            *ppu_dot_accumulator += *ppu_rate_num;
            while *ppu_dot_accumulator >= *ppu_rate_den {
                *ppu_dot_accumulator -= *ppu_rate_den;
                ppu.tick(mapper, cartridge);
            }
        }
        apu.tick_cpu_cycle();
    }

    /// Current PPU position as `(scanline, dot)`.
    pub fn ppu_position(&self) -> (u16, u16) {
        self.ppu.position()
    }

    /// Read-only access to the PPU.
    pub fn ppu(&self) -> &Ppu {
        &self.ppu
    }

    /// Whether the PPU has completed the visible part of a frame.
    pub fn frame_complete(&self) -> bool {
        self.ppu.frame_complete()
    }

    /// Consume the frame-complete flag.
    pub fn clear_frame_complete(&mut self) {
        self.ppu.clear_frame_complete();
    }

    /// The PPU's framebuffer.
    pub fn ppu_frame(&self) -> &Frame {
        self.ppu.frame()
    }

    /// Consume a pending PPU NMI request.
    #[inline]
    pub(crate) fn take_nmi(&mut self) -> bool {
        self.ppu.take_nmi()
    }

    /// Combined level-sensitive IRQ line from APU and mapper IRQ sources.
    #[inline]
    pub(crate) fn irq_line(&self) -> bool {
        self.apu.irq_line() || self.mapper.irq_line_at(self.ppu.cycle())
    }

    /// Consume a pending DMC DMA request address.
    #[inline]
    pub(crate) fn take_dmc_dma(&mut self) -> Option<u16> {
        self.apu.take_dma_request()
    }

    /// Deliver a byte fetched for the DMC DMA request.
    pub(crate) fn dmc_dma_write(&mut self, value: u8) {
        self.apu.dmc_dma_write(value);
    }

    /// Consume a pending OAM DMA request.
    #[inline]
    pub(crate) fn take_oam_dma(&mut self) -> Option<u8> {
        self.oam_dma.take()
    }

    /// Write one byte to OAM during OAM DMA.
    pub(crate) fn oam_dma_write(&mut self, value: u8) {
        self.ppu.oam_dma_write(value);
    }

    /// Reset controllers, mapper state and the open-bus latch.
    ///
    /// Internal RAM content is preserved across a reset, matching hardware.
    pub fn reset(&mut self) {
        self.open_bus = 0;
        for controller in &mut self.controllers {
            controller.reset();
        }
        self.mapper.reset();
        self.ppu.reset();
        self.apu.reset();
        self.oam_dma = None;
        self.ppu_dot_accumulator = 0;
    }

    fn ppu_register_read(&mut self, addr: CpuAddr) -> u8 {
        let reg = (addr.get() & 0x0007) as u8;
        let Bus {
            ppu,
            mapper,
            cartridge,
            ..
        } = self;
        ppu.cpu_read(reg, mapper, cartridge)
    }

    fn ppu_register_write(&mut self, addr: CpuAddr, value: u8) {
        let reg = (addr.get() & 0x0007) as u8;
        let Bus {
            ppu,
            mapper,
            cartridge,
            ..
        } = self;
        ppu.cpu_write(reg, value, mapper, cartridge);
    }

    fn apu_register_write(&mut self, addr: CpuAddr, value: u8) {
        self.apu.write_register(addr.get(), value);
    }

    /// Select the APU clock and output sample rate.
    pub fn configure_audio(&mut self, region: Region, sample_rate: u32) {
        self.apu.configure(region.cpu_clock_hz(), sample_rate);
    }

    /// Change the APU output sample rate without resetting the APU.
    pub fn set_audio_sample_rate(&mut self, sample_rate: u32) {
        self.apu.set_sample_rate(sample_rate);
    }

    /// Select the PPU/CPU clock ratio and frame scanline count for a region.
    pub fn configure_region(&mut self, region: Region) {
        let (num, den) = region.ppu_dots_per_cpu_cycle();
        self.ppu_rate_num = num;
        self.ppu_rate_den = den;
        self.ppu_dot_accumulator = 0;
        self.ppu.configure_scanlines(
            region.scanlines_per_frame(),
            region.odd_frame_skip(),
            region.vblank_scanline(),
        );
    }

    /// Append audio samples generated since the previous call.
    pub fn drain_audio(&mut self, out: &mut Vec<f32>) {
        self.apu.drain_audio(out);
    }

    /// Number of audio samples currently buffered in the APU.
    pub fn buffered_audio_samples(&self) -> usize {
        self.apu.buffered_samples()
    }

    pub(crate) fn save_state(&self) -> BusState {
        BusState {
            ram: self.ram.to_vec(),
            controllers: self.controllers.clone(),
            open_bus: self.open_bus,
            ppu: self.ppu.clone(),
            apu: self.apu.clone(),
            oam_dma: self.oam_dma,
            mapper_state: MapperState {
                kind: self.cartridge.mapper(),
                version: self.mapper.state_version(),
                bytes: self.mapper.save_state(),
            },
            prg_ram: self.cartridge.prg_ram().to_vec(),
            chr_mem: self
                .cartridge
                .chr_ram()
                .then(|| self.cartridge.chr().to_vec()),
            ppu_rate_num: self.ppu_rate_num,
            ppu_rate_den: self.ppu_rate_den,
            ppu_dot_accumulator: self.ppu_dot_accumulator,
            cartridge_fingerprint: self.cartridge.fingerprint(),
        }
    }

    pub(crate) fn load_state(
        &mut self,
        state: BusState,
        region: Region,
        sample_rate: u32,
    ) -> Result<(), StateError> {
        let (rate_num, rate_den) = region.ppu_dots_per_cpu_cycle();
        let chr_matches = match &state.chr_mem {
            Some(chr) if self.cartridge.chr_ram() => chr.len() == self.cartridge.chr().len(),
            // Version 3 states always stored CHR bytes; accept them for CHR ROM
            // cartridges only when they match the ROM exactly.
            Some(chr) => chr.as_slice() == self.cartridge.chr(),
            None => !self.cartridge.chr_ram(),
        };
        if state.ram.len() != RAM_SIZE
            || state.prg_ram.len() != self.cartridge.prg_ram().len()
            || !chr_matches
            || state.ppu_rate_num != rate_num
            || state.ppu_rate_den != rate_den
            || state.ppu_dot_accumulator >= state.ppu_rate_den
            || state.mapper_state.kind != self.cartridge.mapper()
            || state.cartridge_fingerprint != self.cartridge.fingerprint()
            || !state.ppu.is_valid_state()
            || !state.ppu.timing_matches(region)
            || !state.apu.is_valid_state()
            || !state.apu.timing_matches(region, sample_rate)
        {
            return Err(StateError::Corrupt);
        }
        // Load into a fresh mapper first so a corrupt mapper payload leaves the
        // live machine unchanged.
        let mut mapper = mapper::create(&self.cartridge).map_err(|_| StateError::Corrupt)?;
        mapper.load_state(state.mapper_state.version, &state.mapper_state.bytes)?;
        self.ram.copy_from_slice(&state.ram);
        self.controllers = state.controllers;
        self.open_bus = state.open_bus;
        self.ppu = state.ppu;
        self.apu = state.apu;
        self.apu.refresh_derived();
        self.oam_dma = state.oam_dma;
        self.cartridge.prg_ram_mut().copy_from_slice(&state.prg_ram);
        if let Some(chr) = &state.chr_mem {
            if self.cartridge.chr_ram() {
                self.cartridge.chr_mut().copy_from_slice(chr);
            }
        }
        self.ppu_rate_num = state.ppu_rate_num;
        self.ppu_rate_den = state.ppu_rate_den;
        self.ppu_dot_accumulator = state.ppu_dot_accumulator;
        self.mapper = mapper;
        self.ppu.refresh_line_cache();
        Ok(())
    }
}

impl From<crate::state::legacy_v3::Controller> for Controller {
    fn from(value: crate::state::legacy_v3::Controller) -> Self {
        Self {
            buttons: Buttons::from_bits(value.buttons.0),
            strobe: value.strobe,
            shift: value.shift,
        }
    }
}

impl From<crate::state::legacy_v3::BusState> for BusState {
    fn from(value: crate::state::legacy_v3::BusState) -> Self {
        Self {
            ram: value.ram,
            controllers: value.controllers.map(Controller::from),
            open_bus: value.open_bus,
            ppu: value.ppu.into(),
            apu: value.apu.into(),
            oam_dma: value.oam_dma,
            mapper_state: MapperState {
                kind: value.mapper,
                version: LEGACY_V3_MAPPER_STATE_VERSION,
                bytes: value.mapper_state,
            },
            prg_ram: value.prg_ram,
            // Version 3 always stored CHR bytes; the bus accepts them for CHR
            // ROM only when they equal the cartridge's ROM.
            chr_mem: Some(value.chr_mem),
            ppu_rate_num: value.ppu_rate_num,
            ppu_rate_den: value.ppu_rate_den,
            ppu_dot_accumulator: value.ppu_dot_accumulator,
            cartridge_fingerprint: value.cartridge_fingerprint,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::{CHR_ROM_BANK_SIZE, HEADER_LEN, PRG_ROM_BANK_SIZE};

    fn test_bus(prg_banks: u8, chr_banks: u8) -> Bus {
        let mut rom = vec![0u8; HEADER_LEN];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = prg_banks;
        rom[5] = chr_banks;

        let prg_len = usize::from(prg_banks) * PRG_ROM_BANK_SIZE;
        let chr_len = usize::from(chr_banks) * CHR_ROM_BANK_SIZE;
        let mut data = vec![0u8; prg_len + chr_len];
        for (index, byte) in data[..prg_len].iter_mut().enumerate() {
            *byte = (index / 0x100) as u8;
        }
        for (index, byte) in data[prg_len..].iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        rom.extend_from_slice(&data);

        Bus::new(Cartridge::parse(&rom).unwrap()).unwrap()
    }

    #[test]
    fn internal_ram_is_mirrored_every_2k() {
        let mut bus = test_bus(1, 0);
        bus.cpu_write(CpuAddr::new(0x0000), 0x12);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x0800)), 0x12);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x1000)), 0x12);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x1800)), 0x12);

        bus.cpu_write(CpuAddr::new(0x1FFF), 0x34);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x07FF)), 0x34);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x17FF)), 0x34);
    }

    #[test]
    fn open_bus_returns_the_last_value() {
        let mut bus = test_bus(1, 0);
        bus.cpu_write(CpuAddr::new(0x4020), 0xAB);
        // $4020 is not mapped by NROM, so the read returns open bus.
        assert_eq!(bus.cpu_read(CpuAddr::new(0x4020)), 0xAB);
        assert_eq!(bus.open_bus(), 0xAB);

        bus.cpu_write(CpuAddr::new(0x0000), 0xCD);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x0000)), 0xCD);
        // Reading a write-only PPU register returns the PPU I/O latch.
        bus.cpu_write(CpuAddr::new(0x2003), 0xCD);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x2000)), 0xCD);
        // $4014 (OAM DMA) is write-only and reads as open bus.
        assert_eq!(bus.cpu_read(CpuAddr::new(0x4014)), 0xCD);
    }

    #[test]
    fn nrom_cartridge_is_mapped_at_8000() {
        let mut bus = test_bus(2, 1);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x8000)), 0);
        assert_eq!(bus.cpu_read(CpuAddr::new(0xC000)), 0x40);
        assert_eq!(bus.cpu_read(CpuAddr::new(0xFFFF)), 0x7F);
        // PRG RAM / trainer space is not mapped by NROM in C0.
        bus.cpu_write(CpuAddr::new(0x6000), 0x55);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x6000)), 0x55);
    }

    #[test]
    fn ppu_chr_access_goes_through_the_mapper() {
        let mut bus = test_bus(1, 1);
        assert_eq!(bus.ppu_read(PpuAddr::new(0x0123)), (0x0123 % 251) as u8);

        // Unmapped PPU space is a C0 placeholder.
        assert_eq!(bus.ppu_read(PpuAddr::new(0x2000)), 0);
        bus.ppu_write(PpuAddr::new(0x2000), 0xAA);
    }

    #[test]
    fn chr_ram_is_writable_through_the_bus() {
        let mut bus = test_bus(1, 0);
        bus.ppu_write(PpuAddr::new(0x0042), 0xAB);
        assert_eq!(bus.ppu_read(PpuAddr::new(0x0042)), 0xAB);
    }

    #[test]
    fn controller_strobe_and_shift_order() {
        let mut bus = test_bus(1, 0);
        bus.set_buttons(0, Buttons::A | Buttons::START);
        bus.cpu_write(CpuAddr::new(0x4016), 1);
        bus.cpu_write(CpuAddr::new(0x4016), 0);

        let expected = [1, 0, 0, 1, 0, 0, 0, 0, 1];
        for bit in expected {
            let value = bus.cpu_read(CpuAddr::new(0x4016));
            assert_eq!(value & 1, bit);
        }
    }

    #[test]
    fn controller_two_reads_from_4017() {
        let mut bus = test_bus(1, 0);
        bus.set_buttons(1, Buttons::RIGHT);
        bus.cpu_write(CpuAddr::new(0x4016), 1);
        bus.cpu_write(CpuAddr::new(0x4016), 0);

        let expected = [0, 0, 0, 0, 0, 0, 0, 1, 1];
        for bit in expected {
            let value = bus.cpu_read(CpuAddr::new(0x4017));
            assert_eq!(value & 1, bit);
        }
    }

    #[test]
    fn strobe_high_keeps_returning_a() {
        let mut bus = test_bus(1, 0);
        bus.set_buttons(0, Buttons::A);
        bus.cpu_write(CpuAddr::new(0x4016), 1);
        for _ in 0..4 {
            assert_eq!(bus.cpu_read(CpuAddr::new(0x4016)) & 1, 1);
        }
        bus.cpu_write(CpuAddr::new(0x4016), 0);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x4016)) & 1, 1);
    }

    #[test]
    fn reset_preserves_ram_but_clears_open_bus() {
        let mut bus = test_bus(1, 0);
        bus.cpu_write(CpuAddr::new(0x0000), 0x42);
        bus.cpu_write(CpuAddr::new(0x4020), 0x99);
        bus.reset();

        assert_eq!(bus.open_bus(), 0);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x0000)), 0x42);
    }

    #[test]
    fn invalid_controller_port_is_ignored() {
        let mut bus = test_bus(1, 0);
        bus.set_buttons(2, Buttons::ALL);
        assert_eq!(bus.cpu_read(CpuAddr::new(0x4016)) & 1, 0);
    }

    #[test]
    fn dma_hook_accepts_a_page_without_panicking() {
        let mut bus = test_bus(1, 0);
        bus.cpu_write(CpuAddr::new(0x4014), 0x02);
        assert_eq!(bus.open_bus(), 0x02);
    }
}

#[cfg(test)]
mod p0_regression_tests {
    use super::*;
    use crate::cartridge::HEADER_LEN;

    fn test_bus() -> Bus {
        let mut rom = vec![0u8; HEADER_LEN + 16 * 1024];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 16 KiB PRG, CHR RAM
        Bus::new(Cartridge::parse(&rom).unwrap()).unwrap()
    }

    #[test]
    fn reading_4015_preserves_open_bus_bit5_and_latch() {
        let mut bus = test_bus();
        bus.open_bus = 0xFF;
        let value = bus.cpu_read(CpuAddr::new(0x4015));
        assert_eq!(value & 0x20, 0x20);
        assert_eq!(value & 0x1F, 0);
        // The APU status read does not drive the external bus.
        assert_eq!(bus.open_bus(), 0xFF);
        // A later open-bus read still sees the previous latch value.
        assert_eq!(bus.cpu_read(CpuAddr::new(0x4014)), 0xFF);
    }

    #[test]
    fn mapper_writes_invalidate_ppu_line_cache() {
        let mut bus = test_bus();
        bus.cpu_write(CpuAddr::new(0x2001), 0x1E);
        while bus.ppu_position() != (1, 1) {
            bus.tick_cpu_cycle();
        }
        assert!(bus.ppu().line_cache_valid().0);
        assert!(bus.ppu().line_cache_valid().1);

        bus.cpu_write(CpuAddr::new(0x8000), 0x00);
        assert!(!bus.ppu().line_cache_valid().0);
        assert!(!bus.ppu().line_cache_valid().1);
    }
}
