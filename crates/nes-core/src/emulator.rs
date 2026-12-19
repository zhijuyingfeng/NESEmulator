//! Top-level emulator facade.

use crate::bus::Bus;
use crate::buttons::Buttons;
use crate::cartridge::Cartridge;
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
/// Phase C0 establishes the public API and the bus/cartridge plumbing.
/// CPU/PPU/APU execution lands in later phases; until then
/// [`Emulator::run_frame`] returns a blank 256x240 frame.
#[derive(Debug)]
pub struct Emulator {
    config: EmulatorConfig,
    bus: Bus,
    frame: Frame,
}

impl Emulator {
    /// Parse the iNES/NES 2.0 image, build the mapper, and return an emulator.
    pub fn new(rom: &[u8], config: EmulatorConfig) -> Result<Self, RomError> {
        let cartridge = Cartridge::parse(rom)?;
        let bus = Bus::new(cartridge)?;
        Ok(Self {
            config,
            bus,
            frame: Frame::new(),
        })
    }

    /// Reset the emulated hardware.
    ///
    /// CPU/PPU/APU reset behavior is added with those chips in C1/C2.
    pub fn reset(&mut self) {
        self.bus.reset();
        self.frame.pixels_mut().fill(0);
    }

    /// Run one complete frame and return its 256x240 RGBA8 framebuffer.
    ///
    /// TODO(C1/C2): execute CPU/PPU/APU until the PPU completes a frame.
    pub fn run_frame(&mut self) -> &Frame {
        &self.frame
    }

    /// Append all audio samples generated since the previous call.
    ///
    /// TODO(C3): APU sample generation. Nothing is produced in C0.
    pub fn drain_audio(&mut self, _out: &mut Vec<f32>) {}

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
    fn new_loads_nrom_and_run_frame_returns_a_blank_frame() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        assert_eq!(emulator.cartridge().mapper(), 0);
        assert_eq!(emulator.config(), &EmulatorConfig::default());
        assert_eq!(emulator.cartridge().prg_rom().len(), 16 * 1024);

        let frame = emulator.run_frame();
        assert_eq!(frame.pixels().len(), Frame::BYTE_LEN);
        assert!(frame.pixels().iter().all(|&byte| byte == 0));
    }

    #[test]
    fn audio_save_and_load_state_are_stubbed() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        let mut out = vec![0.25_f32];
        emulator.drain_audio(&mut out);
        assert_eq!(out, vec![0.25_f32]);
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
}
