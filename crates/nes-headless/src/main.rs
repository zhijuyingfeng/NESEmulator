//! Headless verification tool (no UI dependencies).
//!
//! Loads an iNES/NES 2.0 ROM, runs the emulator core for a number of frames
//! and optionally writes each frame as a binary PPM image, a frame hash, or
//! the generated audio as a mono 16-bit WAV file.
//! The CPU can be checked against a nestest golden log, and CPU memory can be
//! checked with `--expect` (used by the PPU test-ROM runner).

mod nestest;

use std::env;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nes_core::{CpuAddr, Emulator, EmulatorConfig, Frame};

const USAGE: &str = "\
Usage:
  nes-headless --rom <FILE> [--frames <N>] [--out <DIR>]
  nes-headless --rom <FILE> [--frames <N>] [--wav <FILE>]
  nes-headless --nestest --rom <FILE> [--log <FILE>]

Load an iNES/NES 2.0 ROM and run the emulator core without a window.
--nestest runs the CPU from $C000 and compares every instruction against a
nestest golden log. Normal mode runs frames through the PPU and can report the
frame hash or assert CPU memory values.

Options:
  --rom <FILE>    Path to an iNES/NES 2.0 (.nes) file (required)
  --frames <N>    Number of frames to run (default: 1)
  --out <DIR>     Write each frame as binary PPM (P6): frame_000000.ppm, ...
  --hash          Print an FNV-1a 64-bit hash of the last frame
  --expect A=V    After running, check the CPU memory byte at A equals V
                  (accepts 0x/$ hex or decimal; repeatable)
  --wav <FILE>    Write generated audio as mono 16-bit PCM WAV
  --nestest       Run nestest golden-log comparison (CPU only)
  --log <FILE>    Golden log for --nestest (default: <rom>.log)
  -h, --help      Show this help
";

struct Args {
    rom: PathBuf,
    frames: u64,
    out: Option<PathBuf>,
    nestest: bool,
    log: Option<PathBuf>,
    hash: bool,
    expects: Vec<(u16, u8)>,
    wav: Option<PathBuf>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let Some(args) = parse_args(env::args().skip(1))? else {
        print!("{USAGE}");
        return Ok(());
    };

    if args.nestest {
        if args.out.is_some() || args.hash || !args.expects.is_empty() || args.wav.is_some() {
            return Err(
                "--out/--hash/--expect/--wav cannot be combined with --nestest".to_string(),
            );
        }
        let log_path = args.log.unwrap_or_else(|| args.rom.with_extension("log"));
        return nestest::run(&args.rom, &log_path);
    }
    if args.log.is_some() {
        return Err("--log requires --nestest".to_string());
    }

    let rom = fs::read(&args.rom)
        .map_err(|error| format!("failed to read {}: {error}", args.rom.display()))?;
    let config = EmulatorConfig::default();
    let mut emulator = Emulator::new(&rom, config)
        .map_err(|error| format!("failed to load {}: {error}", args.rom.display()))?;

    let cartridge = emulator.cartridge();
    let header = cartridge.header();
    println!("ROM: {}", args.rom.display());
    println!("  format: {}", header.format);
    println!(
        "  mapper: {} (submapper {})",
        header.mapper, header.submapper
    );
    println!(
        "  PRG ROM: {} bytes; CHR: {} ({} bytes)",
        header.prg_rom_size,
        if cartridge.chr_ram() { "RAM" } else { "ROM" },
        cartridge.chr().len()
    );
    println!(
        "  mirroring: {}, battery: {}, trainer: {}",
        header.mirroring, header.battery, header.trainer
    );
    println!(
        "  region: {:?}, sample rate: {} Hz",
        config.region, config.sample_rate
    );
    println!("Running {} frame(s)...", args.frames);

    if let Some(out_dir) = &args.out {
        fs::create_dir_all(out_dir)
            .map_err(|error| format!("failed to create {}: {error}", out_dir.display()))?;
    }

    let mut last_hash = None;
    let mut audio = Vec::new();
    let mut discarded_audio = Vec::new();
    for index in 0..args.frames {
        let frame = emulator.run_frame();
        if args.hash {
            last_hash = Some(frame_hash(frame));
        }
        if let Some(out_dir) = &args.out {
            let path = out_dir.join(format!("frame_{index:06}.ppm"));
            write_ppm(&path, frame)
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
        }
        if args.wav.is_some() {
            emulator.drain_audio(&mut audio);
        } else {
            discarded_audio.clear();
            emulator.drain_audio(&mut discarded_audio);
        }
    }

