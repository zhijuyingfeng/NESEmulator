//! nestest golden-log runner.
//!
//! Loads a nestest ROM and its golden trace, forces the CPU to the automation
//! entry point at `$C000`, and compares PC, registers, PPU position and cycle
//! count before every instruction.

use std::fs;
use std::path::Path;

use nes_core::{CpuAddr, Emulator, EmulatorConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Trace {
    pc: u16,
    a: u8,
    x: u8,
    y: u8,
    p: u8,
    sp: u8,
    scanline: u16,
    dot: u16,
    cycles: u64,
}

pub fn run(rom_path: &Path, log_path: &Path) -> Result<(), String> {
    let rom = fs::read(rom_path)
        .map_err(|error| format!("failed to read {}: {error}", rom_path.display()))?;
    let log_text = fs::read_to_string(log_path)
        .map_err(|error| format!("failed to read {}: {error}", log_path.display()))?;

    let mut expected = Vec::new();
    for (index, line) in log_text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let trace = parse_trace(line)
            .map_err(|error| format!("{}:{}: {error}", log_path.display(), index + 1))?;
        expected.push((index + 1, trace));
    }
    if expected.is_empty() {
        return Err(format!("{}: golden log is empty", log_path.display()));
    }

    let mut emulator = Emulator::new(&rom, EmulatorConfig::default())
        .map_err(|error| format!("failed to load {}: {error}", rom_path.display()))?;
    // nestest automation mode: bypass the reset vector and start at $C000.
    emulator.cpu_mut().set_pc(CpuAddr::new(0xC000));

    let count = expected.len();
    for (index, (line_number, expected_trace)) in expected.iter().enumerate() {
        let actual = trace_of(&emulator);
        if actual != *expected_trace {
            return Err(format!(
                "nestest mismatch at line {line_number} (PC ${:04X}):\n  expected: {}\n  actual:   {}",
                expected_trace.pc,
                format_trace(expected_trace),
                format_trace(&actual)
            ));
        }
        if index + 1 < count {
            emulator.step_instruction();
        }
    }

    println!("nestest: {count} instructions matched");
    Ok(())
}

fn trace_of(emulator: &Emulator) -> Trace {
    let cpu = emulator.cpu();
    let (scanline, dot) = emulator.bus().ppu_position();
    Trace {
        pc: cpu.pc().get(),
        a: cpu.a(),
        x: cpu.x(),
        y: cpu.y(),
        p: cpu.p(),
        sp: cpu.sp(),
        scanline,
        dot,
        cycles: cpu.cycles(),
    }
}

fn format_trace(trace: &Trace) -> String {
    format!(
        "A:{:02X} X:{:02X} Y:{:02X} P:{:02X} SP:{:02X} PPU:{:3}, {:3} CYC:{}",
        trace.a, trace.x, trace.y, trace.p, trace.sp, trace.scanline, trace.dot, trace.cycles
    )
}

fn parse_trace(line: &str) -> Result<Trace, String> {
    let pc_text = line.get(..4).ok_or("line is too short for a PC")?;
    let pc = u16::from_str_radix(pc_text, 16).map_err(|_| format!("invalid PC '{pc_text}'"))?;

    let a = hex_field(line, "A:")?;
    let x = hex_field(line, " X:")?;
    let y = hex_field(line, " Y:")?;
    let p = hex_field(line, " P:")?;
    let sp = hex_field(line, " SP:")?;

    let ppu_marker = " PPU:";
    let cyc_marker = " CYC:";
    let ppu_start = line.rfind(ppu_marker).ok_or("missing PPU field")? + ppu_marker.len();
    let cyc_start = line.rfind(cyc_marker).ok_or("missing CYC field")?;
    let ppu_text = line
        .get(ppu_start..cyc_start)
        .ok_or("malformed PPU field")?;
    let (scanline_text, dot_text) = ppu_text.split_once(',').ok_or("malformed PPU field")?;
    let scanline = scanline_text
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("invalid PPU scanline '{scanline_text}'"))?;
    let dot = dot_text
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("invalid PPU dot '{dot_text}'"))?;

    let cycles_text = line
        .get(cyc_start + cyc_marker.len()..)
        .ok_or("missing CYC value")?
        .trim();
    let cycles = cycles_text
        .parse::<u64>()
        .map_err(|_| format!("invalid CYC '{cycles_text}'"))?;

    Ok(Trace {
        pc,
        a,
        x,
        y,
        p,
        sp,
        scanline,
        dot,
        cycles,
    })
}

fn hex_field(line: &str, marker: &str) -> Result<u8, String> {
    let start = line
        .rfind(marker)
        .ok_or_else(|| format!("missing {marker} field"))?
        + marker.len();
    let text = line
        .get(start..start + 2)
        .ok_or_else(|| format!("malformed {marker} field"))?;
    u8::from_str_radix(text, 16).map_err(|_| format!("invalid hex '{text}' for {marker}"))
}
