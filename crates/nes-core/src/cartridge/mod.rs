//! iNES and NES 2.0 cartridge parsing.
//!
//! Parses the header, PRG/CHR memories, trainer (loaded into PRG RAM), mirroring,
//! battery flag, mapper number and NES 2.0 PRG RAM/NVRAM sizes. The runtime
//! cartridge identity is cached as a fingerprint for save-state validation.

use std::fmt;

use crate::error::RomError;

/// Size of the iNES/NES 2.0 header.
pub const HEADER_LEN: usize = 16;
/// Size of the optional trainer block.
pub const TRAINER_LEN: usize = 512;
/// Size of one PRG ROM bank.
pub const PRG_ROM_BANK_SIZE: usize = 16 * 1024;
/// Size of one CHR ROM bank.
pub const CHR_ROM_BANK_SIZE: usize = 8 * 1024;
/// CHR RAM size assumed when the header declares no CHR ROM.
pub const DEFAULT_CHR_RAM_SIZE: usize = 8 * 1024;

/// Nametable mirroring declared by the cartridge header.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mirroring {
    /// Nametables 0/1 and 2/3 are mirrored (CIRAM A10 = PPU A11).
    Horizontal,
    /// Nametables 0/2 and 1/3 are mirrored (CIRAM A10 = PPU A10).
    Vertical,
    /// Four independent nametables.
    FourScreen,
    /// Mapper-controlled single-screen mirroring using nametable 0.
    OneScreenLower,
    /// Mapper-controlled single-screen mirroring using nametable 1.
    OneScreenUpper,
}

impl fmt::Display for Mirroring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
            Self::FourScreen => "four-screen",
            Self::OneScreenLower => "one-screen (lower)",
            Self::OneScreenUpper => "one-screen (upper)",
        })
    }
}

/// Format of the cartridge header.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HeaderFormat {
    /// Classic iNES header.
    INes,
    /// NES 2.0 header (identified by bits 2-3 of byte 7 being `10`).
    Nes2,
}

impl fmt::Display for HeaderFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::INes => "iNES",
            Self::Nes2 => "NES 2.0",
        })
    }
}

/// Parsed cartridge header fields used by C0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Header format (iNES or NES 2.0).
    pub format: HeaderFormat,
    /// Mapper number.
    pub mapper: u16,
    /// NES 2.0 submapper (0 for classic iNES).
    pub submapper: u8,
    /// Nametable mirroring declared by the header.
    pub mirroring: Mirroring,
    /// Battery-backed PRG RAM present.
    pub battery: bool,
    /// Trainer present.
    pub trainer: bool,
    /// PRG ROM size in bytes.
    pub prg_rom_size: usize,
    /// CHR ROM size in bytes; 0 means CHR RAM.
    pub chr_rom_size: usize,
    /// Volatile PRG RAM size declared by the header.
    pub prg_ram_size: usize,
    /// Battery-backed PRG NVRAM size declared by the header.
    pub prg_nvram_size: usize,
}

/// A parsed cartridge: header metadata plus PRG/CHR memories.
#[derive(Debug, Clone)]
pub struct Cartridge {
    header: Header,
    prg_rom: Box<[u8]>,
    chr_mem: Box<[u8]>,
    trainer: Option<Box<[u8]>>,
    prg_ram: Box<[u8]>,
    fingerprint: u64,
}

