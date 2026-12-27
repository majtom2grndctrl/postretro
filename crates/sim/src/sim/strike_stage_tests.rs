// A host wielder's strike over live bodies: what it covers, what stops it, and
// whom it may hurt.
// See: context/lib/entity_model.md §5, §Components (Weapon vocabulary)

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use glam::{Quat, Vec3};
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    EntityId, EntityRegistry, FriendlyFireDispatch, FriendlyFireRowDescriptor,
    LifeStatesDescriptor, LiveFriendlyFire, NpcBody, NpcLifeStateProfile, ScriptCtx, Transform,
    WeaponDescriptor,
};
use postretro_foundation::{ActivationInput, ActivationLane, ActivationToken, DeclaredStrike};
use postretro_level_format::surface_class::TextureSurface;
use serde_json::json;

use super::allegiance_tests::{DRONE_FACTION, SHOOTER_FACTION, drone_table, set_faction};
use super::tests::{idle_brain, trigger_movement};
use super::weapon_stage::run_local_weapon_command_with_content;
use crate::collision::moving::{CombinedCollisionWorld, MoverCollider};
use crate::collision::test_movers::{DoorPoses, door_slab, surfaced_door_slab};
use crate::collision::test_surfaces::{
    SurfacedLevel, blind_glass, fence, glass, shot_through_glass, stopping_fence,
};
use crate::collision::{CollisionWorld, MovingBody};
use crate::emission::{Emitter, WeaponEmission};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::EnvironmentView;
use crate::weapon::execution::ActivationCommand;
use crate::weapon::tests::head_zone_store;
use crate::weapon::{FireButtonState, WeaponFireCommand};

mod lookup;
mod push;
mod window;

const RELEASED: FireButtonState = FireButtonState {
    pressed: false,
    active: false,
};
const START: u32 = 100;
const DOOR: u32 = 7;
/// `trigger_movement`'s eye and feet about a pawn at the origin.
const EYE_HEIGHT: f32 = 0.5;
const FEET: f32 = -1.2;
const HEALTH: f32 = 100.0;
const DAMAGE: f32 = 5.0;

/// A two metre blade whose `primary` is `strikes`, on a press.
fn blade(strikes: serde_json::Value) -> WeaponDescriptor {
    serde_json::from_value::<WeaponDescriptor>(json!({
        "damage": DAMAGE, "range": 2.0, "resolution": "melee",
        "primary": { "trigger": "press", "recoveryMs": 0, "steps": strikes },
        "lowerMs": 0, "raiseMs": 0,
    }))
    .expect("the blade parses")
    .validate()
    .expect("the blade validates")
}

/// One 90 degree strike that hits on its start tick.
fn chop() -> WeaponDescriptor {
    blade(json!([{ "kind": "strike", "name": "chop", "arc": 90 }]))
}

/// A pawn at the origin facing -Z with a blade, and what stands about it.
struct Arena {
    registry: Rc<RefCell<EntityRegistry>>,
    pawn: EntityId,
    weapon: EntityId,
    world: CollisionWorld,
    movers: Vec<MoverCollider>,
    poses: DoorPoses,
    zones: HitZoneStore,
    tick: u32,
    yaw: f32,
    pitch: f32,
}

