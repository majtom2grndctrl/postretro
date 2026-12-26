// Authored first-person arms: one arms model a player shows for every weapon.
// See: context/lib/entity_model.md §Components (Weapon clips)

use super::combat::WeaponPlacementDescriptor;

/// A player's `arms` component. Presentation only, drawn in the local
/// first-person view.
#[derive(Debug, Clone, PartialEq)]
pub struct ArmsDescriptor {
    /// Content-relative arms model, its clips embedded.
    pub model: String,
    /// Where the model sits before the offsets the weapon in hand takes. An
    /// omitted placement is zero, the model's origin at the eye, and never the
    /// weapon's fallback placement.
    pub placement: WeaponPlacementDescriptor,
}
