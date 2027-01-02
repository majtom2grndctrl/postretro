//! A commit in a swap's three parts, with no renderer: what the swap frame
//! places, the order the stepper follows, what the level's data script is told,
//! and that the level ends as a loading screen leaves it.
//! See: context/lib/boot_sequence.md §3 (Swap in parts)

use std::collections::HashSet;

use postretro_entities::components::light::LightComponent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::spawner::SpawnerComponent;
use postretro_entities::{ComponentKind, EntityId, Transform};
use postretro_level_format::assemblies::{
    AssembliesSection, AssemblyMember, AssemblyRecord, AssemblyTable,
};
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::navmesh::NavMeshSection;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::seam_window::SeamWindowCells;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_commit_crowd_fixtures::*;
use super::lifecycle_commit_run::StageRun;
use super::lifecycle_commit_run_fixtures::*;
use super::lifecycle_commit_stages::SwapPart;
use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_install::populate_level_lights;
use super::lifecycle_test_fixtures::{level_world, map_light, script_ctx};
use super::*;
use crate::level_load::ArrivalCells;
use crate::level_load::cell_row_test_fixture::cells_in_a_row;

fn arrival_at(world: &LevelWorld, seam: &[u32]) -> ArrivalCells {
    let window = SeamWindowCells {
        seam: seam.to_vec(),
        ..Default::default()
    };
    ArrivalCells::at_seam(world, &window)
}

/// `world` in parts, its players arriving in the cells of `seam`.
fn swap_run(app: &App, world: LevelWorld, seam: &[u32]) -> StageRun {
    let cells = arrival_at(&world, seam);
    StageRun::without_renderer(app, world).swapping_in(cells)
}

/// Each spawned map placement and where along x it stands, in slot order.
fn placed(app: &App) -> Vec<(EntityId, f32)> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::MapOrdinal)
        .map(|(id, _)| {
            let transform = registry.get_component::<Transform>(id).unwrap();
            (id, transform.position.x)
        })
        .collect()
}

fn held(app: &App, kind: ComponentKind) -> HashSet<EntityId> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    registry.iter_with_kind(kind).map(|(id, _)| id).collect()
}

/// Step `run` while `part` lasts: what each unit of `stage` spawned.
fn spawned_by(run: &mut StageRun, app: &mut App, part: SwapPart, stage: &str) -> Vec<f32> {
    let mut spawned = Vec::new();
    while run.upcoming_part() == Some(part) {
        let before: HashSet<EntityId> = placed(app).into_iter().map(|(id, _)| id).collect();
        let (ran, _) = run.run_unit(app).expect("a unit is left");
        borrow_everything(app);
        let new = placed(app)
            .into_iter()
            .filter(|(id, _)| !before.contains(id));
        let new: Vec<f32> = new.map(|(_, x)| x).collect();
        assert!(new.len() <= 1, "`{ran}` spawned {new:?} in one unit");
        if ran == stage {
            spawned.extend(new);
        }
    }
    spawned
}

// Whatever the swap frame placed, the ids, components, tags, network ids,
// script answers and log lines are a loading screen's by the last unit.
#[test]
fn a_swap_in_parts_ends_as_a_loading_screen_leaves_the_level() {
    let script = reporting_script();
    let empty = || {
        let mut world = level_world("nothing_placed", 1);
        world.data_script = Some(script.clone());
        world
    };
    let crowd = || crowd_in_cells(&script);
    type Level<'a> = (&'a str, &'a dyn Fn() -> LevelWorld, &'a [u32]);
    let levels: [Level<'_>; 5] = [
        ("one cell", &crowd, &[ARRIVAL]),
        ("two cells", &crowd, &[0, ARRIVAL]),
        ("a seam in no cell", &crowd, &[]),
        ("every cell", &crowd, &[0, 1, 2, 3, 4, 6]),
        ("nothing placed", &empty, &[0]),
    ];
    for (label, world, seam) in levels {
        let install = |swaps: bool| {
            let mut app = crowded_app();
            let log = LogCapture::start();
            let world = world();
            if swaps {
                let mut run = swap_run(&app, world, seam);
                run.run_swap_frame(&mut app);
                assert_eq!(run.upcoming_part(), Some(SwapPart::Stepper), "{label}");
                while run.run_unit(&mut app).is_some() {
                    borrow_everything(&mut app);
                }
            } else {
                StageRun::without_renderer(&app, world).run_all(&mut app);
            }
            // The parts say the same things in another order.
            let mut said = said(&log);
            said.sort();
            (Installed::of(&app), said)
        };
        let (loaded, loaded_said) = install(false);
        let (swapped, swapped_said) = install(true);
        assert_eq!(swapped, loaded, "{label}");
        assert_eq!(swapped_said, loaded_said, "{label}");
    }
}

