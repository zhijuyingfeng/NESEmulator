//! Cartridge mappers.

use std::fmt;

use crate::address::{CpuAddr, PpuAddr};
use crate::cartridge::{Cartridge, Mirroring};
use crate::error::{RomError, StateError};

pub mod cnrom;
pub mod mmc1;
pub mod mmc3;
pub mod nrom;
pub mod uxrom;

pub use cnrom::CnRom;
pub use mmc1::Mmc1;
pub use mmc3::Mmc3;
pub use nrom::Nrom;
pub use uxrom::UxRom;

/// A cartridge mapper implementation: CPU/PPU address translation plus
/// mapper-owned state.
///
/// Implementations receive the cartridge on every access so ROM and CHR memory
/// stay owned by the bus, with no shared ownership or interior mutability.
/// The bus holds the concrete [`Mapper`] enum; this trait only provides the
/// per-board methods (statically dispatched through the enum).
pub trait MapperImpl: fmt::Debug + Send {
    /// Map a CPU read in `$4020-$FFFF`. Returns `None` for unmapped addresses
    /// (the bus then supplies open bus).
    fn cpu_read(&mut self, addr: CpuAddr, cart: &mut Cartridge) -> Option<u8>;

    /// Map a CPU write in `$4020-$FFFF`.
    fn cpu_write(&mut self, addr: CpuAddr, value: u8, cart: &mut Cartridge);

    /// Map a PPU read in `$0000-$1FFF` (pattern tables / CHR memory).
    fn ppu_read(&mut self, addr: PpuAddr, cart: &mut Cartridge) -> u8;

    /// Map a PPU write in `$0000-$1FFF` (CHR RAM or mapper registers).
    fn ppu_write(&mut self, addr: PpuAddr, value: u8, cart: &mut Cartridge);

    /// Current nametable mirroring.
    fn mirroring(&self) -> Mirroring;

    /// Reset mapper registers (called from `Bus::reset`).
    fn reset(&mut self) {}

    /// Current level of the mapper's IRQ line.
    fn irq_line(&self) -> bool {
        false
    }

    /// Mapper IRQ line sampled at a specific PPU cycle (MMC3 delays its
    /// output by one CPU cycle).
    fn irq_line_at(&self, _ppu_cycle: u64) -> bool {
        self.irq_line()
    }

    /// Notification of a PPU A12 level change (used by MMC3).
    fn on_ppu_a12(&mut self, _high: bool, _ppu_cycle: u64) {}

    /// Whether the mapper observes PPU A12 (MMC3 scanline counter).
    ///
    /// PPU skips A12 sampling and per-line sprite-table lookahead entirely
    /// for boards that return false.
    fn uses_ppu_a12(&self) -> bool {
        false
    }

    /// Serialize mapper-owned state (without the cartridge memories).
    ///
    /// The layout is versioned by [`Mapper::state_version`]; bump the version
    /// whenever the byte layout changes and migrate in [`Mapper::load_state`].
    fn save_state(&self) -> Vec<u8> {
        Vec::new()
    }

    /// Restore mapper-owned state from [`Mapper::save_state`].
    fn load_state(&mut self, version: u8, bytes: &[u8]) -> Result<(), StateError> {
        if version != self.state_version() {
            return Err(StateError::UnsupportedVersion(u32::from(version)));
        }
        if bytes.is_empty() {
            Ok(())
        } else {
            Err(StateError::InvalidFormat)
        }
    }

    /// Version of the state this mapper instance would emit.
    fn state_version(&self) -> u8 {
        1
    }
}

/// The active cartridge mapper, dispatched statically through this enum.
///
/// Each variant owns a board implementation; there is no trait object or
/// vtable on the CPU/PPU hot paths.
#[derive(Debug)]
pub enum Mapper {
    Nrom(Nrom),
    Mmc1(Mmc1),
    UxRom(UxRom),
    CnRom(CnRom),
    Mmc3(Mmc3),
}

impl Mapper {
    /// Construct the mapper declared by a parsed cartridge.
    pub fn new(cart: &Cartridge) -> Result<Self, RomError> {
        match cart.mapper() {
            0 => Ok(Self::Nrom(Nrom::new(cart.mirroring()))),
            1 => Ok(Self::Mmc1(Mmc1::new(cart))),
            2 => Ok(Self::UxRom(UxRom::new(cart))),
            3 => Ok(Self::CnRom(CnRom::new(cart))),
            4 => Ok(Self::Mmc3(Mmc3::new(cart))),
            mapper => Err(RomError::UnsupportedMapper(mapper)),
        }
    }
}

