//! Headless verification tool (no UI dependencies).
//!
//! Loads an iNES/NES 2.0 ROM, runs the emulator core for a number of frames
//! and optionally writes each frame as a binary PPM image. In C0 `run_frame`
//! does not execute CPU/PPU logic yet and returns a blank frame.

use std::env;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nes_core::{Emulator, EmulatorConfig, Frame};

const USAGE: &str = "\
Usage: nes-headless --rom <FILE> [--frames <N>] [--out <DIR>]

Load an iNES/NES 2.0 ROM and run the emulator core without a window.
In phase C0 run_frame() returns a blank frame until CPU/PPU are implemented.

Options:
  --rom <FILE>    Path to an iNES/NES 2.0 (.nes) file (required)
  --frames <N>    Number of frames to run (default: 1)
  --out <DIR>     Write each frame as binary PPM (P6): frame_000000.ppm, ...
  -h, --help      Show this help
";

struct Args {
    rom: PathBuf,
    frames: u64,
    out: Option<PathBuf>,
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

    for index in 0..args.frames {
        let frame = emulator.run_frame();
        if let Some(out_dir) = &args.out {
            let path = out_dir.join(format!("frame_{index:06}.ppm"));
            write_ppm(&path, frame)
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
        }
    }

    println!("Done.");
    Ok(())
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let mut args = args;
    let mut rom = None;
    let mut frames = 1u64;
    let mut out = None;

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
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let rom = rom.ok_or_else(|| "missing required --rom <FILE>".to_string())?;
    Ok(Some(Args { rom, frames, out }))
}

fn next_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{flag} requires a value"))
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
