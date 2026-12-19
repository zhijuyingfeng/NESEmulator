//! Cartridge mappers.

use std::fmt;

use crate::address::{CpuAddr, PpuAddr};
use crate::cartridge::{Cartridge, Mirroring};
use crate::error::RomError;

pub mod nrom;

pub use nrom::Nrom;

/// A cartridge mapper: CPU/PPU address translation plus mapper-owned state.
///
/// Implementations receive the cartridge on every access so ROM and CHR memory
/// stay owned by the bus, with no shared ownership or interior mutability.
pub trait Mapper: fmt::Debug {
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
}

/// Construct the mapper for a parsed cartridge.
pub fn create(cart: &Cartridge) -> Result<Box<dyn Mapper>, RomError> {
    match cart.mapper() {
        0 => Ok(Box::new(Nrom::new(cart.mirroring()))),
        mapper => Err(RomError::UnsupportedMapper(mapper)),
    }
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
        let cart = Cartridge::parse(&rom_with_mapper(1)).unwrap();
        assert_eq!(create(&cart).unwrap_err(), RomError::UnsupportedMapper(1));
    }
}
