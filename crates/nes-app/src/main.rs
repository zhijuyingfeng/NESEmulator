//! Application entry point: SDL3 window, event loop and egui UI.

mod app;
mod audio;
mod input;
mod settings;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use app::NesApp;
use egui_sdl3::{EguiWindow, Renderer};
use settings::{AppSettings, DataDirs};

const USAGE: &str = "\
Usage: nes-app [ROM.nes] [OPTIONS]

Options:
  --smoke-frames N   Run N UI frames (N >= 1) without pacing, print a summary
                     and exit
                     (use with SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy in CI)
  --help, -h         Show this help
  --version, -V      Print the version

Shortcuts: Ctrl+O open ROM, F5 quick save, F9 quick load, F11 fullscreen,
           Ctrl+R reset, Ctrl+P pause, F1 about.
";

#[derive(Debug, PartialEq, Eq)]
struct Args {
    rom: Option<PathBuf>,
    smoke_frames: Option<u32>,
    help: bool,
    version: bool,
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut parsed = Args {
        rom: None,
        smoke_frames: None,
        help: false,
        version: false,
    };
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--help" | "-h" => parsed.help = true,
            "--version" | "-V" => parsed.version = true,
            "--smoke-frames" => {
                let value = iter.next().ok_or("--smoke-frames requires a count")?;
                let count: u32 = value
                    .parse()
                    .map_err(|_| format!("invalid --smoke-frames value: {value}"))?;
                if count == 0 {
                    return Err("--smoke-frames must be at least 1".into());
                }
                parsed.smoke_frames = Some(count);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            other => {
                if parsed.rom.is_some() {
                    return Err(format!("unexpected extra argument: {other}"));
                }
                parsed.rom = Some(PathBuf::from(other));
            }
        }
    }
    Ok(parsed)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args(std::env::args().skip(1))?;
    if args.help {
        print!("{USAGE}");
        return Ok(());
    }
    if args.version {
        println!("nes-app {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let dirs = DataDirs::resolve();
    if let Err(error) = dirs.ensure() {
        eprintln!(
            "warning: cannot create {}: {error}",
            dirs.config_dir.display()
        );
    }
    let mut settings = AppSettings::load(&dirs.settings_path());
    if let Some(path) = &args.rom {
        settings.recent_rom = Some(path.clone());
    }

    let sdl = sdl3::init()?;
    let video = sdl.video()?;
    let mut window = EguiWindow::new(
        &video,
        "NES Emulator",
        (960, 720),
        |builder| {
            builder.resizable().high_pixel_density();
        },
        &Renderer::FALLBACK_CHAIN,
    )
    .map_err(|error| format!("could not create the window/renderer: {error}"))?;
    let mut event_pump = sdl.event_pump()?;
    let mut app = NesApp::new(settings, dirs, &sdl);
    if args.smoke_frames.is_some() {
        app.set_smoke_mode();
    }
    if let Some(path) = &args.rom {
        app.open_initial_rom(path);
    } else {
        app.open_recent_rom();
    }
    if let Some(error) = app.rom_error() {
        eprintln!("error: {error}");
        if args.smoke_frames.is_some() {
            return Err("smoke test could not load the ROM".into());
        }
    }
    if app.fullscreen() {
        let _ = window.window_mut().set_fullscreen(true);
    }
    if let Some(title) = app.take_title_request() {
        let _ = window.window_mut().set_title(&title);
    }

    let smoke = args.smoke_frames;
    let frame_duration = Duration::from_secs_f64(1.0 / 60.0);
    let mut next_ui_frame = Instant::now();
    let mut ui_frames: u32 = 0;
    let (mut events_time, mut run_time, mut paint_time) =
        (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    while app.running() {
        let t = Instant::now();
        for event in event_pump.poll_iter() {
            app.on_event(&event);
            let _ = window.on_event(&event);
        }
        events_time += t.elapsed();

        let t = Instant::now();
        window.run_ui(|ui| app.frame(ui));
        run_time += t.elapsed();

        if let Some(fullscreen) = app.take_fullscreen_request() {
            let _ = window.window_mut().set_fullscreen(fullscreen);
        }
        if let Some(title) = app.take_title_request() {
            let _ = window.window_mut().set_title(&title);
        }
        let t = Instant::now();
        window.paint([0.06, 0.06, 0.08, 1.0]);
        paint_time += t.elapsed();

        ui_frames = ui_frames.saturating_add(1);
        if let Some(limit) = smoke {
            if ui_frames >= limit {
                break;
            }
            continue;
        }

        // Vsync usually blocks in `paint`; this keeps the UI at 60 Hz on
        // setups where it doesn't and keeps input latency bounded.
        next_ui_frame += frame_duration;
        let now = Instant::now();
        if next_ui_frame > now {
            std::thread::sleep(next_ui_frame - now);
        } else if now.duration_since(next_ui_frame) > frame_duration {
            next_ui_frame = now;
        }
    }

    if smoke.is_some() {
        let texture_ready = app.texture_ready();
        let save_size = app.smoke_save_load(5)?;
        println!(
            "smoke: ui_frames={ui_frames} emulated_frames={} rom_loaded={} texture={} audio_samples={} renderer={:?} save_slot_bytes={save_size} events_ms={:.0} run_ms={:.0} paint_ms={:.0}",
            app.emulated_frames(),
            app.has_rom(),
            texture_ready,
            app.audio_samples(),
            window.renderer(),
            events_time.as_secs_f64() * 1000.0,
            run_time.as_secs_f64() * 1000.0,
            paint_time.as_secs_f64() * 1000.0,
        );
        let expected = u64::from(smoke.unwrap_or(0));
        if !app.has_rom() || app.emulated_frames() != expected {
            return Err(format!(
                "smoke test expected {expected} emulated frames, got {}",
                app.emulated_frames()
            )
            .into());
        }
    }

    app.shutdown();
    window.destroy();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn parses_rom_and_smoke_frames() {
        let parsed = parse_args(strings(&["--smoke-frames", "120", "game.nes"])).unwrap();
        assert_eq!(parsed.rom, Some(PathBuf::from("game.nes")));
        assert_eq!(parsed.smoke_frames, Some(120));
        assert!(!parsed.help);
    }

    #[test]
    fn rejects_unknown_options_and_extra_roms() {
        assert!(parse_args(strings(&["--bogus"])).is_err());
        assert!(parse_args(strings(&["--smoke-frames"])).is_err());
        assert!(parse_args(strings(&["--smoke-frames", "x"])).is_err());
        assert!(parse_args(strings(&["--smoke-frames", "0"])).is_err());
        assert!(parse_args(strings(&["a.nes", "b.nes"])).is_err());
    }

    #[test]
    fn help_and_version_flags() {
        assert!(parse_args(strings(&["--help"])).unwrap().help);
        assert!(parse_args(strings(&["-V"])).unwrap().version);
        assert!(parse_args(strings(&[])).unwrap().rom.is_none());
    }
}
