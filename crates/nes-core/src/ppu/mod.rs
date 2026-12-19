//! PPU: Ricoh 2C02.
//!
//! C1 only needs the dot/scanline timing counter so the CPU can run against the
//! nestest golden log (which records PPU position). Rendering, registers and
//! the frame loop are implemented in C2.

/// Minimal PPU timing state for C1.
#[derive(Debug, Clone)]
pub struct Ppu {
    scanline: u16,
    dot: u16,
}

impl Ppu {
    /// Create a PPU at scanline 0, dot 0.
    pub fn new() -> Self {
        Self {
            scanline: 0,
            dot: 0,
        }
    }

    /// Reset timing to scanline 0, dot 0.
    pub fn reset(&mut self) {
        self.scanline = 0;
        self.dot = 0;
    }

    /// Advance three PPU dots for one CPU cycle (NTSC).
    pub fn tick_cpu_cycle(&mut self) {
        for _ in 0..3 {
            self.tick_dot();
        }
    }

    fn tick_dot(&mut self) {
        self.dot += 1;
        if self.dot >= 341 {
            self.dot = 0;
            self.scanline = if self.scanline >= 261 {
                0
            } else {
                self.scanline + 1
            };
        }
    }

    /// Current `(scanline, dot)` position.
    pub fn position(&self) -> (u16, u16) {
        (self.scanline, self.dot)
    }
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_cycles_advance_three_dots() {
        let mut ppu = Ppu::new();
        for _ in 0..7 {
            ppu.tick_cpu_cycle();
        }
        assert_eq!(ppu.position(), (0, 21));

        for _ in 0..107 {
            ppu.tick_cpu_cycle();
        }
        // 114 CPU cycles = 342 dots = scanline 1, dot 1.
        assert_eq!(ppu.position(), (1, 1));
    }

    #[test]
    fn scanline_wraps_after_262_lines() {
        let mut ppu = Ppu::new();
        // 29781 CPU cycles = 89343 dots: one frame (89342 dots) plus one dot.
        for _ in 0..(341 * 262 / 3 + 1) {
            ppu.tick_cpu_cycle();
        }
        assert_eq!(ppu.position(), (0, 1));
    }
}
