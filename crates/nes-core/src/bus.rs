//! CPU/PPU bus and memory map.
//!
//! Implements the CPU address map, 2 KiB WRAM, controller strobe/shift
//! registers, an open-bus latch, cartridge/mapper routing and the PPU register
//! window, plus the APU register/IRQ and DMC DMA hooks.

use crate::address::{CpuAddr, PpuAddr};
use crate::apu::Apu;
use crate::buttons::Buttons;
use crate::cartridge::{Cartridge, HeaderFormat, Mirroring};
use crate::error::{RomError, StateError};
use crate::frame::Frame;
use crate::mapper::{self, Mapper};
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
    mapper: Box<dyn Mapper>,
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
    pub(crate) mapper_state: Vec<u8>,
    pub(crate) prg_ram: Vec<u8>,
    pub(crate) chr_mem: Vec<u8>,
    pub(crate) ppu_rate_num: u32,
    pub(crate) ppu_rate_den: u32,
    pub(crate) ppu_dot_accumulator: u32,
    pub(crate) mapper: u16,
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
        let value = match addr.get() {
            0x0000..=0x1FFF => self.ram[usize::from(addr.get()) & RAM_MASK],
            0x2000..=0x3FFF => self.ppu_register_read(addr),
            0x4000..=0x401F => match addr.get() {
                0x4014 => self.open_bus,
                0x4016 => (self.open_bus & 0xFE) | self.controllers[0].read(),
                0x4017 => (self.open_bus & 0xFE) | self.controllers[1].read(),
                _ => self.apu_register_read(addr),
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
            0x4020..=0xFFFF => self.mapper.cpu_write(addr, value, &mut self.cartridge),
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
        *ppu_dot_accumulator += *ppu_rate_num;
        while *ppu_dot_accumulator >= *ppu_rate_den {
            *ppu_dot_accumulator -= *ppu_rate_den;
            ppu.tick(mapper.as_mut(), cartridge);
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
        ppu.cpu_read(reg, mapper.as_mut(), cartridge)
    }

    fn ppu_register_write(&mut self, addr: CpuAddr, value: u8) {
        let reg = (addr.get() & 0x0007) as u8;
        let Bus {
            ppu,
            mapper,
            cartridge,
            ..
        } = self;
        ppu.cpu_write(reg, value, mapper.as_mut(), cartridge);
    }

    fn apu_register_read(&mut self, addr: CpuAddr) -> u8 {
        if addr.get() == 0x4015 {
            self.apu.read_status()
        } else {
            self.open_bus
        }
    }

    fn apu_register_write(&mut self, addr: CpuAddr, value: u8) {
        self.apu.write_register(addr.get(), value);
    }

    /// Select the APU clock and output sample rate.
    pub fn configure_audio(&mut self, region: Region, sample_rate: u32) {
        self.apu.configure(region.cpu_clock_hz(), sample_rate);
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
            mapper_state: self.mapper.save_state(),
            prg_ram: self.cartridge.prg_ram().to_vec(),
            chr_mem: self.cartridge.chr().to_vec(),
            ppu_rate_num: self.ppu_rate_num,
            ppu_rate_den: self.ppu_rate_den,
            ppu_dot_accumulator: self.ppu_dot_accumulator,
            mapper: self.cartridge.mapper(),
            cartridge_fingerprint: cartridge_fingerprint(&self.cartridge),
        }
    }

    pub(crate) fn load_state(
        &mut self,
        state: BusState,
        region: Region,
        sample_rate: u32,
    ) -> Result<(), StateError> {
        let (rate_num, rate_den) = region.ppu_dots_per_cpu_cycle();
        if state.ram.len() != RAM_SIZE
            || state.prg_ram.len() != self.cartridge.prg_ram().len()
            || state.chr_mem.len() != self.cartridge.chr().len()
            || state.ppu_rate_num != rate_num
            || state.ppu_rate_den != rate_den
            || state.ppu_dot_accumulator >= state.ppu_rate_den
            || state.mapper != self.cartridge.mapper()
            || state.cartridge_fingerprint != cartridge_fingerprint(&self.cartridge)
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
        mapper.load_state(&state.mapper_state)?;
        self.ram.copy_from_slice(&state.ram);
        self.controllers = state.controllers;
        self.open_bus = state.open_bus;
        self.ppu = state.ppu;
        self.apu = state.apu;
        self.apu.refresh_derived();
        self.oam_dma = state.oam_dma;
        self.cartridge.prg_ram_mut().copy_from_slice(&state.prg_ram);
        self.cartridge.chr_mut().copy_from_slice(&state.chr_mem);
        self.ppu_rate_num = state.ppu_rate_num;
        self.ppu_rate_den = state.ppu_rate_den;
        self.ppu_dot_accumulator = state.ppu_dot_accumulator;
        self.mapper = mapper;
        {
            let Bus {
                ppu,
                mapper,
                cartridge,
                ..
            } = self;
            ppu.refresh_line_cache(mapper.as_mut(), cartridge);
        }
        Ok(())
    }
}

fn fingerprint_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn cartridge_fingerprint(cart: &Cartridge) -> u64 {
    let header = cart.header();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fingerprint_bytes(
        hash,
        &match header.format {
            HeaderFormat::INes => 0u8,
            HeaderFormat::Nes2 => 1u8,
        }
        .to_le_bytes(),
    );
    hash = fingerprint_bytes(hash, &header.mapper.to_le_bytes());
    hash = fingerprint_bytes(hash, &[header.submapper]);
    hash = fingerprint_bytes(
        hash,
        &[match header.mirroring {
            Mirroring::Horizontal => 0,
            Mirroring::Vertical => 1,
            Mirroring::FourScreen => 2,
            Mirroring::OneScreenLower => 3,
            Mirroring::OneScreenUpper => 4,
        }],
    );
    hash = fingerprint_bytes(
        hash,
        &[
            u8::from(header.battery),
            u8::from(header.trainer),
            u8::from(cart.chr_ram()),
        ],
    );
    hash = fingerprint_bytes(hash, &(header.prg_rom_size as u64).to_le_bytes());
    hash = fingerprint_bytes(hash, &(header.chr_rom_size as u64).to_le_bytes());
    hash = fingerprint_bytes(hash, &(header.prg_ram_size as u64).to_le_bytes());
    hash = fingerprint_bytes(hash, &(header.prg_nvram_size as u64).to_le_bytes());
    hash = fingerprint_bytes(hash, cart.prg_rom());
    if !cart.chr_ram() {
        hash = fingerprint_bytes(hash, cart.chr());
    }
    if let Some(trainer) = cart.trainer() {
        hash = fingerprint_bytes(hash, trainer);
    }
    hash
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
