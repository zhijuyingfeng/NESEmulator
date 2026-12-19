use super::*;
use crate::cartridge::{Cartridge, HEADER_LEN};
use crate::mapper::{self, Mapper};

fn test_ppu() -> (Ppu, Box<dyn Mapper>, Cartridge) {
    let mut rom = vec![0u8; HEADER_LEN + 16 * 1024];
    rom[..4].copy_from_slice(b"NES\x1A");
    rom[4] = 1; // 16 KiB PRG, CHR RAM
    let cart = Cartridge::parse(&rom).expect("valid test ROM");
    let mapper = mapper::create(&cart).expect("NROM mapper");
    (Ppu::new(), mapper, cart)
}

fn tick_n(ppu: &mut Ppu, mapper: &mut dyn Mapper, cart: &mut Cartridge, dots: usize) {
    for _ in 0..dots {
        ppu.tick(mapper, cart);
    }
}

fn write_ppu(ppu: &mut Ppu, mapper: &mut dyn Mapper, cart: &mut Cartridge, addr: u16, data: &[u8]) {
    ppu.cpu_write(6, (addr >> 8) as u8, mapper, cart);
    ppu.cpu_write(6, addr as u8, mapper, cart);
    for &byte in data {
        ppu.cpu_write(7, byte, mapper, cart);
    }
}

#[test]
fn dots_wrap_at_341_and_scanlines_at_262() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 21);
    assert_eq!(ppu.position(), (0, 21));

    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 321);
    assert_eq!(ppu.position(), (1, 1));

    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341 * 262);
    assert_eq!(ppu.position(), (1, 1));
}

#[test]
fn vblank_sets_nmi_and_is_cleared_by_status_read() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    ppu.cpu_write(0, 0x80, mapper.as_mut(), &mut cart); // enable NMI

    let mut dots = 0usize;
    while !ppu.frame_complete() {
        ppu.tick(mapper.as_mut(), &mut cart);
        dots += 1;
        assert!(dots < 341 * 262, "vblank never occurred");
    }
    assert_ne!(ppu.status & 0x80, 0);
    assert!(ppu.take_nmi());
    assert_eq!(ppu.position(), (241, 2));

    let status = ppu.cpu_read(2, mapper.as_mut(), &mut cart);
    assert_ne!(status & 0x80, 0);
    assert_eq!(ppu.status & 0x80, 0);
    assert!(!ppu.take_nmi());
}

#[test]
fn status_read_on_vblank_dot_still_completes_the_frame() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    ppu.scanline = 241;
    ppu.dot = 1;
    ppu.cpu_read(2, mapper.as_mut(), &mut cart); // arms the VBL suppression race
    assert!(ppu.suppress_vblank);

    ppu.tick(mapper.as_mut(), &mut cart);
    assert!(
        ppu.frame_complete(),
        "frame boundary must not be suppressed"
    );
    assert_eq!(ppu.status & 0x80, 0, "VBL flag itself is suppressed");
    assert!(!ppu.suppress_vblank);
}

#[test]
fn background_line_cache_matches_per_pixel_background() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    setup_two_tile_scene(&mut ppu, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(5, 0x04, mapper.as_mut(), &mut cart); // fine X = 4
    ppu.cpu_write(1, 0x0A, mapper.as_mut(), &mut cart); // background enabled

    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341); // reaches (1, 0)
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 1); // begin_line for line 1
    assert!(ppu.bg_line_valid);
    for x in 0..=255u8 {
        let (pixel, palette) = ppu.background_pixel(x, mapper.as_mut(), &mut cart);
        let cached = ppu.bg_line[usize::from(x)];
        assert_eq!(cached & 0x03, pixel, "pixel at x={x}");
        if pixel != 0 {
            assert_eq!(cached >> 2, palette, "palette at x={x}");
        }
    }
}

