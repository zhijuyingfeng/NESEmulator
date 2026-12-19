//! NES controller button state.
//!
//! Bit layout matches the order in which the NES controller shift register
//! reports buttons: A, B, Select, Start, Up, Down, Left, Right.

use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use serde::{Deserialize, Serialize};

/// Pressed buttons for one standard NES controller.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buttons(u8);

impl Buttons {
    /// A
    pub const A: Self = Self(0x01);
    /// B
    pub const B: Self = Self(0x02);
    /// Select
    pub const SELECT: Self = Self(0x04);
    /// Start
    pub const START: Self = Self(0x08);
    /// Up
    pub const UP: Self = Self(0x10);
    /// Down
    pub const DOWN: Self = Self(0x20);
    /// Left
    pub const LEFT: Self = Self(0x40);
    /// Right
    pub const RIGHT: Self = Self(0x80);

    /// Every button.
    pub const ALL: Self = Self(0xFF);

    /// No buttons pressed.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Construct from raw bits (all 8 bits are valid buttons).
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Raw bit representation, with A in bit 0.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether all buttons in `other` are pressed.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Whether no buttons are pressed.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Union of two button sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Intersection of two button sets.
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Press the buttons in `other`.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Release the buttons in `other`.
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    /// Toggle the buttons in `other`.
    pub fn toggle(&mut self, other: Self) {
        self.0 ^= other.0;
    }
}

impl BitOr for Buttons {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

impl BitOrAssign for Buttons {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}

impl BitAnd for Buttons {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self {
        self.intersection(rhs)
    }
}

impl BitAndAssign for Buttons {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_empty() {
        assert_eq!(Buttons::default(), Buttons::empty());
        assert!(Buttons::default().is_empty());
    }

    #[test]
    fn bit_layout_matches_controller_shift_order() {
        assert_eq!(Buttons::A.bits(), 0x01);
        assert_eq!(Buttons::B.bits(), 0x02);
        assert_eq!(Buttons::SELECT.bits(), 0x04);
        assert_eq!(Buttons::START.bits(), 0x08);
        assert_eq!(Buttons::UP.bits(), 0x10);
        assert_eq!(Buttons::DOWN.bits(), 0x20);
        assert_eq!(Buttons::LEFT.bits(), 0x40);
        assert_eq!(Buttons::RIGHT.bits(), 0x80);
        assert_eq!(Buttons::ALL.bits(), 0xFF);
    }

    #[test]
    fn contains_and_set_operations() {
        let mut buttons = Buttons::A | Buttons::START;
        assert!(buttons.contains(Buttons::A));
        assert!(buttons.contains(Buttons::A | Buttons::START));
        assert!(!buttons.contains(Buttons::B));

        buttons.insert(Buttons::B);
        assert_eq!(buttons, Buttons::from_bits(0x0B));

        buttons.remove(Buttons::A);
        assert!(!buttons.contains(Buttons::A));
        assert!(buttons.contains(Buttons::B | Buttons::START));

        buttons.toggle(Buttons::B);
        assert!(!buttons.contains(Buttons::B));

        assert_eq!(
            (Buttons::A | Buttons::B) & (Buttons::B | Buttons::START),
            Buttons::B
        );
    }
}
