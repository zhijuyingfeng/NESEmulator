//! MMC3 / TxROM (iNES mapper 4).

use super::{Mapper, bank_index, chr_read, chr_write, prg_ram_read, prg_ram_write, wrap_index};
use crate::address::{CpuAddr, PpuAddr};
use crate::cartridge::{Cartridge, Mirroring};
use crate::error::StateError;

const A12_LOW_FILTER: u64 = 10;
const IRQ_OUTPUT_DELAY: u64 = 6;

/// MMC3 (mapper 4).
#[derive(Debug)]
pub struct Mmc3 {
    bank_select: u8,
    bank_regs: [u8; 8],
    mirroring: Mirroring,
    initial_mirroring: Mirroring,
    four_screen: bool,
    prg_ram_protect: u8,
    prg_ram_enabled: bool,
    irq_latch: u8,
    irq_counter: u8,
    irq_reload: bool,
    irq_enabled: bool,
    irq_pending: bool,
    irq_assert_cycle: Option<u64>,
    a12_high: bool,
    a12_low_start: u64,
}

fn mirroring_to_byte(mirroring: Mirroring) -> u8 {
    match mirroring {
        Mirroring::Horizontal => 0,
        Mirroring::Vertical => 1,
        Mirroring::FourScreen => 2,
        Mirroring::OneScreenLower => 3,
        Mirroring::OneScreenUpper => 4,
    }
}

fn mirroring_from_byte(value: u8) -> Option<Mirroring> {
    match value {
        0 => Some(Mirroring::Horizontal),
        1 => Some(Mirroring::Vertical),
        2 => Some(Mirroring::FourScreen),
        3 => Some(Mirroring::OneScreenLower),
        4 => Some(Mirroring::OneScreenUpper),
        _ => None,
    }
}

impl Mmc3 {
    /// Create an MMC3 with the header's mirroring.
    pub fn new(mirroring: Mirroring) -> Self {
        Self {
            bank_select: 0,
            bank_regs: [0; 8],
            mirroring,
            initial_mirroring: mirroring,
            four_screen: mirroring == Mirroring::FourScreen,
            prg_ram_protect: 0,
            prg_ram_enabled: true,
            irq_latch: 0,
            irq_counter: 0,
            irq_reload: false,
            irq_enabled: false,
            irq_pending: false,
            irq_assert_cycle: None,
            a12_high: false,
            a12_low_start: 0,
        }
    }

    fn prg_bank(&self, addr: u16, cart: &Cartridge) -> usize {
        let prg = cart.prg_rom();
        let banks = (prg.len() / 0x2000).max(1);
        let prg_mode = self.bank_select & 0x40 != 0;
        let r6 = usize::from(self.bank_regs[6] & 0x3F);
        let r7 = usize::from(self.bank_regs[7] & 0x3F);
        let last = banks - 1;
        let second_last = banks.saturating_sub(2);
        let bank = match (prg_mode, addr) {
            (false, 0x8000..=0x9FFF) => r6,
            (false, 0xA000..=0xBFFF) => r7,
            (false, 0xC000..=0xDFFF) => second_last,
            (false, _) => last,
            (true, 0x8000..=0x9FFF) => second_last,
            (true, 0xA000..=0xBFFF) => r7,
            (true, 0xC000..=0xDFFF) => r6,
            (true, _) => last,
        };
        bank_index(bank, banks)
    }

