// What a capture shows of the tick before it: whole ticks of a capture run,
// short of the renderer that draws them.
// See: context/lib/entity_model.md §5, §7d

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3};
use postretro_collision::EnvironmentVolumes;
use postretro_combat_model::FluidMovementTable;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::{
    AnimationState, BodyFrame, InterruptPolicy, MeshAnimation, MeshComponent,
};
use postretro_entities::components::statuses::StatusApplier;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::{
    HealthDescriptor, NamedReaction, PrimitiveDescriptor, ReactionDescriptor,
};
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{
    EntityId, NpcEventDescriptor, NpcEventSource, PoseInputs, ScriptCtx, SequenceStep,
    SequenceTarget, Transform,
};
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::status::parse_statuses;
use postretro_foundation::{
    ARM_GHOST_LINK, DescriptorError, GhostStyle, GhostStyleDescriptor, GhostStyleRegistry,
    PlayerMovementComponent,
};
use postretro_level_format::ghost_links::GhostMembers;
use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld};
use postretro_render_cpu::flash_limiter::{LimiterFrameInput, pack_limiter_frame};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
use postretro_visibility::VisibleCells;
use serde_json::json;

use super::advance::TICK_END;
use super::settle::SimulatedTick;
use crate::App;
use crate::collision::CollisionWorld;
use crate::ghost_links::app_test_fixtures::{LinkedApp, box_link};
use crate::kinematic_mover::MoverTickStateTable;
use crate::model_glow::GlowStage;
use crate::model_glow::visual_heat_tests::{RIFLE, warming};
use crate::observability::commands::camera_aim_at;
use crate::observability::npc_fixture::spawn_npc;
use crate::observability::tick_loop::{TICK_DT, TickInputs, TickLoop};
use crate::observability::{CommandEntry, parse_runspec};
use crate::scene_presentation::PresentationState;

