//! Game-wide attack-mode numbers: each mode name interns once, from 1, and keeps
//! its number for the session. A compared identity binds as this number; its
//! name stays the identity on every author and data surface.
//! See: context/lib/scripting.md §11 (IR substrate)
use std::sync::Arc;

use crate::WeaponDescriptor;

/// The number an empty hand, or a weapon listing no modes, reads: no mode.
pub const NO_ATTACK_MODE: u32 = 0;

/// Append-only interning of attack-mode names. A name keeps its number for the
/// table's life, so a mode a hot reload removes is never renumbered and its
/// number never names another mode. Numbers are never authored, persisted or
/// carried.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttackModeNumbers {
    names: Vec<Arc<str>>,
}

impl AttackModeNumbers {
    /// The number `name` holds, interning it first when new.
    pub fn intern(&mut self, name: &str) -> u32 {
        if let Some(number) = self.number(name) {
            return number;
        }
        self.names.push(Arc::from(name));
        let number = self.names.len() as u32;
        // Per-player values carry the number as `f32`, exact to 2^24.
        debug_assert!(number < 1 << 24, "attack-mode numbers stay f32-exact");
        number
    }

    /// The number `name` interned to, if it ever did.
    pub fn number(&self, name: &str) -> Option<u32> {
        self.names
            .iter()
            .position(|known| known.as_ref() == name)
            .map(|index| index as u32 + 1)
    }

    /// The name `number` interned, if any.
    pub fn name(&self, number: u32) -> Option<&str> {
        let index = usize::try_from(number.checked_sub(1)?).ok()?;
        self.names.get(index).map(AsRef::as_ref)
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Intern every mode `weapon` lists and stamp each mode's number.
    pub fn stamp(&mut self, weapon: &mut WeaponDescriptor) {
        for mode in &mut weapon.modes {
            mode.number = self.intern(&mode.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning_appends_and_never_renumbers() {
        let mut numbers = AttackModeNumbers::default();
        assert_eq!(numbers.intern("burst"), 1);
        assert_eq!(numbers.intern("semi"), 2);
        assert_eq!(numbers.intern("burst"), 1);
        assert_eq!(numbers.number("semi"), Some(2));
        assert_eq!(numbers.number("auto"), None);
        assert_eq!(numbers.name(1), Some("burst"));
        assert_eq!(numbers.name(NO_ATTACK_MODE), None);
        assert_eq!(numbers.name(3), None);
    }
}
