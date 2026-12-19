//! Background and sprite rendering for the 2C02.

use super::{Ppu, SpritePixel, SpriteSlot, palette};
use crate::address::PpuAddr;
use crate::cartridge::Cartridge;
use crate::frame::Frame;
use crate::mapper::{Mapper, MapperImpl};

impl Ppu {
    /// Snapshot the scroll state and evaluate sprites at the start of a line.
    #[inline]
    pub(super) fn begin_line(&mut self, mapper: &mut Mapper, cart: &mut Cartridge) {
        self.line_v = self.v;
        self.line_fine_x = self.fine_x;
        self.sprite_count = 0;
        self.bg_line_valid = false;
        self.sprite_line_valid = false;

        if self.mask & 0x18 == 0 {
            return;
        }

        let height: i16 = if self.control & 0x20 != 0 { 16 } else { 8 };
        let first_sprite = usize::from(self.oam_addr) >> 2;
        let mut count = 0usize;
        for offset in 0..64usize {
            let sprite_index = (first_sprite + offset) & 63;
            let base = sprite_index * 4;
            let y = self.oam[base];
            let row = self.scanline as i16 - i16::from(y) - 1;
            if row < 0 || row >= height {
                continue;
            }
            if count >= 8 {
                self.status |= 0x20;
                break;
            }

            let tile = self.oam[base + 1];
            let attr = self.oam[base + 2] & 0xE3;
            let x = self.oam[base + 3];
            let mut row = row as u8;
            if attr & 0x80 != 0 {
                row = height as u8 - 1 - row;
            }

            let (pattern_base, tile_index) = if height == 16 {
                let pattern_base = if tile & 0x01 != 0 { 0x1000u16 } else { 0 };
                let mut tile_index = tile & 0xFE;
                if row >= 8 {
                    tile_index = tile_index.wrapping_add(1);
                }
                (pattern_base, tile_index)
            } else {
                let pattern_base = if self.control & 0x08 != 0 {
                    0x1000u16
                } else {
                    0
                };
                (pattern_base, tile)
            };

            let addr = pattern_base + u16::from(tile_index) * 16 + u16::from(row & 0x07);
            let low = mapper.ppu_read(PpuAddr::new(addr), cart);
            let high = mapper.ppu_read(PpuAddr::new(addr + 8), cart);
            self.sprites[count] = SpriteSlot {
                x,
                attr,
                low,
                high,
                sprite_zero: sprite_index == 0,
            };
            count += 1;
        }
        self.sprite_count = count;

        // Precompute the line once instead of fetching tiles/sprite slots for
        // every pixel. Mid-line mask changes fall back to the per-pixel path.
        if self.mask & 0x08 != 0 {
            self.build_background_line(mapper, cart);
            self.bg_line_valid = true;
        }
        if self.mask & 0x10 != 0 && self.sprite_count > 0 {
            self.build_sprite_line();
            self.sprite_line_valid = true;
        }
    }

    #[inline]
    fn build_background_line(&mut self, mapper: &mut Mapper, cart: &mut Cartridge) {
        let v = self.line_v;
        let fine_x = usize::from(self.line_fine_x);
        let coarse_x0 = v & 0x001F;
        let coarse_y = (v >> 5) & 0x001F;
        let fine_y = ((v >> 12) & 0x0007) as u8;
        let nametable = ((v >> 10) & 0x0003) as u8;
        let nametable_y = (nametable >> 1) & 1;
        let mirroring = mapper.mirroring();
        let pattern_base = if self.control & 0x10 != 0 {
            0x1000u16
        } else {
            0
        };

        // 33 tiles cover 256 pixels plus up to 7 fine-X pixels.
        for tile_col in 0..33u16 {
            let mut coarse_x = coarse_x0 + tile_col;
            let mut nametable_x = nametable & 1;
            if coarse_x >= 32 {
                coarse_x -= 32;
                nametable_x ^= 1;
            }
            let nt = nametable_x | (nametable_y << 1);
            let base = 0x2000 + u16::from(nt) * 0x0400;
            let tile = self.nametable_read(base + coarse_y * 32 + coarse_x, mirroring);
            let attribute = self.nametable_read(
                base + 0x03C0 + (coarse_y / 4) * 8 + (coarse_x / 4),
                mirroring,
            );
            let shift = ((coarse_y & 2) << 1) | (coarse_x & 2);
            let palette = (attribute >> shift) & 0x03;
            let addr = pattern_base + u16::from(tile) * 16 + u16::from(fine_y);
            let low = mapper.ppu_read(PpuAddr::new(addr), cart);
            let high = mapper.ppu_read(PpuAddr::new(addr + 8), cart);

            let start = usize::from(tile_col) * 8;
            let x_start = start.saturating_sub(fine_x);
            let x_end = (start + 8).saturating_sub(fine_x).min(256);
            for (x, cell) in self
                .bg_line
                .iter_mut()
                .enumerate()
                .take(x_end)
                .skip(x_start)
            {
                let pixel_in_tile = (x + fine_x - start) as u8;
                let bit = 7 - pixel_in_tile;
                let pixel = (((high >> bit) & 1) << 1) | ((low >> bit) & 1);
                *cell = if pixel == 0 {
                    0
                } else {
                    (palette << 2) | pixel
                };
            }
        }
    }