    fn chr_bank_offset(&self, addr: u16) -> (usize, usize) {
        let chr_mode = self.bank_select & 0x80 != 0;
        let r0 = usize::from(self.bank_regs[0] & 0xFE);
        let r1 = usize::from(self.bank_regs[1] & 0xFE);
        let r2 = usize::from(self.bank_regs[2]);
        let r3 = usize::from(self.bank_regs[3]);
        let r4 = usize::from(self.bank_regs[4]);
        let r5 = usize::from(self.bank_regs[5]);
        if chr_mode {
            match addr & 0x1FFF {
                0x0000..=0x03FF => (r2, usize::from(addr & 0x03FF)),
                0x0400..=0x07FF => (r3, usize::from(addr & 0x03FF)),
                0x0800..=0x0BFF => (r4, usize::from(addr & 0x03FF)),
                0x0C00..=0x0FFF => (r5, usize::from(addr & 0x03FF)),
                0x1000..=0x13FF => (r0, usize::from(addr & 0x03FF)),
                0x1400..=0x17FF => (r0 + 1, usize::from(addr & 0x03FF)),
                0x1800..=0x1BFF => (r1, usize::from(addr & 0x03FF)),
                _ => (r1 + 1, usize::from(addr & 0x03FF)),
            }
        } else {
            match addr & 0x1FFF {
                0x0000..=0x07FF => (
                    r0 + usize::from((addr & 0x0400) != 0),
                    usize::from(addr & 0x03FF),
                ),
                0x0800..=0x0FFF => (
                    r1 + usize::from((addr & 0x0400) != 0),
                    usize::from(addr & 0x03FF),
                ),
                0x1000..=0x13FF => (r2, usize::from(addr & 0x03FF)),
                0x1400..=0x17FF => (r3, usize::from(addr & 0x03FF)),
                0x1800..=0x1BFF => (r4, usize::from(addr & 0x03FF)),
                _ => (r5, usize::from(addr & 0x03FF)),
            }
        }
    }

    fn clock_irq(&mut self, ppu_cycle: u64) {
        if self.irq_counter == 0 || self.irq_reload {
            self.irq_counter = self.irq_latch;
            self.irq_reload = false;
        } else {
            self.irq_counter = self.irq_counter.wrapping_sub(1);
        }
        if self.irq_counter == 0 && self.irq_enabled {
            // The MMC3's /IRQ output trails the counter reaching zero; the
            // observed PPU/CPU fetch-phase alignment requires a 6-dot
            // deferral for the scanline timing ROMs.
            self.irq_assert_cycle = Some(ppu_cycle.saturating_add(IRQ_OUTPUT_DELAY));
        }
    }
}

impl Mapper for Mmc3 {
    fn cpu_read(&mut self, addr: CpuAddr, cart: &mut Cartridge) -> Option<u8> {
        if (0x6000..=0x7FFF).contains(&addr.get()) {
            if !self.prg_ram_enabled {
                return None;
            }
            return prg_ram_read(addr, cart);
        }
        if addr.get() < 0x8000 {
            return None;
        }
        let prg = cart.prg_rom();
        let bank = self.prg_bank(addr.get(), cart);
        let offset = bank * 0x2000 + usize::from(addr.get() & 0x1FFF);
        Some(prg[wrap_index(offset, prg.len())])
    }

    fn cpu_write(&mut self, addr: CpuAddr, value: u8, cart: &mut Cartridge) {
        if (0x6000..=0x7FFF).contains(&addr.get()) {
            if self.prg_ram_enabled && self.prg_ram_protect & 0x40 == 0 {
                prg_ram_write(addr, value, cart);
            }
            return;
        }
        if addr.get() < 0x8000 {
            return;
        }
        let region = (addr.get() - 0x8000) / 0x2000;
        let even = addr.get() & 1 == 0;
        match (region, even) {
            (0, true) => self.bank_select = value,
            (0, false) => self.bank_regs[usize::from(self.bank_select & 0x07)] = value,
            (1, true) => {
                if !self.four_screen {
                    self.mirroring = if value & 0x01 != 0 {
                        Mirroring::Horizontal
                    } else {
                        Mirroring::Vertical
                    };
                }
            }
            (1, false) => {
                self.prg_ram_protect = value;
                self.prg_ram_enabled = value & 0x80 != 0;
            }
            (2, true) => self.irq_latch = value,
            (2, false) => self.irq_reload = true,
            (3, true) => {
                self.irq_enabled = false;
                self.irq_pending = false;
                self.irq_assert_cycle = None;
            }
            (3, false) => self.irq_enabled = true,
            _ => {}
        }
    }

