//! Region timing models for NES hardware.

/// The timing region of the emulated console.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Region {
    /// NTSC (Japan/US), the default.
    #[default]
    Ntsc,
    /// PAL.
    Pal,
    /// Dendy (PAL timing with NTSC CPU clock ratio).
    Dendy,
}

impl Region {
    /// CPU clock frequency in Hz for this region.
    pub const fn cpu_clock_hz(self) -> u32 {
        match self {
            Self::Ntsc => 1_789_773,
            Self::Pal => 1_662_607,
            Self::Dendy => 1_773_448,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntsc_is_the_default() {
        assert_eq!(Region::default(), Region::Ntsc);
    }

    #[test]
    fn cpu_clocks_match_known_console_rates() {
        assert_eq!(Region::Ntsc.cpu_clock_hz(), 1_789_773);
        assert_eq!(Region::Pal.cpu_clock_hz(), 1_662_607);
        assert_eq!(Region::Dendy.cpu_clock_hz(), 1_773_448);
    }
}
