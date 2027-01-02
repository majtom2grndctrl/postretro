// A weapon's tuning row is compared with what was sent in two ways: the live
// weapon against the row, and payload against payload. Both must see every field.
// See: context/lib/networking.md §What gates, and what replicates instead

use std::collections::BTreeSet;

use postretro_combat_model::TuningPayload;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::inventory::{HandQuickMelee, Inventory};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    ActivationTrigger, AttackModeRoute, KnockbackDescriptor, ResolutionMode,
    WeaponActivationDescriptor, WeaponPlacementDescriptor,
};

use crate::tuning_partial_update_tests::{env, every_kind_of_weapon, provenance, spawn_weapon};
use crate::tuning_payload::partial::{diff_payloads, encode_tuning_update};
use crate::tuning_payload_for_pawn;
use crate::tuning_resend::diff_live_for_test;

/// A pawn with one weapon in hand, on the host.
struct Wielder {
    reg: EntityRegistry,
    pawn: EntityId,
    weapon: EntityId,
    descriptors: Vec<EntityTypeDescriptor>,
    placement: Option<WeaponPlacementDescriptor>,
}

impl Wielder {
    fn with_a_rifle() -> Self {
        let descriptors = every_kind_of_weapon();
        let mut reg = EntityRegistry::new();
        let pawn = reg.spawn(Transform::default());
        reg.set_component(pawn, provenance("player", DescriptorSpawnPath::NetworkSlot))
            .unwrap();
        let weapon = spawn_weapon(&mut reg, &descriptors[0]);
        let mut wielder = Self {
            reg,
            pawn,
            weapon,
            descriptors,
            placement: None,
        };
        wielder.hold(weapon, HandQuickMelee::Pawns);
        wielder
    }

    fn hold(&mut self, weapon: EntityId, quick_melee: HandQuickMelee) {
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        inventory.hand_quick_melee[0] = quick_melee;
        self.reg.set_component(self.pawn, inventory).unwrap();
        self.weapon = weapon;
    }

    /// A fresh weapon of the kind at `index` of [`every_kind_of_weapon`].
    fn fresh(&self, index: usize) -> WeaponComponent {
        WeaponComponent::from_descriptor(self.descriptors[index].weapon.as_ref().unwrap())
    }

    fn payload(&self) -> TuningPayload {
        tuning_payload_for_pawn(
            &self.reg,
            self.pawn,
            &self.descriptors,
            self.placement.as_ref(),
            &env(-9.81),
            &[],
            0,
        )
    }
}

fn row_fields(payload: &TuningPayload) -> serde_json::Map<String, serde_json::Value> {
    let row = serde_json::to_value(payload.wieldables[0].as_ref().unwrap()).unwrap();
    row.as_object().unwrap().clone()
}

// A field the live compare forgot would never reach a guest.
#[test]
fn a_change_to_any_field_of_a_row_is_sent_by_the_live_compare_as_by_the_whole_one() {
    /// Changes one thing of the wielder, or of its weapon.
    type Change = fn(&mut Wielder, &mut WeaponComponent);
    let changes: [Change; 31] = [
        |wielder, _| {
            let renamed = provenance("plasma", DescriptorSpawnPath::MapPlacement);
            wielder.reg.set_component(wielder.weapon, renamed).unwrap();
        },
        |wielder, _| {
            let placement = serde_json::json!({ "positionFromCenter": { "right": 9.0 } });
            wielder.placement = Some(serde_json::from_value(placement).unwrap());
        },
        |wielder, _| {
            let rifle = wielder.descriptors[0].weapon.as_mut().unwrap();
            rifle.default_mode = Some("semi".to_string());
        },
        |wielder, _| wielder.hold(wielder.weapon, HandQuickMelee::Off),
        |wielder, _| {
            let same_again = spawn_weapon(&mut wielder.reg, &wielder.descriptors[0]);
            wielder.hold(same_again, HandQuickMelee::Pawns);
        },
        |_, weapon| weapon.muzzle_offset = Some(glam::Vec3::X),
        |_, weapon| weapon.range += 1.0,
        |_, weapon| {
            weapon.primary =
                WeaponActivationDescriptor::single(ActivationTrigger::Press, 90.0).into();
        },
        |_, weapon| weapon.secondary = None,
        |_, weapon| weapon.damage += 1.0,
        |_, weapon| {
            weapon.knockback = Some(KnockbackDescriptor {
                speed: 4.0,
                upward_bias: 0.0,
                direction: None,
            });
        },
        |wielder, weapon| weapon.projectile = wielder.fresh(1).projectile,
        |_, weapon| weapon.splash = weapon.attack_modes[1].splash.clone(),
        |_, weapon| weapon.ammo.as_mut().unwrap().cost_per_shot += 1,
        |wielder, weapon| weapon.heat = wielder.fresh(2).heat,
        |_, weapon| weapon.pellet_count += 1,
        |_, weapon| weapon.spread_degrees += 1.0,
        |_, weapon| weapon.bloom_per_shot_degrees += 1.0,
        |_, weapon| weapon.bloom_max_degrees += 1.0,
        |_, weapon| weapon.bloom_decay_degrees_per_second += 1.0,
        |_, weapon| weapon.bloom_decay_delay_ms += 1.0,
        |_, weapon| weapon.movement_spread_degrees += 1.0,
        |_, weapon| weapon.spread_vertical_bias += 0.5,
        |_, weapon| weapon.resolution = ResolutionMode::Projectile,
        |_, weapon| weapon.lower_ms += 1,
        |_, weapon| weapon.raise_ms += 1,
        |_, weapon| weapon.block_during_reload = Some(true),
        |_, weapon| weapon.secondary_route = Some(AttackModeRoute::Cycle),
        |_, weapon| weapon.mode_switch_ms += 1,
        |_, weapon| weapon.applied_mode = Some(0),
        |_, weapon| {
            let mut modes = weapon.attack_modes.to_vec();
            modes[0].range_scale = 0.5;
            modes[0].number = 9;
            weapon.attack_modes = modes.into();
        },
    ];

    let mut moved = BTreeSet::new();
    for (index, change) in changes.into_iter().enumerate() {
        let mut wielder = Wielder::with_a_rifle();
        let sent = wielder.payload();
        let weapon = wielder.reg.get_component::<WeaponComponent>(wielder.weapon);
        let mut weapon = weapon.unwrap().clone();
        change(&mut wielder, &mut weapon);
        wielder.reg.set_component(wielder.weapon, weapon).unwrap();

        let now = wielder.payload();
        let (before, after) = (row_fields(&sent), row_fields(&now));
        let changed: Vec<String> = after
            .iter()
            .filter(|(field, value)| before.get(*field) != Some(*value))
            .map(|(field, _)| field.clone())
            .collect();
        assert!(!changed.is_empty(), "change {index} moves a field");

        let live = diff_live_for_test(
            &sent,
            &wielder.reg,
            wielder.pawn,
            &wielder.descriptors,
            wielder.placement.as_ref(),
            &env(-9.81),
            &[],
            0,
        );
        let whole = encode_tuning_update(&diff_payloads(&sent, &now));
        assert_eq!(
            live.map(|bytes| String::from_utf8(bytes).unwrap()),
            Some(String::from_utf8(whole).unwrap()),
            "{changed:?}"
        );
        moved.extend(changed);
    }

    let fields = row_fields(&Wielder::with_a_rifle().payload());
    let untried: Vec<&String> = fields.keys().filter(|key| !moved.contains(*key)).collect();
    assert!(untried.is_empty(), "no change moves {untried:?}");
}
