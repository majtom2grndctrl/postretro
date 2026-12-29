// An early press on a melee action, kept until its pawn is free.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_foundation::ActivationLane;

/// The press waiting to start, by the client tick it was made on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptPress {
    pub lane: ActivationLane,
    pub tick: u32,
}