    fn ppu_read(&mut self, addr: PpuAddr, cart: &mut Cartridge) -> u8 {
        let (bank, offset_in_bank) = self.chr_bank_offset(addr.get());
        let chr = cart.chr();
        let banks = (chr.len() / 0x400).max(1);
        let bank = bank_index(bank, banks);
        chr_read(cart, bank * 0x400 + offset_in_bank)
    }

    fn ppu_write(&mut self, addr: PpuAddr, value: u8, cart: &mut Cartridge) {
        if !cart.chr_ram() {
            return;
        }
        let (bank, offset_in_bank) = self.chr_bank_offset(addr.get());
        let chr = cart.chr();
        let banks = (chr.len() / 0x400).max(1);
        let bank = bank_index(bank, banks);
        chr_write(cart, bank * 0x400 + offset_in_bank, value);
    }

    fn mirroring(&self) -> Mirroring {
        if self.four_screen {
            Mirroring::FourScreen
        } else {
            self.mirroring
        }
    }

    fn reset(&mut self) {
        self.bank_select = 0;
        self.bank_regs = [0; 8];
        self.mirroring = self.initial_mirroring;
        self.prg_ram_protect = 0;
        self.prg_ram_enabled = true;
        self.irq_latch = 0;
        self.irq_counter = 0;
        self.irq_reload = false;
        self.irq_enabled = false;
        self.irq_pending = false;
        self.irq_assert_cycle = None;
        self.a12_high = false;
        self.a12_low_start = 0;
    }

    fn irq_line(&self) -> bool {
        self.irq_pending || self.irq_assert_cycle.is_some()
    }

    fn irq_line_at(&self, ppu_cycle: u64) -> bool {
        self.irq_pending
            || self
                .irq_assert_cycle
                .is_some_and(|assert_cycle| ppu_cycle >= assert_cycle)
    }

    fn on_ppu_a12(&mut self, high: bool, ppu_cycle: u64) {
        if high == self.a12_high {
            return;
        }
        if high {
            if ppu_cycle.saturating_sub(self.a12_low_start) >= A12_LOW_FILTER {
                self.clock_irq(ppu_cycle);
            }
        } else {
            self.a12_low_start = ppu_cycle;
        }
        self.a12_high = high;
    }

    fn save_state(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(34);
        out.push(self.bank_select);
        out.extend_from_slice(&self.bank_regs);
        out.push(mirroring_to_byte(self.mirroring));
        out.push(self.prg_ram_protect);
        out.push(u8::from(self.prg_ram_enabled));
        out.push(self.irq_latch);
        out.push(self.irq_counter);
        out.push(u8::from(self.irq_reload));
        out.push(u8::from(self.irq_enabled));
        out.push(u8::from(self.irq_pending));
        out.push(u8::from(self.a12_high));
        out.extend_from_slice(&self.a12_low_start.to_le_bytes());
        out.extend_from_slice(&self.irq_assert_cycle.unwrap_or(u64::MAX).to_le_bytes());
        out
    }

