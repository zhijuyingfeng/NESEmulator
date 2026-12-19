//! Top-level emulator facade.

use crate::bus::Bus;
use crate::buttons::Buttons;
use crate::cartridge::Cartridge;
use crate::cpu::Cpu;
use crate::error::{RomError, StateError};
use crate::frame::Frame;
use crate::region::Region;
use serde::{Deserialize, Serialize};

/// Runtime configuration for an [`Emulator`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    pub fn new(rom: &[u8], mut config: EmulatorConfig) -> Result<Self, RomError> {
        // Normalize the sample rate so the saved configuration always matches
        // the APU's configured rate and an untrusted state cannot request an
        // absurd number of samples per second.
        config.sample_rate = config.sample_rate.clamp(1, crate::apu::MAX_SAMPLE_RATE);
        let cartridge = Cartridge::parse(rom)?;
        let mut bus = Bus::new(cartridge)?;
        bus.configure_audio(config.region, config.sample_rate);
        bus.configure_region(config.region);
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
        // A debugger may have stepped past VBlank, leaving the flag set from
        // the previous frame; always run until the next completed frame.
        self.bus.clear_frame_complete();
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

    /// Number of audio samples currently buffered (bounded to two seconds).
    pub fn buffered_audio_samples(&self) -> usize {
        self.bus.buffered_audio_samples()
    }

    /// Change the audio sample rate for subsequent frames.
    ///
    /// The current machine state is preserved; buffered samples at the old
    /// rate are discarded. Hosts that change output device sample rate (or load
    /// a state recorded at another rate) can adapt without rebuilding the
    /// emulator.
    pub fn set_audio_sample_rate(&mut self, sample_rate: u32) {
        let sample_rate = sample_rate.clamp(1, crate::apu::MAX_SAMPLE_RATE);
        if self.config.sample_rate == sample_rate {
            return;
        }
        self.config.sample_rate = sample_rate;
        self.bus.set_audio_sample_rate(sample_rate);
    }

    /// Set the pressed buttons for controller `port` (0 or 1).
    pub fn set_buttons(&mut self, port: u8, buttons: Buttons) {
        self.bus.set_buttons(port, buttons);
    }

    /// Serialize the full machine state.
    pub fn save_state(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.save_state_into(&mut out);
        out
    }

    /// Serialize the full machine state into `out`, reusing its allocation.
    ///
    /// `out` is cleared first. The framebuffer and immutable CHR ROM are not
    /// stored; see the state module documentation for the chunked format.
    pub fn save_state_into(&self, out: &mut Vec<u8>) {
        crate::state::encode(
            crate::state::SaveStateV4 {
                config: self.config,
                cpu: self.cpu.clone(),
                bus: self.bus.save_state(),
            },
            out,
        );
    }

    /// Restore a save state produced by [`Emulator::save_state`].
    ///
    /// The saved configuration (region and sample rate) and all machine state
    /// are restored. Invalid or incompatible states return an error without
    /// applying the snapshot.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let state = crate::state::decode(bytes)?;
        if !(1..=crate::apu::MAX_SAMPLE_RATE).contains(&state.config.sample_rate) {
            return Err(StateError::Corrupt);
        }
        self.bus
            .load_state(state.bus, state.config.region, state.config.sample_rate)?;
        self.cpu = state.cpu;
        self.config = state.config;
        Ok(())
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
    use crate::cartridge::HEADER_LEN;

    fn nrom_rom(mapper: u16) -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 16 * 1024];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 16 KiB PRG
        rom[6] = ((mapper & 0x0F) << 4) as u8;
        rom[7] = (mapper & 0xF0) as u8;
        rom
    }

    #[test]
    fn set_audio_sample_rate_preserves_machine_state() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        emulator.run_frame();
        let cycles = emulator.cpu().cycles();
        let mut discard = Vec::new();
        emulator.drain_audio(&mut discard);

        emulator.set_audio_sample_rate(44_100);
        assert_eq!(emulator.config().sample_rate, 44_100);
        assert_eq!(emulator.cpu().cycles(), cycles);

        let frame = emulator.run_frame();
        assert_eq!(frame.pixels().len(), Frame::BYTE_LEN);
        let mut audio = Vec::new();
        emulator.drain_audio(&mut audio);
        assert!(!audio.is_empty());

        emulator.set_audio_sample_rate(u32::MAX);
        assert_eq!(emulator.config().sample_rate, crate::apu::MAX_SAMPLE_RATE);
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
    fn audio_is_generated_and_drained() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        let mut out = vec![0.25_f32];
        emulator.drain_audio(&mut out);
        assert_eq!(out, vec![0.25_f32]);
        emulator.run_frame();
        emulator.drain_audio(&mut out);
        assert!(out.len() > 1);
        assert!(!emulator.save_state().is_empty());
        assert_eq!(emulator.load_state(&[]), Err(StateError::InvalidFormat));
    }

    fn hash_bytes(bytes: &[u8], mut hash: u64) -> u64 {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    fn frame_hash(frame: &Frame) -> u64 {
        hash_bytes(frame.pixels(), 0xcbf2_9ce4_8422_2325)
    }

    fn audio_hash(samples: &[f32]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for &sample in samples {
            hash = hash_bytes(&sample.to_bits().to_le_bytes(), hash);
        }
        hash
    }

    fn mmc1_save_test_rom() -> Vec<u8> {
        let mut rom = vec![0u8; HEADER_LEN];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 4; // 4 x 16 KiB PRG banks
        rom[5] = 0; // CHR RAM
        rom[6] = 0x10; // mapper 1, horizontal mirroring
        let mut prg = vec![0u8; 4 * 0x4000];
        for (bank, chunk) in prg.chunks_mut(0x4000).enumerate() {
            chunk.fill(bank as u8);
        }
        let last = 3 * 0x4000;
        prg[last..last + 3].copy_from_slice(&[0x4C, 0x00, 0xC0]); // JMP $C000
        prg[last + 0x3FFA] = 0x00;
        prg[last + 0x3FFB] = 0xC0;
        prg[last + 0x3FFC] = 0x00;
        prg[last + 0x3FFD] = 0xC0; // reset -> $C000
        rom.extend_from_slice(&prg);
        rom
    }

    fn mmc1_write_reg(emulator: &mut Emulator, addr: u16, value: u8) {
        for bit in 0..5 {
            emulator
                .bus_mut()
                .cpu_write(CpuAddr::new(addr), (value >> bit) & 1);
        }
    }

    fn ppu_memory_write(emulator: &mut Emulator, addr: u16, data: &[u8]) {
        let bus = emulator.bus_mut();
        bus.cpu_write(CpuAddr::new(0x2006), (addr >> 8) as u8);
        bus.cpu_write(CpuAddr::new(0x2006), addr as u8);
        for &byte in data {
            bus.cpu_write(CpuAddr::new(0x2007), byte);
        }
    }

    fn configure_save_demo(emulator: &mut Emulator) {
        // Mapper state: horizontal mirroring, PRG mode 3, bank 1 at $8000.
        mmc1_write_reg(emulator, 0x8000, 0x0F);
        mmc1_write_reg(emulator, 0xE000, 1);

        // PPU memory: one solid tile, a populated nametable, palette.
        let mut tile = vec![0xFF; 8];
        tile.extend_from_slice(&[0x00; 8]);
        ppu_memory_write(emulator, 0x0010, &tile);
        ppu_memory_write(emulator, 0x3F00, &[0x0F, 0x16, 0x2A, 0x30]);
        ppu_memory_write(emulator, 0x2000, &vec![0x01; 960]);
        emulator.set_buttons(0, Buttons::A | Buttons::START);
        emulator.set_buttons(1, Buttons::B | Buttons::LEFT);
        let bus = emulator.bus_mut();
        bus.cpu_write(CpuAddr::new(0x2006), 0x20);
        bus.cpu_write(CpuAddr::new(0x2006), 0x00);

        // OAM and work RAM.
        bus.cpu_write(CpuAddr::new(0x2003), 0x00);
        for index in 0..32u8 {
            bus.cpu_write(CpuAddr::new(0x2004), index);
        }
        for index in 0..16u8 {
            bus.cpu_write(CpuAddr::new(0x0300 + u16::from(index)), index);
        }
        bus.cpu_write(CpuAddr::new(0x6000), 0x5A); // PRG RAM

        // APU: enable all channels first so the trigger writes below load their
        // length counters, then program the channels including DMC DMA.
        bus.cpu_write(CpuAddr::new(0x4015), 0x1F);
        for (addr, value) in [
            (0x4000u16, 0xBFu8),
            (0x4002, 0x10),
            (0x4003, 0x08),
            (0x4004, 0x7F),
            (0x4006, 0x20),
            (0x4007, 0x08),
            (0x4008, 0xFF),
            (0x400A, 0x30),
            (0x400B, 0x08),
            (0x400C, 0x3F),
            (0x400E, 0x03),
            (0x400F, 0x08),
            (0x4010, 0x0F),
            (0x4012, 0x00),
            (0x4013, 0x01),
        ] {
            bus.cpu_write(CpuAddr::new(addr), value);
        }

        bus.cpu_write(CpuAddr::new(0x2000), 0x00);
        bus.cpu_write(CpuAddr::new(0x2001), 0x0A); // background rendering
    }

    #[test]
    fn save_state_preserves_pending_boxcar_state() {
        let rom = mmc1_save_test_rom();
        for pre_frames in [12u32, 13, 23] {
            let mut original = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
            configure_save_demo(&mut original);
            for _ in 0..pre_frames {
                original.run_frame();
            }
            let mut discard = Vec::new();
            original.drain_audio(&mut discard);
            let saved = original.save_state();

            let mut direct = Vec::new();
            for _ in 0..15 {
                original.run_frame();
            }
            original.drain_audio(&mut direct);

            let mut loaded = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
            loaded.load_state(&saved).unwrap();
            let mut via_load = Vec::new();
            for _ in 0..15 {
                loaded.run_frame();
            }
            loaded.drain_audio(&mut via_load);

            assert!(!direct.is_empty(), "pre_frames={pre_frames}: no audio");
            assert!(
                direct.iter().any(|&sample| sample != 0.0),
                "pre_frames={pre_frames}: audio is silent"
            );
            assert_eq!(direct, via_load, "pre_frames={pre_frames}");
        }
    }

    #[test]
    fn save_state_roundtrip_preserves_frames_audio_and_mapper() {
        let rom = mmc1_save_test_rom();
        let mut original = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        configure_save_demo(&mut original);
        for _ in 0..12 {
            original.run_frame();
        }
        assert_eq!(original.bus_mut().cpu_read(CpuAddr::new(0x8000)), 1);
        let saved = original.save_state();
        assert_eq!(&saved[..4], b"NSSV");
        assert_eq!(saved, original.save_state());
        let saved_cycles = original.cpu().cycles();

        let mut direct_audio = Vec::new();
        for _ in 0..60 {
            original.run_frame();
        }
        original.drain_audio(&mut direct_audio);
        let direct_frame_hash = frame_hash(original.bus().ppu_frame());

        let mut loaded = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        loaded.load_state(&saved).unwrap();
        assert_eq!(loaded.cpu().cycles(), saved_cycles);
        assert_eq!(loaded.bus_mut().cpu_read(CpuAddr::new(0x8000)), 1);
        let mut check = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        check.load_state(&saved).unwrap();
        assert_eq!(check.bus_mut().cpu_read(CpuAddr::new(0x0300)), 0);
        assert_eq!(check.bus_mut().cpu_read(CpuAddr::new(0x030F)), 15);
        assert_eq!(check.bus_mut().cpu_read(CpuAddr::new(0x6000)), 0x5A);
        check.bus_mut().cpu_write(CpuAddr::new(0x4016), 1);
        check.bus_mut().cpu_write(CpuAddr::new(0x4016), 0);
        let buttons: Vec<u8> = (0..8)
            .map(|_| check.bus_mut().cpu_read(CpuAddr::new(0x4016)) & 1)
            .collect();
        assert_eq!(buttons[0], 1); // A
        assert_eq!(buttons[3], 1); // Start
        let mut loaded_audio = Vec::new();
        for _ in 0..60 {
            loaded.run_frame();
        }
        loaded.drain_audio(&mut loaded_audio);

        assert_eq!(frame_hash(loaded.bus().ppu_frame()), direct_frame_hash);
        assert_eq!(audio_hash(&loaded_audio), audio_hash(&direct_audio));
        assert_eq!(loaded.cpu().cycles(), original.cpu().cycles());
        assert_eq!(loaded_audio, direct_audio);
    }

    #[test]
    fn save_state_rejects_bad_envelopes_and_payloads() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        let state = emulator.save_state();
        assert_eq!(emulator.load_state(&[]), Err(StateError::InvalidFormat));
        let mut bad_magic = state.clone();
        bad_magic[0] = 0;
        assert_eq!(
            emulator.load_state(&bad_magic),
            Err(StateError::InvalidFormat)
        );
        let mut bad_version = state.clone();
        bad_version[4..8].copy_from_slice(&999u32.to_le_bytes());
        assert_eq!(
            emulator.load_state(&bad_version),
            Err(StateError::UnsupportedVersion(999))
        );
        let mut unreleased_v2 = state.clone();
        unreleased_v2[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(
            emulator.load_state(&unreleased_v2),
            Err(StateError::UnsupportedVersion(2))
        );
        let mut other_rom = nrom_rom(0);
        other_rom[16] = 0xEA;
        let mut other = Emulator::new(&other_rom, EmulatorConfig::default()).unwrap();
        assert_eq!(other.load_state(&state), Err(StateError::Corrupt));
        let mut vertical_rom = nrom_rom(0);
        vertical_rom[6] |= 1; // same PRG, different header mirroring
        let mut vertical = Emulator::new(&vertical_rom, EmulatorConfig::default()).unwrap();
        assert_eq!(vertical.load_state(&state), Err(StateError::Corrupt));
        let mut chr_rom = nrom_rom(0);
        chr_rom[5] = 1;
        chr_rom.extend_from_slice(&vec![0u8; 8 * 1024]);
        let mut chr_emulator = Emulator::new(&chr_rom, EmulatorConfig::default()).unwrap();
        assert_eq!(chr_emulator.load_state(&state), Err(StateError::Corrupt));
        let mut trailing = state.clone();
        trailing.extend_from_slice(b"trailing");
        assert_eq!(emulator.load_state(&trailing), Err(StateError::Corrupt));
        let mut truncated = state;
        truncated.pop();
        assert_eq!(emulator.load_state(&truncated), Err(StateError::Corrupt));
    }

    #[test]
    fn region_timing_uses_fractional_ppu_dots_and_longer_frames() {
        let mut rom = nrom_rom(0);
        rom[16..20].copy_from_slice(&[0xEA, 0x4C, 0x00, 0xC0]); // NOP; JMP $C000
        rom[16 + 0x3FFC] = 0x00;
        rom[16 + 0x3FFD] = 0xC0;
        let mut ntsc = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        let pal_config = EmulatorConfig {
            region: Region::Pal,
            sample_rate: 48_000,
        };
        let mut pal = Emulator::new(&rom, pal_config).unwrap();
        assert_eq!(ntsc.bus().ppu_position(), (0, 21));
        assert_eq!(pal.bus().ppu_position(), (0, 22));
        ntsc.step_instruction();
        pal.step_instruction();
        assert_eq!(ntsc.bus().ppu_position(), (0, 27));
        assert_eq!(pal.bus().ppu_position(), (0, 28));

        // The first frame only runs from the current position to VBlank; the
        // second measures a complete VBlank-to-VBlank frame.
        ntsc.run_frame();
        pal.run_frame();
        let ntsc_start = ntsc.cpu().cycles();
        ntsc.run_frame();
        let ntsc_cycles = ntsc.cpu().cycles() - ntsc_start;
        let pal_start = pal.cpu().cycles();
        pal.run_frame();
        let pal_cycles = pal.cpu().cycles() - pal_start;
        assert!(pal_cycles > ntsc_cycles + 3000);
        let mut dendy = Emulator::new(
            &rom,
            EmulatorConfig {
                region: Region::Dendy,
                sample_rate: 48_000,
            },
        )
        .unwrap();
        dendy.run_frame();
        assert_eq!(dendy.bus().ppu_position().0, 291);
    }

    #[test]
    fn emulator_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Emulator>();
        assert_send::<Cpu>();
        assert_send::<Bus>();
    }

    #[test]
    fn run_frame_after_stepping_past_vblank_runs_a_full_frame() {
        let mut emulator = Emulator::new(&nrom_rom(0), EmulatorConfig::default()).unwrap();
        emulator.run_frame();
        let mut guard = 0;
        while !emulator.bus().frame_complete() {
            emulator.step_instruction();
            guard += 1;
            assert!(guard < 1_000_000, "never crossed VBlank");
        }
        let before = emulator.cpu().cycles();
        emulator.run_frame();
        let ran = emulator.cpu().cycles() - before;
        assert!(
            ran > 20_000,
            "run_frame returned immediately after a debugger step past VBlank: {ran} cycles"
        );
    }

    #[test]
    fn load_state_restores_the_saved_configuration() {
        let rom = mmc1_save_test_rom();
        let pal_config = EmulatorConfig {
            region: Region::Pal,
            sample_rate: 44_100,
        };
        let mut pal = Emulator::new(&rom, pal_config).unwrap();
        pal.run_frame();
        let pal_cycles = pal.cpu().cycles();
        let state = pal.save_state();
        let mut ntsc = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        ntsc.load_state(&state).unwrap();
        assert_eq!(ntsc.config(), &pal_config);
        assert_eq!(ntsc.bus().ppu_position(), pal.bus().ppu_position());
        assert_eq!(ntsc.cpu().cycles(), pal_cycles);
        for _ in 0..5 {
            pal.run_frame();
            ntsc.run_frame();
        }
        assert_eq!(
            frame_hash(ntsc.bus().ppu_frame()),
            frame_hash(pal.bus().ppu_frame())
        );
        assert_eq!(ntsc.cpu().cycles(), pal.cpu().cycles());
    }

    #[test]
    fn zero_sample_rate_is_normalized_and_roundtrips() {
        let config = EmulatorConfig {
            region: Region::Ntsc,
            sample_rate: 0,
        };
        let emulator = Emulator::new(&nrom_rom(0), config).unwrap();
        assert_eq!(emulator.config().sample_rate, 1);
        let state = emulator.save_state();
        let mut loaded = Emulator::new(&nrom_rom(0), config).unwrap();
        loaded.load_state(&state).unwrap();
        assert_eq!(loaded.config().sample_rate, 1);

        let huge = EmulatorConfig {
            region: Region::Ntsc,
            sample_rate: u32::MAX,
        };
        let clamped = Emulator::new(&nrom_rom(0), huge).unwrap();
        assert_eq!(clamped.config().sample_rate, crate::apu::MAX_SAMPLE_RATE);
        let state = clamped.save_state();
        let mut loaded = Emulator::new(&nrom_rom(0), huge).unwrap();
        loaded.load_state(&state).unwrap();
        assert_eq!(loaded.config().sample_rate, crate::apu::MAX_SAMPLE_RATE);
    }

    #[test]
    fn identical_inputs_produce_identical_frames_and_audio() {
        let rom = mmc1_save_test_rom();
        let mut first = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        let mut second = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        configure_save_demo(&mut first);
        configure_save_demo(&mut second);
        for _ in 0..30 {
            first.run_frame();
            second.run_frame();
        }
        let mut first_audio = Vec::new();
        let mut second_audio = Vec::new();
        first.drain_audio(&mut first_audio);
        second.drain_audio(&mut second_audio);
        assert_eq!(first_audio, second_audio);
        assert_eq!(
            frame_hash(first.bus().ppu_frame()),
            frame_hash(second.bus().ppu_frame())
        );
        assert_eq!(first.cpu().cycles(), second.cpu().cycles());
    }

    #[test]
    fn load_state_fuzz_never_panics_and_keeps_the_emulator_usable() {
        let rom = nrom_rom(0);
        let mut emulator = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        let valid = emulator.save_state();
        let mut rng = 0x1234_5678u32;
        for round in 0..200 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let len = (rng as usize) % (valid.len() + 24);
            let mut bytes = vec![0u8; len];
            for byte in &mut bytes {
                rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *byte = (rng >> 24) as u8;
            }
            if round % 3 == 0 {
                bytes = valid[..len.min(valid.len())].to_vec();
            }
            let _ = emulator.load_state(&bytes);
        }
        emulator.load_state(&valid).unwrap();
        assert_eq!(emulator.run_frame().pixels().len(), Frame::BYTE_LEN);
    }

    #[test]
    fn unsupported_mapper_is_rejected() {
        let error = Emulator::new(&nrom_rom(5), EmulatorConfig::default()).unwrap_err();
        assert_eq!(error, RomError::UnsupportedMapper(5));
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