#[test]
fn state_validation_rejects_out_of_range_fine_x() {
    let (mut ppu, _mapper, _cart) = test_ppu();
    assert!(ppu.is_valid_state());
    ppu.fine_x = 8;
    assert!(!ppu.is_valid_state());
    ppu.fine_x = 0;
    ppu.line_fine_x = 8;
    assert!(!ppu.is_valid_state());
}

#[test]
fn palette_writes_mirror_at_3f10() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F10, &[0x15]);
    assert_eq!(ppu.read_palette(0x3F00), 0x15);
    assert_eq!(ppu.read_palette(0x3F10), 0x15);

    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F04, &[0x2A]);
    assert_eq!(ppu.read_palette(0x3F14), 0x2A);
}

#[test]
fn nametable_mirroring_horizontal_and_vertical() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    let mirroring = mapper.mirroring();
    assert_eq!(mirroring, Mirroring::Horizontal);

    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(7, 0xAB, mapper.as_mut(), &mut cart);

    // Horizontal: $2000 and $2400 are the same nametable, $2800 is the other.
    ppu.cpu_write(6, 0x24, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_read(7, mapper.as_mut(), &mut cart); // prime read buffer
    assert_eq!(ppu.cpu_read(7, mapper.as_mut(), &mut cart), 0xAB);

    ppu.cpu_write(6, 0x28, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_read(7, mapper.as_mut(), &mut cart); // prime read buffer
    assert_eq!(ppu.cpu_read(7, mapper.as_mut(), &mut cart), 0x00);
}

#[test]
fn one_screen_mirroring_maps_both_nametables_to_one_screen() {
    assert_eq!(Ppu::nametable_index(0x0000, Mirroring::OneScreenLower), 0);
    assert_eq!(
        Ppu::nametable_index(0x0FFF, Mirroring::OneScreenLower),
        0x03FF
    );
    assert_eq!(
        Ppu::nametable_index(0x0000, Mirroring::OneScreenUpper),
        0x0400
    );
    assert_eq!(
        Ppu::nametable_index(0x0FFF, Mirroring::OneScreenUpper),
        0x07FF
    );
}

#[test]
fn sprite_a12_uses_8x16_tile_lsb_and_unused_slots() {
    let (mut ppu, _mapper, _cart) = test_ppu();
    ppu.control = 0x20; // 8x16 sprites, PPUCTRL bit3 clear
    ppu.mask = 0x18;
    ppu.oam_addr = 0;
    for byte in ppu.oam.iter_mut() {
        *byte = 0xFF;
    }
    ppu.oam[0] = 0; // sprite 0 on line 1
    ppu.oam[1] = 1; // tile LSB = 1 -> pattern table $1000

    let tables = ppu.sprite_tables_for_line(1);
    assert!(tables[0]);
    assert!(tables[1..].iter().all(|&table| table)); // unused slots fetch $FF
    ppu.sprite_a12 = tables;
    ppu.dot = 261; // sprite fetch slot 0, pattern fetch phase
    assert!(ppu.a12_level());

    // 8x16 sprites ignore PPUCTRL bit3 and use the sprite tile LSB.
    ppu.control = 0x28;
    ppu.oam[1] = 0;
    let tables = ppu.sprite_tables_for_line(1);
    assert!(!tables[0]);
    ppu.sprite_a12 = tables;
    assert!(!ppu.a12_level());

    // 8x8 sprites use PPUCTRL bit3 for all eight fetch slots.
    ppu.control = 0x08;
    let tables = ppu.sprite_tables_for_line(1);
    assert!(tables.iter().all(|&table| table));
    ppu.control = 0x00;
    let tables = ppu.sprite_tables_for_line(1);
    assert!(tables.iter().all(|&table| !table));
}

#[test]
fn renders_background_tile_and_palette() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();

    // Pattern table tile 1: low plane all ones, high plane all zeroes.
    let mut tile = vec![0xFF; 8];
    tile.extend_from_slice(&[0x00; 8]);
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x0010, &tile);

    // Fill nametable 0 with tile index 1.
    write_ppu(
        &mut ppu,
        mapper.as_mut(),
        &mut cart,
        0x2000,
        &vec![0x01; 960],
    );

    // Backdrop = $0F, background palette 0 color 1 = $16.
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F00, &[0x0F, 0x16]);

    // Reset scroll to nametable 0, offset 0, then enable background rendering.
    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(1, 0x0A, mapper.as_mut(), &mut cart); // bg on, left 8 shown

    // Finish scanline 0 (dots 0..340).
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341);

    let expected = crate::ppu::palette::rgb(0x16, false, 0);
    let pixels = ppu.frame().pixels();
    for x in 0..256 {
        let offset = x * 4;
        assert_eq!(&pixels[offset..offset + 3], &expected, "pixel {x}");
        assert_eq!(pixels[offset + 3], 255);
    }
}

