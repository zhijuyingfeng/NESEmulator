//! Region timing models for NES hardware.

use serde::{Deserialize, Serialize};

/// The timing region of the emulated console.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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

    /// PPU dots per CPU cycle as a `(numerator, denominator)` pair.
    pub const fn ppu_dots_per_cpu_cycle(self) -> (u32, u32) {
        match self {
            Self::Ntsc | Self::Dendy => (3, 1),
            Self::Pal => (16, 5),
        }
    }

    /// Number of PPU scanlines in a frame.
    pub const fn scanlines_per_frame(self) -> u16 {
        match self {
            Self::Ntsc => 262,
            Self::Pal | Self::Dendy => 312,
        }
    }

    /// Whether rendering-enabled odd frames skip the pre-render dot 340.
    pub const fn odd_frame_skip(self) -> bool {
        matches!(self, Self::Ntsc)
    }

    /// Scanline on which the VBlank flag/NMI is asserted.
    ///
    /// Dendy's VBlank starts at scanline 291 (50 lines after NTSC/PAL) while
    /// still using 312 lines and a pre-render line at 311.
    pub const fn vblank_scanline(self) -> u16 {
        match self {
            Self::Ntsc | Self::Pal => 241,
            Self::Dendy => 291,
        }
    }

    /// PPU dot clock derived from the CPU clock and dot ratio.
    pub const fn ppu_clock_hz(self) -> u32 {
        let (num, den) = self.ppu_dots_per_cpu_cycle();
        self.cpu_clock_hz() * num / den
    }

    /// Nominal frames per second derived from the PPU clock and frame height.
    ///
    /// Used by frontends for frame pacing and the report API.
    pub const fn frames_per_second(self) -> f64 {
        self.ppu_clock_hz() as f64 / (341.0 * self.scanlines_per_frame() as f64)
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
        assert_eq!(Region::Ntsc.ppu_dots_per_cpu_cycle(), (3, 1));
        assert_eq!(Region::Pal.ppu_dots_per_cpu_cycle(), (16, 5));
        assert_eq!(Region::Dendy.ppu_dots_per_cpu_cycle(), (3, 1));
        assert_eq!(Region::Ntsc.scanlines_per_frame(), 262);
        assert_eq!(Region::Pal.scanlines_per_frame(), 312);
        assert_eq!(Region::Dendy.scanlines_per_frame(), 312);
        assert!(Region::Ntsc.odd_frame_skip());
        assert!(!Region::Pal.odd_frame_skip());
        assert!(!Region::Dendy.odd_frame_skip());
        assert_eq!(Region::Ntsc.vblank_scanline(), 241);
        assert_eq!(Region::Pal.vblank_scanline(), 241);
        assert_eq!(Region::Dendy.vblank_scanline(), 291);
        assert_eq!(Region::Ntsc.ppu_clock_hz(), 5_369_319);
        assert_eq!(Region::Pal.ppu_clock_hz(), 5_320_342);
        assert_eq!(Region::Dendy.ppu_clock_hz(), 5_320_344);
        assert!((Region::Ntsc.frames_per_second() - 60.0988).abs() < 0.01);
        assert!((Region::Pal.frames_per_second() - 50.0070).abs() < 0.01);
        assert!((Region::Dendy.frames_per_second() - 50.0070).abs() < 0.01);
    }
}
