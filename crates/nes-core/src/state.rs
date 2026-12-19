//! Save-state serialization and determinism helpers.
//!
//! The public API is `Emulator::save_state` / `Emulator::load_state`. The byte
//! stream starts with a magic/version envelope, followed by a postcard payload
//! containing the complete CPU, bus, PPU, APU, mapper, controller and memory
//! state. Version 3 is the current format. Version 1 is a reserved
//! compatibility layout (machine state without configuration) that is
//! migrated by filling the destination emulator's configuration; no C0-C4
//! release emitted this envelope. Version 2 was an unreleased C5 pre-release
//! layout and is rejected with `UnsupportedVersion`.

use crate::bus::BusState;
use crate::cpu::Cpu;
use crate::emulator::EmulatorConfig;
use crate::error::StateError;
use serde::{Deserialize, Serialize};

const MAGIC: [u8; 4] = *b"NSSV";

/// Current save-state payload version.
pub(crate) const STATE_VERSION: u32 = 3;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SaveStateV3 {
    pub(crate) config: EmulatorConfig,
    pub(crate) cpu: Cpu,
    pub(crate) bus: BusState,
}

/// Reserved legacy version 1 layout. It stores the machine but not the
/// emulator configuration; migration fills the configuration from the
/// destination emulator.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SaveStateV1 {
    pub(crate) cpu: Cpu,
    pub(crate) bus: BusState,
}

/// Serialize a complete machine state with the version envelope.
pub(crate) fn encode(state: &SaveStateV3) -> Vec<u8> {
    let payload = postcard::to_allocvec(state).expect("save-state serialization");
    let mut bytes = Vec::with_capacity(8 + payload.len());
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&STATE_VERSION.to_le_bytes());
    bytes.extend_from_slice(&payload);
    bytes
}

/// Decode a save state, dispatching by the envelope version.
pub(crate) fn decode(
    bytes: &[u8],
    current_config: EmulatorConfig,
) -> Result<SaveStateV3, StateError> {
    if bytes.len() < 8 {
        return Err(StateError::InvalidFormat);
    }
    if bytes[..4] != MAGIC {
        return Err(StateError::InvalidFormat);
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let payload = &bytes[8..];
    match version {
        STATE_VERSION => {
            let (state, rest): (SaveStateV3, _) =
                postcard::take_from_bytes(payload).map_err(|_| StateError::Corrupt)?;
            if !rest.is_empty() {
                return Err(StateError::Corrupt);
            }
            Ok(state)
        }
        1 => {
            let (legacy, rest): (SaveStateV1, _) =
                postcard::take_from_bytes(payload).map_err(|_| StateError::Corrupt)?;
            if !rest.is_empty() {
                return Err(StateError::Corrupt);
            }
            Ok(SaveStateV3 {
                config: current_config,
                cpu: legacy.cpu,
                bus: legacy.bus,
            })
        }
        other => Err(StateError::UnsupportedVersion(other)),
    }
}
