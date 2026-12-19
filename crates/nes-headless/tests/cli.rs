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
        assert!(data[ppm_header.len()..].iter().all(|&byte| byte == 0));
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