    fn load_state(&mut self, version: u8, bytes: &[u8]) -> Result<(), StateError> {
        if version != self.state_version() {
            return Err(StateError::UnsupportedVersion(u32::from(version)));
        }
        if bytes.len() != 34 {
            return Err(StateError::InvalidFormat);
        }
        let mut cursor = 0usize;
        self.bank_select = bytes[cursor];
        cursor += 1;
        self.bank_regs.copy_from_slice(&bytes[cursor..cursor + 8]);
        cursor += 8;
        self.mirroring = mirroring_from_byte(bytes[cursor]).ok_or(StateError::InvalidFormat)?;
        cursor += 1;
        self.prg_ram_protect = bytes[cursor];
        self.prg_ram_enabled = bytes[cursor + 1] != 0;
        cursor += 2;
        self.irq_latch = bytes[cursor];
        self.irq_counter = bytes[cursor + 1];
        self.irq_reload = bytes[cursor + 2] != 0;
        self.irq_enabled = bytes[cursor + 3] != 0;
        self.irq_pending = bytes[cursor + 4] != 0;
        self.a12_high = bytes[cursor + 5] != 0;
        cursor += 6;
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&bytes[cursor..cursor + 8]);
        self.a12_low_start = u64::from_le_bytes(raw);
        cursor += 8;
        raw.copy_from_slice(&bytes[cursor..cursor + 8]);
        let assert_cycle = u64::from_le_bytes(raw);
        self.irq_assert_cycle = (assert_cycle != u64::MAX).then_some(assert_cycle);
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
        for (bank, chunk) in data[..prg_len].chunks_mut(0x2000).enumerate() {
            chunk.fill(bank as u8);
        }
        for (bank, chunk) in data[prg_len..].chunks_mut(0x400).enumerate() {
            chunk.fill(bank as u8);
        }
        rom.extend_from_slice(&data);
        Cartridge::parse(&rom).unwrap()
    }

    fn set_reg(mapper: &mut Mmc3, cart: &mut Cartridge, mode: u8, reg: u8, value: u8) {
        mapper.cpu_write(CpuAddr::new(0x8000), mode | (reg & 0x07), cart);
        mapper.cpu_write(CpuAddr::new(0x8001), value, cart);
    }

    #[test]
    fn prg_and_chr_banking_modes() {
        let mut cart = make_cart(4, 4); // 8 x 8 KiB PRG banks, 32 x 1 KiB CHR banks
        let mut mapper = Mmc3::new(cart.mirroring());

        // PRG mode 0: R6 at $8000, R7 at $A000, second-last/last fixed.
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xA000), &mut cart), Some(0));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(6));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xE000), &mut cart), Some(7));
        set_reg(&mut mapper, &mut cart, 0x00, 6, 2);
        set_reg(&mut mapper, &mut cart, 0x00, 7, 3);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(2));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xA000), &mut cart), Some(3));

        // PRG mode 1: second-last fixed, R7 at $A000, R6 at $C000, last fixed.
        set_reg(&mut mapper, &mut cart, 0x40, 6, 1);
        set_reg(&mut mapper, &mut cart, 0x40, 7, 4);
        mapper.cpu_write(CpuAddr::new(0x8000), 0x40, &mut cart);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x8000), &mut cart), Some(6));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xA000), &mut cart), Some(4));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xC000), &mut cart), Some(1));
        assert_eq!(mapper.cpu_read(CpuAddr::new(0xE000), &mut cart), Some(7));

        // CHR mode 0: R0/R1 are 2 KiB banks (low bit ignored), R2-R5 are 1 KiB.
        set_reg(&mut mapper, &mut cart, 0x00, 0, 2);
        set_reg(&mut mapper, &mut cart, 0x00, 1, 4);
        set_reg(&mut mapper, &mut cart, 0x00, 2, 8);
        set_reg(&mut mapper, &mut cart, 0x00, 3, 9);
        set_reg(&mut mapper, &mut cart, 0x00, 4, 10);
        set_reg(&mut mapper, &mut cart, 0x00, 5, 11);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 2);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0400), &mut cart), 3);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0800), &mut cart), 4);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0C00), &mut cart), 5);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1000), &mut cart), 8);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1400), &mut cart), 9);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1800), &mut cart), 10);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1C00), &mut cart), 11);
        set_reg(&mut mapper, &mut cart, 0x00, 0, 3);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 2);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0400), &mut cart), 3);

        // CHR mode 1: R0/R1 move to $1000/$1800, R2-R5 move to $0000-$0C00.
        set_reg(&mut mapper, &mut cart, 0x80, 0, 3);
        set_reg(&mut mapper, &mut cart, 0x80, 1, 4);
        mapper.cpu_write(CpuAddr::new(0x8000), 0x80, &mut cart);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0000), &mut cart), 8);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0400), &mut cart), 9);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0800), &mut cart), 10);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x0C00), &mut cart), 11);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1000), &mut cart), 2);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1400), &mut cart), 3);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1800), &mut cart), 4);
        assert_eq!(mapper.ppu_read(PpuAddr::new(0x1C00), &mut cart), 5);
    }

    #[test]
    fn mirroring_prg_ram_protect_and_irq() {
        let mut cart = make_cart(4, 4);
        let mut mapper = Mmc3::new(cart.mirroring());

        mapper.cpu_write(CpuAddr::new(0xA000), 0, &mut cart);
        assert_eq!(mapper.mirroring(), Mirroring::Vertical);
        mapper.cpu_write(CpuAddr::new(0xA000), 1, &mut cart);
        assert_eq!(mapper.mirroring(), Mirroring::Horizontal);

        mapper.cpu_write(CpuAddr::new(0x6000), 0x5A, &mut cart);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x6000), &mut cart), Some(0x5A));
        mapper.cpu_write(CpuAddr::new(0xA001), 0x00, &mut cart);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x6000), &mut cart), None);
        mapper.cpu_write(CpuAddr::new(0x6000), 0x11, &mut cart);
        mapper.cpu_write(CpuAddr::new(0xA001), 0x80, &mut cart);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x6000), &mut cart), Some(0x5A));
        mapper.cpu_write(CpuAddr::new(0xA001), 0xC0, &mut cart);
        mapper.cpu_write(CpuAddr::new(0x6000), 0x22, &mut cart);
        assert_eq!(mapper.cpu_read(CpuAddr::new(0x6000), &mut cart), Some(0x5A));

        mapper.cpu_write(CpuAddr::new(0xA001), 0x80, &mut cart);
        mapper.cpu_write(CpuAddr::new(0xC000), 2, &mut cart);
        mapper.cpu_write(CpuAddr::new(0xC001), 0, &mut cart);
        mapper.cpu_write(CpuAddr::new(0xE000), 0, &mut cart);
        mapper.cpu_write(CpuAddr::new(0xE001), 0, &mut cart);

        mapper.on_ppu_a12(false, 0);
        mapper.on_ppu_a12(true, 100);
        assert_eq!(mapper.irq_counter, 2);
        assert!(!mapper.irq_line());
        mapper.on_ppu_a12(false, 200);
        mapper.on_ppu_a12(true, 300);
        assert_eq!(mapper.irq_counter, 1);
        assert!(!mapper.irq_line());
        mapper.on_ppu_a12(false, 400);
        mapper.on_ppu_a12(true, 500);
        assert_eq!(mapper.irq_counter, 0);
        assert!(mapper.irq_line());
        assert!(!mapper.irq_line_at(500));
        assert!(mapper.irq_line_at(500 + IRQ_OUTPUT_DELAY));

        // A12 low shorter than 10 PPU cycles is filtered out.
        mapper.cpu_write(CpuAddr::new(0xC000), 5, &mut cart);
        mapper.cpu_write(CpuAddr::new(0xC001), 0, &mut cart);
        mapper.cpu_write(CpuAddr::new(0xE000), 0, &mut cart);
        mapper.cpu_write(CpuAddr::new(0xE001), 0, &mut cart);
        mapper.on_ppu_a12(false, 600);
        mapper.on_ppu_a12(true, 604);
        assert_eq!(mapper.irq_counter, 0);
        mapper.on_ppu_a12(false, 700);
        mapper.on_ppu_a12(true, 800);
        assert_eq!(mapper.irq_counter, 5);
        mapper.cpu_write(CpuAddr::new(0xE000), 0, &mut cart);
        assert!(!mapper.irq_line());

        let saved = mapper.save_state();
        mapper.reset();
        let version = mapper.state_version();
        mapper.load_state(version, &saved).unwrap();
        assert_eq!(mapper.mirroring(), Mirroring::Horizontal);
        assert_eq!(mapper.irq_counter, 5);
        assert_eq!(
            mapper.load_state(version, &[0; 33]),
            Err(StateError::InvalidFormat)
        );
    }
}
