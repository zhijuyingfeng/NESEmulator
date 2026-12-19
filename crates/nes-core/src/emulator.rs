//! Top-level emulator facade.

use crate::bus::Bus;
use crate::buttons::Buttons;
use crate::cartridge::Cartridge;
use crate::cpu::Cpu;
use crate::error::{RomError, StateError};
use crate::frame::Frame;
use crate::region::Region;

/// Runtime configuration for an [`Emulator`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct EmulatorConfig {
    /// Region timing model.
    pub region: Region,
    /// Audio sample rate requested from the core.
    pub sample_rate: u32,
}

impl Default for EmulatorConfig {
    fn default() -> Self {
        Self {
            region: Region::Ntsc,
            sample_rate: 48_000,
        }
    }
}

/// A complete NES emulator instance.
///
/// CPU execution, PPU rendering and APU audio are available from C3.
#[derive(Debug)]
pub struct Emulator {
    config: EmulatorConfig,
    bus: Bus,
    cpu: Cpu,
}

impl Emulator {
    /// Parse the iNES/NES 2.0 image, build the mapper, and return an emulator.
    pub fn new(rom: &[u8], config: EmulatorConfig) -> Result<Self, RomError> {
        let cartridge = Cartridge::parse(rom)?;
        let mut bus = Bus::new(cartridge)?;
        bus.configure_audio(config.region, config.sample_rate);
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        Ok(Self { config, bus, cpu })
    }

    /// Reset the emulated hardware.
    ///
    /// Resets PPU/framebuffer, mapper/controllers/open bus and runs the CPU
    /// reset sequence. Internal CPU RAM is preserved, matching hardware.
    pub fn reset(&mut self) {
        self.bus.reset();
        self.cpu.reset(&mut self.bus);
    }

    /// Run one complete frame and return its 256x240 RGBA8 framebuffer.
    ///
    /// Runs CPU instructions until the PPU reaches the start of VBlank (the
    /// visible part of the frame is complete). Audio is accumulated in the
    /// APU and can be drained with [`Emulator::drain_audio`].
    pub fn run_frame(&mut self) -> &Frame {
        while !self.bus.frame_complete() {
            if self.cpu.is_halted() {
                // KIL/JAM locks the CPU; keep the PPU running so frames still end.
                self.bus.tick_cpu_cycle();
            } else {
                self.step_instruction();
            }
        }
        self.bus.clear_frame_complete();
        self.bus.ppu_frame()
    }

    /// Execute exactly one CPU instruction.
    pub fn step_instruction(&mut self) {
        self.cpu.step(&mut self.bus);
    }

    /// Append all audio samples generated since the previous call.
    pub fn drain_audio(&mut self, out: &mut Vec<f32>) {
        self.bus.drain_audio(out);
    }

    /// Set the pressed buttons for controller `port` (0 or 1).
    pub fn set_buttons(&mut self, port: u8, buttons: Buttons) {
        self.bus.set_buttons(port, buttons);
    }

    /// Serialize the full machine state.
    ///
    /// TODO(C5): versioned save states. C0 returns an empty buffer.
    pub fn save_state(&self) -> Vec<u8> {
        Vec::new()
    }

    /// Restore a save state produced by [`Emulator::save_state`].
    ///
    /// TODO(C5): not implemented yet.
    pub fn load_state(&mut self, _bytes: &[u8]) -> Result<(), StateError> {
        Err(StateError::NotImplemented)
    }

    /// The configuration this emulator was created with.
    pub fn config(&self) -> &EmulatorConfig {
        &self.config
    }

    /// The parsed cartridge (header metadata and ROM memories).
    pub fn cartridge(&self) -> &Cartridge {
        self.bus.cartridge()
    }

    /// Read-only access to the CPU (registers, cycle count).
    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    /// Mutable CPU access, for tests and debuggers.
    pub fn cpu_mut(&mut self) -> &mut Cpu {
        &mut self.cpu
    }

    /// Direct read-only bus access, for tests and debugging.
    pub fn bus(&self) -> &Bus {
        &self.bus
    }

