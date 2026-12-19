//! CNROM (iNES mapper 3): fixed PRG and switchable 8 KiB CHR banks.

use super::{MapperImpl, bank_index, chr_read, chr_write, prg_ram_read, prg_ram_write, wrap_index};
use crate::address::{CpuAddr, PpuAddr};
use crate::cartridge::{Cartridge, Mirroring};
use crate::error::StateError;

/// CNROM (mapper 3).
#[derive(Debug)]
pub struct CnRom {
    bank: u8,
    mirroring: Mirroring,
    chr_len: usize,
    /// Byte offset of the selected 8 KiB CHR window.
    chr_offset: usize,
}

impl CnRom {
    /// Create a mapper with the header's nametable mirroring.
    pub fn new(cart: &Cartridge) -> Self {
        let mut mapper = Self {
            bank: 0,
            mirroring: cart.mirroring(),
            chr_len: cart.chr().len(),
            chr_offset: 0,
        };
        mapper.update_offsets();
        mapper
    }

    fn update_offsets(&mut self) {
        if self.chr_len == 0 {
            self.chr_offset = 0;
            return;
        }
        let banks = (self.chr_len / 0x2000).max(1);
        let bank = if banks > 1 {
            bank_index(usize::from(self.bank), banks)
        } else {
            0
        };
        self.chr_offset = wrap_index(bank * 0x2000, self.chr_len);
    }
}

impl MapperImpl for CnRom {
    fn cpu_read(&mut self, addr: CpuAddr, cart: &mut Cartridge) -> Option<u8> {
        if let Some(value) = prg_ram_read(addr, cart) {
            return Some(value);
        }
        if addr.get() < 0x8000 {
            return None;
        }
        let prg = cart.prg_rom();
        Some(prg[wrap_index(usize::from(addr.get() - 0x8000), prg.len())])
    }

    fn cpu_write(&mut self, addr: CpuAddr, value: u8, cart: &mut Cartridge) {
        if prg_ram_write(addr, value, cart) {
            return;
        }
        if addr.get() >= 0x8000 && self.bank != value {
            self.bank = value;
            self.update_offsets();
        }
    }

    fn ppu_read(&mut self, addr: PpuAddr, cart: &mut Cartridge) -> u8 {
        chr_read(cart, self.chr_offset + usize::from(addr.get() & 0x1FFF))
    }

    fn ppu_write(&mut self, addr: PpuAddr, value: u8, cart: &mut Cartridge) {
        if !cart.chr_ram() {
            return;
        }
        chr_write(
            cart,
            self.chr_offset + usize::from(addr.get() & 0x1FFF),
            value,
        );
    }

    fn mirroring(&self) -> Mirroring {
        self.mirroring
    }

    fn reset(&mut self) {
        self.bank = 0;
        self.update_offsets();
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
        self.update_offsets();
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
    fn switches_8k_chr_banks_and_keeps_prg_fixed() {
        let mut cart = make_cart(2, 2);
        let mut mapper = CnRom::new(&cart);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 0);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1FFF), &mut cart), 0);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(1));

        mapper.cpu_write(CpuAddr::new(0x8000), 1, &mut cart);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 1);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1FFF), &mut cart), 1);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(1));

        let saved = mapper.save_state();
        mapper.reset();
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 0);
        let version = mapper.state_version();
        mapper.load_state(version, &saved).unwrap();
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 1);
        assert_eq!(
            mapper.load_state(version, &[1, 2]),
            Err(StateError::InvalidFormat)
        );
    }
}
