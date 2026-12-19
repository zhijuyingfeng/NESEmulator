//! MMC1 / SxROM (iNES mapper 1).

use super::{Mapper, bank_index, chr_read, chr_write, prg_ram_read, prg_ram_write, wrap_index};
use crate::address::{CpuAddr, PpuAddr};
use crate::cartridge::{Cartridge, Mirroring};
use crate::error::StateError;

/// MMC1 (mapper 1).
#[derive(Debug)]
pub struct Mmc1 {
    control: u8,
    chr0: u8,
    chr1: u8,
    prg_bank: u8,
    shift: u8,
    shift_count: u8,
    four_screen: bool,
    initial_control: u8,
}

fn mirroring_bits(mirroring: Mirroring) -> u8 {
    match mirroring {
        Mirroring::Horizontal => 3,
        Mirroring::Vertical => 2,
        Mirroring::OneScreenLower => 0,
        Mirroring::OneScreenUpper => 1,
        Mirroring::FourScreen => 0,
    }
}

impl Mmc1 {
    /// Create an MMC1 with the header's mirroring as the initial control bits.
    pub fn new(mirroring: Mirroring) -> Self {
        let initial_control = 0x0C | mirroring_bits(mirroring);
        Self {
            control: initial_control,
            chr0: 0,
            chr1: 0,
            prg_bank: 0,
            shift: 0,
            shift_count: 0,
            four_screen: mirroring == Mirroring::FourScreen,
            initial_control,
        }
    }

    fn chr_offset(&self, addr: u16, cart: &Cartridge) -> usize {
        let chr = cart.chr();
        if chr.is_empty() {
            return 0;
        }
        if self.control & 0x10 == 0 {
            let banks = (chr.len() / 0x2000).max(1);
            let bank = bank_index(usize::from(self.chr0 >> 1), banks);
            bank * 0x2000 + usize::from(addr & 0x1FFF)
        } else {
            let banks = (chr.len() / 0x1000).max(1);
            let bank = if addr & 0x1000 == 0 {
                bank_index(usize::from(self.chr0), banks)
            } else {
                bank_index(usize::from(self.chr1), banks)
            };
            bank * 0x1000 + usize::from(addr & 0x0FFF)
        }
    }
}

impl Mapper for Mmc1 {
    fn cpu_read(&mut self, addr: CpuAddr, cart: &mut Cartridge) -> Option<u8> {
        if let Some(value) = prg_ram_read(addr, cart) {
            return Some(value);
        }
        if addr.get() < 0x8000 {
            return None;
        }
        let prg = cart.prg_rom();
        let banks = (prg.len() / 0x4000).max(1);
        let mode = (self.control >> 2) & 0x03;
        // SUROM/SXROM boards with 512 KiB PRG and <=8 KiB CHR use CHR bank 0
        // bit 4 as PRG A18, selecting one of two 256 KiB halves. The fixed
        // windows are relative to the selected half.
        let outer = banks > 16 && cart.chr().len() <= 0x2000;
        let half_banks = if outer { 16 } else { banks };
        let base = if outer && self.chr0 & 0x10 != 0 {
            16
        } else {
            0
        };
        let bank = match mode {
            0 | 1 => {
                let local = usize::from(self.prg_bank & 0x0E);
                if addr.get() < 0xC000 {
                    base + local
                } else {
                    base + local + 1
                }
            }
            2 => {
                if addr.get() < 0xC000 {
                    base
                } else {
                    base + usize::from(self.prg_bank & 0x0F)
                }
            }
            _ => {
                if addr.get() < 0xC000 {
                    base + usize::from(self.prg_bank & 0x0F)
                } else {
                    base + half_banks - 1
                }
            }
        };
        let bank = wrap_index(bank, banks);
        let offset = bank * 0x4000 + usize::from(addr.get() & 0x3FFF);
        Some(prg[wrap_index(offset, prg.len())])
    }

    fn cpu_write(&mut self, addr: CpuAddr, value: u8, cart: &mut Cartridge) {
        if prg_ram_write(addr, value, cart) {
            return;
        }
        if addr.get() < 0x8000 {
            return;
        }
        if value & 0x80 != 0 {
            self.shift = 0;
            self.shift_count = 0;
            self.control |= 0x0C;
            return;
        }

        self.shift = (self.shift >> 1) | ((value & 0x01) << 4);
        self.shift_count += 1;
        if self.shift_count == 5 {
            match (addr.get() >> 13) & 0x03 {
                0 => self.control = self.shift,
                1 => self.chr0 = self.shift,
                2 => self.chr1 = self.shift,
                _ => self.prg_bank = self.shift,
            }
            self.shift = 0;
            self.shift_count = 0;
        }
    }

    fn ppu_read(&mut self, addr: PpuAddr, cart: &mut Cartridge) -> u8 {
        let offset = self.chr_offset(addr.get(), cart);
        chr_read(cart, offset)
    }

    fn ppu_write(&mut self, addr: PpuAddr, value: u8, cart: &mut Cartridge) {
        if !cart.chr_ram() {
            return;
        }
        let offset = self.chr_offset(addr.get(), cart);
        chr_write(cart, offset, value);
    }

    fn mirroring(&self) -> Mirroring {
        if self.four_screen {
            Mirroring::FourScreen
        } else {
            match self.control & 0x03 {
                0 => Mirroring::OneScreenLower,
                1 => Mirroring::OneScreenUpper,
                2 => Mirroring::Vertical,
                _ => Mirroring::Horizontal,
            }
        }
    }

