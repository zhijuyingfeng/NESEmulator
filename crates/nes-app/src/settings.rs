//! Persistent application settings and save-state path helpers.
//!
//! Settings are stored as JSON in the platform preference directory
//! (`SDL_GetPrefPath`). Every field has a default so older or partial files
//! keep loading.

use egui_sdl3::egui;
use std::fs;
use std::path::{Path, PathBuf};

use nes_core::Buttons;
use serde::{Deserialize, Serialize};

/// Which emulated frame rate the core should use.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegionSetting {
    #[default]
    Ntsc,
    Pal,
    Dendy,
}

impl RegionSetting {
    pub const ALL: [Self; 3] = [Self::Ntsc, Self::Pal, Self::Dendy];

    pub fn to_region(self) -> nes_core::Region {
        match self {
            Self::Ntsc => nes_core::Region::Ntsc,
            Self::Pal => nes_core::Region::Pal,
            Self::Dendy => nes_core::Region::Dendy,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ntsc => "NTSC",
            Self::Pal => "PAL",
            Self::Dendy => "Dendy",
        }
    }

    pub fn from_region(region: nes_core::Region) -> Self {
        match region {
            nes_core::Region::Ntsc => Self::Ntsc,
            nes_core::Region::Pal => Self::Pal,
            nes_core::Region::Dendy => Self::Dendy,
        }
    }
}

/// Keyboard keys usable for controller bindings.
///
/// Serialized by name so the settings file stays readable and independent of
/// egui's `Key` enum representation.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameKey {
    #[default]
    Z,
    X,
    A,
    S,
    Enter,
    Space,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Tab,
    Backspace,
    Q,
    W,
    E,
    R,
    F,
    D,
    C,
    V,
    K,
    J,
    L,
    I,
    M,
    N,
    U,
    O,
    P,
    T,
    G,
    H,
    B,
    Y,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F12,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Backtick,
    Minus,
    Equals,
    BracketLeft,
    BracketRight,
    Semicolon,
    Quote,
    Comma,
    Period,
    Slash,
    Backslash,
}

