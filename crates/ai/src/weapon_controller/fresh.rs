// New weapons for the NPCs that enter on one tick: built once, then copied.
// See: context/lib/entity_model.md §7c

use std::sync::Arc;

use postretro_foundation::WeaponDescriptor;

use super::AiWeapon;

/// The weapons one [`super::AiWeaponControllers::sync`] installs, each as it
/// comes from its descriptor. Building one binds every expression its author
/// wrote; a copy shares what was bound and keeps its own state. A level's whole
/// crowd enters on one tick, each NPC with a weapon behind every strike attack.
#[derive(Default)]
pub(super) struct FreshWeapons {
    /// One for each descriptor and name. A few archetypes make a crowd, so a list
    /// finds one.
    built: Vec<AiWeapon>,
}

impl FreshWeapons {
    /// A new weapon of `descriptor`, named `canonical`.
    pub(super) fn weapon(
        &mut self,
        descriptor: &Arc<WeaponDescriptor>,
        canonical: &str,
        incarnation: u64,
    ) -> AiWeapon {
        let known = self.built.iter().position(|weapon| {
            Arc::ptr_eq(&weapon.descriptor, descriptor)
                && *weapon.component.descriptor_identity == *canonical
        });
        let index = known.unwrap_or_else(|| {
            let weapon = AiWeapon::new(Arc::clone(descriptor), canonical);
            self.built.push(weapon);
            self.built.len() - 1
        });
        AiWeapon {
            incarnation,
            ..self.built[index].clone()
        }
    }
}
