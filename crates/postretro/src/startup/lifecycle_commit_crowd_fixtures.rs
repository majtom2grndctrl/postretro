//! The crowd: `furnish`'s level with more placements, each named, laid out along
//! a row of cells, and what an install of it leaves and says.
//! See: context/lib/boot_sequence.md §3

use glam::Vec3;
use postretro_entities::components::light::{FalloffKind, LightComponent};
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, ReactionDescriptor, SequenceTarget,
    Transform,
};
use postretro_foundation::ProjectileLight;
use postretro_level_format::blocking_volumes::BlockedBodies;
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection};
use postretro_level_loader::LevelWorld;
use postretro_physics::collision::test_volumes::volume_box;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_commit_run_fixtures::*;
use super::lifecycle_commit_tests::trigger_record;
use super::lifecycle_test_fixtures::{level_world, script_ctx, test_app};
use super::*;
use crate::level_load::cell_row_test_fixture::cells_in_a_row;
use crate::scripting::builtins::entity_spawner;

/// Placements a built-in handler spawns and a descriptor spawns, `furnish`'s
/// included.
pub(super) const BUILT_INS: usize = 8;
pub(super) const ARCHETYPES: usize = 5;

/// `furnish`'s level with placements of both stages in between one another, each
/// with a name, and something for every install warning to say.
fn crowd(world: &mut LevelWorld) {
    furnish(world);
    let mut x = 59.0;
    let mut place = |classname: &str, tag: &str, mark: &str, keys: &[(&str, &str)]| {
        x += 1.0;
        let keys = [&[("mark", mark)][..], keys].concat();
        world
            .map_entities
            .push(placement(classname, x, &[tag], &keys));
    };
    let den = |archetype| [("archetype", archetype), ("count", "1")];
    place("billboard_emitter", "glow", "glow 0", &[]);
    place(GRUNT, "pack", "pack 0", &[]);
    place(entity_spawner::CLASSNAME, "den", "den 0", &den(RAIDER));
    place(GRUNT, "pack", "pack 1", &[]);
    place("billboard_emitter", "glow", "glow 1", &[]);
    place("stage_nobody", "", "nobody", &[]);
    place(
        "projectile_trap",
        "trap",
        "trap",
        &[("weapon", "stage_nothing")],
    );
    place(GRUNT, "pack", "pack 2", &[]);
    place(
        entity_spawner::CLASSNAME,
        "den",
        "den 1",
        &den("stage_nobody"),
    );
    place("ai_attack_pool", "pool", "pool", &[("member_tag", "pack")]);
    place("billboard_emitter", "glow", "glow 2", &[]);
    // Nothing the lamp is starts.
    world.trigger_volumes = (0..2)
        .map(|index| {
            let mut trigger = trigger_record("gate", index);
            trigger.target_tag = "lamp".to_string();
            trigger
        })
        .collect();
    // The first two of the pack stand in it.
    world.blocking_volumes = vec![volume_box(
        BlockedBodies::NPCS,
        Vec3::new(60.0, -2.0, -2.0),
        Vec3::new(64.0, 4.0, 2.0),
    )];
}

/// Fires the wave from `levelLoad`, counts the pack's kills, and keeps what
/// `getMapEntities` lowers to answered it.
pub(super) fn reporting_script() -> DataScriptSection {
    data_script_of(&format!(
        r#"
        const found = (component, tag) => worldQuery({{ component, tag }}).map((member) =>
            ({{ id: member.id, primitive: "armTrigger", args: {{}} }}));
        return {{ reactions: [
            {wave},
            {{ name: "count", progress: {{ tag: "pack", at: 1.0, fire: "cleared" }} }},
            {{ name: "seen", sequence: found("emitter", "glow").concat(found("spawner", "den")) }},
        ] }};
        "#,
        wave = spawn_the_wave(),
    ))
}

pub(super) fn crowded_world(script: &DataScriptSection) -> LevelWorld {
    let mut world = level_world("commit_units", 1);
    crowd(&mut world);
    world.data_script = Some(script.clone());
    world
}

/// The crowd's cells. The first pack member stands on the plane the arrival
/// cell begins at and an emitter on the one it ends at; two placements stand in
/// the solid cell, and no path leads past it.
const EDGES: [f32; 8] = [-10.0, 10.0, 30.0, 61.0, 64.0, 67.0, 68.5, 80.0];
const SOLID: usize = 5;
pub(super) const ARRIVAL: u32 = 3;