impl GameKey {
    pub const ALL: &'static [Self] = &[
        Self::Z,
        Self::X,
        Self::A,
        Self::S,
        Self::Enter,
        Self::Space,
        Self::ArrowUp,
        Self::ArrowDown,
        Self::ArrowLeft,
        Self::ArrowRight,
        Self::Tab,
        Self::Backspace,
        Self::Q,
        Self::W,
        Self::E,
        Self::R,
        Self::F,
        Self::D,
        Self::C,
        Self::V,
        Self::K,
        Self::J,
        Self::L,
        Self::I,
        Self::M,
        Self::N,
        Self::U,
        Self::O,
        Self::P,
        Self::T,
        Self::G,
        Self::H,
        Self::B,
        Self::Y,
        Self::F1,
        Self::F2,
        Self::F3,
        Self::F4,
        Self::F5,
        Self::F6,
        Self::F7,
        Self::F8,
        Self::F9,
        Self::F10,
        Self::F12,
        Self::Digit0,
        Self::Digit1,
        Self::Digit2,
        Self::Digit3,
        Self::Digit4,
        Self::Digit5,
        Self::Digit6,
        Self::Digit7,
        Self::Digit8,
        Self::Digit9,
        Self::Backtick,
        Self::Minus,
        Self::Equals,
        Self::BracketLeft,
        Self::BracketRight,
        Self::Semicolon,
        Self::Quote,
        Self::Comma,
        Self::Period,
        Self::Slash,
        Self::Backslash,
    ];

    pub fn to_egui(self) -> egui::Key {
        use egui::Key as K;
        match self {
            Self::Z => K::Z,
            Self::X => K::X,
            Self::A => K::A,
            Self::S => K::S,
            Self::Enter => K::Enter,
            Self::Space => K::Space,
            Self::ArrowUp => K::ArrowUp,
            Self::ArrowDown => K::ArrowDown,
            Self::ArrowLeft => K::ArrowLeft,
            Self::ArrowRight => K::ArrowRight,
            Self::Tab => K::Tab,
            Self::Backspace => K::Backspace,
            Self::Q => K::Q,
            Self::W => K::W,
            Self::E => K::E,
            Self::R => K::R,
            Self::F => K::F,
            Self::D => K::D,
            Self::C => K::C,
            Self::V => K::V,
            Self::K => K::K,
            Self::J => K::J,
            Self::L => K::L,
            Self::I => K::I,
            Self::M => K::M,
            Self::N => K::N,
            Self::U => K::U,
            Self::O => K::O,
            Self::P => K::P,
            Self::T => K::T,
            Self::G => K::G,
            Self::H => K::H,
            Self::B => K::B,
            Self::Y => K::Y,
            Self::F1 => K::F1,
            Self::F2 => K::F2,
            Self::F3 => K::F3,
            Self::F4 => K::F4,
            Self::F5 => K::F5,
            Self::F6 => K::F6,
            Self::F7 => K::F7,
            Self::F8 => K::F8,
            Self::F9 => K::F9,
            Self::F10 => K::F10,
            Self::F12 => K::F12,
            Self::Digit0 => K::Num0,
            Self::Digit1 => K::Num1,
            Self::Digit2 => K::Num2,
            Self::Digit3 => K::Num3,
            Self::Digit4 => K::Num4,
            Self::Digit5 => K::Num5,
            Self::Digit6 => K::Num6,
            Self::Digit7 => K::Num7,
            Self::Digit8 => K::Num8,
            Self::Digit9 => K::Num9,
            Self::Backtick => K::Backtick,
            Self::Minus => K::Minus,
            Self::Equals => K::Equals,
            Self::BracketLeft => K::OpenBracket,
            Self::BracketRight => K::CloseBracket,
            Self::Semicolon => K::Semicolon,
            Self::Quote => K::Quote,
            Self::Comma => K::Comma,
            Self::Period => K::Period,
            Self::Slash => K::Slash,
            Self::Backslash => K::Backslash,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Z => "Z",
            Self::X => "X",
            Self::A => "A",
            Self::S => "S",
            Self::Enter => "Enter",
            Self::Space => "Space",
            Self::ArrowUp => "Up",
            Self::ArrowDown => "Down",
            Self::ArrowLeft => "Left",
            Self::ArrowRight => "Right",
            Self::Tab => "Tab",
            Self::Backspace => "Backspace",
            Self::Q => "Q",
            Self::W => "W",
            Self::E => "E",
            Self::R => "R",
            Self::F => "F",
            Self::D => "D",
            Self::C => "C",
            Self::V => "V",
            Self::K => "K",
            Self::J => "J",
            Self::L => "L",
            Self::I => "I",
            Self::M => "M",
            Self::N => "N",
            Self::U => "U",
            Self::O => "O",
            Self::P => "P",
            Self::T => "T",
            Self::G => "G",
            Self::H => "H",
            Self::B => "B",
            Self::Y => "Y",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F12 => "F12",
            Self::Digit0 => "0",
            Self::Digit1 => "1",
            Self::Digit2 => "2",
            Self::Digit3 => "3",
            Self::Digit4 => "4",
            Self::Digit5 => "5",
            Self::Digit6 => "6",
            Self::Digit7 => "7",
            Self::Digit8 => "8",
            Self::Digit9 => "9",
            Self::Backtick => "`",
            Self::Minus => "-",
            Self::Equals => "=",
            Self::BracketLeft => "[",
            Self::BracketRight => "]",
            Self::Semicolon => ";",
            Self::Quote => "'",
            Self::Comma => ",",
            Self::Period => ".",
            Self::Slash => "/",
            Self::Backslash => "\\",
        }
    }
}

/// A controller button as exposed in the settings UI and key mappings.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PadButton {
    A,
    B,
    Select,
    Start,
    Up,
    Down,
    Left,
    Right,
}

impl PadButton {
    pub const ALL: [Self; 8] = [
        Self::A,
        Self::B,
        Self::Select,
        Self::Start,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
    ];

