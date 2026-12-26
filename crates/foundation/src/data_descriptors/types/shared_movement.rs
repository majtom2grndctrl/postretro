//! The `movement` entries players and NPCs share, declared once, and an NPC's
//! `movement` block, which holds nothing else.
//! See: context/lib/scripting.md §9 (One setting, one home).

use serde::{Deserialize, Serialize};

use super::{KnockbackResponse, SlopeParams};

/// How any character's body moves. Every entry is optional to author, and an
/// omitted one takes the default here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedMovementParams {
    /// How steep it climbs, and what happens past that.
    pub slopes: SlopeParams,
    /// Response to weapon and blast impulses.
    pub knockback: KnockbackResponse,
    /// How far the head and chest reach from the centre, metres, for the
    /// distance characters keep from each other. Never a collision size.
    /// `None`, or less than the capsule's radius, is that radius. Skipped when
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing_radius: Option<f32>,
}

impl From<SlopeParams> for SharedMovementParams {
    /// A character that authors its slopes alone.
    fn from(slopes: SlopeParams) -> Self {
        Self {
            slopes,
            ..Self::default()
        }
    }
}

/// An NPC's `movement` block. `behavior` decides what the NPC does; this says
/// how its body moves. An NPC that omits the block moves by the defaults.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NpcMovementDescriptor {
    pub shared: SharedMovementParams,
}
