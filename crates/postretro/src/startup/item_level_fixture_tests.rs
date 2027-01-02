//! A mod of medkits, shells and guns on a compiled level: what the item-point
//! tests install, walk through and count.
//! See: context/lib/testing_guide.md · context/lib/items.md §3

use glam::Vec3;
use postretro_entities::components::health::{HealthComponent, set_health_absolute};
use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::{AmmoReserve, ComponentKind, DescriptorProvenance, EntityId, Transform};
use postretro_level_loader::LevelWorld;

use super::level_host::Level;
use super::map_groups_test_map::RoomMap;

/// The mod's entities, and the store and reactions its events count with. A
/// resource nothing else gives is a per-player tally.
const MOD_TS: &str = r#"
import {
  activation, becomes, ceases, defineEntity, defineImpactEvent, defineMod, defineReaction,
  defineResource, defineStore, defineStrike, getGameState, pickedUp, players, read, shotFired,
  updateState,
} from "postretro";
import type { PlayerEventParams, WeaponEntityDescriptor } from "postretro";

const { player } = getGameState();
const shells = defineResource({ max: 999 });
const tokens = defineResource({ max: 999 });
const ofOne = defineResource({ max: 999 });

const medkit = defineEntity({
  canonicalName: "medkit",
  components: { touchable: { gives: [player.health.amount(25)], radius: 0.5 } },
});
const shellBox = defineEntity({
  canonicalName: "shell_box",
  components: { touchable: { gives: [shells.amount(8)], radius: 0.5 } },
});
const shot = { trigger: "press", recoveryMs: 50, steps: [activation.shot()] } as const;
const shotgun = defineEntity({
  canonicalName: "shotgun",
  components: {
    weapon: { damage: 1, range: 64, pelletCount: 8, spreadDegrees: 5, resolution: "hitscan", primary: shot },
    touchable: { mode: "auto", radius: 0.5 },
  },
});
const burstRifle = defineEntity({
  canonicalName: "burst_rifle",
  components: {
    weapon: {
      damage: 1, range: 64, resolution: "hitscan",
      primary: {
        trigger: "press", recoveryMs: 50,
        steps: [activation.shot(), activation.wait(50), activation.shot(), activation.wait(50), activation.shot()],
      },
    },
    touchable: { mode: "auto", radius: 0.5 },
  },
});
const swing = defineStrike({ arc: 60, swingMs: 50 });
const knife = defineEntity({
  canonicalName: "knife",
  components: {
    weapon: {
      resolution: "melee", damage: 1, range: 1.5,
      primary: { trigger: "press", recoveryMs: 50, steps: [swing] },
    },
    touchable: { mode: "auto", radius: 0.5 },
  },
});
const emptyGun = defineEntity({
  canonicalName: "empty_gun",
  components: {
    weapon: {
      damage: 1, range: 64, resolution: "hitscan", primary: shot,
      ammo: { resource: shells },
    },
    touchable: { mode: "auto", radius: 0.5 },
  },
});

const standsStill = {
  initial: "idle", moveSpeed: 3, transitions: {},
  activities: { idle: { animation: "idle", motion: "hold" } },
} as const;
const body = (loadout: WeaponEntityDescriptor[]) => defineEntity({
  canonicalName: "player",
  components: {
    health: { max: 100 },
    inventory: { loadout, slots: 6 },
    movement: {
      capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 },
      ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 10, stepHeight: 0.3 },
      air: { forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0 },
      fall: { terminalVelocity: 40 },
    },
  },
});
const base = {
  id: "item-points", name: "Item Points", version: "0.1.0",
  resources: [shells, tokens, ofOne],
};
const items = [medkit, shellBox, shotgun, burstRifle, knife, emptyGun];
"#;

/// The mod, bundled, with `rest` after its entities: what it exports.
pub(super) fn mod_with(rest: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("start-script.ts");
    std::fs::write(&entry, format!("{MOD_TS}\n{rest}")).unwrap();
    postretro_script_compiler::bundle_entry(&entry).expect("the mod bundles")
}

/// The mod with an empty-handed player and `keys` beside its manifest's own.
pub(super) fn mod_of(keys: &str) -> String {
    mod_with(&format!(
        "export default defineMod({{ ...base, entities: [...items, body([])], {keys} }});"
    ))
}

pub(super) fn install(source: &str, world: LevelWorld) -> Level {
    Level::install_mod("start-script.js", source, world, false)
}