#[test]
fn render_disabled_produces_backdrop_color() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F00, &[0x0F]);
    // Point v at a nametable address so the background-palette hack is not
    // active; only then is the backdrop ($3F00) shown.
    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341);

    let expected = crate::ppu::palette::rgb(0x0F, false, 0);
    let pixels = ppu.frame().pixels();
    assert_eq!(&pixels[0..3], &expected);
    assert_eq!(pixels[3], 255);
}

#[test]
fn render_disabled_uses_palette_address_from_v() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F05, &[0x16]);
    ppu.cpu_write(6, 0x3F, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x05, mapper.as_mut(), &mut cart);
    ppu.cpu_write(1, 0x00, mapper.as_mut(), &mut cart);

    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341);

    let expected = crate::ppu::palette::rgb(0x16, false, 0);
    let pixels = ppu.frame().pixels();
    assert_eq!(&pixels[0..3], &expected);
    assert_eq!(pixels[3], 255);
}

#[test]
fn oam_addr_is_reset_during_rendering() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    ppu.cpu_write(3, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(4, 0xAA, mapper.as_mut(), &mut cart); // OAM[0]
    ppu.cpu_write(3, 0x05, mapper.as_mut(), &mut cart);
    ppu.cpu_write(4, 0xBB, mapper.as_mut(), &mut cart); // OAM[5]
    ppu.cpu_write(3, 0x05, mapper.as_mut(), &mut cart); // leave OAMADDR = 5
    ppu.cpu_write(1, 0x18, mapper.as_mut(), &mut cart); // enable BG + sprites

    while !ppu.frame_complete() {
        ppu.tick(mapper.as_mut(), &mut cart);
    }
    assert_eq!(ppu.oam_addr, 0);
    assert_eq!(ppu.cpu_read(4, mapper.as_mut(), &mut cart), 0xAA);
}

fn setup_two_tile_scene(ppu: &mut Ppu, mapper: &mut dyn Mapper, cart: &mut Cartridge) {
    let mut color1 = vec![0xFF; 8];
    color1.extend_from_slice(&[0x00; 8]);
    let mut color2 = vec![0x00; 8];
    color2.extend_from_slice(&[0xFF; 8]);
    write_ppu(ppu, mapper, cart, 0x0010, &color1); // tile 1 -> color 1
    write_ppu(ppu, mapper, cart, 0x0020, &color2); // tile 2 -> color 2

    let mut nametable = vec![0x02; 960];
    nametable[0] = 0x01; // tile 1 at (0, 0), tile 2 everywhere else
    write_ppu(ppu, mapper, cart, 0x2000, &nametable);
    write_ppu(
        ppu,
        mapper,
        cart,
        0x3F00,
        &[0x0F, 0x16, 0x2A], // backdrop, palette 0 colors 1 and 2
    );
}

