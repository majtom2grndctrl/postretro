// Combat-model type leaf shared below gameplay simulation and netcode.
// See: context/lib/development_guide.md §Workspace

mod shot_authority;
pub use shot_authority::*;

mod carried_loadout;
pub use carried_loadout::*;

mod fluid_tuning;
pub use fluid_tuning::*;

mod slot_list;
pub use slot_list::deserialize_slot_list;

pub mod activation;