// The placements of the arrival cell, one on its near plane included and one on
// its far plane not, and all the level's own sections spawn.
#[test]
fn the_swap_frame_places_what_stands_in_the_arrival_cells_and_nothing_else() {
    let script = reporting_script();
    for (seam, also, expected) in [
        (vec![ARRIVAL], vec![], vec![61.0, 62.0, 63.0]),
        (vec![ARRIVAL], vec![1], vec![20.0, 61.0, 62.0, 63.0]),
        (vec![], vec![], vec![]),
        // What stands in solid stands in no cell, even one that is listed.
        (vec![5], vec![], vec![]),
    ] {
        let mut app = crowded_app();
        let world = crowd_in_cells(&script);
        let cells = arrival_at(&world, &seam).also_placing(&also);
        let mut run = StageRun::without_renderer(&app, world).swapping_in(cells);
        run.run_swap_frame(&mut app);

        let mut stand: Vec<f32> = placed(&app).into_iter().map(|(_, x)| x).collect();
        stand.sort_by(f32::total_cmp);
        assert_eq!(stand, expected, "arriving in {seam:?} and {also:?}");
        for (kind, count) in [
            (ComponentKind::TriggerVolume, 2),
            (ComponentKind::KinematicMover, 1),
            (ComponentKind::Teleporter, 1),
            (ComponentKind::GhostLink, 1),
            (ComponentKind::PlayerMovement, 1),
        ] {
            assert_eq!(held(&app, kind).len(), count, "{kind:?}");
        }
        assert!(app.level.is_some());
    }
}

// The stepper's own spawns, stage by stage: by metres along portals from the
// seam, then in map order what stands in the solid cell or past it.
#[test]
fn the_stepper_places_the_nearest_first_and_the_unreached_last() {
    let script = reporting_script();
    for (stage, on_frame, stepped) in [
        (
            "classname_dispatch",
            vec![62.0],
            vec![64.0, 66.0, 60.0, 20.0, 68.0, 69.0, 70.0],
        ),
        ("archetype_sweep", vec![61.0, 63.0], vec![4.0, 6.0, 67.0]),
    ] {
        let total = if stage == "classname_dispatch" {
            BUILT_INS
        } else {
            ARCHETYPES
        };
        assert_eq!(on_frame.len() + stepped.len(), total);
        let mut app = crowded_app();
        let world = crowd_in_cells(&script);
        let mut run = swap_run(&app, world, &[ARRIVAL]);
        assert_eq!(
            spawned_by(&mut run, &mut app, SwapPart::Frame, stage),
            on_frame,
            "{stage}"
        );
        assert_eq!(
            spawned_by(&mut run, &mut app, SwapPart::Stepper, stage),
            stepped,
            "{stage}"
        );
    }
}

// The load found each placement's cell and the order. A level that would answer
// otherwise by now, one cell over everything, is not asked.
#[test]
fn a_swap_takes_the_placements_cells_and_order_from_its_load() {
    let mut app = crowded_app();
    let mut world = crowd_in_cells(&reporting_script());
    let cells = arrival_at(&world, &[ARRIVAL]);
    cells_in_a_row(&mut world, &[-10.0, 80.0], &[]);
    let mut run = StageRun::without_renderer(&app, world).swapping_in(cells);
    let mut spawned = |part| spawned_by(&mut run, &mut app, part, "classname_dispatch");
    assert_eq!(spawned(SwapPart::Frame), [62.0]);
    assert_eq!(
        spawned(SwapPart::Stepper),
        [64.0, 66.0, 60.0, 20.0, 68.0, 69.0, 70.0]
    );
}