impl MapperImpl for Mapper {
    fn cpu_read(&mut self, addr: CpuAddr, cart: &mut Cartridge) -> Option<u8> {
        match self {
            Self::Nrom(m) => m.cpu_read(addr, cart),
            Self::Mmc1(m) => m.cpu_read(addr, cart),
            Self::UxRom(m) => m.cpu_read(addr, cart),
            Self::CnRom(m) => m.cpu_read(addr, cart),
            Self::Mmc3(m) => m.cpu_read(addr, cart),
        }
    }

    fn cpu_write(&mut self, addr: CpuAddr, value: u8, cart: &mut Cartridge) {
        match self {
            Self::Nrom(m) => m.cpu_write(addr, value, cart),
            Self::Mmc1(m) => m.cpu_write(addr, value, cart),
            Self::UxRom(m) => m.cpu_write(addr, value, cart),
            Self::CnRom(m) => m.cpu_write(addr, value, cart),
            Self::Mmc3(m) => m.cpu_write(addr, value, cart),
        }
    }

    fn ppu_read(&mut self, addr: PpuAddr, cart: &mut Cartridge) -> u8 {
        match self {
            Self::Nrom(m) => m.ppu_read(addr, cart),
            Self::Mmc1(m) => m.ppu_read(addr, cart),
            Self::UxRom(m) => m.ppu_read(addr, cart),
            Self::CnRom(m) => m.ppu_read(addr, cart),
            Self::Mmc3(m) => m.ppu_read(addr, cart),
        }
    }

    fn ppu_write(&mut self, addr: PpuAddr, value: u8, cart: &mut Cartridge) {
        match self {
            Self::Nrom(m) => m.ppu_write(addr, value, cart),
            Self::Mmc1(m) => m.ppu_write(addr, value, cart),
            Self::UxRom(m) => m.ppu_write(addr, value, cart),
            Self::CnRom(m) => m.ppu_write(addr, value, cart),
            Self::Mmc3(m) => m.ppu_write(addr, value, cart),
        }
    }

    fn mirroring(&self) -> Mirroring {
        match self {
            Self::Nrom(m) => m.mirroring(),
            Self::Mmc1(m) => m.mirroring(),
            Self::UxRom(m) => m.mirroring(),
            Self::CnRom(m) => m.mirroring(),
            Self::Mmc3(m) => m.mirroring(),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Nrom(m) => m.reset(),
            Self::Mmc1(m) => m.reset(),
            Self::UxRom(m) => m.reset(),
            Self::CnRom(m) => m.reset(),
            Self::Mmc3(m) => m.reset(),
        }
    }

    fn irq_line(&self) -> bool {
        match self {
            Self::Nrom(m) => m.irq_line(),
            Self::Mmc1(m) => m.irq_line(),
            Self::UxRom(m) => m.irq_line(),
            Self::CnRom(m) => m.irq_line(),
            Self::Mmc3(m) => m.irq_line(),
        }
    }

    fn irq_line_at(&self, ppu_cycle: u64) -> bool {
        match self {
            Self::Nrom(m) => m.irq_line_at(ppu_cycle),
            Self::Mmc1(m) => m.irq_line_at(ppu_cycle),
            Self::UxRom(m) => m.irq_line_at(ppu_cycle),
            Self::CnRom(m) => m.irq_line_at(ppu_cycle),
            Self::Mmc3(m) => m.irq_line_at(ppu_cycle),
        }
    }

    fn on_ppu_a12(&mut self, high: bool, ppu_cycle: u64) {
        match self {
            Self::Nrom(m) => m.on_ppu_a12(high, ppu_cycle),
            Self::Mmc1(m) => m.on_ppu_a12(high, ppu_cycle),
            Self::UxRom(m) => m.on_ppu_a12(high, ppu_cycle),
            Self::CnRom(m) => m.on_ppu_a12(high, ppu_cycle),
            Self::Mmc3(m) => m.on_ppu_a12(high, ppu_cycle),
        }
    }

    fn uses_ppu_a12(&self) -> bool {
        match self {
            Self::Nrom(m) => m.uses_ppu_a12(),
            Self::Mmc1(m) => m.uses_ppu_a12(),
            Self::UxRom(m) => m.uses_ppu_a12(),
            Self::CnRom(m) => m.uses_ppu_a12(),
            Self::Mmc3(m) => m.uses_ppu_a12(),
        }
    }

