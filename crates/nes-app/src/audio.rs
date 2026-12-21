//! SDL3 audio output stream.
//!
//! Samples are produced by the core (mono `f32`, `sample_rate` Hz) and pushed
//! into an SDL3 audio stream. SDL performs sample conversion and buffering; we
//! only convert to stereo because most playback devices are stereo and SDL3's
//! stream API can bind a mono stream to a stereo device, but duplicating the
//! sample keeps compatibility simple.

use sdl3::audio::{AudioFormat, AudioSpec, AudioStreamOwner};

/// Maximum queued audio (in seconds) before old playback catches up; beyond
/// this the queue is cleared to bound latency.
#[cfg(not(target_os = "android"))]
const MAX_QUEUED_SECONDS: f32 = 0.35;
/// Android: keep the queue shorter for low-latency AAudio output.
#[cfg(target_os = "android")]
const MAX_QUEUED_SECONDS: f32 = 0.18;

pub struct AudioOutput {
    stream: AudioStreamOwner,
    /// App-side sample rate of the stream (matches the core's output rate).
    pub sample_rate: u32,
    total_samples: u64,
    /// Reused stereo interleave buffer (avoids one heap allocation per frame).
    interleaved: Vec<f32>,
}

impl AudioOutput {
    /// Open the default playback device. Returns `None` when SDL cannot open a
    /// playback device (e.g. no audio driver at all); the emulator keeps
    /// running. SDL's dummy audio driver usually succeeds, so a `Some` result
    /// does not imply audible output.
    pub fn open(subsystem: &sdl3::AudioSubsystem, sample_rate: u32) -> Option<Self> {
        let spec = AudioSpec {
            freq: Some(sample_rate as i32),
            channels: Some(2),
            format: Some(AudioFormat::f32_sys()),
        };
        // SDL_OpenAudioDeviceStream opens the default playback device and
        // creates a stream that owns it (closing the stream closes the device).
        // Pass the spec explicitly: the stream's app-side (input) format is
        // then f32 stereo at `sample_rate`, and SDL converts to the device's
        // hardware format internally. `queued_bytes()` is in this input format.
        let device = subsystem.default_playback_device();
        let stream = device.open_device_stream(Some(&spec)).ok()?;
        stream.resume().ok()?;
        Some(Self {
            stream,
            sample_rate: sample_rate.max(1),
            total_samples: 0,
            interleaved: Vec::new(),
        })
    }

    /// Push mono samples; they are duplicated to stereo for the device.
    pub fn push(&mut self, samples: &[f32], volume: f32) {
        if samples.is_empty() {
            return;
        }
        let volume = sanitize_volume(volume);
        fill_stereo(samples, volume, &mut self.interleaved);
        let frames = (self.interleaved.len() / 2) as u64;
        self.total_samples += frames;
        // Stereo f32: 8 bytes per sample frame.
        let queued = (self.stream.queued_bytes().unwrap_or(0).max(0) as u64) / 8;
        if queue_overflowed(queued, frames, self.sample_rate) {
            // Host fell behind: drop old data instead of accumulating latency.
            let _ = self.stream.clear();
        }
        let _ = self.stream.put_data_f32(&self.interleaved);
    }

    /// Drop any queued audio (used when switching ROMs or loading a state).
    pub fn clear(&mut self) {
        let _ = self.stream.clear();
    }

    /// Total mono samples pushed to the device since startup.
    pub fn total_samples(&self) -> u64 {
        self.total_samples
    }

    /// Called once per frontend frame: pull all samples the core produced.
    pub fn drain_from(
        &mut self,
        emulator: &mut nes_core::Emulator,
        scratch: &mut Vec<f32>,
        volume: f32,
    ) {
        scratch.clear();
        emulator.drain_audio(scratch);
        self.push(scratch, volume);
    }
}

/// Clamp a user-supplied volume to [0, 1]; non-finite values mute.
fn sanitize_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Duplicate mono samples to stereo into `out`, applying `volume`, clamping
/// to [-1, 1] and mapping non-finite samples to silence. `out` is cleared and
/// reused across calls.
fn fill_stereo(samples: &[f32], volume: f32, out: &mut Vec<f32>) {
    out.clear();
    out.reserve(samples.len() * 2);
    for &sample in samples {
        let sample = if sample.is_finite() {
            (sample * volume).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        out.push(sample);
        out.push(sample);
    }
}

/// Whether adding `new_frames` to `queued_frames` would exceed the latency cap.
fn queue_overflowed(queued_frames: u64, new_frames: u64, sample_rate: u32) -> bool {
    let limit = (f64::from(sample_rate) * f64::from(MAX_QUEUED_SECONDS)) as u64;
    queued_frames + new_frames > limit
}

impl std::fmt::Debug for AudioOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioOutput")
            .field("sample_rate", &self.sample_rate)
            .field("total_samples", &self.total_samples)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleave_duplicates_and_clamps() {
        let mut out = Vec::new();
        fill_stereo(&[0.5f32, -2.0, f32::NAN, 0.25], 1.0, &mut out);
        assert_eq!(out.len(), 8);
        assert_eq!(&out[0..2], &[0.5, 0.5]);
        assert_eq!(&out[2..4], &[-1.0, -1.0]);
        assert_eq!(&out[4..6], &[0.0, 0.0]);
        assert_eq!(&out[6..8], &[0.25, 0.25]);
    }

    #[test]
    fn fill_stereo_applies_volume_and_reuses_buffer() {
        let mut out = Vec::new();
        fill_stereo(&[0.5, -0.5], 0.5, &mut out);
        assert_eq!(out, vec![0.25, 0.25, -0.25, -0.25]);
        let capacity = out.capacity();
        fill_stereo(&[0.25], 1.0, &mut out);
        assert_eq!(out, vec![0.25, 0.25]);
        assert_eq!(
            out.capacity(),
            capacity,
            "buffer reused without reallocating"
        );
    }

    #[test]
    fn volume_is_clamped_and_non_finite_mutes() {
        assert_eq!(sanitize_volume(0.5), 0.5);
        assert_eq!(sanitize_volume(-1.0), 0.0);
        assert_eq!(sanitize_volume(2.0), 1.0);
        assert_eq!(sanitize_volume(f32::NAN), 0.0);
        assert_eq!(sanitize_volume(f32::INFINITY), 0.0);
    }

    #[test]
    fn queue_overflow_cap_matches_configured_seconds() {
        let limit_48k = (48_000.0 * MAX_QUEUED_SECONDS) as u64;
        assert!(!queue_overflowed(0, limit_48k - 100, 48_000));
        assert!(queue_overflowed(0, limit_48k + 100, 48_000));
        assert!(queue_overflowed(limit_48k, 1, 48_000));

        let limit_44k = (44_100.0 * MAX_QUEUED_SECONDS) as u64;
        assert!(!queue_overflowed(0, limit_44k - 100, 44_100));
        assert!(queue_overflowed(0, limit_44k + 100, 44_100));
    }
}