    #[inline]
    fn build_sprite_line(&mut self) {
        self.sprite_line = [SpritePixel::default(); 256];
        for index in 0..self.sprite_count {
            let slot = self.sprites[index];
            let start = usize::from(slot.x);
            let end = (start + 8).min(256);
            for (x, cell) in self
                .sprite_line
                .iter_mut()
                .enumerate()
                .take(end)
                .skip(start)
            {
                if cell.pixel != 0 {
                    continue;
                }
                let column = (x - start) as u8;
                let bit = if slot.attr & 0x40 != 0 {
                    column
                } else {
                    7 - column
                };
                let pixel = (((slot.high >> bit) & 1) << 1) | ((slot.low >> bit) & 1);
                if pixel != 0 {
                    *cell = SpritePixel {
                        pixel,
                        palette: slot.attr & 0x03,
                        priority: slot.attr & 0x20 != 0,
                        zero: slot.sprite_zero,
                    };
                }
            }
        }
    }

    /// Discard the derived per-line caches after loading a state.
    ///
    /// The caches are not serialized. Falling back to per-pixel rendering for
    /// the remainder of the current line uses the reference path (it sees
    /// mid-line PPUCTRL/mapper/CHR changes immediately, unlike the cache), and
    /// the next line rebuilds both caches at dot 0.
    pub(crate) fn refresh_line_cache(&mut self) {
        self.invalidate_line_cache();
    }

    /// Drop the per-line caches so the per-pixel reference path is used for
    /// the rest of the line (register/mapper writes mid-line, state loads).
    #[inline]
    pub(crate) fn invalidate_line_cache(&mut self) {
        self.bg_line_valid = false;
        self.sprite_line_valid = false;
    }

