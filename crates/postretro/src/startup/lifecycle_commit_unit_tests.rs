//! The commit a unit at a time, with no renderer: a run that stops after any
//! unit is the run taken whole, in whatever order it visits the placements, and
//! one dropped part-way unloads clean.
//! See: context/lib/boot_sequence.md §3

use postretro_entities::{ComponentKind, EntityId, Transform};
use postretro_level_format::data_script::DataScriptSection;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_commit_crowd_fixtures::*;
use super::lifecycle_commit_run::StageRun;
use super::lifecycle_commit_tests::host_level_change;
use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_test_fixtures::script_ctx;
use super::*;
use crate::scripting::map_entity::MapEntity;

fn crowded_run(app: &App, script: &DataScriptSection) -> StageRun {
    StageRun::without_renderer(app, crowded_world(script))
}

/// The named placements in the registry, in slot order.
fn marked(app: &App) -> Vec<(EntityId, String)> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::Transform)
        .filter_map(|(id, _)| Some((id, mark_of(&registry, id)?)))
        .collect()
}

fn marks(app: &App) -> Vec<String> {
    marked(app).into_iter().map(|(_, mark)| mark).collect()
}

/// What a query for `kind` and `tag` answers, by name.
fn queried(app: &App, kind: ComponentKind, tag: &str) -> Vec<String> {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    registry
        .query_by_component_and_tag(kind, Some(tag))
        .filter_map(|(id, _)| mark_of(&registry, id))
        .collect()
}

/// The units a stage about to run takes: one an entity it visits, and one at
/// least. Any other stage is one unit.
fn units_to_come(app: &App, stage: &str) -> usize {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let held = |kind| registry.iter_with_kind(kind).count();
    let entities = match stage {
        "classname_dispatch" => BUILT_INS,
        "archetype_sweep" => ARCHETYPES,
        "spawners" => held(ComponentKind::Spawner),
        "traps" => held(ComponentKind::ProjectileTrap) + held(ComponentKind::TriggerVolume),
        "model_bindings" => held(ComponentKind::Mesh),
        "progress_membership" => registry
            .iter_with_kind(ComponentKind::Transform)
            .filter(|(id, _)| !registry.get_tags(*id).unwrap().is_empty())
            .count(),
        "host_registration" => held(ComponentKind::DescriptorProvenance),
        _ => return 1,
    };
    assert!(entities > 1, "{stage}: {entities}");
    entities
}

// A run stopped after every unit leaves the ids, components, tags, network ids,
// script answers and log lines of the run taken whole.
#[test]
fn unit_by_unit_equals_one_whole_run() {
    let script = reporting_script();
    let install = |stepped: bool| {
        let mut app = crowded_app();
        let log = LogCapture::start();
        let mut run = crowded_run(&app, &script);
        if stepped {
            while run.run_unit(&mut app).is_some() {
                borrow_everything(&mut app);
            }
        } else {
            run.run_all(&mut app);
        }
        let timed: Vec<&str> = run.stage_times().iter().map(|(stage, _)| *stage).collect();
        (Installed::of(&app), said(&log), timed)
    };
    let (whole, whole_said, whole_timed) = install(false);
    let (stepped, stepped_said, stepped_timed) = install(true);

    assert_eq!(stepped, whole);
    assert_eq!(stepped_said, whole_said);
    assert_eq!(stepped_timed, whole_timed, "one time a stage");
    for (warning, times) in [
        ("is placed inside a `blocking_volume`", 2),
        ("classname `stage_nobody` has no registered descriptor", 1),
        ("unknown archetype `stage_nobody`", 1),
        ("entity_spawner placement(s) remain unresolved", 1),
        ("the trap is inert", 1),
        ("reaches no member tagged `lamp`", 2),
        ("descriptor entity/entities for replication", 2),
    ] {
        let said = whole_said.iter().filter(|(_, line)| line.contains(warning));
        assert_eq!(said.count(), times, "{warning}: {whole_said:#?}");
    }
}

// A cap that admits one unit a frame takes one frame an entity.
#[test]
fn a_pass_over_n_entities_takes_n_units() {
    let script = reporting_script();
    let mut app = crowded_app();
    let mut run = crowded_run(&app, &script);
    let mut stepped = 0;
    while let Some(stage) = run.next_stage() {
        let expected = units_to_come(&app, stage);
        let before = marks(&app).len();
        for unit in 1..=expected {
            let progress = if unit < expected {
                StageProgress::More
            } else {
                StageProgress::Done
            };
            assert_eq!(
                run.run_unit(&mut app),
                Some((stage, progress)),
                "unit {unit} of {expected}"
            );
            if stage == "archetype_sweep" {
                assert!(marks(&app).len() <= before + unit, "one spawn a unit");
            }
        }
        stepped += usize::from(expected > 1);
    }
    assert_eq!(
        stepped, 7,
        "every stage that grows with the level's entities"
    );
    assert_eq!(run.run_unit(&mut app), None);
}

