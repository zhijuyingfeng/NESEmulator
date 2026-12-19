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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntsc_is_the_default() {
        assert_eq!(Region::default(), Region::Ntsc);
    }
}
