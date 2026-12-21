//! Player input: keyboard mappings (via egui) and SDL3 gamepads/joysticks.
//!
//! The frontend translates physical input into [`Buttons`] bitmasks for both
//! NES controller ports each frame: keyboard and the first controller drive
//! port 0, the second controller drives port 1. Recognised SDL gamepads use
//! the configured button map; their left stick also drives the D-pad.
//! Controllers SDL does not recognise as gamepads fall back to a raw joystick
//! layout (common Xbox/PlayStation button and hat indices).

use egui_sdl3::egui;
use nes_core::Buttons;
use sdl3::gamepad::{Axis, Gamepad};
use sdl3::joystick::{HatState, Joystick, JoystickId};

use crate::settings::{KeyMap, PadButton};

/// Left-stick deadzone (SDL axes span -32768..=32767).
pub const STICK_DEADZONE: i16 = 16_384;

/// A source of per-button pressed state.
pub trait InputSource {
    fn is_down(&self, button: PadButton) -> bool;
}

/// D-pad buttons produced by an analog stick position.
pub fn stick_buttons(x: i16, y: i16) -> Buttons {
    let mut buttons = Buttons::empty();
    if y < -STICK_DEADZONE {
        buttons = buttons.union(Buttons::UP);
    }
    if y > STICK_DEADZONE {
        buttons = buttons.union(Buttons::DOWN);
    }
    if x < -STICK_DEADZONE {
        buttons = buttons.union(Buttons::LEFT);
    }
    if x > STICK_DEADZONE {
        buttons = buttons.union(Buttons::RIGHT);
    }
    buttons
}

/// Keyboard state snapshot from egui, looked up through the key map.
pub struct EguiKeyboard<'a> {
    pub input: &'a egui::InputState,
    pub map: &'a KeyMap,
}

impl InputSource for EguiKeyboard<'_> {
    fn is_down(&self, button: PadButton) -> bool {
        self.map
            .keyboard
            .iter()
            .any(|binding| binding.button == button && self.input.key_down(binding.key.to_egui()))
    }
}

/// A snapshot of SDL gamepad state for an opened gamepad.
pub struct SdlGamepad<'a> {
    pub gamepad: &'a Gamepad,
    pub map: &'a KeyMap,
}

impl InputSource for SdlGamepad<'_> {
    fn is_down(&self, button: PadButton) -> bool {
        let mapped =
            self.map.gamepad.iter().any(|binding| {
                binding.button == button && self.gamepad.button(binding.physical.sdl())
            });
        if mapped {
            return true;
        }
        // The left stick also drives the D-pad.
        stick_buttons(
            self.gamepad.axis(Axis::LeftX),
            self.gamepad.axis(Axis::LeftY),
        )
        .contains(button.bit())
    }
}

/// Button/hat layout for a raw joystick (controller SDL does not map as a
/// gamepad).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum JoystickLayout {
    /// Xbox-style: Back/Start at buttons 6/7, hat 0, left stick axes 0/1.
    Xbox,
    /// PlayStation-style: Share/Options at buttons 8/9, hat 0, left stick 0/1.
    PlayStation,
}

impl JoystickLayout {
    pub fn from_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        if lower.contains("xbox") || lower.contains("xinput") || lower.contains("x-box") {
            Self::Xbox
        } else {
            Self::PlayStation
        }
    }
}

/// A raw joystick fallback input source.
pub struct SdlJoystick<'a> {
    pub joystick: &'a Joystick,
    pub layout: JoystickLayout,
}

