//! APU: Ricoh 2A03 audio processing unit.
//!
//! C3 implements the two pulse channels, triangle, noise, DMC, length/envelope/
//! sweep units, the frame counter and frame/DMC IRQs, the nonlinear mixer and
//! sample generation at the configured output rate.

#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::region::Region;

/// Maximum supported output sample rate (used to bound host/config input).
pub const MAX_SAMPLE_RATE: u32 = 768_000;

/// Nonlinear pulse mixer: `95.88 / (8128 / (pulse1 + pulse2) + 100)` for
/// pulse sums 0..=30.
const PULSE_MIX: [f32; 31] = [
    0.0,
    0.011652893,
    0.023025937,
    0.034129094,
    0.044971857,
    0.055563282,
    0.06591201,
    0.07602628,
    0.08591398,
    0.095582634,
    0.10503944,
    0.11429129,
    0.12334477,
    0.13220619,
    0.14088161,
    0.14937682,
    0.15769737,
    0.1658486,
    0.17383562,
    0.18166335,
    0.1893365,
    0.1968596,
    0.20423703,
    0.21147296,
    0.21857144,
    0.22553632,
    0.23237136,
    0.23908016,
    0.24566618,
    0.25213276,
    0.2584831,
];

/// TND mixer table: index = triangle | noise << 4 | dmc << 8.
///
/// `159.79 / (1 / (triangle/8227 + noise/12241 + dmc/22638) + 100)`, built
/// once and shared by all APU instances (32 KiB, far cheaper per sample than
/// four floating-point divisions).
fn tnd_mix_table() -> &'static [f32; 16 * 16 * 128] {
    static TABLE: OnceLock<Box<[f32; 16 * 16 * 128]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Box::new([0.0f32; 16 * 16 * 128]);
        for dmc in 0..128u8 {
            for noise in 0..16u8 {
                for triangle in 0..16u8 {
                    let sum = f64::from(triangle) / 8227.0
                        + f64::from(noise) / 12241.0
                        + f64::from(dmc) / 22638.0;
                    let out = if sum == 0.0 {
                        0.0
                    } else {
                        159.79 / (1.0 / sum + 100.0)
                    };
                    table[usize::from(triangle)
                        | (usize::from(noise) << 4)
                        | (usize::from(dmc) << 8)] = out as f32;
                }
            }
        }
        table
    })
}

/// Cached pointer to the shared TND table (skipped by serde; the table is
/// rebuilt once per process by `tnd_mix_table`).
#[derive(Clone)]
struct TndTable(&'static [f32; 16 * 16 * 128]);

impl TndTable {
    fn get() -> Self {
        Self(tnd_mix_table())
    }
}

impl Default for TndTable {
    fn default() -> Self {
        Self::get()
    }
}

impl fmt::Debug for TndTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TndTable")
    }
}

