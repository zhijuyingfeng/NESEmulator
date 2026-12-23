//! egui application state: emulator loop, texture upload, menus and settings.
//!
//! The SDL3 window/event loop lives in `main.rs`; this module is driven by
//! `NesApp::frame(ctx)` once per UI frame and by `NesApp::on_event` for each
//! SDL event.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use egui_sdl3::egui::{self, Color32, ColorImage, Context, Key, TextureHandle, TextureOptions};
use nes_core::{Buttons, Emulator, EmulatorConfig, Frame};

use crate::audio::AudioOutput;
use crate::input::{Gamepads, apply_input, touch_buttons};
use crate::settings::{
    AppSettings, DataDirs, GameKey, GamepadBinding, GamepadButtonName, KeyMap, PadButton,
    RegionSetting, atomic_write,
};

/// Tabs shown in the side panel.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Tab {
    Game,
    Video,
    Controls,
    Saves,
    About,
}

/// An on-screen message (errors, confirmations).
struct Toast {
    text: String,
    until: Instant,
}

/// Dialog state while picking a new key/gamepad binding.
#[derive(Copy, Clone, Debug)]
enum Capture {
    Key(PadButton),
    Gamepad(PadButton),
}

/// Native open-file dialog filters.
///
/// SDL3's `pattern` is a semicolon-separated list of file extensions (for
/// example `"nes"`), not a glob: `"*.nes"` is rejected by
/// `SDL_ShowOpenFileDialog` ("Invalid character in pattern"). The whole string
/// `"*"` is the special "all files" filter. Extension matching is
/// case-insensitive on macOS/Windows; "All files" covers uppercase extensions
/// on case-sensitive filesystems.
fn rom_filters() -> [sdl3::dialog::DialogFileFilter<'static>; 2] {
    [
        sdl3::dialog::DialogFileFilter {
            name: "NES ROMs",
            pattern: "nes",
        },
        sdl3::dialog::DialogFileFilter {
            name: "All files",
            pattern: "*",
        },
    ]
}

pub struct NesApp {
    emulator: Option<Emulator>,
    rom_path: Option<PathBuf>,
    rom_hash: u64,
    rom_error: Option<String>,
    settings: AppSettings,
    dirs: DataDirs,
    settings_dirty: bool,
    settings_error: Option<String>,

    texture: Option<TextureHandle>,
    /// Reused frame image; cloned as an Arc into the texture delta each frame.
    frame_image: Option<Arc<ColorImage>>,
    audio: Option<AudioOutput>,
    audio_subsystem: Option<sdl3::AudioSubsystem>,
    audio_error: Option<String>,
    audio_scratch: Vec<f32>,
    state_scratch: Vec<u8>,
    gamepads: Gamepads,
    gamepad_error: Option<String>,
    gamepad_subsystem: Option<sdl3::GamepadSubsystem>,
    joystick_subsystem: Option<sdl3::JoystickSubsystem>,
    gamepad_scan_counter: u32,
    /// Active touch points (finger id, normalized x/y) for the on-screen pad.
    touch_points: Vec<(u64, f32, f32)>,
    backgrounded: bool,
    /// Side panel visibility. Hidden by default on Android so the game gets
    /// the whole landscape screen; toggle with the "Menu" button.
    panel_open: bool,

    /// Accumulated wall time not yet given to the emulator, for frame pacing.
    frame_accumulator: f64,
    last_tick: Instant,
    /// Measured wall time to run one frame, EMA in milliseconds.
    frame_ms: f32,
    /// Emulated frames since the last stats reset.
    frame_count: u64,
    fps_window_start: Instant,
    fps_window_frames: u32,
    fps: f32,

    paused: bool,
    smoke_mode: bool,
    tab: Tab,
    capture: Option<Capture>,
    capture_armed_at: Option<Instant>,
    status: Option<Toast>,
    open_dialog: Option<Receiver<Result<Option<PathBuf>, String>>>,
    show_about: bool,
    fullscreen: bool,
    window: Option<sdl3::video::Window>,
    window_focused: bool,
    gamepad_button_seen_since_load: bool,
    gamepad_buttons_prev: Buttons,
    detached_logged: bool,
    running: bool,
    pending_fullscreen: Option<bool>,
    pending_title: Option<String>,
}

impl NesApp {
    pub fn new(settings: AppSettings, dirs: DataDirs, sdl: &sdl3::Sdl) -> Self {
        let mut settings = settings;
        settings.clamp();
        let fullscreen = settings.fullscreen;
        let mut app = Self {
            emulator: None,
            rom_path: None,
            rom_hash: 0,
            rom_error: None,
            settings,
            dirs,
            settings_dirty: false,
            settings_error: None,
            texture: None,
            frame_image: None,
            audio: None,
            audio_subsystem: None,
            audio_error: None,
            audio_scratch: Vec::new(),
            state_scratch: Vec::new(),
            gamepads: Gamepads::new(),
            gamepad_error: None,
            gamepad_subsystem: None,
            joystick_subsystem: None,
            gamepad_scan_counter: 0,
            touch_points: Vec::new(),
            backgrounded: false,
            panel_open: !cfg!(target_os = "android"),
            frame_accumulator: 0.0,
            last_tick: Instant::now(),
            frame_ms: 0.0,
            frame_count: 0,
            fps_window_start: Instant::now(),
            fps_window_frames: 0,
            fps: 0.0,
            paused: false,
            smoke_mode: false,
            tab: Tab::Game,
            capture: None,
            capture_armed_at: None,
            status: None,
            open_dialog: None,
            show_about: false,
            fullscreen,
            window: None,
            window_focused: true,
            gamepad_button_seen_since_load: false,
            gamepad_buttons_prev: Buttons::empty(),
            detached_logged: false,
            running: true,
            pending_fullscreen: None,
            pending_title: None,
        };
        app.attach_sdl(sdl);
        app
    }