impl InputSource for SdlJoystick<'_> {
    fn is_down(&self, button: PadButton) -> bool {
        let pressed = |index: u32| self.joystick.button(index).unwrap_or(false);
        let hat = self.joystick.hat(0).unwrap_or(HatState::Centered);
        let (select, start) = match self.layout {
            JoystickLayout::Xbox => (6, 7),
            JoystickLayout::PlayStation => (8, 9),
        };
        let stick = stick_buttons(
            self.joystick.axis(0).unwrap_or(0),
            self.joystick.axis(1).unwrap_or(0),
        );
        match button {
            PadButton::A => pressed(0),
            PadButton::B => pressed(1),
            PadButton::Select => pressed(select),
            PadButton::Start => pressed(start),
            PadButton::Up => {
                matches!(hat, HatState::Up | HatState::LeftUp | HatState::RightUp)
                    || stick.contains(Buttons::UP)
            }
            PadButton::Down => {
                matches!(
                    hat,
                    HatState::Down | HatState::LeftDown | HatState::RightDown
                ) || stick.contains(Buttons::DOWN)
            }
            PadButton::Left => {
                matches!(hat, HatState::Left | HatState::LeftUp | HatState::LeftDown)
                    || stick.contains(Buttons::LEFT)
            }
            PadButton::Right => {
                matches!(
                    hat,
                    HatState::Right | HatState::RightUp | HatState::RightDown
                ) || stick.contains(Buttons::RIGHT)
            }
        }
    }
}

/// Combine two input sources into a controller bitmask.
pub fn buttons_from_sources(keyboard: &dyn InputSource, gamepad: &dyn InputSource) -> Buttons {
    let mut buttons = Buttons::empty();
    for button in PadButton::ALL {
        if keyboard.is_down(button) || gamepad.is_down(button) {
            buttons = buttons.union(button.bit());
        }
    }
    buttons
}

struct NoInput;

impl InputSource for NoInput {
    fn is_down(&self, _button: PadButton) -> bool {
        false
    }
}

/// Number of NES controller ports / players.
pub const PLAYER_COUNT: usize = 2;

/// Holds one opened SDL gamepad (or raw joystick fallback).
pub struct GamepadSlot {
    pub gamepad: Option<Gamepad>,
    pub joystick: Option<Joystick>,
    pub layout: JoystickLayout,
    name: Option<String>,
}

impl GamepadSlot {
    pub fn new() -> Self {
        Self {
            gamepad: None,
            joystick: None,
            layout: JoystickLayout::PlayStation,
            name: None,
        }
    }

    fn device_id(&self) -> Option<JoystickId> {
        self.gamepad
            .as_ref()
            .and_then(|gamepad| gamepad.id().ok())
            .or_else(|| self.joystick.as_ref().map(|joystick| joystick.id()))
    }

    fn prune(&mut self) {
        if self
            .gamepad
            .as_ref()
            .is_some_and(|gamepad| !gamepad.connected())
        {
            self.gamepad = None;
        }
        if self
            .joystick
            .as_ref()
            .is_some_and(|joystick| !joystick.connected())
        {
            self.joystick = None;
        }
        if self.gamepad.is_none() && self.joystick.is_none() {
            self.name = None;
            self.layout = JoystickLayout::PlayStation;
        }
    }

    /// Open the first controller not already assigned to another player.
    ///
    /// Prefers devices SDL recognises as gamepads; falls back to a raw
    /// joystick so unrecognised controllers still work.
    fn try_open(
        &mut self,
        gamepads: Option<&sdl3::GamepadSubsystem>,
        joysticks: Option<&sdl3::JoystickSubsystem>,
        used: &[JoystickId],
    ) -> bool {
        if let Some(subsystem) = gamepads
            && let Ok(ids) = subsystem.gamepads()
        {
            for id in ids {
                if used.contains(&id) {
                    continue;
                }
                if let Ok(gamepad) = subsystem.open(id) {
                    self.name = gamepad.name();
                    self.gamepad = Some(gamepad);
                    return true;
                }
            }
        }
        if let Some(subsystem) = joysticks
            && let Ok(ids) = subsystem.joysticks()
        {
            for id in ids {
                if used.contains(&id) {
                    continue;
                }
                if let Ok(joystick) = subsystem.open(id) {
                    let name = joystick.name();
                    self.layout = JoystickLayout::from_name(&name);
                    self.name = Some(name);
                    self.joystick = Some(joystick);
                    return true;
                }
            }
        }
        false
    }

    pub fn name(&self) -> Option<String> {
        self.name.clone()
    }

    /// Whether an SDL handle is currently held (independent of its name).
    pub fn has_device(&self) -> bool {
        self.gamepad.is_some() || self.joystick.is_some()
    }

