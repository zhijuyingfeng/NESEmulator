//! NROM (iNES mapper 0): no bank switching.

use super::{MapperImpl, wrap_index};
use crate::address::{CpuAddr, PpuAddr};
use crate::cartridge::{Cartridge, Mirroring};

/// NROM (iNES mapper 0).
#[derive(Debug)]
pub struct Nrom {
    mirroring: Mirroring,
}

impl Nrom {
    /// Create a mapper with the mirroring declared by the cartridge.
    pub fn new(mirroring: Mirroring) -> Self {
        Self { mirroring }
    }
}

impl MapperImpl for Nrom {
    fn cpu_read(&mut self, addr: CpuAddr, cart: &mut Cartridge) -> Option<u8> {
        if (0x6000..=0x7FFF).contains(&addr.get()) {
            let ram = cart.prg_ram();
            let offset = usize::from(addr.get() - 0x6000);
            return Some(ram[wrap_index(offset, ram.len())]);
        }
        let offset = usize::from(addr.get().checked_sub(0x8000)?);
        let prg = cart.prg_rom();
        if prg.is_empty() {
            return None;
        }
        Some(prg[wrap_index(offset, prg.len())])
    }

    fn cpu_write(&mut self, addr: CpuAddr, value: u8, cart: &mut Cartridge) {
        if (0x6000..=0x7FFF).contains(&addr.get()) {
            let ram = cart.prg_ram_mut();
            let offset = usize::from(addr.get() - 0x6000);
            ram[wrap_index(offset, ram.len())] = value;
        }
        // NROM has no mapper registers; the trainer is loaded by the cartridge.
    }

    fn ppu_read(&mut self, addr: PpuAddr, cart: &mut Cartridge) -> u8 {
        let chr = cart.chr();
        if chr.is_empty() {
            return 0;
        }
        let index = usize::from(addr.get() & 0x1FFF);
        chr[wrap_index(index, chr.len())]
    }

    fn ppu_write(&mut self, addr: PpuAddr, value: u8, cart: &mut Cartridge) {
        if !cart.chr_ram() {
            return;
        }
        let len = cart.chr().len();
        if len == 0 {
            return;
        }
        let index = wrap_index(usize::from(addr.get() & 0x1FFF), len);
        cart.chr_mut()[index] = value;
    }

    fn mirroring(&self) -> Mirroring {
        self.mirroring
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::{
        CHR_ROM_BANK_SIZE, DEFAULT_CHR_RAM_SIZE, HEADER_LEN, PRG_ROM_BANK_SIZE,
    };

    fn make_cart(prg_banks: u8, chr_banks: u8) -> Cartridge {
        let mut rom = vec![0u8; HEADER_LEN];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = prg_banks;
        rom[5] = chr_banks;

        let prg_len = usize::from(prg_banks) * PRG_ROM_BANK_SIZE;
        let chr_len = usize::from(chr_banks) * CHR_ROM_BANK_SIZE;
        let mut data = vec![0u8; prg_len + chr_len];
        for (index, byte) in data[..prg_len].iter_mut().enumerate() {
            *byte = (index / 0x100) as u8;
        }
        for (index, byte) in data[prg_len..].iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        rom.extend_from_slice(&data);
        Cartridge::parse(&rom).unwrap()
    }

    #[test]
    fn mirrors_16k_prg_at_8000_and_c000() {
        let mut cart = make_cart(1, 1);
        let mut mapper = Nrom::new(cart.mirroring());

        // $6000-$7FFF is PRG RAM, not PRG ROM.
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x7FFF), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xBFFF), &mut cart), Some(0x3F));
        // The 16 KiB PRG ROM is mirrored at $C000-$FFFF.
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xFFFF), &mut cart), Some(0x3F));
    }

    #[test]
    fn maps_32k_prg_without_mirroring() {
        let mut cart = make_cart(2, 1);
        let mut mapper = Nrom::new(cart.mirroring());

        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(0x40));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xFFFF), &mut cart), Some(0x7F));
    }

    #[test]
    fn reads_chr_rom_and_ignores_writes() {
        let mut cart = make_cart(1, 1);
        let mut mapper = Nrom::new(cart.mirroring());
        let addr = PpuAddr::new(0x0123);
        let original = (0x0123 % 251) as u8;

        assert_eq!(mapper.ppu_read(addr, &mut cart), original);
        mapper.ppu_write(addr, original.wrapping_add(1), &mut cart);
        assert_eq!(mapper.ppu_read(addr, &mut cart), original);
    }

    #[test]
    fn writes_chr_ram_when_header_has_no_chr_rom() {
        let mut cart = make_cart(1, 0);
        let mut mapper = Nrom::new(cart.mirroring());
        let addr = PpuAddr::new(0x0042);

        assert_eq!(cart.chr().len(), DEFAULT_CHR_RAM_SIZE);
        assert_eq!(mapper.ppu_read(addr, &mut cart), 0);
        mapper.ppu_write(addr, 0xAB, &mut cart);
        assert_eq!(mapper.ppu_read(addr, &mut cart), 0xAB);
    }

    #[test]
    fn reports_configured_mirroring() {
        assert_eq!(
            Nrom::new(Mirroring::Vertical).mirroring(),
            Mirroring::Vertical
        );
    }

    #[test]
    fn prg_ram_is_readable_and_writable() {
        let mut cart = make_cart(1, 1);
        let mut mapper = Nrom::new(cart.mirroring());
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x6000), &mut cart), Some(0));
        mapper.cpu_write(CpuAddr::new(0x7FFF), 0x5A, &mut cart);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x7FFF), &mut cart), Some(0x5A));
    }
}
