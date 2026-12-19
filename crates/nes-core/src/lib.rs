//! NES emulator core.
//!
//! Platform-agnostic: no windowing, audio device, filesystem, or UI
//! dependencies. The headless verification tool and the SDL3/egui frontend
//! consume this crate. See `docs/architecture.md`.
//!
//! # Stable API (core v0.1)
//!
//! The semver-stable surface is the crate root exports: [`Emulator`],
//! [`EmulatorConfig`], [`Region`], [`Buttons`], [`Frame`], [`CpuAddr`],
//! [`PpuAddr`], [`Cartridge`], [`Header`], [`HeaderFormat`], [`Mirroring`],
//! [`RomError`], [`StateError`] and [`VERSION`]. The internal modules (`cpu`,
//! `ppu`, `apu`, `bus`, `mapper`, `state`) are private; debugger/test access is
//! available through the methods on [`Emulator`] (for example `cpu()`,
//! `bus()`, `cpu_mut()`, `bus_mut()`). Their types are intentionally not part
//! of the stable API and may change between minor releases.

#![forbid(unsafe_code)]

/// Version of the emulator core crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

mod address;
mod apu;
mod bus;
mod buttons;
mod cartridge;
mod cpu;
mod emulator;
mod error;
mod frame;
mod mapper;
mod ppu;
mod region;
mod state;

pub use address::{CpuAddr, PpuAddr};
pub use buttons::Buttons;
pub use cartridge::{Cartridge, Header, HeaderFormat, Mirroring};
pub use emulator::{Emulator, EmulatorConfig};
pub use error::{RomError, StateError};
pub use frame::Frame;
pub use region::Region;