#[test]
fn scroll_v_and_fine_x_shift_background_tiles() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    setup_two_tile_scene(&mut ppu, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(1, 0x0A, mapper.as_mut(), &mut cart);
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341);
    let pixels = ppu.frame().pixels();
    assert_eq!(&pixels[0..3], &crate::ppu::palette::rgb(0x16, false, 0));
    assert_eq!(
        &pixels[8 * 4..8 * 4 + 3],
        &crate::ppu::palette::rgb(0x2A, false, 0)
    );

    let (mut ppu, mut mapper, mut cart) = test_ppu();
    setup_two_tile_scene(&mut ppu, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(5, 0x04, mapper.as_mut(), &mut cart); // fine X = 4
    ppu.cpu_write(1, 0x0A, mapper.as_mut(), &mut cart);
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341);
    let pixels = ppu.frame().pixels();
    // With fine X=4, pixels 0-3 show tile 1 and pixel 4 is tile 2.
    assert_eq!(&pixels[0..3], &crate::ppu::palette::rgb(0x16, false, 0));
    assert_eq!(
        &pixels[3 * 4..3 * 4 + 3],
        &crate::ppu::palette::rgb(0x16, false, 0)
    );
    assert_eq!(
        &pixels[4 * 4..4 * 4 + 3],
        &crate::ppu::palette::rgb(0x2A, false, 0)
    );
}

#[test]
fn left_clip_hides_background_in_first_eight_pixels() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    setup_two_tile_scene(&mut ppu, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(1, 0x08, mapper.as_mut(), &mut cart); // BG on, left clip enabled
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341);
    let pixels = ppu.frame().pixels();
    assert_eq!(&pixels[0..3], &crate::ppu::palette::rgb(0x0F, false, 0));
    assert_eq!(
        &pixels[8 * 4..8 * 4 + 3],
        &crate::ppu::palette::rgb(0x2A, false, 0)
    );
}

#[test]
fn odd_frames_skip_one_dot_when_rendering_enabled() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    ppu.cpu_write(1, 0x08, mapper.as_mut(), &mut cart); // enable background

    while !ppu.frame_complete() {
        ppu.tick(mapper.as_mut(), &mut cart);
    }
    ppu.clear_frame_complete();

    let mut first = 0usize;
    while !ppu.frame_complete() {
        ppu.tick(mapper.as_mut(), &mut cart);
        first += 1;
    }
    ppu.clear_frame_complete();

    let mut second = 0usize;
    while !ppu.frame_complete() {
        ppu.tick(mapper.as_mut(), &mut cart);
        second += 1;
    }

    assert_eq!(first, second + 1);
}

#[test]
fn sprite_zero_hit_sets_status() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();

    // Background tile 1: all pixels color 1.
    let mut tile = vec![0xFF; 8];
    tile.extend_from_slice(&[0x00; 8]);
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x0010, &tile);
    write_ppu(
        &mut ppu,
        mapper.as_mut(),
        &mut cart,
        0x2000,
        &vec![0x01; 960],
    );
    // Sprite pattern tile 2 at $0020: same all-ones low plane.
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x0020, &tile);

    // Palette: bg color 1 = $16, sprite palette 0 color 1 = $2A.
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F00, &[0x0F, 0x16]);
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F11, &[0x2A]);

    // Sprite 0: Y = 0 (displayed on scanline 1), tile 2, no flip, X = 0.
    ppu.cpu_write(3, 0, mapper.as_mut(), &mut cart);
    for byte in [0x00, 0x02, 0x00, 0x00] {
        ppu.cpu_write(4, byte, mapper.as_mut(), &mut cart);
    }

    // Reset scroll, enable background and sprites.
    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(1, 0x1E, mapper.as_mut(), &mut cart);

    // Render scanline 1.
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341 + 60);
    assert_ne!(ppu.status & 0x40, 0);
}

