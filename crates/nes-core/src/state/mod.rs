//! Save-state serialization and determinism helpers.
//!
//! The public API is `Emulator::save_state` / `Emulator::save_state_into` /
//! `Emulator::load_state`.
//!
//! # Format version 4
//!
//! ```text
//! "NSSV"            4-byte magic
//! version: u32 LE   4 (current)
//! chunks...         repeated until end of buffer
//! ```
//!
//! Each chunk is `[id: u8][version: u8][length: u32 LE][payload: length bytes]`.
//! Chunk ids are:
//!
//! | id | payload |
//! |---:|---|
//! | 1 | `EmulatorConfig` (postcard) |
//! | 2 | CPU state (postcard) |
//! | 3 | `BusCoreState` (postcard): RAM, controllers, open bus, OAM DMA, timing, cartridge fingerprint |
//! | 4 | PPU state (postcard; the framebuffer is **not** stored) |
//! | 5 | APU state (postcard, including buffered samples, filter history and pending boxcar state; chunk version 2, version 1 accepted) |
//! | 6 | mapper state: `kind: u16 LE` + mapper bytes; chunk version is the mapper state version |
//! | 7 | PRG RAM (raw bytes) |
//! | 8 | CHR RAM (raw bytes; only present for CHR RAM cartridges) |
//!
//! Unknown chunk ids are skipped, so future versions can add optional chunks
//! without breaking older readers. Known chunks with an unsupported version
//! return `StateError::UnsupportedVersion`. Missing or duplicate required
//! chunks return `StateError::Corrupt`.
//!
//! The framebuffer and immutable CHR ROM are deliberately omitted: the
//! framebuffer is refilled as the next frame is rendered, and CHR ROM comes
//! from the cartridge (validated through the cached cartridge fingerprint).
//!
//! # Older versions
//!
//! - Version 3 (core v0.1) is a single postcard payload with the frozen layout
//!   in [`legacy_v3`]; it is migrated on load.
//! - Versions 1 and 2 were unreleased development formats and are rejected
//!   with `StateError::UnsupportedVersion`.

pub(crate) mod legacy_v3;

use crate::bus::{BusCoreState, BusState, MapperState};
use crate::cpu::Cpu;
use crate::emulator::EmulatorConfig;
use crate::error::StateError;
use crate::ppu::Ppu;
use serde::Serialize;
use serde::de::DeserializeOwned;

const MAGIC: [u8; 4] = *b"NSSV";

/// Current save-state format version.
pub(crate) const STATE_VERSION: u32 = 4;

/// Version of the core (non-mapper) chunks in format 4.
const CHUNK_VERSION: u8 = 1;

const CHUNK_CONFIG: u8 = 1;
const CHUNK_CPU: u8 = 2;
const CHUNK_BUS: u8 = 3;
const CHUNK_PPU: u8 = 4;
const CHUNK_APU: u8 = 5;
const CHUNK_MAPPER: u8 = 6;
const CHUNK_PRG_RAM: u8 = 7;
const CHUNK_CHR_RAM: u8 = 8;

/// Logical state serialized by the current format.
#[derive(Debug)]
pub(crate) struct SaveStateV4 {
    pub(crate) config: EmulatorConfig,
    pub(crate) cpu: Cpu,
    pub(crate) bus: BusState,
}

