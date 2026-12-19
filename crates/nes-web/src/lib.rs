//! WebAssembly bindings for the NES emulator core.
//!
//! The JavaScript shell in `web/` owns the DOM, canvas, audio, input and
//! persistence; this crate exposes a small, copy-minimal surface over
//! [`nes_core::Emulator`].
//!
//! Frame pixels are exposed as a pointer into the emulator's framebuffer; the
//! JS shell builds a `Uint8ClampedArray` view over `wasm.memory` and copies it
//! into an `ImageData` each rendered frame.

use nes_core::{Buttons, Emulator, EmulatorConfig, Region};
use wasm_bindgen::prelude::*;

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn region_name(region: Region) -> &'static str {
    match region {
        Region::Ntsc => "ntsc",
        Region::Pal => "pal",
        Region::Dendy => "dendy",
    }
}

/// A live NES emulator instance for the browser.
#[wasm_bindgen]
pub struct WebEmulator {
    emulator: Emulator,
    rom_hash: u64,
    frame_ptr: usize,
    frame_len: usize,
}

#[wasm_bindgen]
impl WebEmulator {
    /// Create an emulator from raw ROM bytes.
    ///
    /// `region` is `"ntsc"`, `"pal"` or `"dendy"`; `sample_rate` is the
    /// WebAudio sample rate.
    #[wasm_bindgen(constructor)]
    pub fn new(rom: &[u8], region: &str, sample_rate: u32) -> Result<WebEmulator, JsValue> {
        let region = match region {
            "ntsc" => Region::Ntsc,
            "pal" => Region::Pal,
            "dendy" => Region::Dendy,
            other => return Err(JsValue::from_str(&format!("unknown region: {other}"))),
        };
        let config = EmulatorConfig {
            region,
            sample_rate: sample_rate.max(1),
        };
        let emulator = Emulator::new(rom, config)
            .map_err(|error| JsValue::from_str(&format!("ROM error: {error}")))?;
        let mut web = Self {
            emulator,
            rom_hash: fnv1a(rom),
            frame_ptr: 0,
            frame_len: 0,
        };
        web.sync_frame();
        Ok(web)
    }

    fn sync_frame(&mut self) {
        let pixels = self.emulator.bus().ppu_frame().pixels();
        self.frame_ptr = pixels.as_ptr() as usize;
        self.frame_len = pixels.len();
    }

    /// Run one emulated frame (until the next VBlank).
    pub fn run_frame(&mut self) {
        self.emulator.run_frame();
        self.sync_frame();
    }

    /// Pointer to the RGBA8 framebuffer (256x240x4 bytes) in wasm memory.
    pub fn frame_ptr(&self) -> usize {
        self.frame_ptr
    }

    pub fn frame_len(&self) -> usize {
        self.frame_len
    }

    /// Set controller port 0 buttons (NES button bitmask).
    pub fn set_buttons(&mut self, bits: u8) {
        self.emulator.set_buttons(0, Buttons::from_bits(bits));
    }

    /// Drain all audio samples produced since the last call (mono f32).
    pub fn drain_audio(&mut self) -> Vec<f32> {
        let mut out = Vec::new();
        self.emulator.drain_audio(&mut out);
        out
    }

    pub fn save_state(&self) -> Vec<u8> {
        self.emulator.save_state()
    }

    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        self.emulator
            .load_state(bytes)
            .map_err(|error| JsValue::from_str(&format!("state error: {error}")))?;
        self.sync_frame();
        Ok(())
    }

    pub fn reset(&mut self) {
        self.emulator.reset();
        self.sync_frame();
    }

    /// FNV-1a 64-bit hash of the ROM, as 16 lowercase hex digits.
    pub fn rom_hash(&self) -> String {
        format!("{:016x}", self.rom_hash)
    }

    pub fn region(&self) -> String {
        region_name(self.emulator.config().region).to_owned()
    }

    pub fn frames_per_second(&self) -> f64 {
        self.emulator.config().region.frames_per_second()
    }

    pub fn mapper(&self) -> u16 {
        self.emulator.cartridge().mapper()
    }

    pub fn prg_rom_size(&self) -> usize {
        self.emulator.cartridge().header().prg_rom_size
    }

    pub fn chr_rom_size(&self) -> usize {
        self.emulator.cartridge().header().chr_rom_size
    }

    pub fn battery(&self) -> bool {
        self.emulator.cartridge().header().battery
    }

    pub fn cpu_cycles(&self) -> f64 {
        self.emulator.cpu().cycles() as f64
    }

    pub fn buffered_audio_samples(&self) -> usize {
        self.emulator.buffered_audio_samples()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_names_and_hash_are_stable() {
        assert_eq!(region_name(Region::Ntsc), "ntsc");
        assert_eq!(region_name(Region::Pal), "pal");
        assert_eq!(region_name(Region::Dendy), "dendy");
        assert_ne!(fnv1a(b"abc"), fnv1a(b"abd"));
    }
}
