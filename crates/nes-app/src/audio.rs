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
const MAX_QUEUED_SECONDS: f32 = 0.35;

pub struct AudioOutput {
    stream: AudioStreamOwner,
    /// Actual rate the stream was configured with.
    pub sample_rate: u32,
    silent: bool,
    total_samples: u64,
}

impl AudioOutput {
    /// Open the default playback device. Returns `None` when no audio device
    /// exists (common on headless systems); the emulator keeps running.
    pub fn open(subsystem: &sdl3::AudioSubsystem, sample_rate: u32) -> Option<Self> {
        let spec = AudioSpec {
            freq: Some(sample_rate as i32),
            channels: Some(2),
            format: Some(AudioFormat::f32_sys()),
        };
        let device = subsystem.open_playback_device(&spec).ok()?;
        let actual_rate = device
            .format()
            .ok()
            .and_then(|(spec, _)| spec.freq)
            .unwrap_or(sample_rate as i32) as u32;
        let stream = device.open_device_stream(None).ok()?;
        // Streams opened from a device with no explicit spec use the device's
        // format; the device was opened with f32 stereo at `sample_rate`.
        stream.resume().ok()?;
        Some(Self {
            stream,
            sample_rate: actual_rate.max(1),
            silent: false,
            total_samples: 0,
        })
    }

    /// Push mono samples; they are duplicated to stereo for the device.
    pub fn push(&mut self, samples: &[f32], volume: f32) {
        if samples.is_empty() {
            return;
        }
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if volume == 0.0 {
            self.silent = true;
            // Push silence so any queued sound finishes rather than loops.
            self.push_stereo(samples.iter().map(|_| 0.0f32));
            return;
        }
        self.silent = false;
        self.push_stereo(samples.iter().map(|&sample| sample * volume));
    }

    fn push_stereo(&mut self, mono: impl Iterator<Item = f32>) {
        let interleaved = interleave_mono(mono);
        let frames = (interleaved.len() / 2) as u64;
        self.total_samples += frames;
        // Stereo f32: 8 bytes per sample frame.
        let queued = (self.stream.queued_bytes().unwrap_or(0).max(0) as u64) / 8;
        if queue_overflowed(queued, frames, self.sample_rate) {
            // Host fell behind: drop old data instead of accumulating latency.
            let _ = self.stream.clear();
        }
        let _ = self.stream.put_data_f32(&interleaved);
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

/// Duplicate mono samples to stereo, clamping to [-1, 1] and mapping
/// non-finite samples to silence.
fn interleave_mono(mono: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut interleaved = Vec::new();
    for sample in mono {
        let sample = if sample.is_finite() {
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        interleaved.push(sample);
        interleaved.push(sample);
    }
    interleaved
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
            .field("silent", &self.silent)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleave_duplicates_and_clamps() {
        let out = interleave_mono([0.5f32, -2.0, f32::NAN, 0.25].into_iter());
        assert_eq!(out.len(), 8);
        assert_eq!(&out[0..2], &[0.5, 0.5]);
        assert_eq!(&out[2..4], &[-1.0, -1.0]);
        assert_eq!(&out[4..6], &[0.0, 0.0]);
        assert_eq!(&out[6..8], &[0.25, 0.25]);
    }

    #[test]
    fn queue_overflow_cap_is_about_350ms() {
        // 0.35 s at 48 kHz is ~16,800 frames (f32 0.35 is slightly below).
        assert!(!queue_overflowed(0, 16_700, 48_000));
        assert!(queue_overflowed(0, 16_900, 48_000));
        assert!(queue_overflowed(16_000, 1_000, 48_000));
        assert!(!queue_overflowed(0, 15_300, 44_100));
        assert!(queue_overflowed(0, 15_600, 44_100));
    }
}
