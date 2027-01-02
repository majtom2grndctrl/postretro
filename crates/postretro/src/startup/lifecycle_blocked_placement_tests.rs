// The real level install reports an enemy placed inside a volume that stops it,
// from the map, and leaves the spawners able to do the same.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use glam::Vec3;
use log::Level;
use postretro_entities::ComponentKind;
use postretro_level_format::blocking_volumes::BlockedBodies;
use postretro_level_format::map_entity::MapEntityRecord;
use postretro_physics::collision::CollisionWorld;
use postretro_physics::collision::test_volumes::volume_box;
use postretro_test_log_capture::LogCapture;

use super::tests::{level_world, script_ctx, test_app};
use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;

const GRUNT: &str = "blocked_grunt";
const LURKER: &str = "blocked_lurker";

fn record(classname: &str, x: f32, key_values: &[(&str, &str)]) -> MapEntityRecord {
    MapEntityRecord {
        classname: classname.to_string(),
        origin: [x, 0.0, 0.0],
        angles: [0.0; 3],
        key_values: key_values
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        tags: Vec::new(),
    }
}

#[test]
fn install_reports_a_map_enemy_in_a_volume_and_its_spawners_report_theirs() {
    let mut app = test_app();
    let ctx = script_ctx(&app);
    {
        let mut data = ctx.data_registry.borrow_mut();
        data.upsert_entity_type(behavior_enemy_descriptor(GRUNT));
        data.upsert_entity_type(behavior_enemy_descriptor(LURKER));
    }
    let mut world = level_world("blocked_placement", 1);
    world.map_entities = vec![
        record(GRUNT, 20.0, &[]),
        // In the open.
        record(GRUNT, 40.0, &[]),
        record(
            crate::scripting::builtins::entity_spawner::CLASSNAME,
            22.0,
            &[("archetype", LURKER), ("count", "1")],
        ),
    ];
    let volumes = CollisionWorld::new().with_blocking_volumes_for_test(&[volume_box(
        BlockedBodies::NPCS,
        Vec3::new(18.0, 0.0, -2.0),
        Vec3::new(24.0, 3.0, 2.0),
    )]);

    let spawn_context = crate::spawner::SpawnContext::default();
    let logs = LogCapture::start();
    let mut timings = StartupTimings::new();
    {
        let session = app.session.as_mut().expect("test app session installed");
        crate::scripting::builtins::register_builtins(&mut session.classname_dispatch);
        let handles = WorldInstallHandles {
            npc_volumes: volumes.npc_volumes(),
            command_diagnostics: Default::default(),
            mover_auto_close_ms: crate::runtime_movers::ENGINE_AUTO_CLOSE_MS,
            spawn_context: spawn_context.clone(),
            world: &world,
            script_ctx: &ctx,
            content_root: std::path::Path::new("content/dev"),
            active_level_tags: &[],
            agent_params: None,
            light_bridge: &app.presentation.light_bridge,
            fog_volume_bridge: &mut app.presentation.fog_volume_bridge,
            emissive_volume_bridge: &mut app.presentation.emissive_volume_bridge,
            trigger_volume_bridge: &mut session.trigger_volume_bridge,
            classname_dispatch: &session.classname_dispatch,
            script_runtime: &session.scripting.script_runtime,
            sequence_registry: &session.scripting.sequence_registry,
            reaction_registry: &session.scripting.reaction_registry,
            system_registry: &session.scripting.system_registry,
            modal_stack: &mut session.modal_stack,
            progress_tracker: &mut session.progress_tracker,
            crossing_detector: &mut session.crossing_detector,
            slot_accumulator_bindings: &mut session.scripting.slot_accumulator_bindings,
            system_reaction_ir_bindings: &session.scripting.system_reaction_ir_bindings,
            impact_policy_runtime: &mut session.scripting.impact_policy_runtime,
            mesh_clip_tables: &mut session.mesh_clip_tables,
            hit_zone_store: &mut session.hit_zone_store,
            occupancy_families: &mut session.occupancy_families,
            trigger_pool_policy: TriggerPoolSeedPolicy::ArmAll,
            suppress_host_replicated: false,
            suppress_boot_pawn: false,
            frontend_backdrop: false,
            seat_table: None,
            spawn_checkpoint: None,
            spawn_checkpoint_seam: false,
            run_memory: None,
        };
        let _ = install_world_cpu(handles, &mut timings, |_models, _clip_tables| {
            crate::scripting_systems::hit_zones::ModelLoadWarningOwner::GameSide
        });
    }
    logs.assert_logged_once(Level::Warn, "is placed inside a `blocking_volume`");
    logs.assert_logged_once(
        Level::Warn,
        &format!("[Spawn] `{GRUNT}` is placed inside a `blocking_volume` that stops NPCs at TrenchBroom (0 -787 0)"),
    );

    let mut registry = ctx.registry.borrow_mut();
    let spawners: Vec<_> = registry
        .iter_with_kind(ComponentKind::Spawner)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(spawners.len(), 1);
    crate::spawner::spawn_from_spawner_targets(&mut registry, &spawners, &spawn_context);
    logs.assert_logged_once(
        Level::Warn,
        &format!("[Spawn] `{LURKER}` is placed inside a `blocking_volume`"),
    );
}