    fn save_state(&self) -> Vec<u8> {
        match self {
            Self::Nrom(m) => m.save_state(),
            Self::Mmc1(m) => m.save_state(),
            Self::UxRom(m) => m.save_state(),
            Self::CnRom(m) => m.save_state(),
            Self::Mmc3(m) => m.save_state(),
        }
    }

    fn load_state(&mut self, version: u8, bytes: &[u8]) -> Result<(), StateError> {
        match self {
            Self::Nrom(m) => m.load_state(version, bytes),
            Self::Mmc1(m) => m.load_state(version, bytes),
            Self::UxRom(m) => m.load_state(version, bytes),
            Self::CnRom(m) => m.load_state(version, bytes),
            Self::Mmc3(m) => m.load_state(version, bytes),
        }
    }

    fn state_version(&self) -> u8 {
        match self {
            Self::Nrom(m) => m.state_version(),
            Self::Mmc1(m) => m.state_version(),
            Self::UxRom(m) => m.state_version(),
            Self::CnRom(m) => m.state_version(),
            Self::Mmc3(m) => m.state_version(),
        }
    }
}

/// Construct the mapper for a parsed cartridge.
pub fn create(cart: &Cartridge) -> Result<Mapper, RomError> {
    Mapper::new(cart)
}

pub(crate) fn prg_ram_read(addr: CpuAddr, cart: &Cartridge) -> Option<u8> {
    if (0x6000..=0x7FFF).contains(&addr.get()) {
        let ram = cart.prg_ram();
        let offset = usize::from(addr.get() - 0x6000);
        Some(
            ram[if offset < ram.len() {
                offset
            } else {
                wrap_index(offset, ram.len())
            }],
        )
    } else {
        None
    }
}

pub(crate) fn prg_ram_write(addr: CpuAddr, value: u8, cart: &mut Cartridge) -> bool {
    if (0x6000..=0x7FFF).contains(&addr.get()) {
        let ram = cart.prg_ram_mut();
        let offset = usize::from(addr.get() - 0x6000);
        let index = if offset < ram.len() {
            offset
        } else {
            wrap_index(offset, ram.len())
        };
        ram[index] = value;
        true
    } else {
        false
    }
}

pub(crate) fn chr_read(cart: &Cartridge, offset: usize) -> u8 {
    let chr = cart.chr();
    if chr.is_empty() {
        0
    } else {
        chr[wrap_index(offset, chr.len())]
    }
}

pub(crate) fn chr_write(cart: &mut Cartridge, offset: usize, value: u8) {
    if !cart.chr_ram() {
        return;
    }
    let len = cart.chr().len();
    if len > 0 {
        cart.chr_mut()[wrap_index(offset, len)] = value;
    }
}

/// Wrap an index into a power-of-two length with a mask (avoiding division on
/// the hot PPU path) and fall back to `%` for unusual NES 2.0 sizes.
#[inline]
pub(crate) fn wrap_index(index: usize, len: usize) -> usize {
    if len.is_power_of_two() {
        index & (len - 1)
    } else {
        index % len
    }
}

#[inline]
pub(crate) fn bank_index(bank: usize, banks: usize) -> usize {
    wrap_index(bank, banks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::{HEADER_LEN, PRG_ROM_BANK_SIZE};

    fn rom_with_mapper(mapper: u16) -> Vec<u8> {
        let mut rom = vec![0u8; HEADER_LEN + PRG_ROM_BANK_SIZE];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1;
        rom[6] = ((mapper & 0x0F) << 4) as u8;
        rom[7] = (mapper & 0xF0) as u8;
        rom
    }

    #[test]
    fn creates_nrom_for_mapper_zero() {
        let cart = Cartridge::parse(&rom_with_mapper(0)).unwrap();
        let mapper = create(&cart).unwrap();
        assert_eq!(mapper.mirroring(), cart.mirroring());
    }

    #[test]
    fn rejects_unimplemented_mappers() {
        let cart = Cartridge::parse(&rom_with_mapper(5)).unwrap();
        assert_eq!(create(&cart).unwrap_err(), RomError::UnsupportedMapper(5));
    }

    #[test]
    fn creates_all_phase_c4_mappers() {
        for mapper in 1..=4u16 {
            let cart = Cartridge::parse(&rom_with_mapper(mapper)).unwrap();
            assert!(create(&cart).is_ok(), "mapper {mapper}");
        }
    }
}