/// Serialize a complete machine state into `out` (which is cleared first).
pub(crate) fn encode(state: SaveStateV4, out: &mut Vec<u8>) {
    out.clear();
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&STATE_VERSION.to_le_bytes());

    let SaveStateV4 { config, cpu, bus } = state;
    let BusState {
        ram,
        controllers,
        open_bus,
        ppu,
        apu,
        oam_dma,
        mapper_state,
        prg_ram,
        chr_mem,
        ppu_rate_num,
        ppu_rate_den,
        ppu_dot_accumulator,
        cartridge_fingerprint,
    } = bus;

    write_postcard_chunk(out, CHUNK_CONFIG, CHUNK_VERSION, &config);
    write_postcard_chunk(out, CHUNK_CPU, CHUNK_VERSION, &cpu);
    let core = BusCoreState {
        ram,
        controllers,
        open_bus,
        oam_dma,
        ppu_rate_num,
        ppu_rate_den,
        ppu_dot_accumulator,
        cartridge_fingerprint,
    };
    write_postcard_chunk(out, CHUNK_BUS, CHUNK_VERSION, &core);
    write_postcard_chunk(out, CHUNK_PPU, CHUNK_VERSION, &ppu);
    write_postcard_chunk(out, CHUNK_APU, crate::apu::STATE_VERSION, &apu);

    let mut mapper_payload = Vec::with_capacity(2 + mapper_state.bytes.len());
    mapper_payload.extend_from_slice(&mapper_state.kind.to_le_bytes());
    mapper_payload.extend_from_slice(&mapper_state.bytes);
    write_chunk(out, CHUNK_MAPPER, mapper_state.version, &mapper_payload);

    write_chunk(out, CHUNK_PRG_RAM, CHUNK_VERSION, &prg_ram);
    if let Some(chr) = &chr_mem {
        write_chunk(out, CHUNK_CHR_RAM, CHUNK_VERSION, chr);
    }
}

fn write_postcard_chunk<T: Serialize>(out: &mut Vec<u8>, id: u8, version: u8, value: &T) {
    let payload = postcard::to_allocvec(value).expect("serializing to a Vec cannot fail");
    write_chunk(out, id, version, &payload);
}

fn write_chunk(out: &mut Vec<u8>, id: u8, version: u8, payload: &[u8]) {
    out.push(id);
    out.push(version);
    let len = u32::try_from(payload.len()).expect("save-state chunk exceeds 4 GiB");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
}