impl Cartridge {
    /// Parse an iNES or NES 2.0 image.
    ///
    /// Trailing bytes after the declared PRG/CHR data are ignored.
    pub fn parse(rom: &[u8]) -> Result<Self, RomError> {
        if rom.len() < HEADER_LEN {
            return Err(RomError::TooShort {
                actual: rom.len(),
                minimum: HEADER_LEN,
            });
        }
        if !rom.starts_with(b"NES\x1A") {
            return Err(RomError::BadMagic);
        }

        let flags6 = rom[6];
        let flags7 = rom[7];
        let format = if (flags7 & 0x0C) == 0x08 {
            HeaderFormat::Nes2
        } else {
            HeaderFormat::INes
        };

        let mut mapper = u16::from(flags6 >> 4) | u16::from(flags7 & 0xF0);
        let mut submapper = 0;
        if format == HeaderFormat::Nes2 {
            mapper |= u16::from(rom[8] & 0x0F) << 8;
            submapper = rom[8] >> 4;
        }

        let (prg_msb, chr_msb) = if format == HeaderFormat::Nes2 {
            (rom[9] & 0x0F, rom[9] >> 4)
        } else {
            (0, 0)
        };
        let prg_rom_size = decode_rom_size(rom[4], prg_msb, format, PRG_ROM_BANK_SIZE)?;
        if prg_rom_size == 0 {
            return Err(RomError::ZeroPrgRom);
        }
        let chr_rom_size = decode_rom_size(rom[5], chr_msb, format, CHR_ROM_BANK_SIZE)?;

        let mirroring = if flags6 & 0x08 != 0 {
            Mirroring::FourScreen
        } else if flags6 & 0x01 != 0 {
            Mirroring::Vertical
        } else {
            Mirroring::Horizontal
        };
        let battery = flags6 & 0x02 != 0;
        let has_trainer = flags6 & 0x04 != 0;
        let trainer_len = if has_trainer { TRAINER_LEN } else { 0 };
        let (prg_ram_size, prg_nvram_size) = if format == HeaderFormat::Nes2 {
            (
                decode_ram_size(rom[10] & 0x0F)?,
                decode_ram_size(rom[10] >> 4)?,
            )
        } else {
            (8 * 1024, 0)
        };

        let expected = HEADER_LEN
            .checked_add(trainer_len)
            .and_then(|size| size.checked_add(prg_rom_size))
            .and_then(|size| size.checked_add(chr_rom_size))
            .ok_or(RomError::SizeOverflow)?;
        if rom.len() < expected {
            return Err(RomError::Truncated {
                expected,
                actual: rom.len(),
            });
        }

        let prg_start = HEADER_LEN + trainer_len;
        let trainer = has_trainer.then(|| rom[HEADER_LEN..prg_start].to_vec().into_boxed_slice());
        let prg_rom = rom[prg_start..prg_start + prg_rom_size]
            .to_vec()
            .into_boxed_slice();
        let chr_start = prg_start + prg_rom_size;
        let chr_mem = if chr_rom_size == 0 {
            vec![0; DEFAULT_CHR_RAM_SIZE].into_boxed_slice()
        } else {
            rom[chr_start..chr_start + chr_rom_size]
                .to_vec()
                .into_boxed_slice()
        };

        let header = Header {
            format,
            mapper,
            submapper,
            mirroring,
            battery,
            trainer: has_trainer,
            prg_rom_size,
            chr_rom_size,
            prg_ram_size,
            prg_nvram_size,
        };
        let ram_size = prg_ram_size
            .checked_add(prg_nvram_size)
            .ok_or(RomError::SizeOverflow)?
            .max(8 * 1024);
        let mut prg_ram = vec![0; ram_size].into_boxed_slice();
        if let Some(trainer_data) = &trainer {
            // The iNES trainer is loaded into PRG RAM at $7000-$71FF.
            prg_ram[0x1000..0x1000 + TRAINER_LEN].copy_from_slice(trainer_data);
        }
        let mut cart = Self {
            header,
            prg_rom,
            chr_mem,
            trainer,
            prg_ram,
            fingerprint: 0,
        };
        cart.fingerprint = cart.compute_fingerprint();
        Ok(cart)
    }

    /// Header metadata.
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Mapper number declared by the header.
    pub fn mapper(&self) -> u16 {
        self.header.mapper
    }

    /// Nametable mirroring declared by the header.
    pub fn mirroring(&self) -> Mirroring {
        self.header.mirroring
    }

    /// Whether battery-backed PRG RAM is declared.
    pub fn battery(&self) -> bool {
        self.header.battery
    }

    /// The optional 512-byte trainer.
    pub fn trainer(&self) -> Option<&[u8]> {
        self.trainer.as_deref()
    }

    /// PRG ROM contents.
    pub fn prg_rom(&self) -> &[u8] {
        &self.prg_rom
    }

    /// CHR memory: CHR ROM if `chr_ram()` is false, otherwise CHR RAM.
    pub fn chr(&self) -> &[u8] {
        &self.chr_mem
    }

    /// Mutable CHR memory (used for CHR RAM writes).
    pub fn chr_mut(&mut self) -> &mut [u8] {
        &mut self.chr_mem
    }

