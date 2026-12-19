//! NES emulator core.
//!
//! Platform-agnostic: no windowing, audio device, filesystem, or UI
//! dependencies. The headless verification tool and the SDL3/egui frontend
//! consume this crate. See `docs/architecture.md`.

#![forbid(unsafe_code)]

/// Version of the emulator core crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod apu;
pub mod bus;
pub mod cartridge;
pub mod cpu;
pub mod mapper;
pub mod ppu;
pub mod state;
