// Per-instance modder-owned numeric state storage.
// See: context/lib/scripting.md §12.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Per-entity numeric fields authored through impact policies.
///
/// Every entity receives an empty component at spawn. Fields are intentionally
/// emergent: writing a name creates it, while an absent name reads as zero.
/// There is no descriptor surface or schema whitelist, so an entity may gain
/// new state during play without a respawn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EntityStateComponent {
    values: HashMap<String, f32>,
}

impl EntityStateComponent {
    /// Read a field, using the IR's total numeric default for an unset name.
    pub fn get(&self, name: &str) -> f32 {
        self.get_opt(name).unwrap_or(0.0)
    }

    /// Read a field while preserving whether it was ever written. Engine-owned
    /// optional state uses this when zero is a meaningful authored value.
    pub fn get_opt(&self, name: &str) -> Option<f32> {
        self.values.get(name).copied()
    }

    /// Write a field, creating it when this is the first write for `name`.
    pub fn set(&mut self, name: impl Into<String>, value: f32) {
        self.values.insert(name.into(), value);
    }

    /// Clear a field so it reads as never written. Returns the value it held.
    /// Engine-owned optional state uses this when absence carries meaning.
    pub fn remove(&mut self, name: &str) -> Option<f32> {
        self.values.remove(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_number_approx_eq(actual: f32, expected: f32) {
        const EPSILON: f32 = 1.0e-6;
        assert!(
            (actual - expected).abs() <= EPSILON,
            "expected {expected} ± {EPSILON}, got {actual}"
        );
    }

    #[test]
    fn absent_field_reads_as_zero_and_first_write_creates_it() {
        let mut state = EntityStateComponent::default();
        assert_number_approx_eq(state.get("hits"), 0.0);
        assert_eq!(state.get_opt("hits"), None);

        state.set("hits", 3.0);
        assert_number_approx_eq(state.get("hits"), 3.0);
        assert_eq!(state.get_opt("hits"), Some(3.0));
    }

    #[test]
    fn removed_field_reads_as_never_written() {
        let mut state = EntityStateComponent::default();
        state.set("hits", 3.0);
        assert_eq!(state.remove("hits"), Some(3.0));
        assert_eq!(state.get_opt("hits"), None);
        assert_eq!(state.remove("hits"), None);
    }
}
