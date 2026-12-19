//! Player input: keyboard mappings (via egui) and SDL3 gamepads.
//!
//! The frontend translates physical input into a [`Buttons`] bitmask for
//! controller port 0 each frame.

use egui_sdl3::egui;
use nes_core::Buttons;

use crate::settings::{KeyMap, PadButton};

/// A source of per-button pressed state.
pub trait InputSource {
    fn is_down(&self, button: PadButton) -> bool;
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

/// A snapshot of SDL gamepad button state for an opened gamepad.
pub struct SdlGamepad<'a> {
    pub gamepad: &'a sdl3::gamepad::Gamepad,
    pub map: &'a KeyMap,
}

impl InputSource for SdlGamepad<'_> {
    fn is_down(&self, button: PadButton) -> bool {
        self.map
            .gamepad
            .iter()
            .any(|(mapped, physical)| *mapped == button && self.gamepad.button(physical.sdl()))
    }
}

/// Combine keyboard and gamepad state into a controller bitmask.
pub fn buttons_from_sources(keyboard: &dyn InputSource, gamepad: &dyn InputSource) -> Buttons {
    let mut buttons = Buttons::empty();
    for button in PadButton::ALL {
        if keyboard.is_down(button) || gamepad.is_down(button) {
            buttons = buttons.union(button.bit());
        }
    }
    buttons
}

/// Holds an opened SDL gamepad and the device id it was opened from.
pub struct GamepadSlot {
    pub gamepad: Option<sdl3::gamepad::Gamepad>,
    pub device_id: Option<sdl3::joystick::JoystickId>,
}

impl GamepadSlot {
    pub fn new() -> Self {
        Self {
            gamepad: None,
            device_id: None,
        }
    }

    /// Scan SDL's gamepad list and open the first available controller.
    pub fn refresh(&mut self, subsystem: Option<&sdl3::GamepadSubsystem>) {
        let Some(subsystem) = subsystem else {
            return;
        };
        if self
            .gamepad
            .as_ref()
            .is_some_and(|gamepad| gamepad.connected())
        {
            return;
        }
        self.gamepad = None;
        self.device_id = None;
        if let Ok(ids) = subsystem.gamepads() {
            for id in ids {
                if let Ok(gamepad) = subsystem.open(id) {
                    self.device_id = Some(id);
                    self.gamepad = Some(gamepad);
                    break;
                }
            }
        }
    }

    pub fn name(&self) -> Option<String> {
        self.gamepad.as_ref().and_then(|gamepad| gamepad.name())
    }
}

/// Apply the current keyboard and gamepad state to the emulator.
pub fn apply_input(
    emulator: &mut nes_core::Emulator,
    ctx: &egui::Context,
    map: &KeyMap,
    gamepad: &GamepadSlot,
) {
    // Clicking UI widgets or typing in a binding capture must not press game
    // buttons: skip emulated input while a text field has focus.
    let mut buttons = Buttons::empty();
    let typing = ctx.egui_wants_keyboard_input();
    if !typing {
        ctx.input(|input| {
            let keyboard = EguiKeyboard { input, map };
            buttons = keyboard_buttons(&keyboard);
        });
    }
    if let Some(pad) = &gamepad.gamepad {
        let source = SdlGamepad { gamepad: pad, map };
        buttons = buttons.union(pad_buttons(&source));
    }
    emulator.set_buttons(0, buttons);
}

fn keyboard_buttons(keyboard: &dyn InputSource) -> Buttons {
    buttons_from_sources(keyboard, &NoInput)
}

fn pad_buttons(pad: &dyn InputSource) -> Buttons {
    buttons_from_sources(&NoInput, pad)
}

struct NoInput;

impl InputSource for NoInput {
    fn is_down(&self, _button: PadButton) -> bool {
        false
    }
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
}
