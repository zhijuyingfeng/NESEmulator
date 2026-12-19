//! Frozen version 3 save-state layout.
//!
//! This mirrors the serialized layout emitted by core v0.1 (commit `132ea14`
//! and the pre-release commits before it). The structs are intentionally
//! independent copies of the live core types and must NOT be changed: new
//! core fields go into the current format, and old states are migrated from
//! these definitions. Field order and types are part of the on-disk contract.

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SaveStateV3 {
    pub(crate) config: EmulatorConfig,
    pub(crate) cpu: Cpu,
    pub(crate) bus: BusState,
}

#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
pub(crate) struct EmulatorConfig {
    pub(crate) region: Region,
    pub(crate) sample_rate: u32,
}

#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Region {
    Ntsc,
    Pal,
    Dendy,
}

#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Buttons(pub(crate) u8);

#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CpuAddr(pub(crate) u16);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Frame {
    pub(crate) pixels: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Cpu {
    pub(crate) a: u8,
    pub(crate) x: u8,
    pub(crate) y: u8,
    pub(crate) sp: u8,
    pub(crate) pc: CpuAddr,
    pub(crate) p: u8,
    pub(crate) cycles: u64,
    pub(crate) nmi_pending: bool,
    pub(crate) irq_line: bool,
    pub(crate) irq_pending: bool,
    pub(crate) halted: bool,
}

#[derive(Copy, Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct SpriteSlot {
    pub(crate) x: u8,
    pub(crate) attr: u8,
    pub(crate) low: u8,
    pub(crate) high: u8,
    pub(crate) sprite_zero: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Ppu {
    pub(crate) control: u8,
    pub(crate) mask: u8,
    pub(crate) status: u8,
    pub(crate) oam_addr: u8,
    pub(crate) oam: Box<[u8]>,
    pub(crate) palette: [u8; 32],
    pub(crate) vram: Box<[u8]>,
    pub(crate) v: u16,
    pub(crate) t: u16,
    pub(crate) fine_x: u8,
    pub(crate) write_toggle: bool,
    pub(crate) read_buffer: u8,
    pub(crate) io_bus: u8,
    pub(crate) scanline: u16,
    pub(crate) dot: u16,
    pub(crate) odd_frame: bool,
    pub(crate) frame_complete: bool,
    pub(crate) suppress_vblank: bool,
    pub(crate) nmi_pending: bool,
    pub(crate) nmi_line: bool,
    pub(crate) frame: Frame,
    pub(crate) line_v: u16,
    pub(crate) line_fine_x: u8,
    pub(crate) sprites: [SpriteSlot; 8],
    pub(crate) sprite_count: usize,
    pub(crate) sprite_a12: [bool; 8],
    pub(crate) cycle: u64,
    pub(crate) a12: bool,
    pub(crate) scanlines_per_frame: u16,
    pub(crate) odd_frame_skip: bool,
    pub(crate) vblank_scanline: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Envelope {
    pub(crate) start: bool,
    pub(crate) divider: u8,
    pub(crate) decay: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Pulse {
    pub(crate) enabled: bool,
    pub(crate) is_first: bool,
    pub(crate) control: u8,
    pub(crate) sweep: u8,
    pub(crate) timer_period: u16,
    pub(crate) timer: u16,
    pub(crate) duty_step: u8,
    pub(crate) length: u8,
    pub(crate) envelope: Envelope,
    pub(crate) sweep_divider: u8,
    pub(crate) sweep_reload: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Triangle {
    pub(crate) enabled: bool,
    pub(crate) control: u8,
    pub(crate) timer_period: u16,
    pub(crate) timer: u16,
    pub(crate) step: u8,
    pub(crate) length: u8,
    pub(crate) linear_counter: u8,
    pub(crate) linear_reload: bool,
    pub(crate) output_level: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Noise {
    pub(crate) enabled: bool,
    pub(crate) control: u8,
    pub(crate) mode: bool,
    pub(crate) timer_period: u16,
    pub(crate) timer: u16,
    pub(crate) lfsr: u16,
    pub(crate) length: u8,
    pub(crate) envelope: Envelope,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Dmc {
    pub(crate) enabled: bool,
    pub(crate) irq_enable: bool,
    pub(crate) loop_flag: bool,
    pub(crate) timer_period: u16,
    pub(crate) timer: u16,
    pub(crate) output_level: u8,
    pub(crate) sample_address: u16,
    pub(crate) sample_length: u16,
    pub(crate) current_address: u16,
    pub(crate) bytes_remaining: u16,
    pub(crate) sample_buffer: Option<u8>,
    pub(crate) shift_register: u8,
    pub(crate) bits_remaining: u8,
    pub(crate) dma_request: Option<u16>,
    pub(crate) dma_in_flight: bool,
    pub(crate) irq_flag: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FrameCounter {
    pub(crate) mode5: bool,
    pub(crate) inhibit: bool,
    pub(crate) cycles: u32,
    pub(crate) irq: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Apu {
    pub(crate) cpu_clock_hz: u32,
    pub(crate) sample_rate: u32,
    pub(crate) sample_accumulator: u64,
    pub(crate) half_cycle_parity: bool,
    pub(crate) pulse1: Pulse,
    pub(crate) pulse2: Pulse,
    pub(crate) triangle: Triangle,
    pub(crate) noise: Noise,
    pub(crate) dmc: Dmc,
    pub(crate) frame_counter: FrameCounter,
    pub(crate) buffer: Vec<f32>,
    pub(crate) hp_prev_input: f32,
    pub(crate) hp_prev_output: f32,
    pub(crate) lp_output: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Controller {
    pub(crate) buttons: Buttons,
    pub(crate) strobe: bool,
    pub(crate) shift: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BusState {
    pub(crate) ram: Vec<u8>,
    pub(crate) controllers: [Controller; 2],
    pub(crate) open_bus: u8,
    pub(crate) ppu: Ppu,
    pub(crate) apu: Apu,
    pub(crate) oam_dma: Option<u8>,
    pub(crate) mapper_state: Vec<u8>,
    pub(crate) prg_ram: Vec<u8>,
    pub(crate) chr_mem: Vec<u8>,
    pub(crate) ppu_rate_num: u32,
    pub(crate) ppu_rate_den: u32,
    pub(crate) ppu_dot_accumulator: u32,
    pub(crate) mapper: u16,
    pub(crate) cartridge_fingerprint: u64,
}

impl From<Region> for crate::region::Region {
    fn from(value: Region) -> Self {
        match value {
            Region::Ntsc => Self::Ntsc,
            Region::Pal => Self::Pal,
            Region::Dendy => Self::Dendy,
        }
    }
}

impl From<EmulatorConfig> for crate::emulator::EmulatorConfig {
    fn from(value: EmulatorConfig) -> Self {
        Self {
            region: value.region.into(),
            sample_rate: value.sample_rate,
        }
    }
}