/// Runs `ticks` ticks of `app` as a capture run does, and hands `drawn` what a
/// capture at each tick after 0 draws from.
fn run_ticks(
    app: &mut App,
    commands: &[CommandEntry],
    ticks: u32,
    mut drawn: impl FnMut(u32, &mut PresentationState, TickInputs<'_>),
) {
    run_simulated_ticks(app, commands, ticks, |simulated, presentation, inputs| {
        drawn(simulated.tick + 1, presentation, inputs);
    });
}

/// [`run_ticks`], handing `drawn` each tick as the run's frame is handed it.
fn run_simulated_ticks(
    app: &mut App,
    commands: &[CommandEntry],
    ticks: u32,
    mut drawn: impl FnMut(SimulatedTick<'_>, &mut PresentationState, TickInputs<'_>),
) {
    let session = app.session.as_mut().expect("the app has a session");
    let script_ctx = session.scripting.script_ctx.clone();
    let environment_volumes = EnvironmentVolumes::empty();
    let environment_fluids = FluidMovementTable::default();
    let inputs = TickInputs {
        commands,
        records_events: false,
        presents: true,
        script_ctx: &script_ctx,
        collision_world: &app.collision_world,
        hit_zone_store: &session.hit_zone_store,
        mesh_clip_tables: &session.mesh_clip_tables,
        nav_graph: None,
        environment_volumes: &environment_volumes,
        environment_fluids: &environment_fluids,
        mover_colliders: &[],
    };
    let mut mover_tick_states = MoverTickStateTable::default();
    let mut tick_loop = TickLoop::new(
        inputs,
        &mut session.scripting,
        &mut session.progress_tracker,
        &mut mover_tick_states,
    );
    for tick in 0..ticks {
        let events = tick_loop.run_tick(tick, &mut app.presentation);
        let simulated = tick_loop.simulated(tick, &events);
        drawn(simulated, &mut app.presentation, inputs);
        app.presentation.anim_time += f64::from(TICK_DT);
    }
}

fn one_cell_world() -> LevelWorld {
    LevelWorld::new_visibility_only(
        vec![CellData {
            bounds_min: Vec3::splat(-1000.0),
            bounds_max: Vec3::splat(1000.0),
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        }],
        Vec::new(),
        CellLocatorChild::Cell(0),
        Vec::new(),
        Vec::new(),
        false,
    )
    .expect("one-cell world")
}

/// Fires `reactions` by name, each when an NPC of its tag dies. The `slay`
/// primitive kills the NPCs it reaches.
fn react_to_deaths(app: &mut App, reactions: Vec<(&str, ReactionDescriptor)>) {
    let scripting = &mut app.session.as_mut().expect("a session").scripting;
    scripting
        .reaction_registry
        .register("slay", |registry, targets, _| {
            for &target in targets {
                assert!(registry.enter_npc_life_state(target, "dead"));
            }
            Ok(())
        });
    let ctx = &scripting.script_ctx;
    ctx.owner_slot_writes_enabled.set(true);
    let named = |tag: &str| format!("{tag} died");
    let events: Vec<_> = reactions
        .iter()
        .map(|(tag, _)| NpcEventDescriptor {
            tag: Some(tag.to_string()),
            source: NpcEventSource::EntersLifeState {
                state: "dead".into(),
            },
            fire: vec![named(tag)],
        })
        .collect();
    let reactions = reactions
        .into_iter()
        .map(|(tag, descriptor)| NamedReaction {
            name: named(tag),
            unnamed: false,
            descriptor,
        })
        .collect();
    let mut data = ctx.data_registry.borrow_mut();
    data.populate_level(reactions, Vec::new(), &[]);
    data.level_npc_events.extend(events);
}

/// The primitive `primitive` on everything tagged `tag`.
fn on_tag(primitive: &str, tag: &str) -> ReactionDescriptor {
    ReactionDescriptor::Primitive(PrimitiveDescriptor {
        primitive: primitive.to_string(),
        target: None,
        kind: None,
        tag: Some(tag.to_string()),
        on_complete: None,
        args: json!({}),
    })
}

const INSIDE: Vec3 = Vec3::new(2.0, 1.0, 0.0);

/// One disarmed link whose volume holds [`INSIDE`].
fn disarmed_link_app() -> LinkedApp {
    let mut world = one_cell_world();
    world.ghost_links.links = vec![box_link(
        4,
        (Vec3::new(0.0, 0.0, -5.0), Vec3::new(10.0, 4.0, 5.0)),
        (Vec3::ZERO, 0.0),
        (Vec3::new(-40.0, 0.0, 0.0), 0.0),
        false,
        GhostMembers::all(),
        "echo",
    )];
    let styles = GhostStyleRegistry::from_declarations(
        "test",
        [Ok::<_, DescriptorError>(GhostStyleDescriptor {
            name: "echo".to_string(),
            style: GhostStyle::FLOOR,
        })],
    );
    LinkedApp::new(&world, styles, &["wraith"])
}

/// Presents ghost links as a capture run does for `elapsed` seconds, and reads
/// how strongly `entity` shows through any.
fn ghost_strength(
    presentation: &mut PresentationState,
    ctx: &ScriptCtx,
    elapsed: f32,
    entity: EntityId,
) -> Option<f32> {
    let links = &mut presentation.ghost_links;
    links.step_elapsed(elapsed);
    let sources = links.single_player_sources();
    links.present_frame(ctx, sources, TICK_END);
    let ghost = links
        .members()
        .iter()
        .find(|member| member.entity == entity)?;
    Some(ghost.membership)
}

/// [`ghost_strength`] at each capture tick of a run, once `queued` has had its
/// say after the tick.
fn ghost_strengths(
    linked: &mut LinkedApp,
    entity: EntityId,
    ticks: u32,
    queued: impl Fn(u32),
) -> Vec<Option<f32>> {
    let ctx = linked.ctx.clone();
    let presentation = &mut linked.app.presentation;
    let mut strengths = vec![ghost_strength(presentation, &ctx, 0.0, entity)];
    run_ticks(&mut linked.app, &[], ticks, |capture, presentation, _| {
        queued(capture);
        presentation
            .ghost_links
            .record_after_fixed_tick(&ctx.registry.borrow(), None);
        strengths.push(ghost_strength(presentation, &ctx, TICK_DT, entity));
    });
    strengths
}

// An arm queued on tick k applies as tick k + 1 begins, so the ghost is
// first a member at k + 2 and ramps to full a quarter second after that.
#[test]
fn a_queued_arm_shows_its_ghost_from_the_tick_after_next() {
    const ARMED_ON: u32 = 3;
    let mut linked = disarmed_link_app();
    let wraith = linked.entity("wraith", INSIDE);
    let link = linked.link(0);
    let mut steps = SequencedPrimitiveRegistry::new();
    postretro_sim::ghost_link_commands::register_sequenced_ghost_link_primitives(
        &mut steps,
        linked.ctx.clone(),
    );
    let strengths = ghost_strengths(&mut linked, wraith, 24, |capture| {
        if capture == ARMED_ON + 1 {
            let arm = steps.get(ARM_GHOST_LINK).expect("registered");
            arm(link, &serde_json::Value::Null).expect("a valid step");
        }
    });
    let at = |after: u32| strengths[(ARMED_ON + after) as usize];
    assert_eq!(at(1), None, "queued, not applied");
    for (after, expected) in [(2, 0.0), (3, 1.0 / 15.0), (7, 1.0 / 3.0), (17, 1.0)] {
        let strength = at(after).expect("a member once armed");
        assert!((strength - expected).abs() < 1e-3, "{after}: {strength}");
    }
}

// A death after tick 0's simulation has its entry dispatched as tick 1 begins.
// Play applies what that queues on the same tick.
#[test]
fn an_arm_queued_as_a_tick_begins_applies_on_that_tick() {
    let mut linked = disarmed_link_app();
    let wraith = linked.entity("wraith", INSIDE);
    let link = linked.link(0);
    let ctx = linked.ctx.clone();
    let arm = ReactionDescriptor::Sequence(vec![SequenceStep {
        id: SequenceTarget::Entity(link),
        primitive: ARM_GHOST_LINK.to_string(),
        args: json!({}),
    }]);
    react_to_deaths(
        &mut linked.app,
        vec![
            ("first", on_tag("slay", "second")),
            ("second", on_tag("slay", "third")),
            ("third", arm),
        ],
    );
    let scripting = &mut linked.app.session.as_mut().expect("a session").scripting;
    postretro_sim::ghost_link_commands::register_sequenced_ghost_link_primitives(
        &mut scripting.sequence_registry,
        ctx.clone(),
    );
    let third = {
        let mut registry = ctx.registry.borrow_mut();
        let first = spawn_npc(&mut registry, "first");
        spawn_npc(&mut registry, "second");
        let third = spawn_npc(&mut registry, "third");
        assert!(registry.enter_npc_life_state(first, "dead"));
        third
    };
    let died = std::cell::Cell::new(None);
    let strengths = ghost_strengths(&mut linked, wraith, 3, |capture| {
        if died.get().is_none() && ctx.registry.borrow().npc_is_dead(third) {
            died.set(Some(capture));
        }
    });
    assert_eq!(died.get(), Some(1), "tick 0's reactions killed it");
    assert_eq!(strengths[1], None, "its entry waits for the next tick");
    assert!(
        strengths[2].is_some(),
        "armed as tick 1 began: {strengths:?}"
    );
}

// Play reads statuses after a tick's own reactions and before the removals that
// end its frame.
#[test]
fn a_frame_shows_the_statuses_left_before_its_removals() {
    let mut app = crate::startup::lifecycle::tests::test_app();
    react_to_deaths(
        &mut app,
        vec![
            ("first", on_tag("slay", "second")),
            ("second", on_tag("end", "glowing")),
        ],
    );
    let scripting = &mut app.session.as_mut().expect("a session").scripting;
    let ctx = scripting.script_ctx.clone();
    let mut registry = ctx.registry.borrow_mut();
    let statuses = json!([{
        "kind": "status", "name": "glowing", "damage": 0, "tickMs": 500,
        "presentation": { "emitter": {
            "kind": "billboard_emitter", "rate": 24.0, "spread": 0.2, "lifetime": 0.6,
            "velocity": [0.0, 1.5, 0.0], "buoyancy": 0.5, "drag": 0.5,
            "size_over_lifetime": [1.0], "opacity_over_lifetime": [1.0, 0.0],
            "color": [1.0, 1.0, 1.0], "sprite": "ember", "spin_rate": 0.0,
        } },
    }]);
    registry.set_defense_vocabulary(std::sync::Arc::new(DefenseVocabulary {
        statuses: parse_statuses(Some(&statuses), |_| None).expect("a valid status"),
        ..Default::default()
    }));
    let source = registry.intern_status_source("test");
    let [doused, removed] = [(); 2].map(|()| {
        let glowing = registry.spawn(Transform::default());
        let health = HealthComponent::from_descriptor(&HealthDescriptor {
            max: 10.0,
            hitbox: None,
            zone_multipliers: Default::default(),
            ..Default::default()
        });
        registry.set_component(glowing, health).unwrap();
        registry
            .set_tags(glowing, vec!["glowing".to_string()])
            .unwrap();
        registry.apply_status(glowing, 0, StatusApplier::Source(source), source, None);
        glowing
    });
    let first = spawn_npc(&mut registry, "first");
    spawn_npc(&mut registry, "second");
    assert!(registry.enter_npc_life_state(first, "dead"));
    drop(registry);
    scripting
        .reaction_registry
        .register("end", move |registry, _, _| {
            registry.clear_status(doused, 0);
            crate::impact_effects::despawn(registry, removed, None);
            Ok(())
        });
    let mut shown = Vec::new();
    run_ticks(&mut app, &[], 2, |_, presentation, _| {
        let gone = !ctx.registry.borrow().exists(removed);
        assert!(gone, "tick 0's frame ends with its removal");
        let attached = presentation.status_presentation.attached();
        shown.push(attached.iter().map(|one| one.entity).collect::<Vec<_>>());
    });
    assert_eq!(shown, [vec![removed], vec![]], "{doused:?} was doused");
}

/// The local player on a wide floor, with an animated body.
fn player_app() -> (App, EntityId) {
    let mut app = crate::startup::lifecycle::tests::test_app();
    app.collision_world = CollisionWorld::from_triangles_for_test(
        [(-90.0, -90.0), (90.0, -90.0), (90.0, 90.0), (-90.0, 90.0)]
            .map(|(x, z)| Vec3::new(x, 0.0, z))
            .to_vec(),
        vec![[0, 2, 1], [0, 3, 2]],
    );
    let scripting = &app.session.as_ref().expect("a session").scripting;
    // A level load sets it; until one does it is NaN.
    scripting.script_ctx.gravity.set(-15.24);
    let mut registry = scripting.script_ctx.registry.borrow_mut();
    let pawn = registry.spawn(Transform {
        position: Vec3::new(0.0, 1.3, 0.0),
        ..Transform::default()
    });
    let descriptor = crate::tests::minimal_player_descriptor();
    registry
        .set_component(pawn, PlayerMovementComponent::from_descriptor(&descriptor))
        .unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();
    let idle = AnimationState {
        clip: "idle".into(),
        looping: true,
        crossfade_ms: 0.0,
        interrupt: InterruptPolicy::Smooth,
        travel_speed: None,
        max_playback_rate: None,
        scale_with_speed: true,
        playback_rate: None,
        clip_index: Some(0),
        glow: None,
    };
    let animation = MeshAnimation::new(HashMap::from([("idle".into(), idle)]), "idle".into());
    let body = MeshComponent::animated("body".into(), animation).with_body_frame(BodyFrame::View);
    registry.set_component(pawn, body).unwrap();
    drop(registry);
    (app, pawn)
}

fn commands(entries: serde_json::Value) -> Vec<CommandEntry> {
    let runspec = json!({ "map": "unused.prl", "ticks": 60, "commands": entries });
    parse_runspec(&runspec.to_string())
        .expect("valid commands")
        .commands
}

/// The player's body as the scene hands it to the renderer: where it draws and
/// how it is posed.
fn drawn_body(
    presentation: &mut PresentationState,
    inputs: TickInputs<'_>,
    pawn: EntityId,
) -> (Mat4, PoseInputs) {
    presentation.mesh_render.collect_with_mirror(
        &inputs.script_ctx.registry.borrow(),
        &one_cell_world(),
        &VisibleCells::DrawAll,
        None,
        TICK_END,
        presentation.anim_time,
        inputs.mesh_clip_tables,
        Vec3::ZERO,
        inputs.hit_zone_store,
        &presentation.model_glow,
    );
    let body = presentation
        .mesh_render
        .instances()
        .iter()
        .find(|instance| instance.phase_seed == pawn.to_raw())
        .expect("the player's body is collected");
    (body.transform, body.pose_inputs.expect("an animated body"))
}

/// Whether `transform` points its model's `+Z` front along the view at `yaw`.
fn faces(transform: Mat4, yaw: f32) -> bool {
    let front = transform.transform_vector3(Vec3::Z).normalize();
    front.abs_diff_eq(Quat::from_rotation_y(yaw) * Vec3::NEG_Z, 1.0e-3)
}

// The pose a tick writes carries the aim that tick applied, so a capture shows
// an aim from the tick after the one it was authored on.
#[test]
fn player_body_instance_follows_the_applied_aim() {
    const AIMED_ON: u32 = 5;
    let (mut app, pawn) = player_app();
    let commands = commands(json!([
        { "tick": 0, "aim": { "origin": [0, 1, 0], "direction": [0, 0, -1] } },
        { "tick": AIMED_ON, "aim": { "origin": [0, 1, 0], "direction": [-3, -1, -4] } },
    ]));
    let (pitch, yaw) = camera_aim_at(&commands, AIMED_ON);
    assert!(pitch < -0.1 && yaw > 0.1, "off both axes: {pitch}, {yaw}");
    let mut bodies = vec![None];
    run_ticks(
        &mut app,
        &commands,
        AIMED_ON + 1,
        |_, presentation, inputs| {
            bodies.push(Some(drawn_body(presentation, inputs, pawn)));
        },
    );
    for (capture, pitch, yaw) in [(AIMED_ON, 0.0, 0.0), (AIMED_ON + 1, pitch, yaw)] {
        let (transform, pose) = bodies[capture as usize].expect("drawn");
        assert!(
            (pose.aim_pitch - pitch).abs() < 1.0e-5 && (pose.aim_yaw - yaw).abs() < 1.0e-5,
            "capture {capture}: {pose:?}"
        );
        assert!(faces(transform, yaw), "capture {capture}: {transform:?}");
    }
}

// A body told a different aim than the one it runs along reads
// the run as backpedalling, and turns its back.
#[test]
fn player_body_runs_forward_facing_where_it_aims() {
    let (mut app, pawn) = player_app();
    let commands = commands(json!([{
        "tick": 0,
        "movement": { "wish_dir": [0, 1], "running": true },
        "aim": { "origin": [0, 1, 0], "direction": [0, 0, 1] },
    }]));
    let mut last = None;
    run_ticks(&mut app, &commands, 30, |_, presentation, inputs| {
        last = Some(drawn_body(presentation, inputs, pawn));
    });
    let (transform, pose) = last.expect("drawn");
    let travelled = transform.transform_point3(Vec3::ZERO);
    assert!(travelled.z > 1.0, "ran along its aim: {travelled}");
    assert!(
        faces(transform, std::f32::consts::PI),
        "{transform:?} {pose:?}"
    );
}

// A capture run hands its glows the tick's own shots, so a weapon that warms as
// it fires shows hot in the frames after, as in play.
#[test]
fn a_fired_weapon_warms_its_first_person_glow() {
    const FIRED_ON: u32 = 3;
    let (mut app, pawn) = player_app();
    let ctx = app
        .session
        .as_ref()
        .expect("a session")
        .scripting
        .script_ctx
        .clone();
    let rifle = warming("rifle", RIFLE);
    let component = WeaponComponent::from_descriptor_with_canonical(
        rifle.weapon.as_ref().unwrap(),
        Some("rifle"),
    );
    ctx.data_registry
        .borrow_mut()
        .replace_entity_types(vec![rifle]);
    {
        let mut registry = ctx.registry.borrow_mut();
        let weapon = registry.spawn(Transform::default());
        registry.set_component(weapon, component).unwrap();
        let provenance = DescriptorProvenance {
            canonical_name: "rifle".to_owned(),
            owned_components: Default::default(),
            map_overrides: Default::default(),
            spawn_path: DescriptorSpawnPath::DefaultWeapon,
        };
        registry.set_component(weapon, provenance).unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(pawn, inventory).unwrap();
    }
    let commands = commands(json!([
        { "tick": FIRED_ON, "fire": true, "aim": { "origin": [0, 1, 0], "direction": [0, 0, -1] } },
    ]));
    let limiter = pack_limiter_frame(
        LimiterFrameInput {
            elapsed_seconds: TICK_DT,
        },
        false,
        false,
    );
    let mut strengths = Vec::new();
    run_simulated_ticks(
        &mut app,
        &commands,
        FIRED_ON + 2,
        |simulated, presentation, _| {
            GlowStage {
                endpoint: None,
                weapons: simulated.weapons(),
                anim_time: presentation.anim_time,
                limiter: &limiter,
                source_of: &|_| None,
            }
            .run(
                &mut ctx.registry.borrow_mut(),
                &ctx.data_registry.borrow(),
                &mut presentation.model_glow,
                &mut presentation.light_bridge,
            );
            let glow = presentation.model_glow.first_person();
            strengths.push(glow.expect("the rifle glows").strength());
        },
    );
    let (before, after) = strengths.split_at(FIRED_ON as usize);
    assert!(before.iter().all(|&strength| strength == 0.0), "{before:?}");
    assert!(after.iter().all(|&strength| strength > 0.0), "{after:?}");
}