    /// Direct mutable bus access, for tests and debugging.
    pub fn bus_mut(&mut self) -> &mut Bus {
        &mut self.bus
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::CpuAddr;

    fn nrom_rom(mapper: u16) -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 16 * 1024];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 16 KiB PRG
        rom[6] = ((mapper & 0x0F) << 4) as u8;
        rom[7] = (mapper & 0xF0) as u8;
        rom
    }

    #[test]
    fn default_config_uses_ntsc_and_48khz() {
        let config = EmulatorConfig::default();
        assert_eq!(config.region, Region::Ntsc);
        assert_eq!(config.sample_rate, 48_000);
    }

    #[test]
    fn new_loads_nrom_and_run_frame_produces_a_full_frame() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        assert_eq!(emulator.cartridge().mapper(), 0);
        assert_eq!(emulator.config(), &EmulatorConfig::default());
        assert_eq!(emulator.cartridge().prg_rom().len(), 16 * 1024);

        let frame = emulator.run_frame();
        assert_eq!(frame.pixels().len(), Frame::BYTE_LEN);
        assert!(
            frame
                .pixels()
                .chunks_exact(Frame::BYTES_PER_PIXEL)
                .all(|pixel| pixel[3] == 255)
        );
    }

    #[test]
    fn audio_is_generated_and_save_load_state_are_stubbed() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        let mut out = vec![0.25_f32];
        emulator.drain_audio(&mut out);
        assert_eq!(out, vec![0.25_f32]);
        emulator.run_frame();
        emulator.drain_audio(&mut out);
        assert!(out.len() > 1);
        assert!(emulator.save_state().is_empty());
        assert_eq!(emulator.load_state(&[]), Err(StateError::NotImplemented));
    }

    #[test]
    fn unsupported_mapper_is_rejected() {
        let error = Emulator::new(&nrom_rom(1), EmulatorConfig::default()).unwrap_err();
        assert_eq!(error, RomError::UnsupportedMapper(1));
    }

    #[test]
    fn invalid_rom_is_rejected() {
        let error = Emulator::new(b"not a rom", EmulatorConfig::default()).unwrap_err();
        assert_eq!(
            error,
            RomError::TooShort {
                actual: 9,
                minimum: 16
            }
        );
    }

    #[test]
    fn reset_and_buttons_are_callable() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        emulator.set_buttons(0, Buttons::A | Buttons::START);
        emulator.set_buttons(2, Buttons::ALL);
        emulator.reset();
        assert_eq!(emulator.run_frame().pixels().len(), Frame::BYTE_LEN);
    }

    #[test]
    fn new_resets_cpu_and_step_instruction_executes() {
        let mut rom = nrom_rom(0);
        // 16 KiB PRG is mirrored at $8000-$BFFF and $C000-$FFFF, so PRG offset 0
        // is visible at $C000. Reset vector -> $C000.
        rom[16] = 0xA9; // LDA #$42
        rom[17] = 0x42;
        rom[16 + 0x3FFC] = 0x00;
        rom[16 + 0x3FFD] = 0xC0;

        let mut emulator = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        assert_eq!(emulator.cpu().pc(), CpuAddr::new(0xC000));
        assert_eq!(emulator.cpu().cycles(), 7);
        assert_eq!(emulator.bus().ppu_position(), (0, 21));

        emulator.step_instruction();
        assert_eq!(emulator.cpu().a(), 0x42);
        assert_eq!(emulator.cpu().pc(), CpuAddr::new(0xC002));
        assert_eq!(emulator.cpu().cycles(), 9);
    }

    #[test]
    fn oam_dma_transfers_page_and_stalls_cpu() {
        let code = [0xA9, 0x02, 0x8D, 0x14, 0x40, 0xEA]; // LDA #$02; STA $4014; NOP
        let mut rom = nrom_rom(0);
        rom[16..16 + code.len()].copy_from_slice(&code);
        rom[16 + 0x3FFC] = 0x00;
        rom[16 + 0x3FFD] = 0xC0; // reset -> $C000

        let mut emulator = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        for index in 0..256u16 {
            let value = (index as u8).wrapping_mul(3);
            emulator
                .bus_mut()
                .cpu_write(CpuAddr::new(0x0200 + index), value);
        }
        emulator.bus_mut().cpu_write(CpuAddr::new(0x2003), 0x05);

        emulator.step_instruction(); // LDA
        emulator.step_instruction(); // STA $4014
        assert_eq!(emulator.cpu().cycles(), 13);
        emulator.step_instruction(); // DMA + NOP
        assert_eq!(emulator.cpu().cycles(), 529); // 13 + 514 + 2
        assert_eq!(emulator.cpu().pc(), CpuAddr::new(0xC006));

        // OAMADDR is still 5 after the 256-byte wrap. OAM[5] holds page byte 0.
        let first = emulator.bus_mut().cpu_read(CpuAddr::new(0x2004));
        assert_eq!(first, 0);
        emulator.bus_mut().cpu_write(CpuAddr::new(0x2003), 0x04);
        let wrapped = emulator.bus_mut().cpu_read(CpuAddr::new(0x2004));
        assert_eq!(wrapped, 255u8.wrapping_mul(3)); // page byte 255 wrapped to OAM[4]
    }

    #[test]
    fn nmi_handler_runs_during_run_frame() {
        let mut rom = nrom_rom(0);
        // LDA #$80; STA $2000; JMP $C005
        let code = [0xA9, 0x80, 0x8D, 0x00, 0x20, 0x4C, 0x05, 0xC0];
        rom[16..16 + code.len()].copy_from_slice(&code);
        // NMI handler at PRG offset $100 => CPU $8100: INC $10; RTI
        rom[16 + 0x100] = 0xE6;
        rom[16 + 0x101] = 0x10;
        rom[16 + 0x102] = 0x40;
        rom[16 + 0x3FFA] = 0x00;
        rom[16 + 0x3FFB] = 0x81; // NMI vector -> $8100
        rom[16 + 0x3FFC] = 0x00;
        rom[16 + 0x3FFD] = 0xC0; // reset -> $C000

        let mut emulator = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        emulator.run_frame();
        emulator.run_frame();
        let count = emulator.bus_mut().cpu_read(CpuAddr::new(0x0010));
        assert!(count > 0, "NMI handler did not run");
    }
}
