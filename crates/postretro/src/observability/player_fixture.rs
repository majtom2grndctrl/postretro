// Test fixture: a player on a wide floor, driven through whole headless ticks
// by a runspec's commands. No map, no mod and no adapter.
// See: context/lib/testing_guide.md

use glam::{Quat, Vec3};
use postretro_collision::EnvironmentVolumes;
use postretro_combat_model::FluidMovementTable;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, ScriptCtx, Transform};
use postretro_foundation::{
    PlayerMovementComponent, ProjectileBodyVisual, ProjectileDescriptor, ProjectileVisual,
    ResolutionMode, WeaponDescriptor,
};
use serde_json::json;

use super::tick_loop::{TICK_DT, TickInputs, TickLoop};
use super::{CommandEntry, parse_runspec};
use crate::App;
use crate::collision::CollisionWorld;
use crate::kinematic_mover::MoverTickStateTable;
use crate::scene_presentation::PresentationState;
use crate::sim::TickEvents;
use crate::viewmodel::test_support::weapon_viewmodel_descriptor;

/// A level load sets it; until one does it is NaN.
pub(super) const GRAVITY: f32 = -15.24;

pub(super) fn wide_floor() -> CollisionWorld {
    CollisionWorld::from_triangles_for_test(
        [(-90.0, -90.0), (90.0, -90.0), (90.0, 90.0), (-90.0, 90.0)]
            .map(|(x, z)| Vec3::new(x, 0.0, z))
            .to_vec(),
        vec![[0, 2, 1], [0, 3, 2]],
    )
}

/// The local player at rest on a wide floor, spawned facing `yaw`.
pub(super) fn player_facing(yaw: f32) -> (App, EntityId) {
    let mut app = crate::startup::lifecycle::tests::test_app();
    app.collision_world = wide_floor();
    let ctx = script_ctx(&app);
    ctx.gravity.set(GRAVITY);
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.spawn(Transform {
        position: Vec3::new(0.0, 1.3, 0.0),
        rotation: Quat::from_rotation_y(yaw),
        ..Transform::default()
    });
    let descriptor = crate::tests::minimal_player_descriptor();
    registry
        .set_component(pawn, PlayerMovementComponent::from_descriptor(&descriptor))
        .unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();
    drop(registry);
    (app, pawn)
}

pub(super) fn script_ctx(app: &App) -> ScriptCtx {
    let session = app.session.as_ref().expect("the app has a session");
    session.scripting.script_ctx.clone()
}

/// A press-to-fire hitscan weapon that reaches across the floor.
pub(super) fn gun(edit: impl FnOnce(&mut WeaponDescriptor)) -> WeaponDescriptor {
    let mut weapon = weapon_viewmodel_descriptor("gun", None, None)
        .weapon
        .expect("a weapon");
    weapon.range = 50.0;
    edit(&mut weapon);
    weapon
}

/// A [`gun`] that launches a rocket slow enough to outlive a test.
pub(super) fn launcher(edit: impl FnOnce(&mut WeaponDescriptor)) -> WeaponDescriptor {
    gun(|weapon| {
        weapon.resolution = ResolutionMode::Projectile;
        weapon.projectile = Some(ProjectileDescriptor {
            speed: 6.0,
            radius: 0.05,
            lifetime_ms: 60_000.0,
            visual: ProjectileVisual {
                body: ProjectileBodyVisual::Model {
                    model: "rocket".into(),
                    glow: None,
                },
                trail: None,
                light: None,
                impact_light: None,
            },
            ghost: false,
        });
        edit(weapon);
    })
}

/// The one rocket in flight, where it is and where it heads.
pub(super) fn rocket(registry: &EntityRegistry) -> Option<(Vec3, Vec3)> {
    let mut rockets = registry.iter_with_kind(ComponentKind::Projectile);
    let (id, _) = rockets.next()?;
    assert!(rockets.next().is_none(), "one rocket at a time");
    let at = registry.get_component::<Transform>(id).ok()?.position;
    let rocket = registry.get_component::<ProjectileComponent>(id).ok()?;
    Some((at, Vec3::from_array(rocket.direction)))
}

/// Puts `weapon` in `slot`, counted from 0, as a pickup would.
pub(super) fn give(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    slot: usize,
    weapon: &WeaponDescriptor,
) {
    let entity = registry.spawn(Transform::default());
    registry
        .set_component(entity, WeaponComponent::from_descriptor(weapon))
        .unwrap();
    let mut inventory = registry
        .get_component::<Inventory>(pawn)
        .cloned()
        .unwrap_or_default();
    inventory.wieldables[slot] = Some(entity);
    registry.set_component(pawn, inventory).unwrap();
}

pub(super) fn commands(entries: serde_json::Value) -> Vec<CommandEntry> {
    let runspec = json!({ "map": "unused.prl", "ticks": 60, "commands": entries });
    parse_runspec(&runspec.to_string())
        .expect("valid commands")
        .commands
}

/// Runs `ticks` ticks as a batch run does. `ended` sees each once it has run.
pub(super) fn run_ticks(
    app: &mut App,
    commands: &[CommandEntry],
    ticks: u32,
    mut ended: impl FnMut(u32, &TickLoop<'_>, &ScriptCtx),
) {
    drive(
        app,
        commands,
        ticks,
        |_| {},
        |tick, tick_loop, _, _, inputs| ended(tick, tick_loop, inputs.script_ctx),
    );
}

/// [`run_ticks`] as a capture run does, handing `ended` each tick before the
/// animation clock moves on, as the run's own end of it takes it.
#[cfg(feature = "capture")]
pub(super) fn run_presented_ticks(
    app: &mut App,
    commands: &[CommandEntry],
    ticks: u32,
    mut ended: impl FnMut(super::capture_run::SimulatedTick<'_>, &mut PresentationState, TickInputs<'_>),
) {
    drive(
        app,
        commands,
        ticks,
        |inputs| inputs.presents = true,
        |tick, tick_loop, events, presentation, inputs| {
            ended(tick_loop.simulated(tick, events), presentation, inputs);
        },
    );
}

fn drive(
    app: &mut App,
    commands: &[CommandEntry],
    ticks: u32,
    set_up: impl FnOnce(&mut TickInputs<'_>),
    mut ended: impl FnMut(u32, &TickLoop<'_>, &TickEvents, &mut PresentationState, TickInputs<'_>),
) {
    let session = app.session.as_mut().expect("the app has a session");
    let script_ctx = session.scripting.script_ctx.clone();
    let environment_volumes = EnvironmentVolumes::empty();
    let environment_fluids = FluidMovementTable::default();
    let mut inputs = TickInputs {
        commands,
        records_events: false,
        #[cfg(feature = "capture")]
        presents: false,
        script_ctx: &script_ctx,
        collision_world: &app.collision_world,
        hit_zone_store: &session.hit_zone_store,
        mesh_clip_tables: &session.mesh_clip_tables,
        nav_graph: None,
        environment_volumes: &environment_volumes,
        environment_fluids: &environment_fluids,
        mover_colliders: &[],
    };
    set_up(&mut inputs);
    let mut mover_tick_states = MoverTickStateTable::default();
    let mut tick_loop = TickLoop::new(
        inputs,
        &mut session.scripting,
        &mut session.progress_tracker,
        &mut mover_tick_states,
    );
    for tick in 0..ticks {
        let events = tick_loop.run_tick(tick, &mut app.presentation);
        ended(tick, &tick_loop, &events, &mut app.presentation, inputs);
        app.presentation.anim_time += f64::from(TICK_DT);
    }
}
