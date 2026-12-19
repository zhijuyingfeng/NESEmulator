//! Error types for ROM loading and save-state operations.

use std::fmt;

/// Errors that can occur while parsing an iNES/NES 2.0 ROM image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomError {
    /// The image is shorter than the 16-byte header.
    TooShort {
        /// Actual image length in bytes.
        actual: usize,
        /// Minimum length required for a header.
        minimum: usize,
    },
    /// The image does not start with the "NES\x1A" signature.
    BadMagic,
    /// The header describes more data than the image contains.
    Truncated {
        /// Minimum image length required by the header.
        expected: usize,
        /// Actual image length in bytes.
        actual: usize,
    },
    /// The header declares no PRG ROM.
    ZeroPrgRom,
    /// Computed ROM sizes overflow the platform's address space.
    SizeOverflow,
    /// The mapper number is not implemented yet.
    UnsupportedMapper(u16),
}

impl fmt::Display for RomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort { actual, minimum } => write!(
                f,
                "ROM is too short: got {actual} bytes, need at least {minimum}"
            ),
            Self::BadMagic => f.write_str("not an iNES/NES 2.0 ROM (missing NES\\x1A header)"),
            Self::Truncated { expected, actual } => write!(
                f,
                "ROM is truncated: header requires at least {expected} bytes, got {actual}"
            ),
            Self::ZeroPrgRom => f.write_str("ROM has zero PRG ROM size"),
            Self::SizeOverflow => f.write_str("ROM size fields overflow"),
            Self::UnsupportedMapper(mapper) => write!(f, "unsupported mapper {mapper}"),
        }
    }
}

impl std::error::Error for RomError {}

/// Errors that can occur while loading a save state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateError {
    /// Save states are not implemented yet.
    NotImplemented,
    /// The state buffer could not be parsed.
    InvalidFormat,
    /// The state was written by an incompatible format version.
    UnsupportedVersion(u32),
    /// The state data is internally inconsistent or truncated.
    Corrupt,
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImplemented => f.write_str("save states are not implemented yet"),
            Self::InvalidFormat => f.write_str("invalid save-state format"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported save-state version {version}")
            }
            Self::Corrupt => f.write_str("corrupt save-state data"),
        }
    }
}

impl std::error::Error for StateError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_messages_are_non_empty() {
        let rom_errors = [
            RomError::TooShort {
                actual: 3,
                minimum: 16,
            },
            RomError::BadMagic,
            RomError::Truncated {
                expected: 100,
                actual: 16,
            },
            RomError::ZeroPrgRom,
            RomError::SizeOverflow,
            RomError::UnsupportedMapper(42),
        ];
        for error in rom_errors {
            assert!(!error.to_string().is_empty());
        }

        let state_errors = [
            StateError::NotImplemented,
            StateError::InvalidFormat,
            StateError::UnsupportedVersion(2),
            StateError::Corrupt,
        ];
        for error in state_errors {
            assert!(!error.to_string().is_empty());
        }
    }
}
