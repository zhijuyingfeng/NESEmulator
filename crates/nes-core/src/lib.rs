//! NES emulator core.
//!
//! Platform-agnostic: no windowing, audio device, filesystem, or UI
//! dependencies. The headless verification tool and the SDL3/egui frontend
//! consume this crate. See `docs/architecture.md`.

#![forbid(unsafe_code)]

/// Version of the emulator core crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod address;
pub mod apu;
pub mod bus;
pub mod buttons;
pub mod cartridge;
pub mod cpu;
pub mod emulator;
pub mod error;
pub mod frame;
pub mod mapper;
pub mod ppu;
pub mod region;
pub mod state;

pub use address::{CpuAddr, PpuAddr};
pub use bus::Bus;
pub use buttons::Buttons;
pub use cartridge::{Cartridge, Header, HeaderFormat, Mirroring};
pub use cpu::Cpu;
pub use emulator::{Emulator, EmulatorConfig};
pub use error::{RomError, StateError};
pub use frame::Frame;
pub use mapper::Mapper;
pub use region::Region;