// The stepper's binding pass visits the meshes the swap frame did not, one a
// unit.
#[test]
fn the_stepper_binds_no_mesh_the_swap_frame_bound() {
    let script = reporting_script();
    let mut app = crowded_app();
    let world = crowd_in_cells(&script);
    let mut run = swap_run(&app, world, &[ARRIVAL]);
    let mut units = [0, 0];
    let mut bound_on_frame = 0;
    while let Some(part) = run.upcoming_part().filter(|part| *part != SwapPart::Arming) {
        let binds = run.next_stage() == Some("model_bindings");
        let meshes = held(&app, ComponentKind::Mesh).len();
        let (_, progress) = run.run_unit(&mut app).unwrap();
        if !binds {
            continue;
        }
        units[usize::from(part == SwapPart::Stepper)] += 1;
        if progress == StageProgress::Done && part == SwapPart::Frame {
            bound_on_frame = meshes;
        }
    }
    assert!(bound_on_frame >= 2, "both the pack in the arrival cell");
    let left = held(&app, ComponentKind::Mesh).len() - bound_on_frame;
    assert_eq!(left, 3, "the grunt, the lamp and the last of the pack");
    assert_eq!(units, [bound_on_frame, left]);
}

fn undrawn_meshes(app: &App) -> HashSet<EntityId> {
    let mut meshes = held(app, ComponentKind::Mesh);
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let surface = registry.presentation();
    meshes.retain(|id| !surface.draws(*id));
    meshes
}

// Regression: frames drew what the stepper had placed and not bound yet, in its
// bind pose with empty hands.
#[test]
fn a_placed_mesh_is_drawn_from_the_unit_that_binds_it() {
    let mut app = crowded_app();
    let world = crowd_in_cells(&reporting_script());
    let mut run = swap_run(&app, world, &[ARRIVAL]);
    run.run_swap_frame(&mut app);
    assert!(undrawn_meshes(&app).is_empty(), "it bound all it placed");

    let mut most = 0;
    while run.upcoming_part() == Some(SwapPart::Stepper) {
        let meshes = held(&app, ComponentKind::Mesh).len();
        let undrawn = undrawn_meshes(&app).len();
        let (stage, _) = run.run_unit(&mut app).unwrap();
        let placed = held(&app, ComponentKind::Mesh).len() - meshes;
        let bound = usize::from(stage == "model_bindings");
        let left = undrawn_meshes(&app).len();
        assert_eq!(left + bound, undrawn + placed, "`{stage}`");
        most = most.max(left);
    }
    assert_eq!(most, 3, "the grunt, the lamp and the last of the pack");
    assert!(undrawn_meshes(&app).is_empty());
}

