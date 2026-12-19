//! Video framebuffer produced by the emulator core.

use serde::{Deserialize, Serialize};

/// A complete 256x240 RGBA8 frame, rows top to bottom.
///
/// Pixel layout is `[R, G, B, A]` per pixel, row-major. The frontend is
/// responsible for scaling and any post-processing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pixels: Vec<u8>,
}

impl Frame {
    /// NES output width in pixels.
    pub const WIDTH: usize = 256;
    /// NES output height in pixels.
    pub const HEIGHT: usize = 240;
    /// Bytes per pixel (RGBA8).
    pub const BYTES_PER_PIXEL: usize = 4;
    /// Total number of bytes in one frame.
    pub const BYTE_LEN: usize = Self::WIDTH * Self::HEIGHT * Self::BYTES_PER_PIXEL;

    /// Allocate a black frame.
    pub fn new() -> Self {
        Self {
            pixels: vec![0; Self::BYTE_LEN],
        }
    }

    /// The raw RGBA8 pixel buffer.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Mutable access to the raw RGBA8 pixel buffer.
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    pub(crate) fn from_pixels(pixels: Vec<u8>) -> Self {
        Self { pixels }
    }
}

impl From<crate::state::legacy_v3::Frame> for Frame {
    fn from(value: crate::state::legacy_v3::Frame) -> Self {
        Self::from_pixels(value.pixels)
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_dimensions_and_default_contents() {
        let mut frame = Frame::default();
        assert_eq!(Frame::WIDTH, 256);
        assert_eq!(Frame::HEIGHT, 240);
        assert_eq!(frame.pixels().len(), 256 * 240 * 4);
        assert!(frame.pixels().iter().all(|&byte| byte == 0));

        frame.pixels_mut()[0..4].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(&frame.pixels()[0..4], &[1, 2, 3, 4]);
    }
}