#[test]
fn synthetic_background_frame_hash_is_stable() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();

    let mut color1 = vec![0xFF; 8];
    color1.extend_from_slice(&[0x00; 8]);
    let mut color2 = vec![0x00; 8];
    color2.extend_from_slice(&[0xFF; 8]);
    let mut color3 = vec![0xFF; 8];
    color3.extend_from_slice(&[0xFF; 8]);
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x0010, &color1);
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x0020, &color2);
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x0030, &color3);

    let mut nametable = vec![0u8; 960];
    for y in 0..30usize {
        for x in 0..32usize {
            nametable[y * 32 + x] = 1 + ((x + 2 * y) % 3) as u8;
        }
    }
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x2000, &nametable);
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x23C0, &[0xE4; 64]);

    let mut palette = vec![0u8; 32];
    palette[0] = 0x0F;
    let groups = [
        [0x16, 0x2A, 0x12],
        [0x11, 0x21, 0x31],
        [0x01, 0x02, 0x03],
        [0x04, 0x05, 0x06],
    ];
    for (group, colors) in groups.iter().enumerate() {
        for (index, &color) in colors.iter().enumerate() {
            palette[group * 4 + 1 + index] = color;
        }
    }
    palette[16] = palette[0]; // $3F10 mirrors $3F00
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F00, &palette);

    ppu.cpu_write(6, 0x20, mapper.as_mut(), &mut cart);
    ppu.cpu_write(6, 0x00, mapper.as_mut(), &mut cart);
    ppu.cpu_write(1, 0x0A, mapper.as_mut(), &mut cart);

    while !ppu.frame_complete() {
        ppu.tick(mapper.as_mut(), &mut cart);
    }

    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in ppu.frame().pixels() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    assert_eq!(hash, 0x0b4a_f2fa_0aa2_5ba5);
}

#[test]
fn register_writes_invalidate_line_cache() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    setup_two_tile_scene(&mut ppu, mapper.as_mut(), &mut cart);
    ppu.cpu_write(1, 0x1E, mapper.as_mut(), &mut cart); // bg + sprites + left

    // First tick 342 dots to reach (1, 1) so begin_line rebuilt the caches.
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 342);
    for (index, (reg, value)) in [(0u8, 0u8), (1, 0x1E), (5, 0), (6, 0), (7, 0)]
        .into_iter()
        .enumerate()
    {
        if index > 0 {
            tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341);
        }
        assert_eq!(ppu.position().1, 1);
        assert!(
            ppu.bg_line_valid && ppu.sprite_line_valid,
            "cache built for reg {reg}"
        );
        ppu.cpu_write(reg, value, mapper.as_mut(), &mut cart);
        assert!(
            !ppu.bg_line_valid,
            "bg cache invalidated by write to reg {reg}"
        );
        assert!(
            !ppu.sprite_line_valid,
            "sprite cache invalidated by write to reg {reg}"
        );
    }
}

#[test]
fn ppudata_read_invalidates_line_cache() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    setup_two_tile_scene(&mut ppu, mapper.as_mut(), &mut cart);
    ppu.cpu_write(1, 0x1E, mapper.as_mut(), &mut cart);
    tick_n(&mut ppu, mapper.as_mut(), &mut cart, 341);
    assert!(ppu.bg_line_valid);
    ppu.cpu_read(7, mapper.as_mut(), &mut cart);
    assert!(!ppu.bg_line_valid);
    assert!(!ppu.sprite_line_valid);
}

#[test]
fn palette_read_uses_io_bus_high_bits_and_grayscale() {
    let (mut ppu, mut mapper, mut cart) = test_ppu();
    write_ppu(&mut ppu, mapper.as_mut(), &mut cart, 0x3F00, &[0x15]);

    ppu.io_bus = 0xC0;
    ppu.v = 0x3F00;
    let value = ppu.cpu_read(7, mapper.as_mut(), &mut cart);
    assert_eq!(value, 0xD5);

    ppu.mask = 0x01; // grayscale
    ppu.io_bus = 0x40;
    ppu.v = 0x3F00;
    let value = ppu.cpu_read(7, mapper.as_mut(), &mut cart);
    assert_eq!(value, 0x50);
}