// An item placed in the arrival cells is there on the swap frame, as any other
// placement is, by its own classname or from an `item_spawn`.
#[test]
fn the_swap_frame_fills_the_item_points_of_the_arrival_cells_and_no_spawner() {
    const KIT: &str = "stage_kit";
    let mut app = crowded_app();
    {
        let ctx = script_ctx(&app);
        let mut data = ctx.data_registry.borrow_mut();
        let mut kit = data.entities[1].clone();
        kit.behavior = None;
        kit.canonical_name = Some(KIT.to_string());
        kit.touchable = Some(serde_json::from_value(serde_json::json!({})).unwrap());
        data.entities.push(kit);
    }
    let mut world = crowd_in_cells(&reporting_script());
    world.map_entities.extend([
        placement(KIT, 62.25, &["kit"], &[]),
        placement(KIT, 20.0, &["kit"], &[]),
        placement("item_spawn", 62.5, &["kit"], &[("item", KIT)]),
        placement("item_spawn", 21.0, &["kit"], &[("item", KIT)]),
    ]);
    let kits = |app: &App| {
        let ctx = script_ctx(app);
        let registry = ctx.registry.borrow();
        let mut kits: Vec<f32> = registry
            .query_by_component_and_tag(ComponentKind::Touchable, Some("kit"))
            .map(|(id, _)| registry.get_component::<Transform>(id).unwrap().position.x)
            .collect();
        kits.sort_by(f32::total_cmp);
        kits
    };
    let mut run = swap_run(&app, world, &[ARRIVAL]);
    run.run_swap_frame(&mut app);
    assert_eq!(kits(&app), [62.25, 62.5]);
    assert!(undrawn_meshes(&app).is_empty(), "and it bound them");
    {
        let ctx = script_ctx(&app);
        let registry = ctx.registry.borrow();
        let spawners = registry.iter_with_kind(ComponentKind::Spawner);
        let mut spawners = spawners
            .map(|(id, _)| registry.get_component::<SpawnerComponent>(id).unwrap())
            .peekable();
        assert!(spawners.peek().is_some());
        assert!(spawners.all(|spawner| !spawner.resolved));
    }
    run.run_all(&mut app);
    assert_eq!(kits(&app), [20.0, 21.0, 62.25, 62.5]);
    assert!(undrawn_meshes(&app).is_empty());
}

// A shot that netcode hid at its contact stays hidden, bound or not.
#[test]
fn a_swap_shows_only_what_it_hid() {
    let mut app = crowded_app();
    let world = crowd_in_cells(&reporting_script());
    let mut run = swap_run(&app, world, &[ARRIVAL]);
    run.run_swap_frame(&mut app);
    let raider = marked(&app, "pack 0");
    let shot = {
        let ctx = script_ctx(&app);
        let mut registry = ctx.registry.borrow_mut();
        let mesh = registry.get_component::<MeshComponent>(raider);
        let mesh = mesh.unwrap().clone();
        let shot = registry.spawn(Transform::default());
        registry.set_component(shot, mesh).unwrap();
        registry.set_drawn(shot, false).unwrap();
        shot
    };
    run.run_all(&mut app);
    assert_eq!(undrawn_meshes(&app), HashSet::from([shot]));
}

// Through the stepper nothing is named to peers, no trigger is bound, no
// spawner fired; on the last frame `levelLoad` fires the wave, and it is
// registered before that frame ends.
#[test]
fn the_level_acts_on_the_last_frame_alone() {
    let script = reporting_script();
    let mut app = crowded_app();
    let world = crowd_in_cells(&script);
    let mut run = swap_run(&app, world, &[ARRIVAL]);
    let raiders = |app: &App| registered(app).values().filter(|it| *it == RAIDER).count();

    run.run_swap_frame(&mut app);
    assert_eq!(registered(&app).len(), 0, "no peer hears of the swap frame");
    {
        let ctx = script_ctx(&app);
        let registry = ctx.registry.borrow();
        for id in held(&app, ComponentKind::Spawner) {
            let spawner = registry.get_component::<SpawnerComponent>(id).unwrap();
            assert!(!spawner.resolved, "a spawner that could fire");
        }
    }
    while run.upcoming_part() == Some(SwapPart::Stepper) {
        run.run_unit(&mut app);
        assert!(app.published_level_identity.is_none());
        assert!(app.trigger_bindings.bound_edges().is_empty());
        assert_eq!(raiders(&app), 0);
    }
    assert_eq!(run.upcoming_part(), Some(SwapPart::Arming));
    let placements = registered(&app);
    assert_eq!(placements.len(), ARCHETYPES + 3, "each, and what moves");

    run.run_all(&mut app);
    assert!(app.published_level_identity.is_some());
    assert!(!app.trigger_bindings.bound_edges().is_empty());
    assert_eq!(raiders(&app), 2);
    let ended = registered(&app);
    assert!(placements.iter().all(|(id, it)| ended.get(id) == Some(it)));
}