    if args.hash {
        match last_hash {
            Some(hash) => println!("frame_hash 0x{hash:016x}"),
            None => return Err("--hash requires --frames >= 1".to_string()),
        }
    }
    if let Some(path) = &args.wav {
        write_wav(path, &audio, config.sample_rate)
            .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
        println!("WAV: {} ({} samples)", path.display(), audio.len());
    }
    for &(addr, expected) in &args.expects {
        let actual = emulator.bus_mut().cpu_read(CpuAddr::new(addr));
        if actual != expected {
            return Err(format!(
                "memory check failed at ${addr:04X}: got ${actual:02X}, expected ${expected:02X}"
            ));
        }
        println!("memory ${addr:04X} = ${actual:02X} (expected)");
    }

    println!("Done.");
    Ok(())
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let mut args = args;
    let mut rom = None;
    let mut frames = 1u64;
    let mut out = None;
    let mut nestest = false;
    let mut log = None;
    let mut hash = false;
    let mut expects = Vec::new();
    let mut wav = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--rom" => rom = Some(PathBuf::from(next_value(&mut args, "--rom")?)),
            "--frames" => {
                let value = next_value(&mut args, "--frames")?;
                frames = value
                    .parse()
                    .map_err(|_| format!("invalid value for --frames: {value}"))?;
            }
            "--out" => out = Some(PathBuf::from(next_value(&mut args, "--out")?)),
            "--nestest" => nestest = true,
            "--log" => log = Some(PathBuf::from(next_value(&mut args, "--log")?)),
            "--hash" => hash = true,
            "--wav" => wav = Some(PathBuf::from(next_value(&mut args, "--wav")?)),
            "--expect" => {
                let value = next_value(&mut args, "--expect")?;
                expects.push(parse_expectation(&value)?);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let rom = rom.ok_or_else(|| "missing required --rom <FILE>".to_string())?;
    Ok(Some(Args {
        rom,
        frames,
        out,
        nestest,
        log,
        hash,
        expects,
        wav,
    }))
}

fn next_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn parse_expectation(text: &str) -> Result<(u16, u8), String> {
    let (address_text, value_text) = text
        .split_once('=')
        .ok_or_else(|| format!("invalid --expect '{text}' (expected ADDR=VALUE)"))?;
    let address = parse_number(address_text)?;
    let value = parse_number(value_text)?;
    let address = u16::try_from(address)
        .map_err(|_| format!("address out of range in --expect: {address:#x}"))?;
    let value =
        u8::try_from(value).map_err(|_| format!("value out of range in --expect: {value:#x}"))?;
    Ok((address, value))
}

fn parse_number(text: &str) -> Result<u32, String> {
    let text = text.trim();
    if let Some(hex) = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .or_else(|| text.strip_prefix('$'))
    {
        u32::from_str_radix(hex, 16).map_err(|_| format!("invalid number '{text}'"))
    } else {
        text.parse::<u32>()
            .map_err(|_| format!("invalid number '{text}'"))
    }
}

fn frame_hash(frame: &Frame) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in frame.pixels() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn write_ppm(path: &Path, frame: &Frame) -> std::io::Result<()> {
    let file = fs::File::create(path)?;
    let mut writer = BufWriter::new(file);
    write!(writer, "P6\n{} {}\n255\n", Frame::WIDTH, Frame::HEIGHT)?;
    for pixel in frame.pixels().chunks_exact(Frame::BYTES_PER_PIXEL) {
        writer.write_all(&pixel[..3])?;
    }
    writer.flush()
}

fn write_wav(path: &Path, samples: &[f32], sample_rate: u32) -> std::io::Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let file = fs::File::create(path)?;
    let mut writer = BufWriter::new(file);
    writer.write_all(b"RIFF")?;
    writer.write_all(&(36 + data_len).to_le_bytes())?;
    writer.write_all(b"WAVEfmt ")?;
    writer.write_all(&16u32.to_le_bytes())?;
    writer.write_all(&1u16.to_le_bytes())?; // PCM
    writer.write_all(&1u16.to_le_bytes())?; // mono
    writer.write_all(&sample_rate.to_le_bytes())?;
    writer.write_all(&(sample_rate * 2).to_le_bytes())?; // byte rate
    writer.write_all(&2u16.to_le_bytes())?; // block align
    writer.write_all(&16u16.to_le_bytes())?; // bits per sample
    writer.write_all(b"data")?;
    writer.write_all(&data_len.to_le_bytes())?;
    for &sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        writer.write_all(&value.to_le_bytes())?;
    }
    writer.flush()
}
