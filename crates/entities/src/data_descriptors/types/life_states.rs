//! Authored player life-state names and their lowering into the mod name table.
//! See: context/lib/scripting.md §12.

use std::{collections::BTreeMap, sync::Arc};

use postretro_foundation::LifeStateProfile;

#[derive(Debug, Clone, PartialEq)]
pub struct LifeStatesDescriptor {
    pub initial: String,
    pub states: BTreeMap<String, LifeStateProfile>,
    pub npc_states: Arc<BTreeMap<String, NpcLifeStateProfile>>,
    pub rejoin: BTreeMap<String, String>,
    pub state_ids: Arc<BTreeMap<String, u8>>,
    pub table_revision: u8,
}

impl LifeStatesDescriptor {
    pub fn state(&self, name: &str) -> Option<(u8, &LifeStateProfile)> {
        Some((*self.state_ids.get(name)?, self.states.get(name)?))
    }

    pub fn profile(&self, id: u8) -> Option<&LifeStateProfile> {
        let name = self
            .state_ids
            .iter()
            .find_map(|(name, &state_id)| (state_id == id).then_some(name))?;
        self.states.get(name)
    }

    /// Parsed blocks always declare `initial`; registry lowering assigns its id
    /// before any pawn can materialize from the descriptor.
    pub fn initial_state(&self) -> (u8, &LifeStateProfile) {
        self.state(&self.initial)
            .expect("validated life-state initial is lowered")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NpcBody {
    #[default]
    Living,
    Down,
    Corpse,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NpcLifeStateProfile {
    pub body: NpcBody,
    pub shots_pass: bool,
    pub splash_pass: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcEventDescriptor {
    pub tag: Option<String>,
    pub source: NpcEventSource,
    pub fire: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum NpcEventSource {
    #[serde(rename = "entersLifeState")]
    EntersLifeState { state: String },
}