const LENGTH_TABLE: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22,
    192, 24, 72, 26, 16, 28, 32, 30,
];
const NOISE_PERIODS: [u16; 16] = [
    4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068,
];
const DMC_RATES: [u16; 16] = [
    428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54,
];
const TRIANGLE_SEQUENCE: [u8; 32] = [
    15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
    13, 14, 15,
];
const PULSE_DUTY: [[u8; 8]; 4] = [
    [0, 1, 0, 0, 0, 0, 0, 0],
    [0, 1, 1, 0, 0, 0, 0, 0],
    [0, 1, 1, 1, 1, 0, 0, 0],
    [1, 0, 0, 1, 1, 1, 1, 1],
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Envelope {
    start: bool,
    divider: u8,
    decay: u8,
}

impl Envelope {
    fn new() -> Self {
        Self {
            start: false,
            divider: 0,
            decay: 0,
        }
    }

    fn clock(&mut self, period: u8, loop_flag: bool) {
        if self.start {
            self.start = false;
            self.decay = 15;
            self.divider = period;
        } else if self.divider == 0 {
            if self.decay > 0 {
                self.decay -= 1;
            } else if loop_flag {
                self.decay = 15;
            }
            self.divider = period;
        } else {
            self.divider -= 1;
        }
    }

    #[inline]
    fn output(&self, constant: bool, volume: u8) -> u8 {
        if constant { volume } else { self.decay }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pulse {
    enabled: bool,
    is_first: bool,
    control: u8,
    sweep: u8,
    timer_period: u16,
    timer: u16,
    duty_step: u8,
    length: u8,
    envelope: Envelope,
    sweep_divider: u8,
    sweep_reload: bool,
}

impl Pulse {
    fn new(is_first: bool) -> Self {
        Self {
            enabled: false,
            is_first,
            control: 0,
            sweep: 0,
            timer_period: 0,
            timer: 0,
            duty_step: 0,
            length: 0,
            envelope: Envelope::new(),
            sweep_divider: 0,
            sweep_reload: false,
        }
    }

    fn write_control(&mut self, value: u8) {
        self.control = value;
    }

    fn write_sweep(&mut self, value: u8) {
        self.sweep = value;
        self.sweep_reload = true;
    }

    fn write_timer_low(&mut self, value: u8) {
        self.timer_period = (self.timer_period & 0x0700) | u16::from(value);
    }

    fn write_timer_high(&mut self, value: u8) {
        self.timer_period = (self.timer_period & 0x00FF) | (u16::from(value & 0x07) << 8);
        self.envelope.start = true;
        self.duty_step = 0;
        // A trigger reloads the length counter whenever the channel is
        // enabled, even if the previous note is still sounding.
        if self.enabled {
            self.length = LENGTH_TABLE[usize::from((value >> 3) & 0x1F)];
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.length = 0;
        }
    }

    #[inline]
    fn clock_timer(&mut self) {
        if self.timer > 0 {
            self.timer -= 1;
        } else {
            self.timer = self.timer_period;
            self.duty_step = (self.duty_step + 1) & 0x07;
        }
    }

    #[inline]
    fn clock_quarter(&mut self) {
        self.envelope
            .clock(self.control & 0x0F, self.control & 0x20 != 0);
    }

    #[inline]
    fn clock_half(&mut self) {
        if self.control & 0x20 == 0 && self.length > 0 {
            self.length -= 1;
        }
        if self.sweep_divider == 0 && self.sweep & 0x80 != 0 && self.sweep & 0x07 != 0 {
            let shift = self.sweep & 0x07;
            let change = self.timer_period >> shift;
            let new_period = if self.sweep & 0x08 != 0 {
                self.timer_period
                    .wrapping_sub(change)
                    .wrapping_sub(u16::from(self.is_first))
            } else {
                self.timer_period.wrapping_add(change)
            };
            if self.timer_period >= 8 && new_period <= 0x07FF {
                self.timer_period = new_period;
            }
        }
        if self.sweep_divider == 0 || self.sweep_reload {
            self.sweep_divider = (self.sweep >> 4) & 0x07;
            self.sweep_reload = false;
        } else {
            self.sweep_divider -= 1;
        }
    }

    fn sweep_muted(&self) -> bool {
        if self.timer_period < 8 {
            return true;
        }
        let shift = self.sweep & 0x07;
        let period = i32::from(self.timer_period);
        let change = period >> shift;
        let target = if self.sweep & 0x08 != 0 {
            period - change - i32::from(self.is_first)
        } else {
            period + change
        };
        target > 0x07FF
    }

    #[inline]
    fn output(&self) -> u8 {
        if !self.enabled || self.length == 0 || self.sweep_muted() {
            return 0;
        }
        let duty = PULSE_DUTY[usize::from((self.control >> 6) & 0x03)][usize::from(self.duty_step)];
        if duty == 0 {
            0
        } else {
            self.envelope
                .output(self.control & 0x10 != 0, self.control & 0x0F)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Triangle {
    enabled: bool,
    control: u8,
    timer_period: u16,
    timer: u16,
    step: u8,
    length: u8,
    linear_counter: u8,
    linear_reload: bool,
    output_level: u8,
}

impl Triangle {
    fn new() -> Self {
        Self {
            enabled: false,
            control: 0,
            timer_period: 0,
            timer: 0,
            step: 0,
            length: 0,
            linear_counter: 0,
            linear_reload: false,
            output_level: 0,
        }
    }

    fn write_linear_control(&mut self, value: u8) {
        self.control = value;
    }

    fn write_timer_low(&mut self, value: u8) {
        self.timer_period = (self.timer_period & 0x0700) | u16::from(value);
    }

    fn write_timer_high(&mut self, value: u8) {
        self.timer_period = (self.timer_period & 0x00FF) | (u16::from(value & 0x07) << 8);
        self.linear_reload = true;
        // A trigger reloads the length counter whenever the channel is
        // enabled, even if the previous note is still sounding.
        if self.enabled {
            self.length = LENGTH_TABLE[usize::from((value >> 3) & 0x1F)];
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.length = 0;
        }
    }

    #[inline]
    fn clock_timer(&mut self) {
        if self.timer > 0 {
            self.timer -= 1;
        } else {
            self.timer = self.timer_period;
            if self.enabled && self.length > 0 && self.linear_counter > 0 {
                self.step = (self.step + 1) & 0x1F;
                self.output_level = TRIANGLE_SEQUENCE[usize::from(self.step)];
            }
        }
    }

    #[inline]
    fn clock_quarter(&mut self) {
        if self.linear_reload {
            self.linear_counter = self.control & 0x7F;
        } else if self.linear_counter > 0 {
            self.linear_counter -= 1;
        }
        if self.control & 0x80 == 0 {
            self.linear_reload = false;
        }
    }

    #[inline]
    fn clock_half(&mut self) {
        if self.control & 0x80 == 0 && self.length > 0 {
            self.length -= 1;
        }
    }

    #[inline]
    fn output(&self) -> u8 {
        self.output_level
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Noise {
    enabled: bool,
    control: u8,
    mode: bool,
    timer_period: u16,
    timer: u16,
    lfsr: u16,
    length: u8,
    envelope: Envelope,
}

impl Noise {
    fn new() -> Self {
        Self {
            enabled: false,
            control: 0,
            mode: false,
            timer_period: NOISE_PERIODS[0],
            timer: 0,
            lfsr: 1,
            length: 0,
            envelope: Envelope::new(),
        }
    }

    fn write_control(&mut self, value: u8) {
        self.control = value;
    }

    fn write_period(&mut self, value: u8) {
        self.mode = value & 0x80 != 0;
        self.timer_period = NOISE_PERIODS[usize::from(value & 0x0F)];
    }

    fn write_length(&mut self, value: u8) {
        self.envelope.start = true;
        // A trigger reloads the length counter whenever the channel is
        // enabled, even if the previous note is still sounding.
        if self.enabled {
            self.length = LENGTH_TABLE[usize::from((value >> 3) & 0x1F)];
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.length = 0;
        }
    }

    #[inline]
    fn clock_timer(&mut self) {
        if self.timer > 0 {
            self.timer -= 1;
        } else {
            // Noise table entries are already full CPU-cycle periods.
            self.timer = self.timer_period.saturating_sub(1);
            let tap = if self.mode {
                (self.lfsr & 1) ^ ((self.lfsr >> 6) & 1)
            } else {
                (self.lfsr & 1) ^ ((self.lfsr >> 1) & 1)
            };
            self.lfsr = (self.lfsr >> 1) | (tap << 14);
        }
    }

    #[inline]
    fn clock_quarter(&mut self) {
        self.envelope
            .clock(self.control & 0x0F, self.control & 0x20 != 0);
    }

    #[inline]
    fn clock_half(&mut self) {
        if self.control & 0x20 == 0 && self.length > 0 {
            self.length -= 1;
        }
    }

    #[inline]
    fn output(&self) -> u8 {
        if !self.enabled || self.length == 0 || self.lfsr & 1 != 0 {
            0
        } else {
            self.envelope
                .output(self.control & 0x10 != 0, self.control & 0x0F)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Dmc {
    enabled: bool,
    irq_enable: bool,
    loop_flag: bool,
    timer_period: u16,
    timer: u16,
    output_level: u8,
    sample_address: u16,
    sample_length: u16,
    current_address: u16,
    bytes_remaining: u16,
    sample_buffer: Option<u8>,
    shift_register: u8,
    bits_remaining: u8,
    dma_request: Option<u16>,
    dma_in_flight: bool,
    irq_flag: bool,
}

impl Dmc {
    fn new() -> Self {
        Self {
            enabled: false,
            irq_enable: false,
            loop_flag: false,
            timer_period: DMC_RATES[0],
            timer: 0,
            output_level: 0,
            sample_address: 0xC000,
            sample_length: 1,
            current_address: 0xC000,
            bytes_remaining: 0,
            sample_buffer: None,
            shift_register: 0,
            bits_remaining: 0,
            dma_request: None,
            dma_in_flight: false,
            irq_flag: false,
        }
    }

    fn restart(&mut self) {
        self.current_address = self.sample_address;
        self.bytes_remaining = self.sample_length;
        self.sample_buffer = None;
    }

    fn write_rate(&mut self, value: u8) {
        self.irq_enable = value & 0x80 != 0;
        if !self.irq_enable {
            self.irq_flag = false;
        }
        self.loop_flag = value & 0x40 != 0;
        self.timer_period = DMC_RATES[usize::from(value & 0x0F)];
    }

    fn write_address(&mut self, value: u8) {
        self.sample_address = 0xC000 | (u16::from(value) << 6);
    }

    fn write_length(&mut self, value: u8) {
        self.sample_length = (u16::from(value) << 4) + 1;
    }

    fn write_direct_load(&mut self, value: u8) {
        self.output_level = value & 0x7F;
    }

    fn set_enabled(&mut self, enabled: bool) {
        if enabled {
            if self.bytes_remaining == 0 {
                self.restart();
            }
        } else {
            self.bytes_remaining = 0;
        }
        self.enabled = enabled;
    }

    #[inline]
    fn clock_timer(&mut self) {
        if self.timer > 0 {
            self.timer -= 1;
        } else {
            self.timer = self.timer_period.saturating_sub(1);
            self.clock_output();
        }
    }

    fn clock_output(&mut self) {
        if self.bits_remaining == 0 {
            if let Some(byte) = self.sample_buffer.take() {
                self.shift_register = byte;
                self.bits_remaining = 8;
            } else {
                return;
            }
        }
        let bit = self.shift_register & 1;
        self.shift_register >>= 1;
        self.bits_remaining -= 1;
        // The DMC output unit is a 7-bit delta counter; each sample bit moves
        // the level by two, but a step that would leave 0..=127 is ignored.
        if bit != 0 {
            if self.output_level <= 125 {
                self.output_level += 2;
            }
        } else if self.output_level >= 2 {
            self.output_level -= 2;
        }
    }

    #[inline]
    fn request_dma(&mut self) {
        if self.enabled
            && self.bytes_remaining > 0
            && self.sample_buffer.is_none()
            && !self.dma_in_flight
        {
            self.dma_in_flight = true;
            self.dma_request = Some(self.current_address);
        }
    }

    fn take_dma_request(&mut self) -> Option<u16> {
        self.dma_request.take()
    }

    fn dma_write(&mut self, value: u8) {
        self.sample_buffer = Some(value);
        self.dma_in_flight = false;
        // The 2A03 wraps the DMC address from $FFFF back to $8000, not $0000.
        self.current_address = if self.current_address == 0xFFFF {
            0x8000
        } else {
            self.current_address.wrapping_add(1)
        };
        if self.bytes_remaining > 0 {
            self.bytes_remaining -= 1;
        }
        if self.bytes_remaining == 0 {
            if self.loop_flag {
                self.current_address = self.sample_address;
                self.bytes_remaining = self.sample_length;
            } else if self.irq_enable {
                self.irq_flag = true;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FrameCounter {
    mode5: bool,
    inhibit: bool,
    cycles: u32,
    irq: bool,
}

impl FrameCounter {
    fn new() -> Self {
        Self {
            mode5: false,
            inhibit: false,
            cycles: 0,
            irq: false,
        }
    }

    /// Write to $4017. Returns (quarter_clock, half_clock) generated immediately.
    fn write(&mut self, value: u8) -> (bool, bool) {
        self.mode5 = value & 0x80 != 0;
        self.inhibit = value & 0x40 != 0;
        self.cycles = 0;
        if self.inhibit {
            self.irq = false;
        }
        if self.mode5 {
            (true, true)
        } else {
            (false, false)
        }
    }

    fn tick(&mut self) -> (bool, bool) {
        self.cycles += 1;
        if self.mode5 {
            match self.cycles {
                7457 => (true, false),
                14913 => (true, true),
                22371 => (true, false),
                37281 => (true, true),
                37282 => {
                    self.cycles = 0;
                    (false, false)
                }
                _ => (false, false),
            }
        } else {
            match self.cycles {
                7457 => (true, false),
                14913 => (true, true),
                22371 => (true, false),
                29828 => {
                    if !self.inhibit {
                        self.irq = true;
                    }
                    (false, false)
                }
                29829 => (true, true),
                29830 => {
                    self.cycles = 0;
                    (false, false)
                }
                _ => (false, false),
            }
        }
    }
}

/// Ricoh 2A03 audio processing unit.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "ApuState")]
pub struct Apu {
    cpu_clock_hz: u32,
    sample_rate: u32,
    sample_accumulator: u64,
    half_cycle_parity: bool,
    pulse1: Pulse,
    pulse2: Pulse,
    triangle: Triangle,
    noise: Noise,
    dmc: Dmc,
    frame_counter: FrameCounter,
    buffer: Vec<f32>,
    hp_prev_input: f32,
    hp_prev_output: f32,
    lp_output: f32,
    #[serde(skip)]
    hp_alpha: f32,
    #[serde(skip)]
    lp_beta: f32,
    #[serde(skip)]
    max_buffer_samples: usize,
    /// Boxcar average of the pre-filter mix over the current output sample
    /// period. Serialized (APU chunk version 2) so save -> load -> continue
    /// produces the same samples as uninterrupted execution.
    boxcar_sum: f32,
    boxcar_count: u32,
    #[serde(skip)]
    tnd_table: TndTable,
}

/// Serialized field set of [`Apu`] (without the derived fields).
///
/// Deserialization goes through this shadow type so the precomputed filter
/// coefficients and buffer cap are rebuilt for any `Apu` loaded directly,
/// not only through `Emulator::load_state`.
#[derive(Debug, Deserialize)]
struct ApuState {
    cpu_clock_hz: u32,
    sample_rate: u32,
    sample_accumulator: u64,
    half_cycle_parity: bool,
    pulse1: Pulse,
    pulse2: Pulse,
    triangle: Triangle,
    noise: Noise,
    dmc: Dmc,
    frame_counter: FrameCounter,
    buffer: Vec<f32>,
    hp_prev_input: f32,
    hp_prev_output: f32,
    lp_output: f32,
    boxcar_sum: f32,
    boxcar_count: u32,
}

/// APU chunk version 1 (0.3.0 and earlier): no pending boxcar state.
#[derive(Debug, Serialize, Deserialize)]
struct ApuStateV1 {
    cpu_clock_hz: u32,
    sample_rate: u32,
    sample_accumulator: u64,
    half_cycle_parity: bool,
    pulse1: Pulse,
    pulse2: Pulse,
    triangle: Triangle,
    noise: Noise,
    dmc: Dmc,
    frame_counter: FrameCounter,
    buffer: Vec<f32>,
    hp_prev_input: f32,
    hp_prev_output: f32,
    lp_output: f32,
}

/// APU save-state chunk version: 2 adds the pending boxcar state.
pub(crate) const STATE_VERSION: u8 = 2;

/// Decode an APU chunk, accepting version 1 (no boxcar fields) for backward
/// compatibility with states written before 0.4.0.
pub(crate) fn decode_state(version: u8, bytes: &[u8]) -> Result<Apu, crate::error::StateError> {
    match version {
        1 => postcard::from_bytes::<ApuStateV1>(bytes)
            .map(Apu::from)
            .map_err(|_| crate::error::StateError::Corrupt),
        2 => postcard::from_bytes::<ApuState>(bytes)
            .map(Apu::from)
            .map_err(|_| crate::error::StateError::Corrupt),
        other => Err(crate::error::StateError::UnsupportedVersion(u32::from(
            other,
        ))),
    }
}

impl From<ApuState> for Apu {
    fn from(state: ApuState) -> Self {
        let mut apu = Self {
            cpu_clock_hz: state.cpu_clock_hz,
            sample_rate: state.sample_rate.clamp(1, MAX_SAMPLE_RATE),
            sample_accumulator: state.sample_accumulator,
            half_cycle_parity: state.half_cycle_parity,
            pulse1: state.pulse1,
            pulse2: state.pulse2,
            triangle: state.triangle,
            noise: state.noise,
            dmc: state.dmc,
            frame_counter: state.frame_counter,
            buffer: state.buffer,
            hp_prev_input: state.hp_prev_input,
            hp_prev_output: state.hp_prev_output,
            lp_output: state.lp_output,
            hp_alpha: 0.0,
            lp_beta: 0.0,
            max_buffer_samples: 0,
            boxcar_sum: state.boxcar_sum,
            boxcar_count: state.boxcar_count,
            tnd_table: TndTable::get(),
        };
        apu.refresh_derived();
        apu
    }
}

impl From<ApuStateV1> for Apu {
    fn from(state: ApuStateV1) -> Self {
        let mut apu = Self {
            cpu_clock_hz: state.cpu_clock_hz,
            sample_rate: state.sample_rate.clamp(1, MAX_SAMPLE_RATE),
            sample_accumulator: state.sample_accumulator,
            half_cycle_parity: state.half_cycle_parity,
            pulse1: state.pulse1,
            pulse2: state.pulse2,
            triangle: state.triangle,
            noise: state.noise,
            dmc: state.dmc,
            frame_counter: state.frame_counter,
            buffer: state.buffer,
            hp_prev_input: state.hp_prev_input,
            hp_prev_output: state.hp_prev_output,
            lp_output: state.lp_output,
            hp_alpha: 0.0,
            lp_beta: 0.0,
            max_buffer_samples: 0,
            boxcar_sum: 0.0,
            boxcar_count: 0,
            tnd_table: TndTable::get(),
        };
        apu.refresh_derived();
        apu
    }
}

impl Apu {
    /// Create an APU with the given CPU clock and output sample rate.
    pub fn new(cpu_clock_hz: u32, sample_rate: u32) -> Self {
        let mut apu = Self {
            cpu_clock_hz: cpu_clock_hz.max(1),
            sample_rate: sample_rate.clamp(1, MAX_SAMPLE_RATE),
            sample_accumulator: 0,
            half_cycle_parity: false,
            pulse1: Pulse::new(true),
            pulse2: Pulse::new(false),
            triangle: Triangle::new(),
            noise: Noise::new(),
            dmc: Dmc::new(),
            frame_counter: FrameCounter::new(),
            buffer: Vec::new(),
            hp_prev_input: 0.0,
            hp_prev_output: 0.0,
            lp_output: 0.0,
            hp_alpha: 0.0,
            lp_beta: 0.0,
            max_buffer_samples: 0,
            boxcar_sum: 0.0,
            boxcar_count: 0,
            tnd_table: TndTable::get(),
        };
        apu.refresh_derived();
        apu
    }

    /// Reconfigure the CPU clock / sample rate and reset the APU.
    pub fn configure(&mut self, cpu_clock_hz: u32, sample_rate: u32) {
        *self = Self::new(cpu_clock_hz, sample_rate);
    }

    /// Reset APU state while keeping the configured clocks.
    pub fn reset(&mut self) {
        let cpu_clock_hz = self.cpu_clock_hz;
        let sample_rate = self.sample_rate;
        *self = Self::new(cpu_clock_hz, sample_rate);
    }

    /// Change the output sample rate while keeping the current APU state.
    ///
    /// Buffered samples are discarded (they are at the old rate); the sample
    /// phase restarts at zero and the filter coefficients are recomputed.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sample_rate = sample_rate.clamp(1, MAX_SAMPLE_RATE);
        if self.sample_rate == sample_rate {
            return;
        }
        self.sample_rate = sample_rate;
        self.sample_accumulator = 0;
        self.boxcar_sum = 0.0;
        self.boxcar_count = 0;
        self.buffer.clear();
        self.refresh_derived();
    }

    /// Write an APU/IO register ($4000-$4013, $4015, $4017).
    pub fn write_register(&mut self, addr: u16, value: u8) {
        match addr {
            0x4000 => self.pulse1.write_control(value),
            0x4001 => self.pulse1.write_sweep(value),
            0x4002 => self.pulse1.write_timer_low(value),
            0x4003 => self.pulse1.write_timer_high(value),
            0x4004 => self.pulse2.write_control(value),
            0x4005 => self.pulse2.write_sweep(value),
            0x4006 => self.pulse2.write_timer_low(value),
            0x4007 => self.pulse2.write_timer_high(value),
            0x4008 => self.triangle.write_linear_control(value),
            0x400A => self.triangle.write_timer_low(value),
            0x400B => self.triangle.write_timer_high(value),
            0x400C => self.noise.write_control(value),
            0x400E => self.noise.write_period(value),
            0x400F => self.noise.write_length(value),
            0x4010 => self.dmc.write_rate(value),
            0x4011 => self.dmc.write_direct_load(value),
            0x4012 => self.dmc.write_address(value),
            0x4013 => self.dmc.write_length(value),
            0x4015 => self.write_status(value),
            0x4017 => {
                let (quarter, half) = self.frame_counter.write(value);
                self.apply_frame_events(quarter, half);
            }
            _ => {}
        }
    }

    /// Read $4015 (channel status and IRQ flags). Clears the frame IRQ flag.
    pub fn read_status(&mut self) -> u8 {
        let mut status = 0u8;
        if self.pulse1.length > 0 {
            status |= 0x01;
        }
        if self.pulse2.length > 0 {
            status |= 0x02;
        }
        if self.triangle.length > 0 {
            status |= 0x04;
        }
        if self.noise.length > 0 {
            status |= 0x08;
        }
        if self.dmc.bytes_remaining > 0 {
            status |= 0x10;
        }
        if self.frame_counter.irq {
            status |= 0x40;
        }
        if self.dmc.irq_flag {
            status |= 0x80;
        }
        self.frame_counter.irq = false;
        status
    }

    /// Combined frame/DMC IRQ line.
    pub fn irq_line(&self) -> bool {
        self.frame_counter.irq || self.dmc.irq_flag
    }

    /// Take a pending DMC DMA request address.
    pub(crate) fn take_dma_request(&mut self) -> Option<u16> {
        self.dmc.take_dma_request()
    }

    /// Deliver a byte fetched for the DMC DMA request.
    pub(crate) fn dmc_dma_write(&mut self, value: u8) {
        self.dmc.dma_write(value);
    }

    /// Move all generated samples into `out`.
    pub fn drain_audio(&mut self, out: &mut Vec<f32>) {
        out.append(&mut self.buffer);
    }

    /// Number of samples currently waiting in the audio buffer.
    pub fn buffered_samples(&self) -> usize {
        self.buffer.len()
    }

    /// Recompute values derived from `sample_rate` after deserialization.
    pub(crate) fn refresh_derived(&mut self) {
        let dt = 1.0 / self.sample_rate as f32;
        let rc_hp = 1.0 / (2.0 * std::f32::consts::PI * 90.0);
        self.hp_alpha = rc_hp / (rc_hp + dt);
        let rc_lp = 1.0 / (2.0 * std::f32::consts::PI * 14000.0);
        self.lp_beta = dt / (rc_lp + dt);
        // Cap buffered audio at two seconds so a host that stops draining
        // cannot grow memory without bound; oldest samples are discarded.
        self.max_buffer_samples = (self.sample_rate as usize).saturating_mul(2).max(1);
    }

    pub(crate) fn is_valid_state(&self) -> bool {
        self.cpu_clock_hz > 0
            && self.sample_rate > 0
            && self.sample_accumulator < u64::from(self.cpu_clock_hz)
            && self.frame_counter.cycles
                < if self.frame_counter.mode5 {
                    37_282
                } else {
                    29_830
                }
            && self.pulse1.duty_step <= 7
            && self.pulse2.duty_step <= 7
            && self.triangle.step <= 31
            && self.dmc.bits_remaining <= 8
    }

    pub(crate) fn timing_matches(&self, region: Region, sample_rate: u32) -> bool {
        self.cpu_clock_hz == region.cpu_clock_hz() && self.sample_rate == sample_rate
    }

    /// Advance the APU by one CPU cycle.
    #[inline]
    pub(crate) fn tick_cpu_cycle(&mut self) {
        self.half_cycle_parity = !self.half_cycle_parity;
        if self.half_cycle_parity {
            self.pulse1.clock_timer();
            self.pulse2.clock_timer();
        }
        self.triangle.clock_timer();
        self.noise.clock_timer();
        self.dmc.clock_timer();

        let (quarter, half) = self.frame_counter.tick();
        self.apply_frame_events(quarter, half);
        self.dmc.request_dma();

        self.sample_accumulator += u64::from(self.sample_rate);
        if self.sample_accumulator >= u64::from(self.cpu_clock_hz) {
            self.sample_accumulator -= u64::from(self.cpu_clock_hz);
            // Boxcar-average the mix over the output period before the
            // filters: a cheap anti-aliasing decimator for the point-sampled
            // 2A03 outputs.
            let count = self.boxcar_count.max(1);
            let average = self.boxcar_sum / count as f32;
            self.boxcar_sum = 0.0;
            self.boxcar_count = 0;
            self.emit_sample(average);
        }
        let mixed = self.mix_sample();
        self.boxcar_sum += mixed;
        self.boxcar_count += 1;
    }

    fn write_status(&mut self, value: u8) {
        self.pulse1.set_enabled(value & 0x01 != 0);
        self.pulse2.set_enabled(value & 0x02 != 0);
        self.triangle.set_enabled(value & 0x04 != 0);
        self.noise.set_enabled(value & 0x08 != 0);
        self.dmc.set_enabled(value & 0x10 != 0);
        // Writing $4015 acknowledges/clears the DMC IRQ flag.
        self.dmc.irq_flag = false;
    }

    #[inline]
    fn apply_frame_events(&mut self, quarter: bool, half: bool) {
        if quarter {
            self.pulse1.clock_quarter();
            self.pulse2.clock_quarter();
            self.triangle.clock_quarter();
            self.noise.clock_quarter();
        }
        if half {
            self.pulse1.clock_half();
            self.pulse2.clock_half();
            self.triangle.clock_half();
            self.noise.clock_half();
        }
    }

    /// Instantaneous (pre-filter, pre-decimation) mixer output.
    #[inline]
    fn mix_sample(&self) -> f32 {
        let pulse_sum = u16::from(self.pulse1.output()) + u16::from(self.pulse2.output());
        let pulse_out = PULSE_MIX[usize::from(pulse_sum)];
        let tnd_index = usize::from(self.triangle.output())
            | (usize::from(self.noise.output()) << 4)
            | (usize::from(self.dmc.output_level) << 8);
        pulse_out + self.tnd_table.0[tnd_index]
    }

    #[inline]
    fn emit_sample(&mut self, mixed: f32) {
        // Simple analog-style high-pass (~90 Hz) and low-pass (~14 kHz)
        // filters; coefficients are precomputed in `refresh_derived`.
        let high_passed = mixed - self.hp_prev_input + self.hp_alpha * self.hp_prev_output;
        self.hp_prev_input = mixed;
        self.hp_prev_output = high_passed;
        self.lp_output += self.lp_beta * (high_passed - self.lp_output);
        if self.buffer.len() >= self.max_buffer_samples {
            let keep = self.max_buffer_samples / 2;
            let drop = self.buffer.len() - keep;
            self.buffer.drain(..drop);
        }
        self.buffer.push(self.lp_output);
    }
}

impl Default for Apu {
    fn default() -> Self {
        Self::new(1_789_773, 48_000)
    }
}

impl From<crate::state::legacy_v3::Envelope> for Envelope {
    fn from(value: crate::state::legacy_v3::Envelope) -> Self {
        Self {
            start: value.start,
            divider: value.divider,
            decay: value.decay,
        }
    }
}

impl From<crate::state::legacy_v3::Pulse> for Pulse {
    fn from(value: crate::state::legacy_v3::Pulse) -> Self {
        Self {
            enabled: value.enabled,
            is_first: value.is_first,
            control: value.control,
            sweep: value.sweep,
            timer_period: value.timer_period,
            timer: value.timer,
            duty_step: value.duty_step,
            length: value.length,
            envelope: value.envelope.into(),
            sweep_divider: value.sweep_divider,
            sweep_reload: value.sweep_reload,
        }
    }
}

impl From<crate::state::legacy_v3::Triangle> for Triangle {
    fn from(value: crate::state::legacy_v3::Triangle) -> Self {
        Self {
            enabled: value.enabled,
            control: value.control,
            timer_period: value.timer_period,
            timer: value.timer,
            step: value.step,
            length: value.length,
            linear_counter: value.linear_counter,
            linear_reload: value.linear_reload,
            output_level: value.output_level,
        }
    }
}

impl From<crate::state::legacy_v3::Noise> for Noise {
    fn from(value: crate::state::legacy_v3::Noise) -> Self {
        Self {
            enabled: value.enabled,
            control: value.control,
            mode: value.mode,
            timer_period: value.timer_period,
            timer: value.timer,
            lfsr: value.lfsr,
            length: value.length,
            envelope: value.envelope.into(),
        }
    }
}

impl From<crate::state::legacy_v3::Dmc> for Dmc {
    fn from(value: crate::state::legacy_v3::Dmc) -> Self {
        Self {
            enabled: value.enabled,
            irq_enable: value.irq_enable,
            loop_flag: value.loop_flag,
            timer_period: value.timer_period,
            timer: value.timer,
            output_level: value.output_level,
            sample_address: value.sample_address,
            sample_length: value.sample_length,
            current_address: value.current_address,
            bytes_remaining: value.bytes_remaining,
            sample_buffer: value.sample_buffer,
            shift_register: value.shift_register,
            bits_remaining: value.bits_remaining,
            dma_request: value.dma_request,
            dma_in_flight: value.dma_in_flight,
            irq_flag: value.irq_flag,
        }
    }
}

impl From<crate::state::legacy_v3::FrameCounter> for FrameCounter {
    fn from(value: crate::state::legacy_v3::FrameCounter) -> Self {
        Self {
            mode5: value.mode5,
            inhibit: value.inhibit,
            cycles: value.cycles,
            irq: value.irq,
        }
    }
}

impl From<crate::state::legacy_v3::Apu> for Apu {
    fn from(value: crate::state::legacy_v3::Apu) -> Self {
        let mut apu = Self {
            cpu_clock_hz: value.cpu_clock_hz.max(1),
            sample_rate: value.sample_rate.clamp(1, MAX_SAMPLE_RATE),
            sample_accumulator: value.sample_accumulator,
            half_cycle_parity: value.half_cycle_parity,
            pulse1: value.pulse1.into(),
            pulse2: value.pulse2.into(),
            triangle: value.triangle.into(),
            noise: value.noise.into(),
            dmc: value.dmc.into(),
            frame_counter: value.frame_counter.into(),
            buffer: value.buffer,
            hp_prev_input: value.hp_prev_input,
            hp_prev_output: value.hp_prev_output,
            lp_output: value.lp_output,
            hp_alpha: 0.0,
            lp_beta: 0.0,
            max_buffer_samples: 0,
            boxcar_sum: 0.0,
            boxcar_count: 0,
            tnd_table: TndTable::get(),
        };
        apu.refresh_derived();
        apu
    }
}