    pub fn is_raw_joystick(&self) -> bool {
        self.gamepad.is_none() && self.joystick.is_some()
    }

    pub fn buttons(&self, map: &KeyMap) -> Buttons {
        if let Some(gamepad) = &self.gamepad {
            buttons_from_sources(&NoInput, &SdlGamepad { gamepad, map })
        } else if let Some(joystick) = &self.joystick {
            buttons_from_sources(
                &NoInput,
                &SdlJoystick {
                    joystick,
                    layout: self.layout,
                },
            )
        } else {
            Buttons::empty()
        }
    }
}

/// Up to two controllers, assigned to NES controller ports 0 and 1.
///
/// Assignments are stable while a device stays connected: player 1 keeps an
/// already-opened controller even if player 2 joins later, and vice versa.
pub struct Gamepads {
    slots: [GamepadSlot; PLAYER_COUNT],
}

impl Gamepads {
    pub fn new() -> Self {
        Self {
            slots: [GamepadSlot::new(), GamepadSlot::new()],
        }
    }

    /// Drop disconnected devices and fill free player slots from SDL's device
    /// lists, skipping devices already assigned to another player.
    pub fn refresh(
        &mut self,
        gamepads: Option<&sdl3::GamepadSubsystem>,
        joysticks: Option<&sdl3::JoystickSubsystem>,
    ) {
        for slot in &mut self.slots {
            slot.prune();
        }
        for index in 0..PLAYER_COUNT {
            if self.slots[index].device_id().is_some() {
                continue;
            }
            let used: Vec<JoystickId> = self
                .slots
                .iter()
                .filter_map(|slot| slot.device_id())
                .collect();
            self.slots[index].try_open(gamepads, joysticks, &used);
        }
    }

    pub fn slots(&self) -> &[GamepadSlot; PLAYER_COUNT] {
        &self.slots
    }

    /// The first connected gamepad, used as the button-capture source.
    pub fn first_gamepad(&self) -> Option<&Gamepad> {
        self.slots.iter().find_map(|slot| slot.gamepad.as_ref())
    }

    pub fn buttons(&self, port: usize, map: &KeyMap) -> Buttons {
        self.slots[port].buttons(map)
    }
}

/// On-screen touch button: normalized window rect (x, y, width, height) and
/// the NES button it produces.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TouchButton {
    pub button: PadButton,
    pub rect: [f32; 4],
}

/// On-screen gamepad layout used on Android (bottom of the screen): D-pad on
/// the left, A/B on the right, Select/Start in the middle.
pub const TOUCH_BUTTONS: [TouchButton; 8] = [
    TouchButton {
        button: PadButton::Up,
        rect: [0.10, 0.70, 0.11, 0.09],
    },
    TouchButton {
        button: PadButton::Down,
        rect: [0.10, 0.89, 0.11, 0.09],
    },
    TouchButton {
        button: PadButton::Left,
        rect: [0.01, 0.80, 0.10, 0.09],
    },
    TouchButton {
        button: PadButton::Right,
        rect: [0.20, 0.80, 0.10, 0.09],
    },
    TouchButton {
        button: PadButton::B,
        rect: [0.68, 0.89, 0.13, 0.10],
    },
    TouchButton {
        button: PadButton::A,
        rect: [0.84, 0.86, 0.14, 0.10],
    },
    TouchButton {
        button: PadButton::Select,
        rect: [0.38, 0.94, 0.11, 0.06],
    },
    TouchButton {
        button: PadButton::Start,
        rect: [0.52, 0.94, 0.11, 0.06],
    },
];

/// Translate active touch points (normalized x/y) into NES buttons.
pub fn touch_buttons(points: &[(u64, f32, f32)]) -> Buttons {
    let mut buttons = Buttons::empty();
    for &(_, x, y) in points {
        for button in &TOUCH_BUTTONS {
            let [bx, by, bw, bh] = button.rect;
            if x >= bx && x <= bx + bw && y >= by && y <= by + bh {
                buttons = buttons.union(button.button.bit());
            }
        }
    }
    buttons
}

