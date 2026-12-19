use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock before Unix epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "nes-headless-{name}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn minimal_nrom() -> Vec<u8> {
    let mut rom = vec![0u8; 16 + 16 * 1024];
    rom[..4].copy_from_slice(b"NES\x1A");
    rom[4] = 1; // one 16 KiB PRG ROM bank
    rom[5] = 0; // CHR RAM
    rom
}

fn nrom_with_code(code: &[u8]) -> Vec<u8> {
    let mut rom = minimal_nrom();
    rom[16..16 + code.len()].copy_from_slice(code);
    rom
}

fn headless() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nes-headless"))
}

#[test]
fn writes_ppm_frames() {
    let dir = temp_dir("ppm");
    let rom_path = dir.join("test.nes");
    let out_dir = dir.join("frames");
    fs::write(&rom_path, minimal_nrom()).expect("write test ROM");

    let output = headless()
        .arg("--rom")
        .arg(&rom_path)
        .arg("--frames")
        .arg("2")
        .arg("--out")
        .arg(&out_dir)
        .output()
        .expect("run nes-headless");

    assert!(
        output.status.success(),
        "nes-headless failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let ppm_header = format!("P6\n{} {}\n255\n", 256, 240);
    for index in 0..2 {
        let path = out_dir.join(format!("frame_{index:06}.ppm"));
        let data = fs::read(&path).unwrap_or_else(|error| {
            panic!("missing {}: {error}", path.display());
        });
        assert!(data.starts_with(ppm_header.as_bytes()));
        assert_eq!(data.len(), ppm_header.len() + 256 * 240 * 3);
        // Rendering is disabled for this all-zero ROM, so the frame is a
        // uniform backdrop color.
        let body = &data[ppm_header.len()..];
        assert!(body.chunks_exact(3).all(|pixel| pixel == &body[..3]));
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reports_missing_rom_argument() {
    let output = headless()
        .arg("--frames")
        .arg("1")
        .output()
        .expect("run nes-headless");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("missing required --rom"),
        "stderr: {stderr}"
    );
}

#[test]
fn rejects_a_bad_rom_file() {
    let dir = temp_dir("badrom");
    let rom_path = dir.join("bad.nes");
    fs::write(&rom_path, b"not a rom").expect("write bad ROM");

    let output = headless()
        .arg("--rom")
        .arg(&rom_path)
        .output()
        .expect("run nes-headless");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("ROM is too short"), "stderr: {stderr}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn nestest_mode_compares_cpu_state_and_reports_mismatches() {
    let dir = temp_dir("nestest");
    let rom_path = dir.join("mini.nes");
    let log_path = dir.join("mini.log");
    // LDA #$01; STA $10
    fs::write(&rom_path, nrom_with_code(&[0xA9, 0x01, 0x85, 0x10])).expect("write test ROM");

    let good_log = concat!(
        "C000  A9 01     LDA #$01      A:00 X:00 Y:00 P:24 SP:FD PPU:  0, 21 CYC:7\n",
        "C002  85 10     STA $10       A:01 X:00 Y:00 P:24 SP:FD PPU:  0, 27 CYC:9\n",
    );
    fs::write(&log_path, good_log).expect("write golden log");

    let output = headless()
        .arg("--nestest")
        .arg("--rom")
        .arg(&rom_path)
        .arg("--log")
        .arg(&log_path)
        .output()
        .expect("run nes-headless");
    assert!(
        output.status.success(),
        "nes-headless failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("2 instructions matched"),
        "stdout: {stdout}"
    );

    // A wrong expected value must fail the comparison.
    fs::write(&log_path, good_log.replace("A:01", "A:02")).expect("write bad golden log");
    let output = headless()
        .arg("--nestest")
        .arg("--rom")
        .arg(&rom_path)
        .arg("--log")
        .arg(&log_path)
        .output()
        .expect("run nes-headless");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("mismatch"), "stderr: {stderr}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn frame_hash_is_stable_and_expect_checks_memory() {
    let dir = temp_dir("hash");
    let rom_path = dir.join("test.nes");
    fs::write(&rom_path, minimal_nrom()).expect("write test ROM");

    let run = || {
        headless()
            .arg("--rom")
            .arg(&rom_path)
            .arg("--frames")
            .arg("2")
            .arg("--hash")
            .arg("--expect")
            .arg("0x00=0x00")
            .output()
            .expect("run nes-headless")
    };

    let first = run();
    assert!(
        first.status.success(),
        "nes-headless failed: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let first_stdout = String::from_utf8_lossy(&first.stdout);
    let first_hash = first_stdout
        .lines()
        .find(|line| line.starts_with("frame_hash "))
        .unwrap_or_else(|| panic!("missing frame hash line: {first_stdout}"))
        .to_string();
    assert!(first_stdout.contains("memory $0000 = $00 (expected)"));

    let second = run();
    assert!(second.status.success());
    let second_stdout = String::from_utf8_lossy(&second.stdout);
    let second_hash = second_stdout
        .lines()
        .find(|line| line.starts_with("frame_hash "))
        .unwrap_or_else(|| panic!("missing frame hash line: {second_stdout}"))
        .to_string();
    assert_eq!(first_hash, second_hash);

    let mismatch = headless()
        .arg("--rom")
        .arg(&rom_path)
        .arg("--frames")
        .arg("1")
        .arg("--expect")
        .arg("0x00=0x01")
        .output()
        .expect("run nes-headless");
    assert!(!mismatch.status.success());
    let stderr = String::from_utf8_lossy(&mismatch.stderr);
    assert!(stderr.contains("memory check failed"), "stderr: {stderr}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wav_export_writes_mono_pcm_header_and_samples() {
    let dir = temp_dir("wav");
    let rom_path = dir.join("test.nes");
    let wav_path = dir.join("audio.wav");
    fs::write(&rom_path, minimal_nrom()).expect("write test ROM");

    let output = headless()
        .arg("--rom")
        .arg(&rom_path)
        .arg("--frames")
        .arg("2")
        .arg("--wav")
        .arg(&wav_path)
        .output()
        .expect("run nes-headless");
    assert!(
        output.status.success(),
        "nes-headless failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let wav = fs::read(&wav_path).expect("read WAV");
    assert!(wav.len() > 44);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..16], b"WAVEfmt ");
    assert_eq!(wav[20..22], 1u16.to_le_bytes()); // PCM
    assert_eq!(wav[22..24], 1u16.to_le_bytes()); // mono
    assert_eq!(wav[24..28], 48_000u32.to_le_bytes());
    let data_len = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
    assert_eq!(data_len, wav.len() - 44);

    let _ = fs::remove_dir_all(&dir);
}