    /// Work RAM mapped at `$6000-$7FFF`.
    pub fn prg_ram(&self) -> &[u8] {
        &self.prg_ram
    }

    /// Mutable PRG RAM.
    pub fn prg_ram_mut(&mut self) -> &mut [u8] {
        &mut self.prg_ram
    }

    /// Whether CHR memory is RAM (the header declares no CHR ROM).
    pub fn chr_ram(&self) -> bool {
        self.header.chr_rom_size == 0
    }

    /// Cached identity hash of everything in the cartridge that can affect
    /// emulation (header fields, PRG ROM, CHR ROM and trainer).
    pub(crate) fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    fn compute_fingerprint(&self) -> u64 {
        let header = &self.header;
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        hash = fingerprint_bytes(
            hash,
            &match header.format {
                HeaderFormat::INes => 0u8,
                HeaderFormat::Nes2 => 1u8,
            }
            .to_le_bytes(),
        );
        hash = fingerprint_bytes(hash, &header.mapper.to_le_bytes());
        hash = fingerprint_bytes(hash, &[header.submapper]);
        hash = fingerprint_bytes(
            hash,
            &[match header.mirroring {
                Mirroring::Horizontal => 0,
                Mirroring::Vertical => 1,
                Mirroring::FourScreen => 2,
                Mirroring::OneScreenLower => 3,
                Mirroring::OneScreenUpper => 4,
            }],
        );
        hash = fingerprint_bytes(
            hash,
            &[
                u8::from(header.battery),
                u8::from(header.trainer),
                u8::from(self.chr_ram()),
            ],
        );
        hash = fingerprint_bytes(hash, &(header.prg_rom_size as u64).to_le_bytes());
        hash = fingerprint_bytes(hash, &(header.chr_rom_size as u64).to_le_bytes());
        hash = fingerprint_bytes(hash, &(header.prg_ram_size as u64).to_le_bytes());
        hash = fingerprint_bytes(hash, &(header.prg_nvram_size as u64).to_le_bytes());
        hash = fingerprint_bytes(hash, &self.prg_rom);
        if !self.chr_ram() {
            hash = fingerprint_bytes(hash, &self.chr_mem);
        }
        if let Some(trainer) = &self.trainer {
            hash = fingerprint_bytes(hash, trainer);
        }
        hash
    }
}

fn fingerprint_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn decode_rom_size(
    lsb: u8,
    msb: u8,
    format: HeaderFormat,
    bank_size: usize,
) -> Result<usize, RomError> {
    let size = if format == HeaderFormat::Nes2 && msb == 0x0F {
        // NES 2.0 exponent-multiplier form: the LSB byte is EEEEEEMM and the
        // size is 2^E * (2*M + 1) bytes.
        let exponent = u32::from(lsb >> 2);
        let multiplier = usize::from((lsb & 0x03) * 2 + 1);
        let base = 1usize.checked_shl(exponent).ok_or(RomError::SizeOverflow)?;
        base.checked_mul(multiplier).ok_or(RomError::SizeOverflow)?
    } else {
        let banks = (usize::from(msb) << 8) | usize::from(lsb);
        banks.checked_mul(bank_size).ok_or(RomError::SizeOverflow)?
    };
    Ok(size)
}

