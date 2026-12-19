//! Newtype wrappers for CPU and PPU addresses.
//!
//! Keeping the two address spaces distinct prevents accidentally passing a CPU
//! address where a PPU address is expected (and vice versa).

use serde::{Deserialize, Serialize};

/// A 16-bit address on the CPU bus.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct CpuAddr(u16);

impl CpuAddr {
    /// Construct a CPU address from a raw 16-bit value.
    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    /// Return the raw 16-bit value.
    pub const fn get(self) -> u16 {
        self.0
    }

    /// Add with wraparound, as the 6502 address bus does.
    pub const fn wrapping_add(self, rhs: u16) -> Self {
        Self(self.0.wrapping_add(rhs))
    }

    /// Subtract with wraparound.
    pub const fn wrapping_sub(self, rhs: u16) -> Self {
        Self(self.0.wrapping_sub(rhs))
    }

    /// High byte (the 256-byte page number).
    pub const fn page(self) -> u8 {
        (self.0 >> 8) as u8
    }

    /// Low byte.
    pub const fn low(self) -> u8 {
        self.0 as u8
    }
}

impl From<u16> for CpuAddr {
    fn from(value: u16) -> Self {
        Self(value)
    }
}

impl From<CpuAddr> for u16 {
    fn from(addr: CpuAddr) -> Self {
        addr.0
    }
}

/// A 14-bit address on the PPU bus (stored in a `u16`).
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct PpuAddr(u16);

impl PpuAddr {
    /// Construct a PPU address from a raw value.
    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    /// Return the raw 16-bit value.
    pub const fn get(self) -> u16 {
        self.0
    }

    /// Add with wraparound.
    pub const fn wrapping_add(self, rhs: u16) -> Self {
        Self(self.0.wrapping_add(rhs))
    }

    /// Subtract with wraparound.
    pub const fn wrapping_sub(self, rhs: u16) -> Self {
        Self(self.0.wrapping_sub(rhs))
    }
}

impl From<u16> for PpuAddr {
    fn from(value: u16) -> Self {
        Self(value)
    }
}

impl From<PpuAddr> for u16 {
    fn from(addr: PpuAddr) -> Self {
        addr.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_address_roundtrips_and_splits_bytes() {
        let addr = CpuAddr::new(0x1234);
        assert_eq!(addr.get(), 0x1234);
        assert_eq!(u16::from(addr), 0x1234);
        assert_eq!(CpuAddr::from(0x1234), addr);
        assert_eq!(addr.page(), 0x12);
        assert_eq!(addr.low(), 0x34);
    }

    #[test]
    fn cpu_address_wraps_at_16_bits() {
        assert_eq!(CpuAddr::new(0xFFFF).wrapping_add(2), CpuAddr::new(0x0001));
        assert_eq!(CpuAddr::new(0x0000).wrapping_sub(1), CpuAddr::new(0xFFFF));
    }

    #[test]
    fn ppu_address_roundtrips() {
        let addr = PpuAddr::new(0x3F01);
        assert_eq!(addr.get(), 0x3F01);
        assert_eq!(PpuAddr::from(0x3F01), addr);
        assert_eq!(addr.wrapping_add(0x0001), PpuAddr::new(0x3F02));
    }

    #[test]
    fn cpu_and_ppu_addresses_are_distinct_types() {
        // This is a compile-time guarantee; a runtime assertion documents it.
        let cpu = CpuAddr::new(0x2000);
        let ppu = PpuAddr::new(cpu.get());
        assert_eq!((cpu.get(), ppu.get()), (0x2000, 0x2000));
    }
}