/// Every query a data script has, each answer kept in a reaction's name.
fn listening_script() -> DataScriptSection {
    data_script_of(
        r#"
        const heard = (asked, answer) => ({
            name: "heard " + JSON.stringify([asked, answer]),
            primitive: "stagePuff",
            tag: "nobody",
        });
        const kinds = ["light", "emitter", "spawner", "transform", "trigger_volume",
            "kinematic_mover", "teleporter", "ghost_link", "projectile_trap", "attack_pool"];
        const groups = worldGroupQuery("den");
        return { reactions: [
            ...kinds.map((component) => heard(component, worldQuery({ component }))),
            ...groups.map(({ id }) =>
                heard("den", worldQuery({ component: "transform", mapGroup: id }))),
        ] };
        "#,
    )
}

/// The crowd, with a map light, and a glow and a raider more in the arrival
/// cell, grouped.
fn listened_world() -> LevelWorld {
    let mut world = crowd_in_cells(&listening_script());
    world.lights = vec![map_light("lamp", [62.0, 2.0, 0.0])];
    let first = world.map_entities.len() as u32;
    world.map_entities.extend([
        placement(
            "billboard_emitter",
            62.5,
            &["glow"],
            &[("mark", "near glow")],
        ),
        placement(RAIDER, 62.75, &["pack"], &[("mark", "near raider")]),
    ]);
    world.assemblies = AssembliesSection {
        assemblies: vec![AssemblyRecord {
            name: "den".to_string(),
            parent: None,
        }],
        members: [first, first + 1]
            .map(|position| AssemblyMember {
                table: AssemblyTable::MapEntities,
                position,
                assembly: 0,
            })
            .to_vec(),
    };
    world
}

/// What was asked and what answered, in order.
fn heard(app: &App) -> Vec<(String, Vec<serde_json::Value>)> {
    let ctx = script_ctx(app);
    let data = ctx.data_registry.borrow();
    let names = data.reactions.iter().map(|reaction| &reaction.name);
    names
        .filter_map(|name| name.strip_prefix("heard "))
        .map(|answer| serde_json::from_str(answer).unwrap())
        .collect()
}

/// Two levels number their entities alike only when no player carried any in.
fn without_ids(
    mut heard: Vec<(String, Vec<serde_json::Value>)>,
) -> Vec<(String, Vec<serde_json::Value>)> {
    for (_, members) in &mut heard {
        for member in members {
            member.as_object_mut().unwrap().remove("id");
        }
    }
    heard
}

fn marked(app: &App, mark: &str) -> EntityId {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let mut ids = registry.iter_with_kind(ComponentKind::Transform);
    ids.find(|(id, _)| mark_of(&registry, *id).as_deref() == Some(mark))
        .unwrap_or_else(|| panic!("`{mark}` has spawned"))
        .0
}

/// Run to where the level's own lights spawn and spawn them: `light_bridge`,
/// the stage that does, needs a renderer.
pub(super) fn run_past_map_lights(run: &mut StageRun, app: &mut App) {
    run.run_to(app, "collision");
    let world = app.level.as_ref().expect("the level is installed");
    let session = app.session.as_ref().expect("a session");
    let mut registry = session.scripting.script_ctx.registry.borrow_mut();
    let bridge = &mut app.presentation.light_bridge;
    populate_level_lights(bridge, &mut registry, world, 0);
}

/// The one light the level's own sections hold.
fn map_light_id(app: &App) -> EntityId {
    let bridge = &app.presentation.light_bridge;
    bridge.entity_for_map_index(0).expect("a map light")
}

fn light_intensity(app: &App, id: EntityId) -> f32 {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    registry
        .get_component::<LightComponent>(id)
        .unwrap()
        .intensity
}