fn decode_ram_size(shift: u8) -> Result<usize, RomError> {
    if shift == 0 {
        return Ok(0);
    }
    let base = 64usize
        .checked_shl(u32::from(shift))
        .ok_or(RomError::SizeOverflow)?;
    Ok(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_rom(
        prg_banks: u8,
        chr_banks: u8,
        flags6: u8,
        flags7: u8,
        extra_header: [u8; 8],
    ) -> Vec<u8> {
        let mut rom = vec![0u8; HEADER_LEN];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = prg_banks;
        rom[5] = chr_banks;
        rom[6] = flags6;
        rom[7] = flags7;
        rom[8..16].copy_from_slice(&extra_header);

        let trainer_len = if flags6 & 0x04 != 0 { TRAINER_LEN } else { 0 };
        let prg_len = usize::from(prg_banks) * PRG_ROM_BANK_SIZE;
        let chr_len = usize::from(chr_banks) * CHR_ROM_BANK_SIZE;
        let mut data = vec![0u8; trainer_len + prg_len + chr_len];
        for (index, byte) in data[..trainer_len].iter_mut().enumerate() {
            *byte = (index % 256) as u8;
        }
        for (index, byte) in data[trainer_len..trainer_len + prg_len]
            .iter_mut()
            .enumerate()
        {
            *byte = (index % 251) as u8;
        }
        for (index, byte) in data[trainer_len + prg_len..].iter_mut().enumerate() {
            *byte = (index % 241) as u8;
        }
        rom.extend_from_slice(&data);
        rom
    }

    #[test]
    fn parses_ines_nrom_metadata_and_memories() {
        let rom = make_rom(2, 1, 0, 0, [0; 8]);
        let cart = Cartridge::parse(&rom).unwrap();
        let header = cart.header();

        assert_eq!(header.format, HeaderFormat::INes);
        assert_eq!(header.mapper, 0);
        assert_eq!(header.submapper, 0);
        assert_eq!(header.mirroring, Mirroring::Horizontal);
        assert!(!header.battery);
        assert!(!header.trainer);
        assert_eq!(header.prg_rom_size, 2 * PRG_ROM_BANK_SIZE);
        assert_eq!(header.chr_rom_size, CHR_ROM_BANK_SIZE);
        assert_eq!(cart.prg_rom()[0], 0);
        assert_eq!(cart.prg_rom()[251], 0);
        assert_eq!(cart.prg_rom()[1], 1);
        assert_eq!(cart.chr()[0], 0);
        assert_eq!(cart.chr()[1], 1);
        assert!(!cart.chr_ram());
        assert!(cart.trainer().is_none());
    }

    #[test]
    fn decodes_mirroring_and_battery_flags() {
        let vertical = Cartridge::parse(&make_rom(1, 0, 0x01, 0, [0; 8])).unwrap();
        assert_eq!(vertical.mirroring(), Mirroring::Vertical);

        let four_screen = Cartridge::parse(&make_rom(1, 0, 0x0A, 0, [0; 8])).unwrap();
        assert_eq!(four_screen.mirroring(), Mirroring::FourScreen);
        assert!(four_screen.battery());

        let both = Cartridge::parse(&make_rom(1, 0, 0x09, 0, [0; 8])).unwrap();
        assert_eq!(both.mirroring(), Mirroring::FourScreen);
    }

    #[test]
    fn parses_trainer_and_starts_prg_after_it() {
        let rom = make_rom(1, 1, 0x04, 0, [0; 8]);
        let cart = Cartridge::parse(&rom).unwrap();
        let trainer = cart.trainer().unwrap();

        assert!(cart.header().trainer);
        assert_eq!(trainer.len(), TRAINER_LEN);
        assert_eq!(trainer[0], 0);
        assert_eq!(trainer[255], 255);
        assert_eq!(cart.prg_rom()[0], 0);
        assert_eq!(cart.prg_rom()[1], 1);
    }

    #[test]
    fn decodes_ines_mapper_from_both_nibbles() {
        let cart = Cartridge::parse(&make_rom(1, 0, 0x10, 0x20, [0; 8])).unwrap();
        assert_eq!(cart.header().format, HeaderFormat::INes);
        assert_eq!(cart.mapper(), 0x21);
    }

    #[test]
    fn parses_nes2_mapper_submapper_and_chr_ram() {
        let mut extra = [0u8; 8];
        extra[0] = 0x51; // submapper 5, mapper bits 12-15 = 1
        let cart = Cartridge::parse(&make_rom(1, 0, 0x30, 0x28, extra)).unwrap();
        let header = cart.header();

        assert_eq!(header.format, HeaderFormat::Nes2);
        assert_eq!(header.mapper, 0x123);
        assert_eq!(header.submapper, 5);
        assert_eq!(header.prg_rom_size, PRG_ROM_BANK_SIZE);
        assert_eq!(header.chr_rom_size, 0);
        assert!(cart.chr_ram());
        assert_eq!(cart.chr().len(), DEFAULT_CHR_RAM_SIZE);
    }

    #[test]
    fn parses_nes2_prg_ram_sizes_and_loads_trainer_into_prg_ram() {
        let mut trainer = vec![0u8; TRAINER_LEN];
        for (index, byte) in trainer.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let mut rom = vec![0u8; HEADER_LEN];
        rom[..4].copy_from_slice(b"NES\x1A");
        rom[4] = 1; // 16 KiB PRG ROM
        rom[5] = 1; // 8 KiB CHR ROM
        rom[6] = 0x04; // trainer present
        rom[7] = 0x08; // NES 2.0
        rom[9] = 0x0F; // no PRG/CHR ROM MSB extension
        rom[10] = 0x57; // PRG RAM shift 7 (8 KiB), NVRAM shift 5 (2 KiB)
        rom.extend_from_slice(&trainer);
        rom.extend_from_slice(&vec![0u8; 16 * 1024 + 8 * 1024]);

        let cart = Cartridge::parse(&rom).unwrap();
        assert_eq!(cart.header().prg_ram_size, 8 * 1024);
        assert_eq!(cart.header().prg_nvram_size, 2 * 1024);
        assert_eq!(cart.prg_ram().len(), 10 * 1024);
        // Trainer bytes are loaded at CPU $7000-$71FF (offset $1000 in PRG RAM).
        assert_eq!(&cart.prg_ram()[0x1000..0x1000 + TRAINER_LEN], &trainer[..]);
        assert_eq!(cart.trainer(), Some(&trainer[..]));
    }

    #[test]
    fn parses_nes2_exponent_encoded_sizes() {
        let mut rom = vec![0u8; HEADER_LEN];
        rom[..4].copy_from_slice(b"NES\x1A");
        // PRG = 40 KiB = 2^13 * 5 -> E=13, M=2 -> (13 << 2) | 2 = 0x36
        rom[4] = 0x36;
        // CHR = 12 KiB = 2^12 * 3 -> E=12, M=1 -> (12 << 2) | 1 = 0x31
        rom[5] = 0x31;
        rom[7] = 0x08; // NES 2.0 identifier
        rom[9] = 0xFF; // both size MSBs = 0xF => exponent form
        rom.resize(HEADER_LEN + 40 * 1024 + 12 * 1024, 0);

        let cart = Cartridge::parse(&rom).unwrap();
        assert_eq!(cart.header().format, HeaderFormat::Nes2);
        assert_eq!(cart.header().prg_rom_size, 40 * 1024);
        assert_eq!(cart.header().chr_rom_size, 12 * 1024);
        assert_eq!(cart.prg_rom().len(), 40 * 1024);
        assert_eq!(cart.chr().len(), 12 * 1024);
    }

    #[test]
    fn rejects_bad_and_truncated_roms() {
        assert_eq!(
            Cartridge::parse(&[0u8; 15]).unwrap_err(),
            RomError::TooShort {
                actual: 15,
                minimum: 16
            }
        );
        assert_eq!(
            Cartridge::parse(&[0u8; 16]).unwrap_err(),
            RomError::BadMagic
        );
        assert_eq!(
            Cartridge::parse(&make_rom(0, 0, 0, 0, [0; 8])).unwrap_err(),
            RomError::ZeroPrgRom
        );

        let mut rom = make_rom(0, 0, 0, 0, [0; 8]);
        rom[4] = 1;
        assert_eq!(
            Cartridge::parse(&rom).unwrap_err(),
            RomError::Truncated {
                expected: HEADER_LEN + PRG_ROM_BANK_SIZE,
                actual: HEADER_LEN
            }
        );

        let mut overflow = vec![0u8; HEADER_LEN];
        overflow[..4].copy_from_slice(b"NES\x1A");
        overflow[4] = 0xFF;
        overflow[7] = 0x08;
        overflow[9] = 0x0F;
        assert_eq!(
            Cartridge::parse(&overflow).unwrap_err(),
            RomError::SizeOverflow
        );
    }

    #[test]
    fn display_strings_for_header_types() {
        assert_eq!(HeaderFormat::INes.to_string(), "iNES");
        assert_eq!(HeaderFormat::Nes2.to_string(), "NES 2.0");
        assert_eq!(Mirroring::Horizontal.to_string(), "horizontal");
        assert_eq!(Mirroring::Vertical.to_string(), "vertical");
        assert_eq!(Mirroring::FourScreen.to_string(), "four-screen");
        assert_eq!(Mirroring::OneScreenLower.to_string(), "one-screen (lower)");
        assert_eq!(Mirroring::OneScreenUpper.to_string(), "one-screen (upper)");
    }
}