    /// Initialize SDL3 input/audio subsystems (best effort; the UI still works
    /// without audio or a gamepad).
    fn attach_sdl(&mut self, sdl: &sdl3::Sdl) {
        match sdl.gamepad() {
            Ok(subsystem) => {
                self.gamepad_subsystem = Some(subsystem);
            }
            Err(error) => {
                self.gamepad_error = Some(format!("gamepad subsystem: {error}"));
                self.log_event(&format!("gamepad subsystem error: {error}"));
            }
        }
        if let Ok(subsystem) = sdl.joystick() {
            self.joystick_subsystem = Some(subsystem);
        }
        self.refresh_gamepad();
        match sdl.audio() {
            Ok(audio) => {
                match AudioOutput::open(&audio, self.settings.sample_rate) {
                    Some(output) => self.audio = Some(output),
                    None => {
                        self.audio_error = Some("no audio playback device available".to_owned())
                    }
                }
                self.audio_subsystem = Some(audio);
            }
            Err(error) => self.audio_error = Some(format!("audio subsystem: {error}")),
        }
    }

    /// (Re)open the audio device for the given core sample rate.
    fn reopen_audio(&mut self, sample_rate: u32) {
        self.audio = None;
        let Some(subsystem) = &self.audio_subsystem else {
            return;
        };
        match AudioOutput::open(subsystem, sample_rate) {
            Some(output) => {
                self.audio = Some(output);
                self.audio_error = None;
            }
            None => {
                self.audio_error = Some("no audio playback device available".to_owned());
            }
        }
    }