    /// Render one visible pixel for the current dot.
    #[inline]
    pub(super) fn render_pixel(&mut self, mapper: &mut Mapper, cart: &mut Cartridge) {
        let x = (self.dot - 1) as u8;
        let bg_enabled = self.mask & 0x08 != 0 && (x >= 8 || self.mask & 0x02 != 0);
        let sprites_enabled = self.mask & 0x10 != 0 && (x >= 8 || self.mask & 0x04 != 0);

        let (mut bg_pixel, mut bg_palette) = (0u8, 0u8);
        if bg_enabled {
            if self.bg_line_valid {
                let value = self.bg_line[usize::from(x)];
                bg_pixel = value & 0x03;
                bg_palette = value >> 2;
            } else {
                let (pixel, palette) = self.background_pixel(x, mapper, cart);
                bg_pixel = pixel;
                bg_palette = palette;
            }
        }

        let mut sprite_pixel = 0u8;
        let mut sprite_palette = 0u8;
        let mut sprite_priority = false;
        let mut sprite_zero = false;
        if sprites_enabled {
            if self.sprite_line_valid {
                let sprite = self.sprite_line[usize::from(x)];
                if sprite.pixel != 0 {
                    sprite_pixel = sprite.pixel;
                    sprite_palette = sprite.palette;
                    sprite_priority = sprite.priority;
                    sprite_zero = sprite.zero;
                }
            } else {
                for &slot in self.sprites.iter().take(self.sprite_count) {
                    let dx = i16::from(x) - i16::from(slot.x);
                    if !(0..8).contains(&dx) {
                        continue;
                    }
                    let column = dx as u8;
                    let bit = if slot.attr & 0x40 != 0 {
                        column
                    } else {
                        7 - column
                    };
                    let low = (slot.low >> bit) & 1;
                    let high = (slot.high >> bit) & 1;
                    let pixel = (high << 1) | low;
                    if pixel == 0 {
                        continue;
                    }
                    sprite_pixel = pixel;
                    sprite_palette = slot.attr & 0x03;
                    sprite_priority = slot.attr & 0x20 != 0;
                    sprite_zero = slot.sprite_zero;
                    break;
                }
            }
        }

        if bg_pixel != 0 && sprite_pixel != 0 && sprite_zero && x != 255 {
            self.status |= 0x40;
        }

        let palette_index = if self.mask & 0x18 == 0 {
            // "Background palette hack": with rendering off, the PPU outputs
            // the palette entry addressed by v when v points at $3F00-$3FFF.
            if self.v & 0x3F00 == 0x3F00 {
                self.v & 0x001F
            } else {
                0
            }
        } else if bg_pixel == 0 {
            if sprite_pixel == 0 {
                0
            } else {
                0x10 + u16::from(sprite_palette) * 4 + u16::from(sprite_pixel)
            }
        } else if sprite_pixel == 0 || sprite_priority {
            u16::from(bg_palette) * 4 + u16::from(bg_pixel)
        } else {
            0x10 + u16::from(sprite_palette) * 4 + u16::from(sprite_pixel)
        };

        let entry = self.read_palette(palette_index);
        let rgba = palette::rgba(entry, self.mask);
        let offset =
            (usize::from(self.scanline) * Frame::WIDTH + usize::from(x)) * Frame::BYTES_PER_PIXEL;
        let pixels = self.frame.pixels_mut();
        pixels[offset..offset + 4].copy_from_slice(&rgba);
    }

    #[inline]
    pub(super) fn background_pixel(
        &self,
        x: u8,
        mapper: &mut Mapper,
        cart: &mut Cartridge,
    ) -> (u8, u8) {
        // Use the live scroll registers: after a mid-line $2005/$2006 write
        // the cache is invalidated and the fallback should see the new value.
        let v = self.v;
        let coarse_x0 = v & 0x001F;
        let coarse_y = (v >> 5) & 0x001F;
        let fine_y = ((v >> 12) & 0x0007) as u8;
        let nametable = ((v >> 10) & 0x0003) as u8;

        let pos = u16::from(x) + u16::from(self.fine_x);
        let tile_offset = pos / 8;
        let pixel_in_tile = (pos % 8) as u8;

        let mut coarse_x = coarse_x0 + tile_offset;
        let mut nametable_x = nametable & 1;
        let nametable_y = (nametable >> 1) & 1;
        if coarse_x >= 32 {
            coarse_x -= 32;
            nametable_x ^= 1;
        }

        let nt = nametable_x | (nametable_y << 1);
        let mirroring = mapper.mirroring();
        let base = 0x2000 + u16::from(nt) * 0x0400;
        let tile = self.nametable_read(base + coarse_y * 32 + coarse_x, mirroring);
        let attribute = self.nametable_read(
            base + 0x03C0 + (coarse_y / 4) * 8 + (coarse_x / 4),
            mirroring,
        );
        let shift = ((coarse_y & 2) << 1) | (coarse_x & 2);
        let palette = (attribute >> shift) & 0x03;

        let pattern_base = if self.control & 0x10 != 0 {
            0x1000u16
        } else {
            0
        };
        let addr = pattern_base + u16::from(tile) * 16 + u16::from(fine_y);
        let low = mapper.ppu_read(PpuAddr::new(addr), cart);
        let high = mapper.ppu_read(PpuAddr::new(addr + 8), cart);
        let bit = 7 - pixel_in_tile;
        let pixel = (((high >> bit) & 1) << 1) | ((low >> bit) & 1);
        (pixel, palette)
    }
}