/// Apply the current keyboard and gamepad state to the emulator.
///
/// Keyboard drives controller port 0 and is merged with player 1's gamepad;
/// the second controller drives port 1.
pub fn apply_input(
    emulator: &mut nes_core::Emulator,
    ctx: &egui::Context,
    map: &KeyMap,
    gamepads: &Gamepads,
    touch: Buttons,
) {
    let mut port0 = touch;
    if !ctx.egui_wants_keyboard_input() {
        ctx.input(|input| {
            let keyboard = EguiKeyboard { input, map };
            port0 = port0.union(buttons_from_sources(&keyboard, &NoInput));
        });
    }
    emulator.set_buttons(0, port0.union(gamepads.buttons(0, map)));
    emulator.set_buttons(1, gamepads.buttons(1, map));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(Vec<PadButton>);

    impl InputSource for Fixed {
        fn is_down(&self, button: PadButton) -> bool {
            self.0.contains(&button)
        }
    }

    #[test]
    fn combines_keyboard_and_gamepad() {
        let keyboard = Fixed(vec![PadButton::A, PadButton::Up]);
        let gamepad = Fixed(vec![PadButton::B, PadButton::Start]);
        let buttons = buttons_from_sources(&keyboard, &gamepad);
        assert_eq!(
            buttons.bits(),
            (Buttons::A | Buttons::UP | Buttons::B | Buttons::START).bits()
        );
    }

    #[test]
    fn empty_sources_yield_no_buttons() {
        let empty = Fixed(Vec::new());
        assert!(buttons_from_sources(&empty, &empty).is_empty());
    }

    #[test]
    fn stick_deadzone_and_directions() {
        assert!(stick_buttons(0, 0).is_empty());
        assert!(stick_buttons(10_000, -10_000).is_empty());
        assert_eq!(stick_buttons(-20_000, 0).bits(), Buttons::LEFT.bits());
        assert_eq!(stick_buttons(0, 20_000).bits(), Buttons::DOWN.bits());
        assert_eq!(
            stick_buttons(20_000, -20_000).bits(),
            (Buttons::RIGHT | Buttons::UP).bits()
        );
    }

    #[test]
    fn touch_layout_maps_points_to_buttons() {
        // Center of the A button rect.
        let a = TOUCH_BUTTONS[5];
        let x = a.rect[0] + a.rect[2] / 2.0;
        let y = a.rect[1] + a.rect[3] / 2.0;
        let buttons = touch_buttons(&[(1, x, y)]);
        assert_eq!(buttons.bits(), PadButton::A.bit().bits());

        // Multi-touch: D-pad Up + B simultaneously.
        let up = TOUCH_BUTTONS[0];
        let b = TOUCH_BUTTONS[4];
        let buttons = touch_buttons(&[
            (1, up.rect[0] + 0.01, up.rect[1] + 0.01),
            (2, b.rect[0] + 0.01, b.rect[1] + 0.01),
        ]);
        assert_eq!(
            buttons.bits(),
            (PadButton::Up.bit() | PadButton::B.bit()).bits()
        );

        // Touching the game area does nothing.
        assert!(touch_buttons(&[(3, 0.5, 0.3)]).is_empty());
        assert!(touch_buttons(&[]).is_empty());
    }

    #[test]
    fn two_player_slots_start_empty() {
        let gamepads = Gamepads::new();
        assert_eq!(gamepads.slots().len(), PLAYER_COUNT);
        assert!(gamepads.first_gamepad().is_none());
        let map = KeyMap::default();
        assert!(gamepads.buttons(0, &map).is_empty());
        assert!(gamepads.buttons(1, &map).is_empty());
        assert!(!gamepads.slots()[0].is_raw_joystick());
        assert!(gamepads.slots()[0].name().is_none());
        assert!(gamepads.slots()[1].name().is_none());
    }

    #[test]
    fn joystick_layout_from_name() {
        assert_eq!(
            JoystickLayout::from_name("Xbox Wireless Controller"),
            JoystickLayout::Xbox
        );
        assert_eq!(
            JoystickLayout::from_name("DualSense Wireless Controller"),
            JoystickLayout::PlayStation
        );
        assert_eq!(
            JoystickLayout::from_name("Generic USB Joystick"),
            JoystickLayout::PlayStation
        );
    }
}
