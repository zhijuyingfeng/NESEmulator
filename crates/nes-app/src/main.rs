//! Desktop entry point: SDL3 window, event loop and egui UI.
//!
//! Release builds on Windows use the GUI subsystem (no console window); debug
//! builds keep the console for diagnostics.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    nes_app::run()
}
