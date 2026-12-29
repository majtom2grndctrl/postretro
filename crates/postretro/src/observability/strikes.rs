// The dump's `strikes` section: every strike's resolved timing, read from the
// table the host's weapons run on.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_foundation::{ActivationAction, StrikeTimingRow, StrikeTimings};
use serde::{Deserialize, Serialize};

/// One strike of a weapon's action, in whole milliseconds at speed 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct StrikeRecord {
    /// Canonical name of the weapon.
    pub owner: String,
    /// The mode whose own action lists the strike; `null` for the weapon's.
    pub mode: Option<String>,
    pub action: String,
    /// Position in the action's `steps`, or among an enemy attack's clip moments,
    /// from 0.
    pub step: u8,
    pub strike: String,
    pub length_ms: u32,
    /// `[start, end]` from the swing's start, as is `chain_ms`.
    pub window_ms: [u32; 2],
    /// `null` when no strike of the action follows.
    pub chain_ms: Option<[u32; 2]>,
    /// The clip the strike's view names; `null` when it names none.
    pub clip: Option<String>,
    pub source: String,
}

pub(crate) fn strike_records(timings: &StrikeTimings) -> Vec<StrikeRecord> {
    timings.rows().iter().map(record).collect()
}

fn record(row: &StrikeTimingRow) -> StrikeRecord {
    let timing = row.timing;
    StrikeRecord {
        owner: row.owner.to_string(),
        mode: row.mode.as_deref().map(str::to_string),
        action: match row.lane.action() {
            ActivationAction::Primary => "primary",
            ActivationAction::Secondary => "secondary",
        }
        .to_string(),
        step: row.step,
        strike: row.strike.to_string(),
        length_ms: timing.swing_ms,
        window_ms: timing.window_ms.into(),
        chain_ms: timing.chain_ms.map(Into::into),
        clip: row.clip.as_deref().map(str::to_string),
        source: row.source.as_str().to_string(),
    }
}
