//! Save-state serialization and determinism helpers.
//!
//! The versioned save-state format is introduced in phase C5; see
//! `Emulator::save_state` and `Emulator::load_state`. In C0 those methods are
//! explicit stubs so the public API is stable before the state layout is
//! finalized.
