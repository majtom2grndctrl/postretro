// Tests: a charge that builds on another glow leaves that glow exactly as it is
// on its own, and blends from it.
// See: context/lib/entity_model.md §2 (Model glow)

use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_resource::WeaponCell;
use postretro_foundation::UnchargedGlow;

use super::glow_test_fixtures::*;
use super::visual_heat_tests::{RIFLE, shot, warming};
use super::{FrameShots, plays_overheated};

const FULL: f32 = 3.0;

/// What both copies of the weapon "inner" show over a scene in which it fires,
/// heats, overheats, is put away and drawn again, cools and unlocks.
struct Scene {
    stage: Stage,
    pawn: postretro_entities::EntityId,
    weapon: postretro_entities::EntityId,
    client: bool,
    /// (first person, third person), while in hand.
    shown: Vec<[f32; 2]>,
}

impl Scene {
    fn play(inner: EntityTypeDescriptor, client: bool, charged_ticks: Option<u32>) -> Self {
        let beacon = weapon("beacon", Some(UnchargedGlow::Plain(steady(0.5)).into()));
        let descriptors = vec![inner, beacon];
        let mut stage = if client {
            Stage::client(descriptors)
        } else {
            Stage::unlimited(descriptors)
        };
        let pawn = stage.spawn_pawn();
        let weapon = stage.give(pawn, 0, "inner");
        stage.give(pawn, 1, "beacon");
        stage.mount_in_hand(pawn, "inner");
        if let Some(ticks) = charged_ticks {
            stage.edit::<WeaponComponent>(weapon, |weapon| hold_charge(weapon, ticks));
        }
        let mut scene = Self {
            stage,
            pawn,
            weapon,
            client,
            shown: vec![],
        };
        scene.frames(5);
        for _ in 0..3 {
            scene.fire();
            scene.frames(6);
        }
        scene.resource(60.0, false);
        scene.frames(10);
        scene.resource(100.0, true);
        scene.frames(20);
        // Away for a while, and unsampled for the first frames back.
        scene.hold(1, "beacon");
        if client {
            scene.stage.host_samples(cell_samples(1, 20.0));
        }
        scene.stage.frames(20);
        scene.hold(0, "inner");
        scene.frames(10);
        scene.resource(80.0, true);
        scene.frames(30);
        scene.resource(40.0, false);
        scene.frames(20);
        scene.resource(100.0, true);
        scene.frames(40);
        scene
    }

    fn hold(&mut self, slot: usize, name: &str) {
        self.stage
            .edit::<Inventory>(self.pawn, |inventory| inventory.active_slot = slot);
        self.stage.mount_in_hand(self.pawn, name);
    }

    /// Bring the weapon's own heat, or a cell a fifth the size, to `heat`.
    fn resource(&mut self, heat: f32, overheated: bool) {
        let live = self
            .stage
            .registry
            .get_component::<WeaponComponent>(self.weapon)
            .unwrap();
        let (heats, cell) = (live.heat.is_some(), live.cell.is_some());
        match (self.client, heats, cell) {
            (true, true, _) => self.stage.host_samples(heat_samples(0, heat, overheated)),
            (true, _, true) => self.stage.host_samples(cell_samples(0, heat / 5.0)),
            (false, true, _) => self.stage.set_heat(self.weapon, heat, overheated),
            (false, _, true) => self.stage.edit::<WeaponComponent>(self.weapon, |weapon| {
                let WeaponCell { charge, .. } = weapon.cell.as_mut().unwrap();
                *charge = heat / 5.0;
            }),
            _ => {}
        }
    }

    fn fire(&mut self) {
        self.stage.frame_firing(FrameShots {
            weapon: &[shot(self.pawn, "inner")],
            ..Default::default()
        });
        self.record();
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.stage.frame();
            self.record();
        }
    }

    fn record(&mut self) {
        let first_person = self.stage.glow.first_person().unwrap().strength();
        self.shown
            .push([first_person, self.stage.mount(self.pawn, 0)]);
    }
}

#[test]
fn a_glow_a_charge_builds_on_is_exactly_what_it_is_alone() {
    let forms: [fn() -> EntityTypeDescriptor; 7] = [
        || heat_weapon("inner", None),
        // A finite glow and a looping one, each on the latch's own clock.
        || heat_weapon("inner", Some(ramp(0.5, Some(1)))),
        || heat_weapon("inner", Some(ramp(0.7, None))),
        || warming("inner", RIFLE),
        || cell_weapon("inner"),
        || weapon("inner", Some(UnchargedGlow::Plain(ramp(0.7, None)).into())),
        || {
            weapon(
                "inner",
                Some(UnchargedGlow::Plain(ramp(0.7, Some(2))).into()),
            )
        },
    ];
    for (form, inner) in forms.into_iter().enumerate() {
        for client in [false, true] {
            let case = format!("form {form}, client {client}");
            let alone = Scene::play(inner(), client, None).shown;
            let first_person: Vec<f32> = alone.iter().map(|[shown, _]| *shown).collect();
            assert!(swing(&first_person) > 0.3, "{case}: {first_person:?}");

            let nested = Scene::play(charging(inner(), FULL), client, None).shown;
            assert_eq!(nested, alone, "{case}: no charge held");
            let full = Scene::play(charging(inner(), FULL), client, Some(60)).shown;
            assert!(full.iter().flatten().all(|&shown| shown == FULL), "{case}");
            let half = Scene::play(charging(inner(), FULL), client, Some(30)).shown;
            for (half, alone) in half.iter().flatten().zip(alone.iter().flatten()) {
                assert!((half - (alone + FULL) / 2.0).abs() < 1e-5, "{case}");
            }
        }
    }
}

// The latch of a nested glow is watched while its weapon is put away, as an
// un-nested one is: nothing else asks this of the declaration.
#[test]
fn the_overheated_glow_is_seen_through_the_charge_over_it() {
    for (overheated, plays) in [(Some(steady(1.0)), true), (None, false)] {
        let nested = charging(heat_weapon("inner", overheated), FULL);
        let glow = nested.weapon.unwrap().glow.unwrap();
        assert_eq!(plays_overheated(&glow), plays);
    }
}

// A weapon lying in the world holds no charge and no heat of its own.
#[test]
fn a_nested_glow_in_the_world_shows_its_inner_rest() {
    use postretro_entities::provenance::DescriptorSpawnPath;
    let mut stage = Stage::unlimited(vec![charging(cell_weapon("inner"), FULL)]);
    let dropped = stage.spawn_mesh(MeshComponent::stateless(MODEL.to_owned()));
    stage.provenance(dropped, "inner", DescriptorSpawnPath::MapPlacement);
    stage.frame();
    assert_eq!(stage.body(dropped), 1.0, "a full cell");
}