/// Put an entity of `classname` with `keys` at map `x`, `y`, on the floor.
pub(super) fn place(map: &mut RoomMap, classname: &str, [x, y]: [i32; 2], keys: &[(&str, &str)]) {
    let origin = format!("{x} {y} 32");
    let own = [("classname", classname), ("origin", origin.as_str())];
    map.entity(&[&own[..], keys].concat(), "");
}

/// How many of `name` lie in the world for somebody to take.
pub(super) fn standing(level: &Level, name: &str) -> usize {
    let registry = level.ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::Touchable)
        .filter(|&(id, _)| {
            !registry
                .is_marked_for_end_of_frame_removal(id)
                .unwrap_or(true)
                && registry
                    .get_component::<DescriptorProvenance>(id)
                    .is_ok_and(|provenance| provenance.canonical_name == name)
        })
        .count()
}

/// The one item point tagged `tag`.
pub(super) fn point(level: &Level, tag: &str) -> EntityId {
    let registry = level.ctx.registry.borrow();
    let found: Vec<EntityId> = registry
        .query_by_component_and_tag(ComponentKind::ItemSpawn, Some(tag))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(found.len(), 1, "one item point tagged `{tag}`");
    found[0]
}

pub(super) fn component(level: &Level, point: EntityId) -> ItemSpawnComponent {
    let registry = level.ctx.registry.borrow();
    registry
        .get_component::<ItemSpawnComponent>(point)
        .unwrap()
        .clone()
}

/// Whether the point's item is there.
pub(super) fn holds(level: &Level, point: EntityId) -> bool {
    postretro_sim::item_spawner::item_remains_on_point(
        &level.ctx.registry.borrow(),
        component(level, point).active_item,
    )
}

/// Where nothing lies.
pub(super) const AWAY: [i32; 2] = [-32, -160];

/// Where what is put down at `AWAY` comes to rest: a metre ahead, out of reach.
pub(super) const PUT_DOWN: [i32; 2] = [8, -160];

/// Stand the player at map `x`, `y`.
pub(super) fn stand_on(level: &Level, [x, y]: [i32; 2]) {
    let metres = super::map_groups_test_map::METRES_PER_MAP_UNIT;
    let floor = level.position().y;
    let mut registry = level.ctx.registry.borrow_mut();
    let mut transform = *registry.get_component::<Transform>(level.pawn).unwrap();
    transform.position = Vec3::new(-y as f32 * metres, floor, -x as f32 * metres);
    registry.set_component(level.pawn, transform).unwrap();
}

/// `fire`, as a trigger or a script does it.
pub(super) fn fire(level: &Level, point: EntityId) {
    let session = level.app.session.as_ref().unwrap();
    postretro_sim::item_spawner::fire_item_spawn_member(
        &mut level.ctx.registry.borrow_mut(),
        point,
        &session.scripting.spawn_context,
    );
}

/// How many frames run before the point's item is there again, out of `most`.
pub(super) fn frames_until_back(level: &mut Level, point: EntityId, most: usize) -> Option<usize> {
    (1..=most).find(|_| {
        level.frame();
        holds(level, point)
    })
}

pub(super) fn set_health(level: &Level, health: f32) {
    set_health_absolute(&mut level.ctx.registry.borrow_mut(), level.pawn, health);
}

pub(super) fn health(level: &Level) -> f32 {
    let registry = level.ctx.registry.borrow();
    registry
        .get_component::<HealthComponent>(level.pawn)
        .unwrap()
        .current
}

/// How much of `resource` the player carries.
pub(super) fn carried(level: &Level, resource: &str) -> u32 {
    let registry = level.ctx.registry.borrow();
    registry
        .get_component::<AmmoReserve>(level.pawn)
        .map_or(0, |reserve| reserve.available(resource))
}

/// How many weapons of `name` the player carries.
pub(super) fn carries(level: &Level, name: &str) -> usize {
    let registry = level.ctx.registry.borrow();
    let inventory = registry
        .get_component::<postretro_entities::components::inventory::Inventory>(level.pawn)
        .unwrap();
    inventory
        .wieldables
        .iter()
        .flatten()
        .filter(|&&held| {
            registry
                .get_component::<DescriptorProvenance>(held)
                .is_ok_and(|provenance| provenance.canonical_name == name)
        })
        .count()
}