    pub fn bit(self) -> Buttons {
        match self {
            Self::A => Buttons::A,
            Self::B => Buttons::B,
            Self::Select => Buttons::SELECT,
            Self::Start => Buttons::START,
            Self::Up => Buttons::UP,
            Self::Down => Buttons::DOWN,
            Self::Left => Buttons::LEFT,
            Self::Right => Buttons::RIGHT,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::Select => "Select",
            Self::Start => "Start",
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
}

/// One keyboard key assigned to an NES button.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBinding {
    pub key: GameKey,
    pub button: PadButton,
}

/// Default keyboard layout (arrows + Z/X, Enter/Tab).
pub fn default_keyboard() -> Vec<KeyBinding> {
    use PadButton::*;
    [
        (GameKey::ArrowUp, Up),
        (GameKey::ArrowDown, Down),
        (GameKey::ArrowLeft, Left),
        (GameKey::ArrowRight, Right),
        (GameKey::Z, A),
        (GameKey::X, B),
        (GameKey::Enter, Start),
        (GameKey::Tab, Select),
    ]
    .into_iter()
    .map(|(key, button)| KeyBinding { key, button })
    .collect()
}

/// Gamepad button assigned to an NES button.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GamepadButtonName {
    South,
    East,
    West,
    North,
    Back,
    Start,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    LeftShoulder,
    RightShoulder,
    LeftStick,
    RightStick,
}

impl GamepadButtonName {
    pub const ALL: [Self; 14] = [
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::Back,
        Self::Start,
        Self::DPadUp,
        Self::DPadDown,
        Self::DPadLeft,
        Self::DPadRight,
        Self::LeftShoulder,
        Self::RightShoulder,
        Self::LeftStick,
        Self::RightStick,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::South => "South (A/Cross)",
            Self::East => "East (B/Circle)",
            Self::West => "West (X/Square)",
            Self::North => "North (Y/Triangle)",
            Self::Back => "Back",
            Self::Start => "Start",
            Self::DPadUp => "D-Pad Up",
            Self::DPadDown => "D-Pad Down",
            Self::DPadLeft => "D-Pad Left",
            Self::DPadRight => "D-Pad Right",
            Self::LeftShoulder => "L1",
            Self::RightShoulder => "R1",
            Self::LeftStick => "L3",
            Self::RightStick => "R3",
        }
    }

    pub fn sdl(self) -> sdl3::gamepad::Button {
        use sdl3::gamepad::Button as B;
        match self {
            Self::South => B::South,
            Self::East => B::East,
            Self::West => B::West,
            Self::North => B::North,
            Self::Back => B::Back,
            Self::Start => B::Start,
            Self::DPadUp => B::DPadUp,
            Self::DPadDown => B::DPadDown,
            Self::DPadLeft => B::DPadLeft,
            Self::DPadRight => B::DPadRight,
            Self::LeftShoulder => B::LeftShoulder,
            Self::RightShoulder => B::RightShoulder,
            Self::LeftStick => B::LeftStick,
            Self::RightStick => B::RightStick,
        }
    }
}

/// Standard Xbox-style gamepad mapping to NES buttons.
pub fn default_gamepad() -> Vec<(GamepadButtonName, PadButton)> {
    use PadButton::*;
    vec![
        (GamepadButtonName::South, A),
        (GamepadButtonName::East, B),
        (GamepadButtonName::Back, Select),
        (GamepadButtonName::Start, Start),
        (GamepadButtonName::DPadUp, Up),
        (GamepadButtonName::DPadDown, Down),
        (GamepadButtonName::DPadLeft, Left),
        (GamepadButtonName::DPadRight, Right),
    ]
}

/// A full copy of the emulated gamepad buttons for the key/gamepad mapping.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyMap {
    pub keyboard: Vec<KeyBinding>,
    /// One entry per NES button: which physical gamepad button produces it.
    pub gamepad: Vec<(PadButton, GamepadButtonName)>,
}

impl Default for KeyMap {
    fn default() -> Self {
        let defaults = default_gamepad();
        Self {
            keyboard: default_keyboard(),
            gamepad: PadButton::ALL
                .iter()
                .map(|&button| {
                    let physical = defaults
                        .iter()
                        .find(|(_, b)| *b == button)
                        .map(|(gp, _)| *gp)
                        .unwrap_or(GamepadButtonName::South);
                    (button, physical)
                })
                .collect(),
        }
    }
}

/// Persistent application settings.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub volume: f32,
    pub integer_scale: bool,
    pub fullscreen: bool,
    pub paused: bool,
    pub region: RegionSetting,
    pub sample_rate: u32,
    pub recent_rom: Option<PathBuf>,
    pub keys: KeyMap,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            volume: 0.6,
            integer_scale: true,
            fullscreen: false,
            paused: false,
            region: RegionSetting::Ntsc,
            sample_rate: 48_000,
            recent_rom: None,
            keys: KeyMap::default(),
        }
    }
}