pub(super) fn crowd_in_cells(script: &DataScriptSection) -> LevelWorld {
    let mut world = crowded_world(script);
    cells_in_a_row(&mut world, &EDGES, &[SOLID]);
    world
}

/// A walkable section whose agent is not the engine's own size.
pub(super) fn baked_for_a_tall_agent() -> NavMeshSection {
    NavMeshSection {
        version: NAVMESH_VERSION,
        origin: [0.0; 3],
        cell_size: 1.0,
        dim_x: 8,
        dim_z: 8,
        agent_radius: 0.7,
        agent_height: 3.0,
        step_height: 0.4,
        max_slope_deg: 45.0,
        regions: Vec::new(),
        portals: Vec::new(),
        gates: Vec::new(),
        links: Vec::new(),
    }
}

pub(super) fn crowded_app() -> App {
    let mut app = test_app();
    prepare_host(&mut app);
    // The step that carries what the script was answered; it never runs.
    let steps = &mut app.session.as_mut().unwrap().scripting.sequence_registry;
    steps.register("armTrigger", |_, _| Ok(()));
    app
}

pub(super) fn mark_of(registry: &EntityRegistry, id: EntityId) -> Option<String> {
    registry.get_map_kvp(id, "mark").unwrap()
}

/// What the level's data script was answered, by name.
pub(super) fn answered(app: &App) -> Vec<String> {
    let ctx = script_ctx(app);
    let data = ctx.data_registry.borrow();
    let registry = ctx.registry.borrow();
    let seen = data
        .reactions
        .iter()
        .find(|reaction| reaction.name == "seen")
        .expect("the data script ran");
    let ReactionDescriptor::Sequence(steps) = &seen.descriptor else {
        panic!("a sequence");
    };
    steps
        .iter()
        .map(|step| match step.id {
            SequenceTarget::Entity(id) => mark_of(&registry, id).expect("a named placement"),
            _ => panic!("a member"),
        })
        .collect()
}

/// Everything a finished run left, and said.
#[derive(Debug, PartialEq)]
pub(super) struct Installed {
    components: Vec<(EntityId, ComponentValue)>,
    tags: Vec<Vec<String>>,
    network_ids: Vec<(u32, String)>,
    answered: Vec<String>,
}

impl Installed {
    pub(super) fn of(app: &App) -> Self {
        let ctx = script_ctx(app);
        let registry = ctx.registry.borrow();
        let tags = registry
            .iter_with_kind(ComponentKind::Transform)
            .map(|(id, _)| registry.get_tags(id).unwrap().to_vec())
            .collect();
        Self {
            components: registry_dump(app),
            tags,
            network_ids: registered(app).into_iter().collect(),
            answered: answered(app),
        }
    }
}

/// What the run said, but for how long things took and the seed each install
/// draws.
pub(super) fn said(log: &LogCapture) -> Vec<(log::Level, String)> {
    let varies = |line: &str| line.contains(" ms") || line.starts_with("[TriggerPools] seed=");
    log.records()
        .into_iter()
        .filter(|record| record.level <= log::Level::Info && !varies(&record.message))
        .map(|record| (record.level, record.message))
        .collect()
}

/// Take and drop every borrow a frame between two units may.
pub(super) fn borrow_everything(app: &mut App) {
    let ctx = script_ctx(app);
    drop(ctx.registry.borrow_mut());
    drop(ctx.data_registry.borrow_mut());
    drop(ctx.slot_table.borrow_mut());
    drop(ctx.presentation_overrides.borrow_mut());
    assert!(app.session.as_mut().is_some());
}

/// A lit entity with a trail, as a shot in flight or an impact's flash is.
pub(super) fn spawn_a_shot(app: &App) -> EntityId {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let id = registry.spawn(Transform::default());
    let light = ProjectileLight {
        color: [1.0; 3],
        intensity: 1.0,
        falloff_range: 4.0,
        falloff_model: FalloffKind::Linear,
        follow_glow: false,
    };
    let light = LightComponent::for_projectile([0.0; 3], &light);
    registry.set_component(id, light).unwrap();
    registry.set_component(id, trail()).unwrap();
    id
}