    fn audio_rate(&self) -> Option<u32> {
        self.audio.as_ref().map(|audio| audio.sample_rate)
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// The window the native file dialog should be modal for.
    pub fn set_window(&mut self, window: sdl3::video::Window) {
        self.window_focused = window.has_input_focus();
        self.window = Some(window);
    }

    /// Deterministic smoke mode: one emulated frame per UI frame, never paused.
    pub fn set_smoke_mode(&mut self) {
        self.smoke_mode = true;
        self.paused = false;
    }

    pub fn has_rom(&self) -> bool {
        self.emulator.is_some()
    }

    pub fn emulated_frames(&self) -> u64 {
        self.frame_count
    }

    pub fn texture_ready(&self) -> bool {
        self.texture.is_some()
    }

    pub fn audio_samples(&self) -> u64 {
        self.audio
            .as_ref()
            .map(|audio| audio.total_samples())
            .unwrap_or(0)
    }

    pub fn rom_error(&self) -> Option<&str> {
        self.rom_error.as_deref()
    }

    /// Exercise the save-slot code path (write, reload, verify byte-identical
    /// state) for the smoke test. Returns a description of the saved size.
    pub fn smoke_save_load(&mut self, slot: u8) -> Result<usize, String> {
        if self.emulator.is_none() {
            return Err("no ROM loaded".into());
        }
        let before = self.emulator.as_ref().expect("checked above").save_state();
        self.save_to_slot(slot);
        let path = self.dirs.save_path(self.rom_hash, slot);
        if !path.is_file() {
            return Err(format!("save slot file missing: {}", path.display()));
        }
        self.load_from_slot(slot);
        let after = self.emulator.as_ref().expect("checked above").save_state();
        if after != before {
            return Err("state changed after save/load roundtrip".into());
        }
        Ok(before.len())
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub fn take_fullscreen_request(&mut self) -> Option<bool> {
        self.pending_fullscreen.take()
    }

    pub fn take_title_request(&mut self) -> Option<String> {
        self.pending_title.take()
    }

    /// Handle SDL events that concern window lifetime. Input events are
    /// translated by `egui-sdl3`; the event pump in `main` drives both.
    pub fn on_event(&mut self, event: &sdl3::event::Event) {
        use sdl3::event::{Event, WindowEvent};
        match event {
            Event::Quit { .. } => self.running = false,
            Event::Window {
                win_event: WindowEvent::CloseRequested,
                ..
            } => self.running = false,
            Event::Window {
                win_event: WindowEvent::FocusGained,
                ..
            } => {
                self.window_focused = true;
                self.log_event("window focus gained");
            }
            Event::Window {
                win_event: WindowEvent::FocusLost,
                ..
            } => {
                self.window_focused = false;
                self.log_event("window focus lost");
            }
            Event::FingerDown {
                finger_id, x, y, ..
            }
            | Event::FingerMotion {
                finger_id, x, y, ..
            } => {
                let point = (*finger_id, *x, *y);
                if let Some(existing) = self
                    .touch_points
                    .iter_mut()
                    .find(|(id, _, _)| *id == *finger_id)
                {
                    *existing = point;
                } else {
                    self.touch_points.push(point);
                }
            }
            Event::FingerUp { finger_id, .. } | Event::FingerCanceled { finger_id, .. } => {
                self.touch_points.retain(|(id, _, _)| id != finger_id);
            }
            Event::AppWillEnterBackground { .. } | Event::AppDidEnterBackground { .. } => {
                self.backgrounded = true;
                self.touch_points.clear();
                if let Some(audio) = &mut self.audio {
                    audio.clear();
                }
                self.log_event("entered background");
            }
            Event::AppWillEnterForeground { .. } | Event::AppDidEnterForeground { .. } => {
                self.backgrounded = false;
                self.frame_accumulator = 0.0;
                self.last_tick = Instant::now();
                self.log_event("entered foreground");
            }
            Event::GamepadAdded { .. }
            | Event::GamepadRemoved { .. }
            | Event::JoyDeviceAdded { .. }
            | Event::JoyDeviceRemoved { .. } => {
                self.refresh_gamepad();
                self.log_event(&format!("hotplug ({})", self.describe_gamepads()));
            }
            _ => {}
        }
    }

    fn refresh_gamepad(&mut self) {
        self.gamepads.refresh(
            self.gamepad_subsystem.as_ref(),
            self.joystick_subsystem.as_ref(),
        );
    }

    /// True when a controller is present in SDL but no player slot holds it.
    fn gamepad_detached_but_present(&self) -> bool {
        let mut any = false;
        if let Some(subsystem) = &self.gamepad_subsystem {
            any |= subsystem
                .gamepads()
                .map(|ids| !ids.is_empty())
                .unwrap_or(false);
        }
        if let Some(subsystem) = &self.joystick_subsystem {
            any |= subsystem
                .joysticks()
                .map(|ids| !ids.is_empty())
                .unwrap_or(false);
        }
        any && self.gamepads.slots().iter().all(|slot| !slot.has_device())
    }

    /// Save settings on shutdown.
    pub fn shutdown(&mut self) {
        let _ = self.dirs.ensure();
        let _ = self.settings.save(&self.dirs.settings_path());
    }

    /// Open a ROM passed on the command line (or a recent ROM on startup).
    pub fn open_initial_rom(&mut self, path: &Path) {
        self.load_rom(path);
    }

    /// Resume the most recently opened ROM, if it still exists.
    pub fn open_recent_rom(&mut self) {
        if let Some(path) = self.settings.recent_rom.clone()
            && path.is_file()
        {
            self.load_rom(&path);
        }
    }

    pub fn request_open_dialog(&mut self, ctx: &Context) {
        if self.open_dialog.is_some() {
            self.set_status("file dialog is already open");
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.open_dialog = Some(receiver);
        let filters = rom_filters();
        let result = sdl3::dialog::show_open_file_dialog(
            &filters,
            self.dirs.config_dir.to_str(),
            false,
            self.window.as_ref(),
            Box::new(move |files, _filter| {
                let outcome = match files {
                    Ok(mut paths) => Ok(paths.drain(..).next()),
                    Err(error) => Err(error.to_string()),
                };
                let _ = sender.send(outcome);
            }),
        );
        if let Err(error) = result {
            self.open_dialog = None;
            self.set_status(&format!("file dialog unavailable: {error}"));
        }
        ctx.request_repaint();
    }

    fn set_status(&mut self, text: &str) {
        self.status = Some(Toast {
            text: text.to_owned(),
            until: Instant::now() + Duration::from_secs(6),
        });
    }

    /// Append a diagnostic line to `<data dir>/nes-app.log`.
    ///
    /// The file is rotated to `nes-app.log.1` once it exceeds 512 KiB so a
    /// long-running session cannot grow it without bound.
    fn log_event(&self, message: &str) {
        use std::io::Write;
        let path = self.dirs.log_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 512 * 1024) {
            let _ = std::fs::rename(&path, path.with_extension("log.1"));
        }
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let message = message.replace(['\n', '\r'], " ");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(file, "{timestamp} {message}");
        }
    }

    fn describe_gamepads(&self) -> String {
        self.gamepads
            .slots()
            .iter()
            .enumerate()
            .map(|(port, slot)| match slot.name() {
                Some(name) => format!("P{}={name}", port + 1),
                None => format!("P{}=none", port + 1),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Load a ROM; returns false (keeping the current machine running) on
    /// failure.
    fn load_rom(&mut self, path: &Path) -> bool {
        let path = match resolve_rom_path(path) {
            Ok(path) => path,
            Err(error) => {
                self.rom_error = Some(error.clone());
                self.log_event(&format!("cannot open ROM: {error}"));
                return false;
            }
        };
        let rom = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.rom_error = Some(format!("{}: {error}", path.display()));
                self.log_event(&format!("read failed {}: {error}", path.display()));
                return false;
            }
        };
        // The SDL audio stream's app-side format is f32 stereo at the rate
        // the core is configured with, so no resampling happens on our side.
        let config = EmulatorConfig {
            region: self.settings.region.to_region(),
            sample_rate: self.audio_rate().unwrap_or(self.settings.sample_rate),
        };
        // Re-scan the controllers on ROM switch: this prunes disconnected
        // slots and fills any empty player slot (a connected handle is kept).
        self.refresh_gamepad();
        match Emulator::new(&rom, config) {
            Ok(emulator) => {
                self.rom_hash = crate::settings::rom_hash(&rom);
                self.emulator = Some(emulator);
                let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.to_path_buf());
                self.rom_path = Some(canonical.clone());
                self.rom_error = None;
                self.settings.recent_rom = Some(canonical);
                self.settings_dirty = true;
                // Loading a ROM always starts running (no blank paused frame)
                // and drops the previous ROM's picture and queued audio.
                self.paused = false;
                self.texture = None;
                if let Some(audio) = &mut self.audio {
                    audio.clear();
                }
                self.frame_accumulator = 0.0;
                self.frame_count = 0;
                self.fps_window_start = Instant::now();
                self.fps_window_frames = 0;
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("ROM");
                self.pending_title = Some(format!("NES Emulator - {name}"));
                self.set_status(&format!("loaded {}", path.display()));
                self.gamepad_button_seen_since_load = false;
                self.gamepad_buttons_prev = Buttons::empty();
                self.log_event(&format!(
                    "loaded {} ({})",
                    path.display(),
                    self.describe_gamepads()
                ));
                true
            }
            Err(error) => {
                self.rom_error = Some(format!("{}: {error}", path.display()));
                self.log_event(&format!("load failed {}: {error}", path.display()));
                false
            }
        }
    }

    fn restart_for_settings(&mut self) -> bool {
        let Some(path) = self.rom_path.clone() else {
            return true;
        };
        self.load_rom(&path)
    }

    fn reset(&mut self) {
        if let Some(emulator) = &mut self.emulator {
            emulator.reset();
            self.set_status("reset");
            self.log_event(&format!("reset ({})", self.describe_gamepads()));
        }
    }

    fn step_frame(&mut self, ctx: &Context) {
        if self.emulator.is_none() {
            return;
        }
        let capture = self.capture.is_some();
        let volume = self.settings.volume;
        let touch = if capture {
            Buttons::empty()
        } else if self.settings.touch_controls && !self.panel_open {
            self.touch_input(ctx)
        } else {
            Buttons::empty()
        };
        let started = Instant::now();
        let image;
        {
            let emulator = self.emulator.as_mut().expect("checked above");
            if capture {
                emulator.set_buttons(0, Buttons::empty());
                emulator.set_buttons(1, Buttons::empty());
            } else {
                apply_input(emulator, ctx, &self.settings.keys, &self.gamepads, touch);
            }
            let frame = emulator.run_frame();
            let image_arc = self.frame_image.get_or_insert_with(|| {
                Arc::new(ColorImage::new(
                    [Frame::WIDTH, Frame::HEIGHT],
                    vec![Color32::BLACK; Frame::WIDTH * Frame::HEIGHT],
                ))
            });
            if let Some(color_image) = Arc::get_mut(image_arc) {
                let pixels = color_image.pixels_mut();
                for (pixel, rgba) in pixels.iter_mut().zip(frame.pixels().as_chunks::<4>().0) {
                    *pixel = Color32::from_rgb(rgba[0], rgba[1], rgba[2]);
                }
            } else {
                // The previous texture delta still holds the old Arc; replace it.
                *image_arc = Arc::new(ColorImage::from_rgba_unmultiplied(
                    [Frame::WIDTH, Frame::HEIGHT],
                    frame.pixels(),
                ));
            }
            image = Arc::clone(image_arc);
            if let Some(audio) = &mut self.audio {
                audio.drain_from(emulator, &mut self.audio_scratch, volume);
            }
        }
        let pressed = if capture {
            Buttons::empty()
        } else {
            self.gamepads.buttons(0, &self.settings.keys)
                | self.gamepads.buttons(1, &self.settings.keys)
        };
        if !self.gamepad_button_seen_since_load
            && !pressed.is_empty()
            && self.gamepad_buttons_prev.is_empty()
        {
            self.gamepad_button_seen_since_load = true;
            self.log_event("first gamepad button after load");
        }
        self.gamepad_buttons_prev = pressed;
        let elapsed_ms = started.elapsed().as_secs_f32() * 1000.0;
        self.frame_ms = if self.frame_ms <= 0.0 {
            elapsed_ms
        } else {
            self.frame_ms * 0.9 + elapsed_ms * 0.1
        };
        self.frame_count += 1;
        self.fps_window_frames += 1;
        self.upload_frame(ctx, image);
    }

    fn upload_frame(&mut self, ctx: &Context, image: Arc<ColorImage>) {
        match &mut self.texture {
            Some(texture) => texture.set(image, TextureOptions::NEAREST),
            None => {
                self.texture = Some(ctx.load_texture("nes-frame", image, TextureOptions::NEAREST));
            }
        }
    }

    fn frame_rate(&self) -> f64 {
        self.settings.region.to_region().frames_per_second()
    }

    fn step_while_paused(&mut self, ctx: &Context) {
        if self.backgrounded {
            self.last_tick = Instant::now();
            self.frame_accumulator = 0.0;
            return;
        }
        if self.paused {
            self.frame_accumulator = 0.0;
            self.last_tick = Instant::now();
            return;
        }
        if self.smoke_mode {
            // Deterministic smoke test: one emulated frame per UI frame.
            self.step_frame(ctx);
            return;
        }
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f64();
        self.last_tick = now;
        // Clamp large pauses (window dragged, debugger) so we don't fast-forward.
        self.frame_accumulator = (self.frame_accumulator + dt.min(0.25)).min(0.25);
        let frame_seconds = 1.0 / self.frame_rate();
        let mut frames = 0u32;
        while self.frame_accumulator >= frame_seconds && frames < 4 {
            self.frame_accumulator -= frame_seconds;
            self.step_frame(ctx);
            frames += 1;
        }
    }

    fn save_to_slot(&mut self, slot: u8) {
        let Some(emulator) = &self.emulator else {
            self.set_status("no ROM loaded");
            return;
        };
        let path = self.dirs.save_path(self.rom_hash, slot);
        emulator.save_state_into(&mut self.state_scratch);
        let len = self.state_scratch.len();
        match atomic_write(&path, &self.state_scratch) {
            Ok(()) => self.set_status(&format!("saved slot {slot} ({len} bytes)")),
            Err(error) => self.set_status(&format!("save failed: {error}")),
        }
    }

    fn load_from_slot(&mut self, slot: u8) {
        let path = self.dirs.save_path(self.rom_hash, slot);
        if self.emulator.is_none() {
            self.set_status("no ROM loaded");
            return;
        }
        let result = match std::fs::read(&path) {
            Ok(bytes) => self
                .emulator
                .as_mut()
                .expect("checked above")
                .load_state(&bytes)
                .map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        match result {
            Ok(()) => {
                let config = *self.emulator.as_ref().expect("checked above").config();
                self.settings.region = RegionSetting::from_region(config.region);
                self.settings.sample_rate = config.sample_rate;
                self.settings_dirty = true;
                if self
                    .audio_rate()
                    .is_some_and(|rate| rate != config.sample_rate)
                {
                    self.reopen_audio(config.sample_rate);
                }
                if let Some(audio) = &mut self.audio {
                    audio.clear();
                }
                // Continue running from the loaded state and drop the stale
                // picture; the next frame repaints the screen.
                self.paused = false;
                self.texture = None;
                self.frame_accumulator = 0.0;
                self.last_tick = Instant::now();
                self.set_status(&format!("loaded slot {slot}"));
            }
            Err(error) => self.set_status(&format!("load failed: {error}")),
        }
    }

    fn save_slot_occupied(&self, slot: u8) -> bool {
        self.dirs.save_path(self.rom_hash, slot).is_file()
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        if self.capture.is_some() {
            // While capturing a binding, keys belong to the binding UI.
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::O)) {
            self.request_open_dialog(ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F11)) {
            self.fullscreen = !self.fullscreen;
            self.settings.fullscreen = self.fullscreen;
            self.settings_dirty = true;
            self.pending_fullscreen = Some(self.fullscreen);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F5)) {
            self.save_to_slot(0);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F9)) {
            self.load_from_slot(0);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::R)) {
            self.reset();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::P)) {
            self.paused = !self.paused;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F1)) {
            self.show_about = !self.show_about;
        }
    }

    /// Open a ROM passed via an `ACTION_VIEW` intent (file manager "Open with").
    #[cfg(target_os = "android")]
    fn poll_android_intent(&mut self) {
        if let Some(uri) = crate::android::take_pending_uri() {
            self.log_event(&format!("received intent URI {uri}"));
            self.load_rom(Path::new(&uri));
        }
    }

    fn poll_open_dialog(&mut self) {
        let Some(receiver) = &self.open_dialog else {
            return;
        };
        match receiver.try_recv() {
            Ok(Ok(Some(path))) => {
                self.open_dialog = None;
                self.load_rom(&path);
            }
            Ok(Ok(None)) => {
                // Canceled by the user.
                self.open_dialog = None;
            }
            Ok(Err(error)) => {
                self.open_dialog = None;
                self.set_status(&format!("file dialog failed: {error}"));
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.open_dialog = None;
                self.set_status("file dialog closed without a result");
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });
        if let Some(path) = dropped.into_iter().next() {
            self.load_rom(&path);
        }
    }

    fn handle_capture(&mut self, ctx: &Context) {
        let Some(capture) = self.capture else {
            return;
        };
        // Avoid instantly binding the click's own gamepad button: require a
        // short settle window after opening capture.
        let armed = self
            .capture_armed_at
            .map(|at| at.elapsed() >= Duration::from_millis(200))
            .unwrap_or(false);
        match capture {
            Capture::Key(button) => {
                let captured = ctx.input(|i| {
                    i.events.iter().find_map(|event| match event {
                        egui::Event::Key {
                            key, pressed: true, ..
                        } => Some(*key),
                        _ => None,
                    })
                });
                if let Some(key) = captured {
                    if matches!(key, Key::Escape) {
                        self.capture = None;
                        return;
                    }
                    if let Some(game_key) = game_key_from_egui(key) {
                        if let Some(binding) = self
                            .settings
                            .keys
                            .keyboard
                            .iter_mut()
                            .find(|binding| binding.button == button)
                        {
                            binding.key = game_key;
                        } else {
                            self.settings
                                .keys
                                .keyboard
                                .push(crate::settings::KeyBinding {
                                    key: game_key,
                                    button,
                                });
                        }
                        self.settings_dirty = true;
                        self.capture = None;
                        self.set_status(&format!("bound {} to {}", button.name(), game_key.name()));
                    }
                }
            }
            Capture::Gamepad(button) => {
                if !armed {
                    return;
                }
                if let Some(gamepad) = self.gamepads.first_gamepad()
                    && let Some(found) = GamepadButtonName::ALL
                        .iter()
                        .find(|&&candidate| gamepad.button(candidate.sdl()))
                {
                    if let Some(entry) = self
                        .settings
                        .keys
                        .gamepad
                        .iter_mut()
                        .find(|binding| binding.button == button)
                    {
                        entry.physical = *found;
                    } else {
                        self.settings.keys.gamepad.push(GamepadBinding {
                            button,
                            physical: *found,
                        });
                    }
                    self.settings_dirty = true;
                    self.capture = None;
                    self.set_status(&format!("bound {} to {}", button.name(), found.name()));
                    return;
                }
                if ctx.input(|i| i.key_pressed(Key::Escape)) {
                    self.capture = None;
                }
            }
        }
    }

    /// One UI frame: input, emulation, texture upload, panels and persistence.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        self.poll_open_dialog();
        #[cfg(target_os = "android")]
        self.poll_android_intent();
        self.handle_dropped_files(ctx);
        self.handle_shortcuts(ctx);
        self.handle_capture(ctx);

        // Refresh gamepad availability roughly once a second.
        self.gamepad_scan_counter = self.gamepad_scan_counter.wrapping_add(1);
        if self.gamepad_scan_counter.is_multiple_of(60) {
            self.refresh_gamepad();
            // Log only on state transitions (and once per second at most) so
            // a permanently unopenable controller cannot fill the log.
            let detached = self.gamepad_detached_but_present();
            if detached && !self.detached_logged {
                self.log_event(&format!(
                    "gamepad present in SDL but no slot assigned (focused={}, {})",
                    self.window_focused,
                    self.describe_gamepads()
                ));
            }
            self.detached_logged = detached;
        }

        // Frame pacing: step the emulator according to elapsed wall time.
        self.step_while_paused(ctx);

        // FPS measurement over a 1-second window.
        let elapsed = self.fps_window_start.elapsed();
        if elapsed >= Duration::from_secs(1) {
            self.fps = self.fps_window_frames as f32 / elapsed.as_secs_f32();
            self.fps_window_start = Instant::now();
            self.fps_window_frames = 0;
        }

        // Keep the UI inside the window's safe area. On Android this moves the
        // top bar below the status bar/notification shade and avoids the system
        // taking taps that were meant for the app.
        let safe = self.safe_area_rect(ctx, ui.max_rect());
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(safe));
        self.top_bar(&mut ui);
        if self.panel_open {
            self.side_panel(&mut ui);
        }
        self.central_panel(&mut ui);
        self.about_window(ctx);
        self.touch_overlay(ctx);
        self.toast(ctx);

        // Keyboard input belongs to the game, not to the UI: surrender widget
        // focus after drawing so Enter/Space don't re-activate a clicked button.
        if self.capture.is_none() {
            ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
        }

        if self.settings_dirty {
            self.settings_dirty = false;
            let result = self
                .dirs
                .ensure()
                .map_err(|error| error.to_string())
                .and_then(|()| {
                    self.settings
                        .save(&self.dirs.settings_path())
                        .map_err(|error| format!("save settings: {error}"))
                });
            self.settings_error = result.err();
        }
    }
}