// The archetypes the swap frame spawned, a carried player's shot and the flash
// it leaves are in no answer, and a drawn light answers as it was placed.
#[test]
fn the_data_script_is_told_what_a_loading_screen_tells_it() {
    let mut app = crowded_app();
    let mut run = StageRun::without_renderer(&app, listened_world());
    run_past_map_lights(&mut run, &mut app);
    run.run_all(&mut app);
    let loaded = heard(&app);
    let answer = |asked: &str| {
        let found = loaded.iter().find(|(kind, _)| kind == asked);
        found
            .unwrap_or_else(|| panic!("`{asked}` was asked"))
            .1
            .len()
    };
    assert_eq!(answer("emitter"), 4, "the glows, and no archetype's");
    assert_eq!(answer("light"), 1, "the map's; the raider's comes later");
    assert_eq!(answer("den"), 1);
    {
        let ctx = script_ctx(&app);
        let raider = marked(&app, "near raider");
        assert_eq!(ctx.registry.borrow().map_groups().group_of(raider), None);
    }

    for carries in [false, true] {
        let mut app = crowded_app();
        let shot = carries.then(|| spawn_a_shot(&app));
        let mut run = swap_run(&app, listened_world(), &[ARRIVAL]);
        run_past_map_lights(&mut run, &mut app);
        run.run_swap_frame(&mut app);
        marked(&app, "near raider");
        let lamp = map_light_id(&app);
        let flash = carries.then(|| spawn_a_shot(&app));
        // As a frame that draws the light writes it.
        {
            let ctx = script_ctx(&app);
            let mut registry = ctx.registry.borrow_mut();
            let light = registry.get_component::<LightComponent>(lamp);
            let mut drawn = light.unwrap().clone();
            drawn.intensity = 77.0;
            registry.set_component(lamp, drawn).unwrap();
        }
        // Its set is composed once the level is about to act.
        run.run_to(&mut app, "trigger_pools");
        if carries {
            assert_eq!(without_ids(heard(&app)), without_ids(loaded.clone()));
        } else {
            assert_eq!(heard(&app), loaded);
        }
        assert_eq!(light_intensity(&app, lamp), 77.0, "what was drawn draws on");
        let ctx = script_ctx(&app);
        let registry = ctx.registry.borrow();
        let group = |mark| registry.map_groups().group_of(marked(&app, mark));
        assert_eq!(group("near glow"), Some(0));
        assert_eq!(group("near raider"), None, "as past a loading screen");
        for id in shot.into_iter().chain(flash) {
            assert!(
                registry
                    .has_component_kind(id, ComponentKind::Light)
                    .unwrap()
            );
            assert!(!registry.is_hidden_from_scripts(id), "hidden no longer");
        }
    }
}

// Bodies stand by the baked agent size before the navigation graph is built,
// and so does whoever respawns meanwhile.
#[test]
fn bodies_on_the_swap_frame_stand_at_the_baked_agents_height() {
    let script = reporting_script();
    let height = |app: &App| {
        let id = marked(app, "pack 0");
        let ctx = script_ctx(app);
        let registry = ctx.registry.borrow();
        registry.get_component::<Transform>(id).unwrap().position.y
    };
    let loaded = |navmesh: Option<NavMeshSection>| {
        let mut app = crowded_app();
        let mut world = crowd_in_cells(&script);
        world.navmesh = navmesh;
        StageRun::without_renderer(&app, world).run_all(&mut app);
        height(&app)
    };
    let tall = loaded(Some(baked_for_a_tall_agent()));
    assert_ne!(tall, loaded(None), "the engine's own agent is another size");

    let mut app = crowded_app();
    let mut world = crowd_in_cells(&script);
    world.navmesh = Some(baked_for_a_tall_agent());
    let mut run = swap_run(&app, world, &[ARRIVAL]);
    run.run_swap_frame(&mut app);
    assert_eq!(height(&app), tall);
    assert!(app.nav_graph.is_none(), "the graph is the stepper's");
    let agent = app.level_agent_params().expect("the section names one");
    assert_eq!((agent.radius, agent.height), (0.7, 3.0));
    run.run_all(&mut app);
    assert!(app.nav_graph.is_some());
}
