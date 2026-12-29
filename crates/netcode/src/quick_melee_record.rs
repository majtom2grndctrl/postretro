// The host's side of the snapshot's quick-melee record.
// See: context/lib/networking.md §Combat authority

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_net::wire::WireQuickMelee;

/// The quick-melee weapon for the hand of the recipient's own `pawn` as it stands. A value no
/// record may carry says nothing, rather than costing the client its snapshot.
pub(crate) fn of_pawn(registry: &EntityRegistry, pawn: EntityId) -> Option<WireQuickMelee> {
    let inventory = registry.get_component::<Inventory>(pawn).ok()?;
    let entity = inventory.quick_melee()?;
    let weapon = registry.get_component::<WeaponComponent>(entity).ok()?;
    let record = WireQuickMelee {
        instance: entity.to_raw(),
        cooldown_ms: weapon.cooldown_remaining_ms,
        overheated: weapon.heat.is_some_and(|heat| heat.overheated),
        cell: weapon.cell.map(|cell| cell.charge),
    };
    record.is_valid().then_some(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::Transform;
    use postretro_entities::components::weapon_resource::WeaponCell;
    use postretro_foundation::CellResource;

    #[test]
    fn a_record_states_the_pawns_own_quick_weapon_and_a_pawn_without_one_has_none() {
        let mut registry = EntityRegistry::new();
        let [pawn, bare, hand, other_hand, quick] =
            [(); 5].map(|()| registry.spawn(Transform::default()));
        let fists = |cooldown_remaining_ms| WeaponComponent {
            cooldown_remaining_ms,
            cell: Some(WeaponCell {
                tuning: CellResource {
                    capacity: 50.0,
                    cost_per_shot: 1.0,
                    regen_per_second: 1.0,
                    regen_delay_ms: 0.0,
                },
                charge: cooldown_remaining_ms / 10.0,
                idle_ms: 0.0,
            }),
            ..WeaponComponent::from_descriptor(&postretro_foundation::fists_weapon())
        };
        registry.set_component(hand, fists(100.0)).unwrap();
        registry.set_component(other_hand, fists(100.0)).unwrap();
        registry.set_component(quick, fists(250.0)).unwrap();
        for (owner, hand, quick_melee) in [(pawn, hand, Some(quick)), (bare, other_hand, None)] {
            let mut inventory = Inventory {
                own_quick_melee: quick_melee,
                ..Default::default()
            };
            inventory.wieldables[0] = Some(hand);
            registry.set_component(owner, inventory).unwrap();
        }
        assert_eq!(
            of_pawn(&registry, pawn),
            Some(WireQuickMelee {
                instance: quick.to_raw(),
                cooldown_ms: 250.0,
                overheated: false,
                cell: Some(25.0),
            })
        );
        assert_eq!(of_pawn(&registry, bare), None);

        registry.set_component(quick, fists(f32::NAN)).unwrap();
        assert_eq!(of_pawn(&registry, pawn), None, "no record beats a bad one");
    }
}