/// Resolve a ROM path for loading: Android SAF `content://` (and `file://`)
/// URIs are copied into the app's files directory first; other paths are used
/// as-is.
fn resolve_rom_path(path: &Path) -> Result<PathBuf, String> {
    if let Some(uri) = path
        .to_str()
        .filter(|uri| uri.starts_with("content://") || uri.starts_with("file://"))
    {
        #[cfg(target_os = "android")]
        {
            return crate::android::copy_uri_to_app_storage(uri)
                .ok_or_else(|| format!("could not open {uri}"));
        }
        #[cfg(not(target_os = "android"))]
        {
            return Err(format!("unsupported URI: {uri}"));
        }
    }
    Ok(path.to_path_buf())
}

fn game_key_from_egui(key: Key) -> Option<GameKey> {
    GameKey::ALL
        .iter()
        .copied()
        .find(|candidate| candidate.to_egui() == key)
}

impl NesApp {
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let menu_label = if self.panel_open { "Hide Menu" } else { "Menu" };
                if ui.button(menu_label).clicked() {
                    self.panel_open = !self.panel_open;
                }
                if ui.button("Open ROM...").clicked() {
                    self.request_open_dialog(&ctx);
                }
                let has_rom = self.emulator.is_some();
                let label = if self.paused { "Resume" } else { "Pause" };
                if ui.add_enabled(has_rom, egui::Button::new(label)).clicked() {
                    self.paused = !self.paused;
                }
                if ui
                    .add_enabled(has_rom, egui::Button::new("Reset"))
                    .clicked()
                {
                    self.reset();
                }
                if ui.add_enabled(has_rom, egui::Button::new("Save")).clicked() {
                    self.save_to_slot(0);
                }
                if ui.add_enabled(has_rom, egui::Button::new("Load")).clicked() {
                    self.load_from_slot(0);
                }
                if ui.button("Fullscreen").clicked() {
                    self.fullscreen = !self.fullscreen;
                    self.settings.fullscreen = self.fullscreen;
                    self.settings_dirty = true;
                    self.pending_fullscreen = Some(self.fullscreen);
                }
                ui.separator();
                ui.label(format!(
                    "{:.1} fps | {:.2} ms/frame",
                    self.fps, self.frame_ms
                ));
                if self.paused {
                    ui.colored_label(egui::Color32::YELLOW, "PAUSED");
                }
            });
        });
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("side").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (tab, name) in [
                    (Tab::Game, "Game"),
                    (Tab::Video, "Video"),
                    (Tab::Controls, "Controls"),
                    (Tab::Saves, "Saves"),
                    (Tab::About, "About"),
                ] {
                    if ui.selectable_label(self.tab == tab, name).clicked() {
                        self.tab = tab;
                    }
                }
            });
            ui.separator();
            match self.tab {
                Tab::Game => self.game_tab(ui),
                Tab::Video => self.video_tab(ui),
                Tab::Controls => self.controls_tab(ui),
                Tab::Saves => self.saves_tab(ui),
                Tab::About => self.about_tab(ui),
            }
        });
    }

    fn game_tab(&mut self, ui: &mut egui::Ui) {
        match &self.rom_path {
            Some(path) => {
                ui.label(format!("ROM: {}", path.display()));
            }
            None => {
                if cfg!(target_os = "android") {
                    ui.label("No ROM loaded. Tap Open ROM to choose a .nes file.");
                } else {
                    ui.label("No ROM loaded. Use Open ROM, drag a .nes file here, or pass a path on the command line.");
                }
            }
        }
        if let Some(error) = &self.rom_error {
            ui.colored_label(egui::Color32::RED, error);
        }
        if let Some(emulator) = &self.emulator {
            let header = emulator.cartridge().header().clone();
            ui.group(|ui| {
                ui.label(format!("Mapper {}", header.mapper));
                ui.label(format!("Format: {}", header.format));
                ui.label(format!(
                    "PRG {:.1} KiB / CHR {:.1} KiB ({})",
                    header.prg_rom_size as f32 / 1024.0,
                    header.chr_rom_size as f32 / 1024.0,
                    if header.chr_rom_size == 0 {
                        "RAM"
                    } else {
                        "ROM"
                    },
                ));
                ui.label(format!("Mirroring: {}", header.mirroring));
                if header.battery {
                    ui.label("Battery-backed RAM");
                }
            });
            ui.label(format!("Frames: {}", self.frame_count));
            ui.label(format!("CPU cycles: {}", emulator.cpu().cycles()));
        }
        if let Some(error) = &self.audio_error {
            ui.label(format!("Audio: {error}"));
        } else if self.audio.is_some() {
            ui.label("Audio: active");
        }
        if let Some(error) = &self.gamepad_error {
            ui.label(format!("Gamepad: {error}"));
        } else {
            for (port, slot) in self.gamepads.slots().iter().enumerate() {
                match slot.name() {
                    Some(name) => ui.label(format!("Player {}: {name}", port + 1)),
                    None => ui.label(format!("Player {}: none", port + 1)),
                };
            }
        }
    }

    fn video_tab(&mut self, ui: &mut egui::Ui) {
        ui.label("Region timing (requires reload)");
        let before = self.settings.region;
        for region in RegionSetting::ALL {
            ui.radio_value(&mut self.settings.region, region, region.name());
        }
        if self.settings.region != before {
            self.settings_dirty = true;
            if !self.restart_for_settings() {
                // The reload failed; keep pacing consistent with the old ROM.
                self.settings.region = before;
            }
        }
        ui.separator();
        ui.label("Scaling");
        if ui
            .checkbox(
                &mut self.settings.integer_scale,
                "Integer scaling (nearest neighbour)",
            )
            .changed()
        {
            self.settings_dirty = true;
        }
        ui.separator();
        ui.label("Audio");
        let volume_before = self.settings.volume;
        ui.add(
            egui::Slider::new(&mut self.settings.volume, 0.0..=1.0)
                .text("Volume")
                .show_value(true),
        );
        if (self.settings.volume - volume_before).abs() > f32::EPSILON {
            self.settings_dirty = true;
        }
        ui.separator();
        ui.label("Display");
        if ui.checkbox(&mut self.fullscreen, "Fullscreen").changed() {
            self.settings.fullscreen = self.fullscreen;
            self.settings_dirty = true;
            self.pending_fullscreen = Some(self.fullscreen);
        }
    }

    fn controls_tab(&mut self, ui: &mut egui::Ui) {
        if ui
            .checkbox(&mut self.settings.touch_controls, "Touch controls")
            .changed()
        {
            self.settings_dirty = true;
        }
        ui.separator();
        ui.label("Keyboard");
        egui::Grid::new("keyboard-bindings")
            .num_columns(2)
            .show(ui, |ui| {
                for button in PadButton::ALL {
                    let key = self
                        .settings
                        .keys
                        .keyboard
                        .iter()
                        .find(|binding| binding.button == button)
                        .map(|binding| binding.key);
                    let capture = matches!(self.capture, Some(Capture::Key(b)) if b == button);
                    let label = if capture {
                        "press a key...".to_owned()
                    } else {
                        key.map(|key| key.name()).unwrap_or("unbound").to_owned()
                    };
                    if ui.button(label).clicked() {
                        if capture {
                            self.capture = None;
                        } else {
                            self.capture = Some(Capture::Key(button));
                            self.capture_armed_at = Some(Instant::now());
                        }
                    }
                    ui.label(button.name());
                    ui.end_row();
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Gamepads");
            if ui.button("Refresh").clicked() {
                self.refresh_gamepad();
            }
        });
        if let Some(error) = &self.gamepad_error {
            ui.label(format!("Gamepad subsystem: {error}"));
        } else {
            let mut any = false;
            for (port, slot) in self.gamepads.slots().iter().enumerate() {
                match slot.name() {
                    Some(name) => {
                        any = true;
                        if slot.is_raw_joystick() {
                            ui.label(format!(
                                "Player {}: {name} (raw joystick fallback: A/B/Select/Start, D-pad, left stick)",
                                port + 1
                            ));
                        } else {
                            ui.label(format!(
                                "Player {}: {name} (left stick also moves the D-pad)",
                                port + 1
                            ));
                        }
                    }
                    None => {
                        ui.label(format!("Player {}: none", port + 1));
                    }
                }
            }
            if !any {
                ui.label("No gamepad connected (hot-plug is detected automatically)");
                ui.label("macOS: if a controller is connected but not listed, allow the app under");
                ui.label("System Settings -> Privacy & Security -> Input Monitoring.");
            }
        }
        ui.label(
            "Gamepad buttons (shared by both players; raw joystick fallback uses a fixed layout)",
        );
        egui::Grid::new("gamepad-bindings")
            .num_columns(2)
            .show(ui, |ui| {
                for button in PadButton::ALL {
                    let physical = self
                        .settings
                        .keys
                        .gamepad
                        .iter()
                        .find(|binding| binding.button == button)
                        .map(|binding| binding.physical);
                    let capture = matches!(self.capture, Some(Capture::Gamepad(b)) if b == button);
                    let label = if capture {
                        "press a button...".to_owned()
                    } else {
                        physical
                            .map(|physical| physical.name())
                            .unwrap_or("unbound")
                            .to_owned()
                    };
                    if ui.button(label).clicked() {
                        if capture {
                            self.capture = None;
                        } else {
                            self.capture = Some(Capture::Gamepad(button));
                            self.capture_armed_at = Some(Instant::now());
                        }
                    }
                    ui.label(button.name());
                    ui.end_row();
                }
            });
        ui.separator();
        if ui.button("Restore defaults").clicked() {
            self.settings.keys = KeyMap::default();
            self.settings_dirty = true;
            self.capture = None;
        }
        if let Some(capture) = self.capture {
            let msg = match capture {
                Capture::Key(_) => "Press a key to bind (Escape cancels)",
                Capture::Gamepad(_) => "Press a gamepad button to bind (Escape cancels)",
            };
            ui.colored_label(egui::Color32::YELLOW, msg);
        }
    }

    fn saves_tab(&mut self, ui: &mut egui::Ui) {
        if self.emulator.is_none() {
            ui.label("Load a ROM to manage save slots.");
            return;
        }
        ui.label(format!("Save directory: {}", self.dirs.save_dir.display()));
        egui::Grid::new("save-slots").num_columns(3).show(ui, |ui| {
            for slot in 0..6u8 {
                let occupied = self.save_slot_occupied(slot);
                if ui
                    .add_enabled(occupied, egui::Button::new("Load"))
                    .clicked()
                {
                    self.load_from_slot(slot);
                }
                if ui.button("Save").clicked() {
                    self.save_to_slot(slot);
                }
                ui.label(format!(
                    "Slot {}{}",
                    slot + 1,
                    if occupied { "" } else { " (empty)" }
                ));
                ui.end_row();
            }
        });
        if let Some(error) = &self.settings_error {
            ui.colored_label(egui::Color32::RED, error);
        }
    }

    fn about_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(format!("NES Emulator {}", nes_core::VERSION));
        ui.label("Core v0.1 (C0-C5).");
        ui.label("Controls (keyboard):");
        for button in PadButton::ALL {
            let key = self
                .settings
                .keys
                .keyboard
                .iter()
                .find(|binding| binding.button == button)
                .map(|binding| binding.key.name())
                .unwrap_or("unbound");
            ui.label(format!("  {} = {}", button.name(), key));
        }
        ui.label("Shortcuts: Ctrl+O open, F5 quick save, F9 quick load, F11 fullscreen,");
        ui.label("Ctrl+R reset, Ctrl+P pause, F1 about.");
    }

    fn about_window(&mut self, ctx: &Context) {
        if !self.show_about {
            return;
        }
        let mut open = true;
        egui::Window::new("About")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(format!("NES Emulator {}", nes_core::VERSION));
                ui.label("SDL3 + egui frontend (desktop + Android).");
            });
        self.show_about = open;
    }

    fn central_panel(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            if self.emulator.is_none() {
                ui.centered_and_justified(|ui| {
                    if cfg!(target_os = "android") {
                        ui.label("Open a ROM to start (Open ROM...)");
                    } else {
                        ui.label("Open a ROM to start (Ctrl+O, drag and drop, or a path argument)");
                    }
                });
                return;
            }
            let Some(texture) = &self.texture else {
                ui.centered_and_justified(|ui| {
                    ui.label(if self.paused {
                        "Paused - press Resume to draw the first frame"
                    } else {
                        "Starting..."
                    });
                });
                return;
            };
            let avail = ui.available_size();
            let (w, h) = (Frame::WIDTH as f32, Frame::HEIGHT as f32);
            let scale = if self.settings.integer_scale {
                ((avail.x / w).min(avail.y / h)).floor().max(1.0)
            } else {
                (avail.x / w).min(avail.y / h).max(0.25)
            };
            let size = egui::vec2(w * scale, h * scale);
            ui.add(egui::Image::new((texture.id(), size)));
        });
    }

    /// The window's interactive safe area in egui points. On Android this
    /// excludes the status bar/notification shade, navigation bar and display
    /// cutout; on desktop SDL normally reports the whole window.
    fn safe_area_rect(&self, ctx: &Context, fallback: egui::Rect) -> egui::Rect {
        let Some(window) = &self.window else {
            return fallback;
        };
        let Ok(safe) = window.safe_area() else {
            return fallback;
        };
        let scale = ctx.pixels_per_point();
        if !(scale.is_finite() && scale > 0.0) {
            return fallback;
        }
        let rect = egui::Rect::from_min_size(
            egui::pos2(safe.x() as f32 / scale, safe.y() as f32 / scale),
            egui::vec2(safe.width() as f32 / scale, safe.height() as f32 / scale),
        );
        let rect = rect.intersect(fallback);
        if rect.width() > 0.0 && rect.height() > 0.0 {
            rect
        } else {
            fallback
        }
    }

    /// Convert active touch points from normalized window coordinates to the
    /// window's safe area, then into NES buttons. The overlay and the input
    /// path both use this mapping so what is drawn is what is pressed.
    fn touch_input(&self, ctx: &Context) -> Buttons {
        if self.touch_points.is_empty() {
            return Buttons::empty();
        }
        let root = ctx.content_rect();
        let safe = self.safe_area_rect(ctx, root);
        if safe.width() <= 0.0 || safe.height() <= 0.0 {
            return touch_buttons(&self.touch_points);
        }
        let points: Vec<(u64, f32, f32)> = self
            .touch_points
            .iter()
            .map(|&(id, x, y)| {
                let px = root.min.x + x * root.width();
                let py = root.min.y + y * root.height();
                (
                    id,
                    (px - safe.min.x) / safe.width(),
                    (py - safe.min.y) / safe.height(),
                )
            })
            .collect();
        touch_buttons(&points)
    }

    /// Draw the on-screen touch gamepad over the game image.
    fn touch_overlay(&mut self, ctx: &Context) {
        if !self.settings.touch_controls || self.panel_open || self.emulator.is_none() {
            return;
        }
        let screen = self.safe_area_rect(ctx, ctx.content_rect());
        let pressed = self.touch_input(ctx);
        egui::Area::new(egui::Id::unique("touch-overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let painter = ui.painter();
                for button in &crate::input::TOUCH_BUTTONS {
                    let [x, y, w, h] = button.rect;
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(
                            screen.min.x + x * screen.width(),
                            screen.min.y + y * screen.height(),
                        ),
                        egui::vec2(w * screen.width(), h * screen.height()),
                    );
                    let active = pressed.contains(button.button.bit());
                    let fill = if active {
                        egui::Color32::from_rgba_unmultiplied(120, 160, 255, 170)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(20, 24, 36, 130)
                    };
                    painter.rect_filled(rect, 10.0, fill);
                    painter.rect_stroke(
                        rect,
                        10.0,
                        egui::Stroke::new(1.5, egui::Color32::from_white_alpha(110)),
                        egui::StrokeKind::Inside,
                    );
                    let label = match button.button {
                        crate::settings::PadButton::A => "A",
                        crate::settings::PadButton::B => "B",
                        crate::settings::PadButton::Up => "▲",
                        crate::settings::PadButton::Down => "▼",
                        crate::settings::PadButton::Left => "◀",
                        crate::settings::PadButton::Right => "▶",
                        crate::settings::PadButton::Start => "Start",
                        crate::settings::PadButton::Select => "Select",
                    };
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(16.0),
                        egui::Color32::WHITE,
                    );
                }
            });
    }

    fn toast(&mut self, ctx: &Context) {
        let expired = self
            .status
            .as_ref()
            .is_some_and(|toast| Instant::now() >= toast.until);
        if expired {
            self.status = None;
        }
        if let Some(toast) = &self.status {
            egui::Area::new(egui::Id::unique("toast"))
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -16.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(&toast.text);
                    });
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_filters_use_sdl_compatible_patterns() {
        for filter in rom_filters() {
            assert!(
                filter.pattern == "*"
                    || filter
                        .pattern
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | ';')),
                "invalid SDL dialog pattern: {}",
                filter.pattern
            );
        }
        assert_eq!(rom_filters()[0].pattern, "nes");
        assert_eq!(rom_filters()[1].pattern, "*");
    }
}
