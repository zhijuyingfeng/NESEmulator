//! Headless verification tool (no UI dependencies).
//!
//! TODO(C0): `nes-headless --rom <file> --frames <N> [--out <dir>]`,
//! nestest golden-log comparison, test-ROM pass/fail detection.

fn main() {
    println!(
        "nes-headless {}: skeleton (see docs/roadmap.md, phase C0)",
        nes_core::VERSION
    );
}