    fn reset(&mut self) {
        self.control = self.initial_control;
        self.chr0 = 0;
        self.chr1 = 0;
        self.prg_bank = 0;
        self.shift = 0;
        self.shift_count = 0;
    }

    fn save_state(&self) -> Vec<u8> {
        vec![
            self.control,
            self.chr0,
            self.chr1,
            self.prg_bank,
            self.shift,
            self.shift_count,
        ]
    }

    fn load_state(&mut self, version: u8, bytes: &[u8]) -> Result<(), StateError> {
        if version != self.state_version() {
            return Err(StateError::UnsupportedVersion(u32::from(version)));
        }
        if bytes.len() != 6 {
            return Err(StateError::InvalidFormat);
        }
        self.control = bytes[0] & 0x1F;
        self.chr0 = bytes[1] & 0x1F;
        self.chr1 = bytes[2] & 0x1F;
        self.prg_bank = bytes[3] & 0x1F;
        self.shift = bytes[4] & 0x1F;
        if bytes[5] > 4 {
            return Err(StateError::Corrupt);
        }
        self.shift_count = bytes[5];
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
        for (bank, chunk) in data[prg_len..].chunks_mut(0x1000).enumerate() {
            chunk.fill(bank as u8);
        }
        rom.extend_from_slice(&data);
        Cartridge::parse(&rom).unwrap()
    }

    fn write_reg(mapper: &mut Mmc1, cart: &mut Cartridge, addr: u16, value: u8) {
        for bit in 0..5 {
            mapper.cpu_write(CpuAddr::new(addr), (value >> bit) & 1, cart);
        }
    }

    #[test]
    fn serial_control_prg_and_chr_modes() {
        let mut cart = make_cart(8, 4);
        let mut mapper = Mmc1::new(cart.mirroring());

        // Control: vertical mirroring, PRG mode 3, CHR mode 1.
        write_reg(&mut mapper, &mut cart, 0x8000, 0x1E);
        assert_eq!(mapper.mirroring(), Mirroring::Vertical);

        // PRG mode 3: selected bank at $8000, last bank fixed at $C000.
        write_reg(&mut mapper, &mut cart, 0xE000, 3);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(3));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(7));

        // PRG mode 2: first bank fixed, selected bank at $C000.
        write_reg(&mut mapper, &mut cart, 0x8000, 0x08);
        write_reg(&mut mapper, &mut cart, 0xE000, 5);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(5));

        // PRG mode 0/1: 32 KiB window, low bank bit ignored.
        write_reg(&mut mapper, &mut cart, 0x8000, 0x00);
        write_reg(&mut mapper, &mut cart, 0xE000, 2);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(2));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(3));

        write_reg(&mut mapper, &mut cart, 0x8000, 0x04);
        write_reg(&mut mapper, &mut cart, 0xE000, 4);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(4));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(5));

        // CHR mode 1: independent 4 KiB banks.
        write_reg(&mut mapper, &mut cart, 0x8000, 0x1C);
        write_reg(&mut mapper, &mut cart, 0xA000, 1);
        write_reg(&mut mapper, &mut cart, 0xC000, 2);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 1);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1000), &mut cart), 2);

        // CHR mode 0: 8 KiB bank selected by CHR bank 0 >> 1.
        write_reg(&mut mapper, &mut cart, 0x8000, 0x0C);
        write_reg(&mut mapper, &mut cart, 0xA000, 4);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 4);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1000), &mut cart), 5);

        for (control, expected) in [
            (0x0C, Mirroring::OneScreenLower),
            (0x0D, Mirroring::OneScreenUpper),
            (0x0E, Mirroring::Vertical),
            (0x0F, Mirroring::Horizontal),
        ] {
            write_reg(&mut mapper, &mut cart, 0x8000, control);
            assert_eq!(mapper.mirroring(), expected);
        }
    }

    #[test]
    fn bit7_reset_forces_prg_mode_and_state_roundtrips() {
        let mut cart = make_cart(8, 4);
        let mut mapper = Mmc1::new(cart.mirroring());
        write_reg(&mut mapper, &mut cart, 0x8000, 0x10);
        mapper.cpu_write(CpuAddr::new(0x8000), 0x80, &mut cart);
        assert_eq!(mapper.control & 0x0C, 0x0C);
        assert_eq!(mapper.shift_count, 0);

        write_reg(&mut mapper, &mut cart, 0x8000, 0x0C);
        write_reg(&mut mapper, &mut cart, 0xE000, 3);
        let saved = mapper.save_state();
        mapper.reset();
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        let version = mapper.state_version();
        mapper.load_state(version, &saved).unwrap();
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(3));
        assert_eq!(
            mapper.load_state(version, &[0; 5]),
            Err(StateError::InvalidFormat)
        );
        let mut invalid = saved.clone();
        invalid[5] = 5;
        assert_eq!(
            mapper.load_state(version, &invalid),
            Err(StateError::Corrupt)
        );
    }

    #[test]
    fn surom_chr0_bit4_selects_the_outer_512k_prg_half() {
        let mut cart = make_cart(32, 0); // 512 KiB PRG, 8 KiB CHR RAM
        let mut mapper = Mmc1::new(cart.mirroring());
        write_reg(&mut mapper, &mut cart, 0x8000, 0x0C); // PRG mode 3
        write_reg(&mut mapper, &mut cart, 0xE000, 0);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(15));

        write_reg(&mut mapper, &mut cart, 0xA000, 0x10); // CHR0 bit 4 = PRG A18
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(16));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(31));

        write_reg(&mut mapper, &mut cart, 0x8000, 0x08); // PRG mode 2
        write_reg(&mut mapper, &mut cart, 0xE000, 3);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(16));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(19));
    }
}