impl AppSettings {
    pub fn clamp(&mut self) {
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            0.6
        };
        self.sample_rate = self.sample_rate.clamp(8_000, 192_000);
        if self.keys.keyboard.is_empty() {
            self.keys.keyboard = default_keyboard();
        }
        if self.keys.gamepad.is_empty() {
            self.keys.gamepad = KeyMap::default().gamepad;
        }
    }
}

/// Where the app keeps settings, saves and other persistent files.
#[derive(Clone, Debug)]
pub struct DataDirs {
    pub config_dir: PathBuf,
    pub save_dir: PathBuf,
}

impl DataDirs {
    /// Resolve platform directories through SDL, falling back to a local
    /// directory when SDL is unavailable (headless tests, unusual environments).
    ///
    /// `NES_APP_DATA_DIR` overrides the platform directory (portable installs
    /// and smoke tests that should not touch the user profile).
    pub fn resolve() -> Self {
        if let Some(dir) = std::env::var_os("NES_APP_DATA_DIR") {
            let base = PathBuf::from(dir);
            return Self {
                save_dir: base.join("saves"),
                config_dir: base,
            };
        }
        match sdl3::filesystem::get_pref_path("NESEmulator", "nes-app") {
            Ok(pref) => {
                let save_dir = pref.join("saves");
                Self {
                    config_dir: pref,
                    save_dir,
                }
            }
            Err(_) => {
                let base = std::env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                let config_dir = base.join("nes-app");
                Self {
                    save_dir: config_dir.join("saves"),
                    config_dir,
                }
            }
        }
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.config_dir)?;
        fs::create_dir_all(&self.save_dir)
    }

    pub fn settings_path(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }

    /// Per-ROM save-state path keyed by the cartridge fingerprint.
    pub fn save_path(&self, fingerprint: u64, slot: u8) -> PathBuf {
        self.save_dir
            .join(format!("{fingerprint:016x}-slot{slot}.state"))
    }
}

/// Cartridge fingerprint computed by `nes-core`'s cartridge identity. The app
/// uses the stable FNV-1a hash of the ROM file itself for save slot naming;
/// the state format carries its own cartridge validation.
pub fn rom_hash(rom: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in rom {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl AppSettings {
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Self>(&text) {
                Ok(mut settings) => {
                    settings.clamp();
                    settings
                }
                Err(_) => Self::default(),
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        fs::write(path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_roundtrip() {
        let settings = AppSettings::default();
        let text = serde_json::to_string(&settings).unwrap();
        let parsed: AppSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.volume, 0.6);
        assert_eq!(parsed.region, RegionSetting::Ntsc);
        assert_eq!(parsed.keys.keyboard.len(), 8);
        assert_eq!(parsed.keys.gamepad.len(), 8);
    }

    #[test]
    fn partial_json_uses_defaults_and_is_clamped() {
        let text = r#"{ "volume": 4.0, "sample_rate": 1 }"#;
        let settings: AppSettings = serde_json::from_str(text).unwrap();
        let mut settings = settings;
        settings.clamp();
        assert_eq!(settings.volume, 1.0);
        assert_eq!(settings.sample_rate, 8_000);
        assert_eq!(settings.keys.keyboard.len(), 8);
    }

    #[test]
    fn keymap_maps_each_default_button() {
        let map = KeyMap::default();
        for (key, button) in [
            (GameKey::ArrowUp, PadButton::Up),
            (GameKey::Z, PadButton::A),
            (GameKey::Enter, PadButton::Start),
        ] {
            assert!(
                map.keyboard
                    .iter()
                    .any(|binding| binding.key == key && binding.button == button)
            );
        }
        for button in PadButton::ALL {
            assert!(map.gamepad.iter().any(|(b, _)| *b == button));
        }
    }

    #[test]
    fn save_path_is_stable_per_rom_and_slot() {
        let dirs = DataDirs {
            config_dir: PathBuf::from("/tmp/x"),
            save_dir: PathBuf::from("/tmp/x/saves"),
        };
        assert_eq!(
            dirs.save_path(0x1234, 0),
            PathBuf::from("/tmp/x/saves/0000000000001234-slot0.state")
        );
        assert_ne!(dirs.save_path(0x1234, 0), dirs.save_path(0x1234, 1));
        assert_ne!(rom_hash(b"abc"), rom_hash(b"abd"));
    }
}
