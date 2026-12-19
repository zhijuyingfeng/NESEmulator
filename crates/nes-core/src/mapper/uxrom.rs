//! UxROM (iNES mapper 2): switchable 16 KiB PRG bank at $8000, fixed last bank at $C000.

use super::{Mapper, bank_index, chr_read, chr_write, prg_ram_read, prg_ram_write, wrap_index};
use crate::address::{CpuAddr, PpuAddr};
use crate::cartridge::{Cartridge, Mirroring};
use crate::error::StateError;

/// UxROM (mapper 2).
#[derive(Debug)]
pub struct UxRom {
    bank: u8,
    mirroring: Mirroring,
}

impl UxRom {
    /// Create a mapper with the header's nametable mirroring.
    pub fn new(mirroring: Mirroring) -> Self {
        Self { bank: 0, mirroring }
    }
}

impl Mapper for UxRom {
    fn cpu_read(&mut self, addr: CpuAddr, cart: &mut Cartridge) -> Option<u8> {
        if let Some(value) = prg_ram_read(addr, cart) {
            return Some(value);
        }
        if addr.get() < 0x8000 {
            return None;
        }
        let prg = cart.prg_rom();
        let banks = (prg.len() / 0x4000).max(1);
        let bank = if addr.get() < 0xC000 {
            bank_index(usize::from(self.bank), banks)
        } else {
            banks - 1
        };
        let offset = bank * 0x4000 + usize::from(addr.get() & 0x3FFF);
        Some(prg[wrap_index(offset, prg.len())])
    }

    fn cpu_write(&mut self, addr: CpuAddr, value: u8, cart: &mut Cartridge) {
        if prg_ram_write(addr, value, cart) {
            return;
        }
        if addr.get() >= 0x8000 {
            self.bank = value;
        }
    }

    fn ppu_read(&mut self, addr: PpuAddr, cart: &mut Cartridge) -> u8 {
        chr_read(cart, usize::from(addr.get() & 0x1FFF))
    }

    fn ppu_write(&mut self, addr: PpuAddr, value: u8, cart: &mut Cartridge) {
        chr_write(cart, usize::from(addr.get() & 0x1FFF), value);
    }

    fn mirroring(&self) -> Mirroring {
        self.mirroring
    }

    fn reset(&mut self) {
        self.bank = 0;
    }

    fn save_state(&self) -> Vec<u8> {
        vec![self.bank]
    }

    fn load_state(&mut self, version: u8, bytes: &[u8]) -> Result<(), StateError> {
        if version != self.state_version() {
            return Err(StateError::UnsupportedVersion(u32::from(version)));
        }
        if bytes.len() != 1 {
            return Err(StateError::InvalidFormat);
        }
        self.bank = bytes[0];
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::{CHR_ROM_BANK_SIZE, HEADER_LEN, PRG_ROM_BANK_SIZE};

    fn make_cart(prg_banks: u8, chr_banks: u8) -> Cartridge {
        let mut rom = vec![0u8; HEADER_LEN];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = prg_banks;
        rom[5] = chr_banks;
        let prg_len = usize::from(prg_banks) * PRG_ROM_BANK_SIZE;
        let chr_len = usize::from(chr_banks) * CHR_ROM_BANK_SIZE;
        let mut data = vec![0u8; prg_len + chr_len];
        for (bank, chunk) in data[..prg_len].chunks_mut(PRG_ROM_BANK_SIZE).enumerate() {
            chunk.fill(bank as u8);
        }
        for (bank, chunk) in data[prg_len..].chunks_mut(CHR_ROM_BANK_SIZE).enumerate() {
            chunk.fill(bank as u8);
        }
        rom.extend_from_slice(&data);
        Cartridge::parse(&rom).unwrap()
    }

    #[test]
    fn switches_16k_banks_and_keeps_last_fixed() {
        let mut cart = make_cart(4, 1);
        let mut mapper = UxRom::new(cart.mirroring());
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        mapper.cpu_write(CpuAddr::new(0x8000), 2, &mut cart);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(2));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xBFFF), &mut cart), Some(2));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(3));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xFFFF), &mut cart), Some(3));

        mapper.cpu_write(CpuAddr::new(0x6000), 0x5A, &mut cart);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x6000), &mut cart), Some(0x5A));

        let saved = mapper.save_state();
        mapper.reset();
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        let version = mapper.state_version();
        mapper.load_state(version, &saved).unwrap();
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(2));
        assert_eq!(
            mapper.load_state(version, &[]),
            Err(StateError::InvalidFormat)
        );
        assert_eq!(
            mapper.load_state(version + 1, &saved),
            Err(StateError::UnsupportedVersion(u32::from(version + 1)))
        );
    }
}