/// Decode a save state, dispatching by the envelope version.
pub(crate) fn decode(bytes: &[u8]) -> Result<SaveStateV4, StateError> {
    if bytes.len() < 8 {
        return Err(StateError::InvalidFormat);
    }
    if bytes[..4] != MAGIC {
        return Err(StateError::InvalidFormat);
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let payload = &bytes[8..];
    match version {
        STATE_VERSION => decode_v4(payload),
        3 => decode_v3(payload),
        other => Err(StateError::UnsupportedVersion(other)),
    }
}

fn decode_v3(payload: &[u8]) -> Result<SaveStateV4, StateError> {
    let legacy: legacy_v3::SaveStateV3 = parse_postcard(payload)?;
    Ok(SaveStateV4 {
        config: legacy.config.into(),
        cpu: legacy.cpu.into(),
        bus: legacy.bus.into(),
    })
}

fn decode_v4(mut payload: &[u8]) -> Result<SaveStateV4, StateError> {
    let mut config: Option<EmulatorConfig> = None;
    let mut cpu: Option<Cpu> = None;
    let mut bus_core: Option<BusCoreState> = None;
    let mut ppu: Option<Ppu> = None;
    let mut apu: Option<crate::apu::Apu> = None;
    let mut mapper: Option<MapperState> = None;
    let mut prg_ram: Option<Vec<u8>> = None;
    let mut chr_mem: Option<Vec<u8>> = None;

    while !payload.is_empty() {
        if payload.len() < 6 {
            return Err(StateError::Corrupt);
        }
        let id = payload[0];
        let version = payload[1];
        let len = u32::from_le_bytes([payload[2], payload[3], payload[4], payload[5]]) as usize;
        payload = &payload[6..];
        if payload.len() < len {
            return Err(StateError::Corrupt);
        }
        let data = &payload[..len];
        payload = &payload[len..];

        match id {
            CHUNK_CONFIG => {
                require_chunk_version(version)?;
                set_once(&mut config, parse_postcard(data)?)?;
            }
            CHUNK_CPU => {
                require_chunk_version(version)?;
                set_once(&mut cpu, parse_postcard(data)?)?;
            }
            CHUNK_BUS => {
                require_chunk_version(version)?;
                set_once(&mut bus_core, parse_postcard(data)?)?;
            }
            CHUNK_PPU => {
                require_chunk_version(version)?;
                set_once(&mut ppu, parse_postcard(data)?)?;
            }
            CHUNK_APU => {
                set_once(&mut apu, crate::apu::decode_state(version, data)?)?;
            }
            CHUNK_MAPPER => {
                if mapper.is_some() || data.len() < 2 {
                    return Err(StateError::Corrupt);
                }
                let kind = u16::from_le_bytes([data[0], data[1]]);
                mapper = Some(MapperState {
                    kind,
                    version,
                    bytes: data[2..].to_vec(),
                });
            }
            CHUNK_PRG_RAM => {
                require_chunk_version(version)?;
                if prg_ram.is_some() {
                    return Err(StateError::Corrupt);
                }
                prg_ram = Some(data.to_vec());
            }
            CHUNK_CHR_RAM => {
                require_chunk_version(version)?;
                if chr_mem.is_some() {
                    return Err(StateError::Corrupt);
                }
                chr_mem = Some(data.to_vec());
            }
            // Unknown chunks are optional extensions; skip them.
            _ => {}
        }
    }

    let core = bus_core.ok_or(StateError::Corrupt)?;
    Ok(SaveStateV4 {
        config: config.ok_or(StateError::Corrupt)?,
        cpu: cpu.ok_or(StateError::Corrupt)?,
        bus: BusState {
            ram: core.ram,
            controllers: core.controllers,
            open_bus: core.open_bus,
            ppu: ppu.ok_or(StateError::Corrupt)?,
            apu: apu.ok_or(StateError::Corrupt)?,
            oam_dma: core.oam_dma,
            mapper_state: mapper.ok_or(StateError::Corrupt)?,
            prg_ram: prg_ram.ok_or(StateError::Corrupt)?,
            chr_mem,
            ppu_rate_num: core.ppu_rate_num,
            ppu_rate_den: core.ppu_rate_den,
            ppu_dot_accumulator: core.ppu_dot_accumulator,
            cartridge_fingerprint: core.cartridge_fingerprint,
        },
    })
}

fn require_chunk_version(version: u8) -> Result<(), StateError> {
    if version == CHUNK_VERSION {
        Ok(())
    } else {
        Err(StateError::UnsupportedVersion(u32::from(version)))
    }
}

fn set_once<T>(slot: &mut Option<T>, value: T) -> Result<(), StateError> {
    if slot.is_some() {
        return Err(StateError::Corrupt);
    }
    *slot = Some(value);
    Ok(())
}

fn parse_postcard<T: DeserializeOwned>(data: &[u8]) -> Result<T, StateError> {
    let (value, rest): (T, _) = postcard::take_from_bytes(data).map_err(|_| StateError::Corrupt)?;
    if !rest.is_empty() {
        return Err(StateError::Corrupt);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::CpuAddr;
    use crate::buttons::Buttons;
    use crate::emulator::Emulator;
    use crate::region::Region;

    const V3_FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/state_v3.rle");

    fn fixture_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 16 * 1024];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 16 KiB PRG, CHR RAM
        let code: &[u8] = &[
            0xA9, 0x3F, 0x8D, 0x06, 0x20, // LDA #$3F; STA $2006
            0xA9, 0x00, 0x8D, 0x06, 0x20, // LDA #$00; STA $2006
            0xA9, 0x16, 0x8D, 0x07, 0x20, // LDA #$16; STA $2007
            0xA9, 0x0A, 0x8D, 0x01, 0x20, // LDA #$0A; STA $2001
            0xA9, 0xBF, 0x8D, 0x00, 0x40, // pulse1 control
            0xA9, 0x10, 0x8D, 0x02, 0x40, // pulse1 timer low
            0xA9, 0x0F, 0x8D, 0x15, 0x40, // enable channels
            0xA9, 0x08, 0x8D, 0x03, 0x40, // pulse1 timer high
            0x4C, 0x28, 0xC0, // JMP $C028 (self)
        ];
        rom[16..16 + code.len()].copy_from_slice(code);
        rom[16 + 0x3FFC] = 0x00;
        rom[16 + 0x3FFD] = 0xC0;
        rom
    }

    fn fnv(bytes: &[u8], mut hash: u64) -> u64 {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    fn frame_hash(frame: &crate::frame::Frame) -> u64 {
        fnv(frame.pixels(), 0xcbf2_9ce4_8422_2325)
    }

    fn audio_hash(samples: &[f32]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for &sample in samples {
            hash = fnv(&sample.to_bits().to_le_bytes(), hash);
        }
        hash
    }

    fn rle_decode(data: &[u8]) -> Vec<u8> {
        let orig_len = u32::from_le_bytes(data[..4].try_into().expect("fixture header")) as usize;
        let words = orig_len / 4;
        let mut out = Vec::with_capacity(orig_len);
        let mut cursor = 4usize;
        let mut decoded_words = 0usize;
        while decoded_words < words {
            let tag = data[cursor];
            cursor += 1;
            let run = if tag == 255 {
                let run = u32::from_le_bytes(data[cursor..cursor + 4].try_into().unwrap()) as usize;
                cursor += 4;
                run
            } else {
                usize::from(tag) + 1
            };
            let word = &data[cursor..cursor + 4];
            cursor += 4;
            assert!(decoded_words + run <= words, "fixture RLE overflow");
            for _ in 0..run {
                out.extend_from_slice(word);
            }
            decoded_words += run;
        }
        out.extend_from_slice(&data[cursor..]);
        assert_eq!(out.len(), orig_len, "fixture length");
        out
    }

    /// Parse a v4 state into `(id, version, payload_start, payload_len)`.
    fn chunks(bytes: &[u8]) -> Vec<(u8, u8, usize, usize)> {
        assert_eq!(&bytes[..4], b"NSSV");
        assert_eq!(
            u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
            STATE_VERSION
        );
        let mut payload = &bytes[8..];
        let mut base = 8usize;
        let mut out = Vec::new();
        while !payload.is_empty() {
            let id = payload[0];
            let version = payload[1];
            let len = u32::from_le_bytes(payload[2..6].try_into().unwrap()) as usize;
            out.push((id, version, base + 6, len));
            base += 6 + len;
            payload = &payload[6 + len..];
        }
        out
    }

    fn append_chunk(bytes: &mut Vec<u8>, id: u8, version: u8, payload: &[u8]) {
        write_chunk(bytes, id, version, payload);
    }

    #[test]
    fn legacy_v3_fixture_migrates_and_reproduces_old_run() {
        // Fixture was emitted by commit 132ea14 (core v0.1, state version 3)
        // from `fixture_rom()` after 5 frames, with buttons A+Start held and
        // $0300/$6000 written. It is RLE-compressed word-wise.
        let state = rle_decode(V3_FIXTURE);
        assert_eq!(state.len(), 284_534);
        assert_eq!(fnv(&state, 0xcbf2_9ce4_8422_2325), 0x79da_013a_7dd3_afc2);

        let mut emulator = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        emulator.load_state(&state).unwrap();
        assert_eq!(emulator.cpu().cycles(), 146_518);
        assert_eq!(emulator.bus().ppu_position(), (241, 7));
        assert_eq!(emulator.bus_mut().cpu_read(CpuAddr::new(0x0300)), 0x5A);
        assert_eq!(emulator.bus_mut().cpu_read(CpuAddr::new(0x6000)), 0xAB);
        // Controller state (A + Start) survived migration.
        emulator.bus_mut().cpu_write(CpuAddr::new(0x4016), 1);
        emulator.bus_mut().cpu_write(CpuAddr::new(0x4016), 0);
        let buttons: Vec<u8> = (0..8)
            .map(|_| emulator.bus_mut().cpu_read(CpuAddr::new(0x4016)) & 1)
            .collect();
        assert_eq!(buttons[0], 1); // A
        assert_eq!(buttons[3], 1); // Start

        let mut audio = Vec::new();
        for _ in 0..30 {
            emulator.run_frame();
        }
        emulator.drain_audio(&mut audio);
        // Values recorded from the old core after loading the same v3 state.
        assert_eq!(emulator.cpu().cycles(), 1_039_933);
        assert_eq!(emulator.bus().ppu_position(), (241, 7));
        assert_eq!(audio.len(), 27_890);
        // 0.4.0 switched the APU decimator to boxcar averaging, so the audio
        // samples differ from the old point-sampled core (which hashed to
        // 0x189c_0602_ceda_efe6); timing, audio length and the frame hash
        // below are unchanged.
        assert_eq!(audio_hash(&audio), 0x83fc_895b_ffb3_197c);
        assert_eq!(
            frame_hash(emulator.bus().ppu_frame()),
            0xc519_86f2_9a4e_a325
        );

        // A cartridge with different runtime-relevant header bits is rejected.
        let mut vertical_rom = fixture_rom();
        vertical_rom[6] |= 1;
        let mut vertical = Emulator::new(&vertical_rom, EmulatorConfig::default()).unwrap();
        assert_eq!(vertical.load_state(&state), Err(StateError::Corrupt));
    }

    #[test]
    fn v1_and_v2_envelopes_are_unsupported() {
        let emulator = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        let state = emulator.save_state();
        for version in [1u32, 2] {
            let mut bytes = state.clone();
            bytes[4..8].copy_from_slice(&version.to_le_bytes());
            let mut target = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
            assert_eq!(
                target.load_state(&bytes),
                Err(StateError::UnsupportedVersion(version))
            );
        }
    }

    #[test]
    fn state_v4_omits_framebuffer_and_chr_rom() {
        // CHR RAM cartridge: no framebuffer (245,760 bytes), CHR RAM chunk present.
        let emulator = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        let state = emulator.save_state();
        assert!(state.len() < 32 * 1024, "state too large: {}", state.len());
        let ids: Vec<u8> = chunks(&state).into_iter().map(|c| c.0).collect();
        assert!(ids.contains(&CHUNK_CHR_RAM));
        assert!(ids.contains(&CHUNK_MAPPER));
        assert!(ids.contains(&CHUNK_PPU));

        // CHR ROM cartridge: CHR bytes are not stored either.
        let mut rom = fixture_rom();
        rom[5] = 1; // 8 KiB CHR ROM
        rom.extend_from_slice(&vec![0xA5; 8 * 1024]);
        let emulator = Emulator::new(&rom, EmulatorConfig::default()).unwrap();
        let state = emulator.save_state();
        let ids: Vec<u8> = chunks(&state).into_iter().map(|c| c.0).collect();
        assert!(!ids.contains(&CHUNK_CHR_RAM));
        assert!(state.len() < 32 * 1024, "state too large: {}", state.len());
    }

    #[test]
    fn save_state_into_clears_and_reuses_the_buffer() {
        let emulator = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        let expected = emulator.save_state();
        let mut out = vec![0xAA; 100_000];
        emulator.save_state_into(&mut out);
        assert_eq!(out, expected);
        let capacity = out.capacity();
        emulator.save_state_into(&mut out);
        assert_eq!(out, expected);
        assert_eq!(out.capacity(), capacity, "buffer allocation was reused");
    }

    #[test]
    fn unknown_chunks_are_skipped_and_bad_chunks_rejected() {
        let mut emulator = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        let state = emulator.save_state();

        // Unknown optional chunk is forward-compatible.
        let mut with_unknown = state.clone();
        append_chunk(&mut with_unknown, 250, 9, b"future");
        emulator.load_state(&with_unknown).unwrap();

        // Duplicate known chunk.
        let mut duplicate = state.clone();
        let config_chunk = chunks(&state)
            .into_iter()
            .find(|c| c.0 == CHUNK_CONFIG)
            .unwrap();
        let config_payload = state[config_chunk.2..config_chunk.2 + config_chunk.3].to_vec();
        append_chunk(&mut duplicate, CHUNK_CONFIG, CHUNK_VERSION, &config_payload);
        assert_eq!(emulator.load_state(&duplicate), Err(StateError::Corrupt));

        // Truncated chunk payload.
        let mut truncated = state.clone();
        truncated.pop();
        assert_eq!(emulator.load_state(&truncated), Err(StateError::Corrupt));

        // Unsupported mapper state version.
        let mut bad_mapper_version = state.clone();
        let mapper_chunk = chunks(&state)
            .into_iter()
            .find(|c| c.0 == CHUNK_MAPPER)
            .unwrap();
        bad_mapper_version[mapper_chunk.2 - 5] = 2; // chunk version byte
        assert_eq!(
            emulator.load_state(&bad_mapper_version),
            Err(StateError::UnsupportedVersion(2))
        );

        // Mapper kind mismatch.
        let mut bad_kind = state.clone();
        let kind_offset = mapper_chunk.2;
        bad_kind[kind_offset..kind_offset + 2].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(emulator.load_state(&bad_kind), Err(StateError::Corrupt));

        // Missing required chunk (PRG RAM).
        let mut missing = state.clone();
        let prg_chunk = chunks(&state)
            .into_iter()
            .find(|c| c.0 == CHUNK_PRG_RAM)
            .unwrap();
        missing.drain(prg_chunk.2 - 6..prg_chunk.2 + prg_chunk.3);
        assert_eq!(emulator.load_state(&missing), Err(StateError::Corrupt));

        // CHR RAM cartridge requires its CHR RAM chunk.
        let mut no_chr = state;
        let chr_chunk = chunks(&no_chr)
            .into_iter()
            .find(|c| c.0 == CHUNK_CHR_RAM)
            .unwrap();
        no_chr.drain(chr_chunk.2 - 6..chr_chunk.2 + chr_chunk.3);
        assert_eq!(emulator.load_state(&no_chr), Err(StateError::Corrupt));
    }

    #[test]
    fn corrupt_mapper_payload_leaves_the_machine_unchanged() {
        let mut emulator = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        for _ in 0..3 {
            emulator.run_frame();
        }
        let before = emulator.save_state();
        let mut corrupt = before.clone();
        let mapper_chunk = chunks(&before)
            .into_iter()
            .find(|c| c.0 == CHUNK_MAPPER)
            .unwrap();
        // Claim the state belongs to a different mapper kind.
        corrupt[mapper_chunk.2..mapper_chunk.2 + 2].copy_from_slice(&7u16.to_le_bytes());
        assert_eq!(emulator.load_state(&corrupt), Err(StateError::Corrupt));
        // The machine is still usable and its state is unchanged.
        let mut after = Vec::new();
        emulator.save_state_into(&mut after);
        assert_eq!(after, before);
        assert_eq!(emulator.config().region, Region::Ntsc);
        assert!(emulator.buffered_audio_samples() > 0);
    }

    #[test]
    fn buttons_and_sample_rate_roundtrip_through_v4() {
        let mut emulator = Emulator::new(
            &fixture_rom(),
            EmulatorConfig {
                region: Region::Pal,
                sample_rate: 44_100,
            },
        )
        .unwrap();
        emulator.set_buttons(0, Buttons::A | Buttons::B);
        emulator.run_frame();
        let state = emulator.save_state();
        let mut loaded = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        loaded.load_state(&state).unwrap();
        assert_eq!(loaded.config().region, Region::Pal);
        assert_eq!(loaded.config().sample_rate, 44_100);
        assert_eq!(loaded.bus().ppu_position(), emulator.bus().ppu_position());
        assert_eq!(loaded.cpu().cycles(), emulator.cpu().cycles());
        loaded.bus_mut().cpu_write(CpuAddr::new(0x4016), 1);
        loaded.bus_mut().cpu_write(CpuAddr::new(0x4016), 0);
        let buttons: Vec<u8> = (0..8)
            .map(|_| loaded.bus_mut().cpu_read(CpuAddr::new(0x4016)) & 1)
            .collect();
        assert_eq!(buttons[0], 1); // A
        assert_eq!(buttons[1], 1); // B
        assert_eq!(buttons[2], 0);
    }

    fn mmc1_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 16];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 4; // 4 x 16 KiB PRG banks
        rom[6] = 0x10; // mapper 1
        let mut prg = vec![0u8; 4 * 0x4000];
        for (bank, chunk) in prg.chunks_mut(0x4000).enumerate() {
            chunk.fill(bank as u8);
        }
        let last = 3 * 0x4000;
        prg[last..last + 3].copy_from_slice(&[0x4C, 0x00, 0xC0]);
        prg[last + 0x3FFC] = 0x00;
        prg[last + 0x3FFD] = 0xC0;
        rom.extend_from_slice(&prg);
        rom
    }

    #[test]
    fn more_chunk_rejection_cases() {
        let mut emulator = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        let state = emulator.save_state();
        let all = chunks(&state);

        // Duplicate mapper chunk.
        let mapper = all.iter().find(|c| c.0 == CHUNK_MAPPER).unwrap();
        let mapper_payload = state[mapper.2..mapper.2 + mapper.3].to_vec();
        let mut duplicate_mapper = state.clone();
        append_chunk(
            &mut duplicate_mapper,
            CHUNK_MAPPER,
            mapper.1,
            &mapper_payload,
        );
        assert_eq!(
            emulator.load_state(&duplicate_mapper),
            Err(StateError::Corrupt)
        );

        // Every required chunk missing in turn.
        for missing_id in [
            CHUNK_CONFIG,
            CHUNK_CPU,
            CHUNK_BUS,
            CHUNK_PPU,
            CHUNK_APU,
            CHUNK_MAPPER,
        ] {
            let chunk = all.iter().find(|c| c.0 == missing_id).unwrap();
            let mut missing = state.clone();
            missing.drain(chunk.2 - 6..chunk.2 + chunk.3);
            assert_eq!(
                emulator.load_state(&missing),
                Err(StateError::Corrupt),
                "missing chunk {missing_id} was accepted"
            );
        }

        // Unsupported version on a non-mapper chunk.
        let mut bad_chunk_version = state.clone();
        let cpu_chunk = all.iter().find(|c| c.0 == CHUNK_CPU).unwrap();
        bad_chunk_version[cpu_chunk.2 - 5] = 2;
        assert_eq!(
            emulator.load_state(&bad_chunk_version),
            Err(StateError::UnsupportedVersion(2))
        );
    }

    #[test]
    fn corrupt_mapper_payload_with_correct_kind_leaves_machine_unchanged() {
        let mut emulator = Emulator::new(&mmc1_rom(), EmulatorConfig::default()).unwrap();
        for _ in 0..3 {
            emulator.run_frame();
        }
        let before = emulator.save_state();
        let mapper_chunk = chunks(&before)
            .into_iter()
            .find(|c| c.0 == CHUNK_MAPPER)
            .unwrap();
        // Shrink the MMC1 payload from 6 to 5 bytes (kind stays mapper 1).
        let mut corrupt = before.clone();
        corrupt[mapper_chunk.2 - 4..mapper_chunk.2 - 2].copy_from_slice(&7u16.to_le_bytes()); // 2 (kind) + 5 (bytes)
        let payload_start = mapper_chunk.2;
        // Remove the last payload byte and fix up the length field.
        corrupt.remove(payload_start + 7);
        let expected = corrupt.len();
        assert_eq!(corrupt.len(), before.len() - 1);
        assert_eq!(expected, before.len() - 1);
        assert_eq!(
            emulator.load_state(&corrupt),
            Err(StateError::InvalidFormat)
        );
        let mut after = Vec::new();
        emulator.save_state_into(&mut after);
        assert_eq!(after, before);
    }

    #[test]
    fn mutating_a_valid_v4_state_never_panics() {
        let mut emulator = Emulator::new(&fixture_rom(), EmulatorConfig::default()).unwrap();
        emulator.run_frame();
        let valid = emulator.save_state();
        let mut rng = 0x9e37_79b9u32;
        for _ in 0..400 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let mut bytes = valid.clone();
            let flips = 1 + (rng as usize % 4);
            for _ in 0..flips {
                rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let index = (rng as usize) % bytes.len();
                rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                bytes[index] ^= 1 << ((rng >> 16) & 7);
            }
            let _ = emulator.load_state(&bytes);
        }
        emulator.load_state(&valid).unwrap();
        assert!(!emulator.run_frame().pixels().is_empty());
    }
}
