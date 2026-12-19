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
    /// Reused audio drain buffer; read from JS via `audio_ptr()`/`audio_len()`.
    audio_buf: Vec<f32>,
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
            audio_buf: Vec::new(),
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

    /// Set the buttons for controller port 0 or 1 (NES button bitmask).
    pub fn set_buttons(&mut self, port: u8, bits: u8) {
        self.emulator.set_buttons(port, Buttons::from_bits(bits));
    }

    /// Drain all audio samples produced since the last call into the internal
    /// buffer; read them with `audio_ptr()` / `audio_len()`. Reusing the
    /// buffer avoids a wasm allocation per frame.
    pub fn drain_audio(&mut self) {
        self.audio_buf.clear();
        self.emulator.drain_audio(&mut self.audio_buf);
    }

    /// Pointer to the drained mono f32 samples in wasm memory.
    pub fn audio_ptr(&self) -> usize {
        self.audio_buf.as_ptr() as usize
    }

    pub fn audio_len(&self) -> usize {
        self.audio_buf.len()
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

    pub fn sample_rate(&self) -> u32 {
        self.emulator.config().sample_rate
    }

    /// Change the output sample rate (e.g. after loading a state recorded at
    /// another rate) while keeping the machine state.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.emulator.set_audio_sample_rate(sample_rate);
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

    fn nrom_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 16 * 1024 + 8 * 1024];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 16 KiB PRG
        rom[5] = 1; // 8 KiB CHR
        // Reset/NMI/IRQ vectors: NROM-128 maps the 16 KiB PRG at $8000 and
        // $C000; point all vectors at a `JMP $8000` loop at $8000.
        let prg = 16 + 16 * 1024 - 6;
        rom[prg..prg + 2].copy_from_slice(&[0x00, 0x80]);
        rom[prg + 2..prg + 4].copy_from_slice(&[0x00, 0x80]);
        rom[prg + 4..prg + 6].copy_from_slice(&[0x00, 0x80]);
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        rom
    }

    #[test]
    fn region_names_and_hash_are_stable() {
        assert_eq!(region_name(Region::Ntsc), "ntsc");
        assert_eq!(region_name(Region::Pal), "pal");
        assert_eq!(region_name(Region::Dendy), "dendy");
        assert_ne!(fnv1a(b"abc"), fnv1a(b"abd"));
    }

    #[test]
    fn web_emulator_runs_saves_and_changes_sample_rate() {
        let rom = nrom_rom();
        let mut emulator = WebEmulator::new(&rom, "ntsc", 48_000).unwrap();
        assert_eq!(emulator.mapper(), 0);
        assert_eq!(emulator.prg_rom_size(), 16 * 1024);
        assert_eq!(emulator.chr_rom_size(), 8 * 1024);
        assert!(!emulator.battery());
        assert_eq!(emulator.rom_hash().len(), 16);
        assert!(emulator.frame_ptr() != 0);
        assert_eq!(emulator.frame_len(), 256 * 240 * 4);

        emulator.run_frame();
        emulator.set_buttons(0, 0x01);
        let state = emulator.save_state();
        assert!(!state.is_empty());

        // A second instance created at another rate can load the state; the
        // web shell then adopts its own AudioContext rate.
        let mut loaded = WebEmulator::new(&rom, "ntsc", 44_100).unwrap();
        loaded.load_state(&state).unwrap();
        assert_eq!(loaded.sample_rate(), 48_000);
        loaded.set_sample_rate(44_100);
        assert_eq!(loaded.sample_rate(), 44_100);
        loaded.run_frame();
        assert_eq!(loaded.frame_len(), 256 * 240 * 4);

        // Error paths return `JsValue`, which is not constructible on
        // non-wasm32 test builds; ROM/config validation is covered in nes-core.
    }
}