impl Arena {
    fn new(blade: &WeaponDescriptor) -> Self {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        registry.set_component(pawn, trigger_movement()).unwrap();
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(weapon, WeaponComponent::from_descriptor(blade))
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(pawn, inventory).unwrap();
        Self {
            registry: Rc::new(RefCell::new(registry)),
            pawn,
            weapon,
            world: CollisionWorld::new(),
            movers: Vec::new(),
            poses: DoorPoses::default(),
            zones: HitZoneStore::new(),
            tick: START,
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    fn behind(mut self, level: SurfacedLevel) -> Self {
        self.world = level.build();
        self
    }

    fn aim_direction(&self) -> Vec3 {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(self.pitch) * Vec3::NEG_Z
    }

    /// A cube `half` a side that takes damage and knockback.
    fn body_of(&self, position: Vec3, half: f32) -> EntityId {
        spawn_cube(&mut self.registry.borrow_mut(), position, half)
    }

    fn body(&self, position: Vec3) -> EntityId {
        self.body_of(position, 0.25)
    }

    fn move_to(&self, body: EntityId, position: Vec3) {
        move_to(&mut self.registry.borrow_mut(), body, position);
    }

    fn health(&self, body: EntityId) -> f32 {
        health(&self.registry.borrow(), body)
    }

    fn hurt(&self, body: EntityId) -> bool {
        self.health(body) < HEALTH
    }

    fn velocity(&self, body: EntityId) -> Vec3 {
        self.registry
            .borrow()
            .get_component::<PlayerMovementComponent>(body)
            .unwrap()
            .velocity
    }

    /// Run the next tick's weapon command, the attack `pressed` or let go.
    fn step(&mut self, pressed: bool) -> Vec<WeaponEmission> {
        self.step_under(pressed, LiveFriendlyFire::engine_defaults(), &mut |_| {})
    }

    fn step_under(
        &mut self,
        pressed: bool,
        friendly_fire: LiveFriendlyFire<'_>,
        on_impact: &mut impl FnMut(&mut EntityRegistry),
    ) -> Vec<WeaponEmission> {
        self.step_with(Default::default(), pressed, friendly_fire, on_impact)
    }

    fn step_with(
        &mut self,
        input: ActivationInput,
        pressed: bool,
        friendly_fire: LiveFriendlyFire<'_>,
        on_impact: &mut impl FnMut(&mut EntityRegistry),
    ) -> Vec<WeaponEmission> {
        let button = FireButtonState {
            pressed,
            active: pressed,
        };
        let command = WeaponFireCommand {
            button,
            aim_origin: Vec3::Y * EYE_HEIGHT,
            aim_direction: self.aim_direction(),
            can_fire: true,
        };
        let result = run_local_weapon_command_with_content(
            &self.registry,
            Some(self.pawn),
            false,
            &[],
            None,
            None,
            &command,
            false,
            &CombinedCollisionWorld::new(
                &self.world,
                &self.movers,
                &self.poses,
                MovingBody::Nobody,
            ),
            EnvironmentView::level_only(0.0),
            &self.zones,
            friendly_fire,
            0.0,
            1.0 / 60.0,
            on_impact,
            Some(Default::default()),
            Some(ActivationCommand {
                tick: self.tick,
                pawn: self.pawn.to_raw(),
                real_command: true,
                input,
                controller_starts: true,
                primary: button,
                secondary: RELEASED,
            }),
            false,
        );
        self.tick += 1;
        result.weapon_events
    }
}

fn spawn_cube(registry: &mut EntityRegistry, position: Vec3, half: f32) -> EntityId {
    let body = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry.set_component(body, cube_health(half)).unwrap();
    registry.set_component(body, trigger_movement()).unwrap();
    body
}

fn cube_health(half: f32) -> HealthComponent {
    HealthComponent {
        max: HEALTH,
        current: HEALTH,
        hitbox: Some(Hitbox {
            half_extents: Vec3::splat(half),
            offset: Vec3::ZERO,
        }),
        death_handled: false,
        pending_kill_credit: None,
        zone_multipliers: Default::default(),
        contributor_ledger: Default::default(),
    }
}

fn move_to(registry: &mut EntityRegistry, body: EntityId, position: Vec3) {
    let mut transform = *registry.get_component::<Transform>(body).unwrap();
    transform.position = position;
    registry.set_component(body, transform).unwrap();
}

fn health(registry: &EntityRegistry, body: EntityId) -> f32 {
    registry
        .get_component::<HealthComponent>(body)
        .unwrap()
        .current
}

/// Ahead, with a quarter metre between the body and the blade's reach.
const AHEAD: Vec3 = Vec3::new(0.0, 0.0, -1.5);

#[test]
fn a_swing_hits_a_body_ahead_and_none_behind_past_reach_or_outside_the_arc() {
    let mut arena = Arena::new(&chop());
    let ahead = arena.body(AHEAD);
    let misses = [
        ("behind", -AHEAD),
        ("past reach", Vec3::new(0.0, 0.0, -2.3)),
        ("beside", Vec3::new(1.5, 0.0, 0.0)),
        ("just outside the edge", Vec3::new(1.4, 0.0, -0.8)),
    ]
    .map(|(what, place)| (what, arena.body(place)));
    arena.step(true);
    assert_eq!(arena.health(ahead), HEALTH - DAMAGE);
    for (what, body) in misses {
        assert!(!arena.hurt(body), "{what}");
    }
}

#[test]
fn reach_is_measured_in_three_dimensions_from_the_body_line() {
    let mut arena = Arena::new(&chop());
    let floor_above = arena.body(Vec3::new(0.0, EYE_HEIGHT + 2.5, -0.5));
    let on_a_step = arena.body(Vec3::new(0.3, EYE_HEIGHT + 0.6, -1.4));
    let at_the_feet = arena.body(Vec3::new(-0.3, FEET + 0.2, -1.4));
    arena.step(true);
    assert!(!arena.hurt(floor_above), "a floor up");
    assert!(arena.hurt(on_a_step), "on a low step");
    assert!(arena.hurt(at_the_feet), "as near the feet as the eye");
}

#[test]
fn a_surface_that_stops_shots_blocks_a_swing_and_one_that_passes_them_does_not() {
    for (surface, passes) in [
        (TextureSurface::Opaque, false),
        (glass(), false),
        (blind_glass(), false),
        (stopping_fence(), false),
        (fence(), true),
        (shot_through_glass(), true),
    ] {
        let pane = SurfacedLevel::default().with_pane(Vec3::NEG_Z, 0.8, 0.1, surface);
        let mut arena = Arena::new(&chop()).behind(pane);
        let target = arena.body(AHEAD);
        arena.step(true);
        assert_eq!(arena.hurt(target), passes, "a pane of {surface:?}");
    }
}

#[test]
fn a_closed_mover_blocks_a_swing_and_an_open_or_cutout_one_does_not() {
    let across = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    for (door, foot, reaches) in [
        (door_slab(DOOR, 0.05, 3.0, 2.0), -1.5, false),
        (door_slab(DOOR, 0.05, 3.0, 2.0), 5.0, true),
        (
            surfaced_door_slab(DOOR, 0.05, 3.0, 2.0, fence()),
            -1.5,
            true,
        ),
    ] {
        let mut arena = Arena::new(&chop());
        arena.movers = vec![door];
        arena.poses = DoorPoses::default().place(DOOR, Vec3::new(0.0, foot, -0.9), across);
        let target = arena.body(AHEAD);
        arena.step(true);
        assert_eq!(arena.hurt(target), reaches, "its foot at {foot}");
    }
}

#[test]
fn a_body_between_does_not_shield_the_one_behind_it() {
    let mut arena = Arena::new(&chop());
    let front = arena.body(Vec3::new(0.0, 0.0, -0.8));
    let behind = arena.body(AHEAD);
    arena.step(true);
    assert!(arena.hurt(front) && arena.hurt(behind));
}

/// What one swing by a squad member did to a drone under `row`.
struct Struck {
    health: f32,
    velocity: Vec3,
    ledger_entries: usize,
    settled: usize,
    dispatches: usize,
}

fn strike_faction(faction: f32, row: FriendlyFireRowDescriptor) -> Struck {
    let mut arena = Arena::new(&chop());
    {
        let mut registry = arena.registry.borrow_mut();
        let mut weapon = registry
            .get_component::<WeaponComponent>(arena.weapon)
            .unwrap()
            .clone();
        weapon.knockback = Some(
            serde_json::from_value(json!({ "speed": 6.0, "upwardBias": 0.0 }))
                .expect("a push parses"),
        );
        registry.set_component(arena.weapon, weapon).unwrap();
    }
    let target = arena.body(AHEAD);
    {
        let mut registry = arena.registry.borrow_mut();
        set_faction(&mut registry, arena.pawn, SHOOTER_FACTION);
        set_faction(&mut registry, target, faction);
    }
    let table = drone_table(row);
    let mut settled = 0;
    arena.step_under(
        true,
        LiveFriendlyFire::with_empty_overlay(&table),
        &mut |_| settled += 1,
    );
    let velocity = arena.velocity(target);
    let mut registry = arena.registry.borrow_mut();
    let taken = registry.get_component::<HealthComponent>(target).unwrap();
    Struck {
        health: taken.current,
        velocity,
        ledger_entries: taken.contributor_ledger.entries().len(),
        settled,
        dispatches: registry.take_impact_dispatches().len(),
    }
}

#[test]
fn a_swing_passes_a_body_its_row_protects_and_hits_one_the_row_lets_it_hurt() {
    let row = |damage, dispatch| FriendlyFireRowDescriptor {
        damage,
        knockback: None,
        dispatch,
        shots: None,
    };
    let full = || row(1.0, None);
    let protected = [
        ("a teammate", strike_faction(SHOOTER_FACTION, full())),
        (
            "a drone the row spares",
            strike_faction(DRONE_FACTION, row(0.0, Some(FriendlyFireDispatch::None))),
        ),
    ];
    for (who, struck) in protected {
        assert_eq!(struck.health, HEALTH, "{who}");
        assert_eq!(struck.velocity, Vec3::ZERO, "{who}");
        assert_eq!(struck.ledger_entries, 0, "{who}");
        assert_eq!((struck.settled, struck.dispatches), (0, 0), "{who}");
    }
    let struck = strike_faction(DRONE_FACTION, full());
    assert_eq!(struck.health, HEALTH - DAMAGE);
    assert!(struck.velocity.z < 0.0, "pushed away: {}", struck.velocity);
    assert_eq!(struck.ledger_entries, 1);
    assert_eq!((struck.settled, struck.dispatches), (1, 1));
}

/// A corpse shots pass and one they stop.
fn corpse_states() -> LifeStatesDescriptor {
    let corpse = |shots_pass| NpcLifeStateProfile {
        body: NpcBody::Corpse,
        shots_pass,
        splash_pass: false,
    };
    let ctx = ScriptCtx::new();
    let mut data = ctx.data_registry.borrow_mut();
    data.default_npc_life_states = Some(LifeStatesDescriptor {
        initial: "alive".into(),
        states: Default::default(),
        npc_states: BTreeMap::from([
            ("alive".into(), NpcLifeStateProfile::default()),
            ("limp".into(), corpse(true)),
            ("solid".into(), corpse(false)),
        ])
        .into(),
        rejoin: Default::default(),
        state_ids: Default::default(),
        table_revision: 0,
    });
    // Names every state's id, which a bound NPC reads.
    data.rebuild_life_state_table();
    data.default_npc_life_states.clone().unwrap()
}

#[test]
fn a_swing_reads_a_corpses_shots_rule() {
    for (state, hit) in [("limp", false), ("solid", true)] {
        let mut arena = Arena::new(&chop());
        let corpse = arena.body(AHEAD);
        {
            let mut registry = arena.registry.borrow_mut();
            registry
                .remove_component::<PlayerMovementComponent>(corpse)
                .unwrap();
            let brain: BrainComponent = idle_brain();
            registry.set_component(corpse, brain).unwrap();
            registry.bind_npc_life_states(corpse, Some(&corpse_states()), None);
            assert!(registry.enter_npc_life_state(corpse, state));
        }
        arena.step(true);
        assert_eq!(arena.hurt(corpse), hit, "{state}");
    }
}

#[test]
fn a_swing_aimed_at_the_head_takes_its_multiplier_and_one_off_it_the_plain_amount() {
    // The ball of the head fills its body's volume but for the corners.
    for (pitch, multiplier) in [(0.0, 3.0), (-60.0_f32, 1.0)] {
        let mut arena = Arena::new(&chop());
        arena.zones = head_zone_store("mob", 0.25);
        arena.pitch = pitch.to_radians();
        let target = arena.body(Vec3::new(0.0, EYE_HEIGHT, -1.5));
        // Nearer, and on the same line: it takes no zone from the one behind.
        let before = arena.body(Vec3::new(0.0, EYE_HEIGHT, -0.8));
        {
            let mut registry = arena.registry.borrow_mut();
            let mut health = cube_health(0.25);
            health.zone_multipliers.insert("head".into(), 3.0);
            registry.set_component(target, health).unwrap();
            registry
                .set_component(target, MeshComponent::stateless("mob".into()))
                .unwrap();
        }
        arena.step(true);
        assert_eq!(
            arena.health(target),
            HEALTH - DAMAGE * multiplier,
            "{pitch}"
        );
        assert_eq!(arena.health(before), HEALTH - DAMAGE, "{pitch}");
    }
}