// The furthest placements first: each still takes its map-order slot.
#[test]
fn a_reversed_visiting_order_leaves_the_same_registry() {
    let script = reporting_script();
    let mut app = crowded_app();
    crowded_run(&app, &script).run_all(&mut app);
    let in_map_order = Installed::of(&app);

    let mut app = crowded_app();
    let mut run = crowded_run(&app, &script).visiting_by(|placement| -placement.origin.x);
    run.run_to(&mut app, "classname_dispatch");
    assert_eq!(marks(&app), [""; 0]);
    run.run_unit(&mut app);
    assert_eq!(marks(&app), ["glow 2"], "the furthest built-in is first");
    run.run_to(&mut app, "archetype_sweep");
    run.run_unit(&mut app);
    assert_eq!(queried(&app, ComponentKind::Mesh, "pack"), ["pack 2"]);
    run.run_all(&mut app);

    assert_eq!(Installed::of(&app), in_map_order);
}

// Queries walk slots, so a script is answered in map order whatever the
// placements' visiting order.
#[test]
fn map_queries_answer_in_map_order_whatever_the_visiting_order() {
    let script = reporting_script();
    type Rank = fn(&MapEntity) -> f32;
    let orders: [(&str, Rank); 3] = [
        ("map order", |_| 0.0),
        ("furthest first", |placement| -placement.origin.x),
        ("from the middle out", |placement| {
            (placement.origin.x - 64.5).abs()
        }),
    ];
    for (order, rank) in orders {
        let mut app = crowded_app();
        crowded_run(&app, &script)
            .visiting_by(rank)
            .run_all(&mut app);
        assert_eq!(
            answered(&app),
            ["glow 0", "glow 1", "glow 2", "den 0", "den 1"],
            "{order}: the data script"
        );
        assert_eq!(
            queried(&app, ComponentKind::Mesh, "pack"),
            ["pack 0", "pack 1", "pack 2"],
            "{order}: the archetypes"
        );
    }
}

// Between two units the game spawns and despawns: it never takes a slot a
// placement still waits for, nor moves one that has spawned.
#[test]
fn spawns_between_units_leave_every_placement_its_slot() {
    let script = reporting_script();
    let mut app = crowded_app();
    crowded_run(&app, &script).run_all(&mut app);
    let undisturbed = marked(&app);
    assert_eq!(undisturbed.len(), 10);

    let mut app = crowded_app();
    let mut run = crowded_run(&app, &script);
    run.run_to(&mut app, "classname_dispatch");
    let ctx = script_ctx(&app);
    let mut kept = Vec::new();
    while run.next_stage() != Some("boot_pawn") {
        {
            let mut registry = ctx.registry.borrow_mut();
            kept.push(registry.spawn(Transform::default()));
            let passing = registry.spawn(Transform::default());
            registry.despawn(passing).unwrap();
        }
        run.run_unit(&mut app);
    }
    run.run_all(&mut app);

    assert_eq!(marked(&app), undisturbed);
    let registry = ctx.registry.borrow();
    assert!(kept.iter().all(|id| registry.exists(*id)));
}

// Every member the pass captured counts: the reaction fires on the last kill.
#[test]
fn progress_captured_a_member_a_unit_counts_them_all() {
    let script = reporting_script();
    let mut app = crowded_app();
    let mut run = crowded_run(&app, &script);
    while run.run_unit(&mut app).is_some() {}
    let pack: Vec<EntityId> = marked(&app)
        .into_iter()
        .filter(|(_, mark)| mark.starts_with("pack"))
        .map(|(id, _)| id)
        .collect();
    let tracker = &mut app.session.as_mut().unwrap().progress_tracker;
    let fired: Vec<Vec<String>> = pack
        .into_iter()
        .map(|id| tracker.on_entity_killed(id))
        .collect();
    assert_eq!(fired, [vec![], vec![], vec!["cleared".to_string()]]);
}

/// More slots than one level here takes.
const SLOTS: u32 = 64;

// One app takes every drop in turn, so what one left would also meet the next.
#[test]
fn a_run_dropped_after_any_unit_leaves_no_entity_and_no_slot() {
    let script = reporting_script();
    let mut app = crowded_app();
    let mut unfilled = 0;
    for units in 0.. {
        host_level_change(&mut app, std::path::Path::new("content/dev/maps/e2m1.prl"));
        let mut run = crowded_run(&app, &script);
        let ran = (0..units)
            .take_while(|_| run.run_unit(&mut app).is_some())
            .count();
        let stopped_in = run.next_stage();
        unfilled += usize::from(stopped_in == Some("archetype_sweep"));
        drop(run);
        app.unload_level();

        let at = format!("after {ran} units, before `{stopped_in:?}`");
        let ctx = script_ctx(&app);
        let mut registry = ctx.registry.borrow_mut();
        let held = registry.iter_with_kind(ComponentKind::Transform).count();
        assert_eq!(held, 0, "{at}: entities");
        // A slot left reserved would be missing from the next level's.
        let next: Vec<u32> = (0..SLOTS)
            .map(|_| registry.spawn(Transform::default()).to_raw() & 0xffff)
            .collect();
        assert_eq!(next, (0..SLOTS).collect::<Vec<_>>(), "{at}: slots");
        registry.clear_for_level_unload();
        drop(registry);
        if stopped_in.is_none() {
            break;
        }
    }
    assert_eq!(unfilled, ARCHETYPES, "drops with slots still to fill");
}
