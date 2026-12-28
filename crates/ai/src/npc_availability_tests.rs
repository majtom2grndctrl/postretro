// Unavailable attacks at the graph/turn/clip boundary, without equipment sets.
// See: context/lib/entity_model.md §7c (Equipment and switching)
use std::sync::Arc;

use super::*;
use crate::ai_host::{AiRun, AiSchedule};
use crate::alloc_probe::AllocSnapshot;
use crate::brain_programs::{GraphPrograms, bind_entity};
use crate::brain_scope::BrainScope;
use crate::candidate_scope::CandidateScope;
use crate::graph_eval::{action_for_path, select_transitions};

const RIFLE: &str = "availability.rifle";
const BAD: &str = "unavailable";
const SHOT: &str = "projectile";

fn always() -> IrNode {
    IrNode::Const {
        value: IrValue::Bool(true),
    }
}
fn attack(weapon: &str) -> AttackParams {
    AttackParams {
        weapon: Some(weapon.to_string()),
        ..contact_attack(1000.0)
    }
}
fn row(to: &str) -> GuardedRow {
    edge(to, always())
}
fn never() -> IrNode {
    IrNode::Const {
        value: IrValue::Bool(false),
    }
}
/// The rifle fires projectiles in its default `live` mode. Its `hitscan` mode
/// is unfireable for an NPC, so an attack naming it loads and stays
/// unavailable.
fn rifle() -> EntityTypeDescriptor {
    let mut descriptor = projectile_weapon_descriptor(RIFLE, 12.0, 6.0, 1000.0);
    let weapon = descriptor.weapon.as_mut().unwrap();
    let projectile = weapon.projectile.take().unwrap();
    weapon.resolution = postretro_foundation::ResolutionMode::Hitscan;
    weapon.modes = vec![
        serde_json::from_value(serde_json::json!({"name":"live", "projectile": projectile}))
            .unwrap(),
        serde_json::from_value(serde_json::json!({"name":"hitscan"})).unwrap(),
    ];
    weapon.default_mode = Some("live".to_string());
    descriptor
}
fn fixture_graph() -> BehaviorGraphDescriptor {
    clip_graph(
        "idle",
        vec![
            ("idle", act("idle", None)),
            ("bad", act("shoot", Some(untimed(BAD)))),
            ("ready", act("shoot", Some(untimed(SHOT)))),
        ],
        vec![],
        vec![
            (
                BAD,
                AttackParams {
                    mode: Some("hitscan".to_string()),
                    ..attack(RIFLE)
                },
            ),
            (SHOT, attack(RIFLE)),
        ],
    )
}
fn scene(graph: &BehaviorGraphDescriptor, state: &str) -> (Scene, EntityId) {
    let mut scene = Scene::new(vec![looping("shoot", 1.0, &[("hit", 0.8)])]);
    scene.descriptors = vec![rifle()];
    let enemy = scene.spawn(0, graph, state);
    (scene, enemy)
}
fn held_names(scene: &Scene, enemy: EntityId) -> Vec<String> {
    let brain = scene.brain(enemy);
    brain
        .attack_turns
        .held()
        .filter_map(|turn| {
            crate::attack_turns::attack_name(&brain.graph, turn.attack).map(str::to_string)
        })
        .collect()
}
fn tick_generation(scene: &mut Scene, generation: u64, run: AiRun) -> AiTickResult {
    let schedule = |_| run;
    run_ai_tick_with_navigation_and_impact(
        &mut scene.reg,
        &mut scene.runtime,
        DT,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &scene.descriptors,
            descriptor_generation: generation,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: Some(&scene.clips),
            schedule: AiSchedule::scheduled(&schedule),
            cpu: None,
        },
        |_| {},
    )
}

#[test]
fn no_equipment_rows_skip_unavailable_direct_wildcard_queued_and_nested_targets() {
    for kind in ["direct", "wildcard", "queued", "nested", "nested_mark"] {
        let mut graph = fixture_graph();
        let mut skipped = row("bad");
        if kind == "queued" {
            skipped.queue = Some(BAD.to_string());
        }
        if kind.starts_with("nested") {
            let mut initial = act("shoot", Some(untimed(BAD)));
            if kind == "nested_mark" {
                initial.action = None;
                initial.attack_turn = Some(BAD.to_string());
            }
            let child = BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: "initial".to_string(),
                activities: BTreeMap::from([("initial".to_string(), initial)]),
                transitions: Default::default(),
            };
            let mut compound = act("idle", None);
            compound
                .layers
                .insert("offense".to_string(), BehaviorLayerDescriptor::Graph(child));
            graph
                .envelope
                .activities
                .insert("compound".to_string(), compound);
            skipped.to = "compound".to_string();
        }
        graph.envelope.transitions.insert(
            if kind == "wildcard" { "*" } else { "idle" }.to_string(),
            vec![skipped, row("ready")],
        );
        let (mut scene, enemy) = scene(&graph, "idle");
        let result = scene.tick();
        assert_eq!(
            scene.state(enemy),
            "ready",
            "{kind}: next row enters on this decide"
        );
        assert_eq!(
            result.projectile_spawns.len(),
            1,
            "{kind}: next row fires on this tick"
        );
        assert_eq!(
            held_names(&scene, enemy),
            vec![SHOT],
            "{kind}: skipped attack takes no turn"
        );
        let brain = scene.brain(enemy);
        assert!(
            !brain.attack_cooldown_remaining_ms.contains_key(BAD),
            "{kind}: no whiff cooldown"
        );
        assert!(
            brain.attack_turns.request.is_none(),
            "{kind}: no queued request left behind"
        );
    }
}

#[test]
fn no_equipment_selector_skips_unavailable_rows_before_record_and_keeps_its_activity() {
    for fallback in [Some(SHOT), None] {
        let mut graph = fixture_graph();
        let mut activity = act("shoot", None);
        let selector_row = |name: &str| {
            BehaviorSelectorEntry::Row(BehaviorSelectorRow {
                when: None,
                motion: None,
                action: Some(untimed(name)),
            })
        };
        let mut rows = vec![selector_row(BAD)];
        if let Some(name) = fallback {
            rows.push(selector_row(name));
        }
        activity.layers.insert(
            "offense".to_string(),
            BehaviorLayerDescriptor::Selector(rows),
        );
        graph
            .envelope
            .activities
            .insert("selector".to_string(), activity);
        let (mut scene, enemy) = scene(&graph, "selector");
        let result = scene.tick();
        assert_eq!(scene.state(enemy), "selector");
        assert_eq!(
            result.projectile_spawns.len(),
            usize::from(fallback.is_some())
        );
        assert_eq!(
            held_names(&scene, enemy),
            fallback.into_iter().map(str::to_string).collect::<Vec<_>>()
        );
        // A non-decide tick fires no second shot: one attack per entry.
        let result = tick_generation(&mut scene, 0, AiRun::RunDormant { decide: false });
        assert!(result.projectile_spawns.is_empty(), "one attack per entry");
        assert_eq!(scene.state(enemy), "selector");
    }
}

#[test]
fn no_equipment_modes_gate_per_attack_and_contact_always_fires() {
    for contact in [false, true] {
        let mut graph = fixture_graph();
        let mut descriptor = rifle();
        descriptor.weapon.as_mut().unwrap().default_mode = Some("hitscan".to_string());
        graph.attacks.insert(BAD.to_string(), attack(RIFLE)); // default is unfireable
        graph.attacks.get_mut(SHOT).unwrap().mode = Some("live".to_string());
        if contact {
            graph
                .attacks
                .insert(SHOT.to_string(), contact_attack(1000.0));
        }
        graph
            .envelope
            .transitions
            .insert("idle".to_string(), vec![row("bad"), row("ready")]);
        let (mut scene, enemy) = scene(&graph, "idle");
        scene.descriptors = if contact {
            Vec::new()
        } else {
            vec![descriptor]
        };
        let hp = player_hp(&scene.reg, scene.pawn);
        let result = scene.tick();
        assert_eq!(scene.state(enemy), "ready");
        assert_eq!(result.projectile_spawns.len(), usize::from(!contact));
        assert_eq!(player_hp(&scene.reg, scene.pawn) < hp, contact);
        assert_eq!(held_names(&scene, enemy), vec![SHOT]);
        assert!(
            !scene
                .brain(enemy)
                .attack_cooldown_remaining_ms
                .contains_key(BAD)
        );
    }
}

/// Seat the NPC in `bad`, whose `kind` (a mark, a hold or a release) holds the
/// rifle attack `BAD`, then run its entry decide, a skipped tick, a non-decide
/// and a decide. With `unavailable`, the rifle's descriptor goes before the
/// skipped tick. Unless `exit` is `initial`, `bad` has a local or `"*"` row to
/// `retreat` that never opens in play here. A local row from a hold waits on a
/// release time no test reaches, one from a release on a moment 0.8 s in. A
/// mark's row, and every `"*"` row, is closed by a false guard: load rejects
/// a release time or a moment gate on a `"*"` row, which belongs to no
/// activity.
fn run_active_exit(kind: &str, exit: &str, unavailable: bool) -> (Scene, EntityId) {
    let mut graph = fixture_graph();
    graph.attacks.insert(BAD.to_string(), attack(RIFLE));
    graph
        .envelope
        .activities
        .insert("retreat".to_string(), act("idle", None));
    let mut active = act("shoot", None);
    active.attack_turn = Some(BAD.to_string());
    if kind == "hold" {
        active.pose = Some("stance".to_string());
    }
    if kind == "release" {
        active.action = Some(timed(BAD, "hit"));
    }
    graph.envelope.activities.insert("bad".to_string(), active);
    if exit != "initial" {
        let gated = exit == "local" && kind != "mark";
        let mut escape = edge("retreat", if gated { always() } else { never() });
        escape.after_moment = gated && kind == "release";
        escape.release_after = (gated && kind == "hold").then_some([100_000.0, 100_000.0]);
        graph.envelope.transitions.insert(
            if exit == "wildcard" { "*" } else { "bad" }.to_string(),
            vec![escape],
        );
    }
    let (mut scene, enemy) = scene(&graph, "bad");
    assert!(
        scene.tick().projectile_spawns.is_empty(),
        "mark/hold/future moment never fire initially"
    );
    assert_eq!(
        held_names(&scene, enemy),
        vec![BAD],
        "{kind}/{exit}: the entry holds the turn"
    );
    let generation = u64::from(unavailable);
    if unavailable {
        scene.descriptors.clear(); // descriptor invalidation is visible to binding immediately
    }
    for run in [AiRun::Skip, AiRun::RunDormant { decide: false }] {
        assert!(
            tick_generation(&mut scene, generation, run)
                .projectile_spawns
                .is_empty()
        );
        assert_eq!(
            scene.state(enemy),
            "bad",
            "{kind}/{exit}: path waits for decide"
        );
        assert_eq!(held_names(&scene, enemy), vec![BAD], "turn waits with path");
    }
    assert!(
        tick_generation(&mut scene, generation, AiRun::RunDormant { decide: true })
            .projectile_spawns
            .is_empty()
    );
    (scene, enemy)
}

#[test]
fn unavailable_active_mark_hold_and_release_exit_only_on_next_decide_and_free_turn() {
    for kind in ["mark", "hold", "release"] {
        for exit in ["local", "wildcard", "initial"] {
            let (scene, enemy) = run_active_exit(kind, exit, true);
            // A mark's row and a `"*"` row are closed by their guards, so
            // only the initial activity is left to take.
            let through_row = exit == "local" && kind != "mark";
            assert_eq!(
                scene.state(enemy),
                if through_row { "retreat" } else { "idle" },
                "{kind}/{exit}: the first enabled row, else the initial activity"
            );
            assert!(held_names(&scene, enemy).is_empty());
            let brain = scene.brain(enemy);
            assert!(brain.attack_turns.request.is_none());
            assert!(
                !brain.attack_cooldown_remaining_ms.contains_key(BAD),
                "{kind}/{exit}: left before any strike or moment: no cooldown"
            );
        }
    }
}

// The engine's row gates hold a hold's release row and a release's own row
// in play, but not the exit from an activity whose attack became unavailable.
// Both gates sit on an activity's own rows only. Fails on code that keeps
// those gates on that exit: the row is skipped and the NPC falls back to the
// initial activity.
#[test]
fn unavailable_hold_and_release_leave_through_their_row_before_release_time_or_moment() {
    for kind in ["hold", "release"] {
        let (scene, enemy) = run_active_exit(kind, "local", false);
        assert_eq!(
            scene.state(enemy),
            "bad",
            "{kind}: control: the gate keeps the row closed in play"
        );
        assert_eq!(held_names(&scene, enemy), vec![BAD]);
        let (scene, enemy) = run_active_exit(kind, "local", true);
        assert_eq!(
            scene.state(enemy),
            "retreat",
            "{kind}: the gate does not hold the exit"
        );
        assert!(held_names(&scene, enemy).is_empty());
    }
}

#[test]
fn unavailable_graph_selection_and_selector_walk_add_no_tick_allocations() {
    let mut graph = fixture_graph();
    graph
        .envelope
        .transitions
        .insert("idle".to_string(), vec![row("bad"), row("ready")]);
    graph
        .envelope
        .activities
        .get_mut("idle")
        .unwrap()
        .layers
        .insert(
            "offense".to_string(),
            BehaviorLayerDescriptor::Selector(vec![BehaviorSelectorEntry::Row(
                BehaviorSelectorRow {
                    when: None,
                    motion: None,
                    action: Some(untimed(BAD)),
                },
            )]),
        );
    let scope = BrainScope::for_validation();
    let candidate = CandidateScope::for_validation();
    let mut warned = HashSet::new();
    let programs = GraphPrograms::bind(&scope, &candidate, Arc::new(graph.clone()), &mut warned);
    let bound = bind_entity(
        Arc::new(programs),
        None,
        &[],
        0,
        &postretro_foundation::attack_budget::AttackBudgetVocabulary::default(),
        &mut warned,
    );
    let mut brain = BrainComponent::from_graph(&graph);
    let mut scope = scope;
    // Both weapon rows are unavailable; no path entry/allocation occurs.
    let allocations = AllocSnapshot::arm();
    let pass = select_transitions(&bound, &mut scope, &mut brain, None);
    assert!(!pass.transitioned && pass.queued.is_none());
    assert!(action_for_path(&bound, &mut scope, &brain).is_none());
    assert_eq!(allocations.allocs_since(), 0);
}

// An untimed attack with no mark holds its turn while its cooldown runs, so
// only the decide's unavailability check ends it. Fails on code without that
// check: the owed cooldown keeps the turn past the decide that leaves `bad`.
#[test]
fn unavailable_weapon_cancels_burst_while_skipped_before_next_decide_releases_turn() {
    let mut graph = fixture_graph();
    graph.attacks.insert(BAD.to_string(), attack(RIFLE));
    graph
        .envelope
        .activities
        .insert("bad".to_string(), act("shoot", Some(untimed(BAD))));
    let (mut scene, enemy) = scene(&graph, "bad");
    scene.descriptors[0].weapon.as_mut().unwrap().primary = serde_json::from_value(
        serde_json::json!({"trigger":"press", "recoveryMs":1000, "steps":[
            {"kind":"shot"}, {"kind":"wait", "durationMs":16}, {"kind":"shot"},
            {"kind":"wait", "durationMs":16}, {"kind":"shot"},
        ]}),
    )
    .unwrap();
    assert_eq!(scene.tick().projectile_spawns.len(), 1, "burst starts");
    assert_eq!(held_names(&scene, enemy), vec![BAD]);
    scene.descriptors.clear();
    for run in [AiRun::Skip, AiRun::RunDormant { decide: false }] {
        assert!(
            tick_generation(&mut scene, 1, run)
                .projectile_spawns
                .is_empty()
        );
        assert_eq!(scene.state(enemy), "bad");
        assert_eq!(held_names(&scene, enemy), vec![BAD]);
        assert!(
            scene.runtime.weapons.executing_attack(enemy).is_none(),
            "invalid descriptor cancels execution immediately"
        );
    }
    assert!(
        tick_generation(&mut scene, 1, AiRun::RunDormant { decide: true })
            .projectile_spawns
            .is_empty()
    );
    assert_eq!(scene.state(enemy), "idle");
    assert!(
        held_names(&scene, enemy).is_empty(),
        "owed cooldown cannot keep an unavailable turn"
    );
    assert!(
        scene
            .brain(enemy)
            .attack_cooldown_remaining_ms
            .get(BAD)
            .is_some_and(|remaining| *remaining > 0.0),
        "fixture: the cooldown is still owed"
    );
}

#[test]
fn unavailable_wield_row_never_borrows_an_attack_turn_or_clip_moment() {
    let mut graph = fixture_graph();
    graph.envelope.activities.insert(
        "draw".to_string(),
        act(
            "shoot",
            Some(ActionVerb::Wield {
                name: "not_carried".to_string(),
                at: Some("hit".to_string()),
            }),
        ),
    );
    graph
        .envelope
        .transitions
        .insert("idle".to_string(), vec![row("draw"), row("ready")]);
    let (mut scene, enemy) = scene(&graph, "idle");
    let result = scene.tick();
    assert_eq!(scene.state(enemy), "ready");
    assert_eq!(
        result.projectile_spawns.len(),
        1,
        "the skipped wield's future moment never delays the attack"
    );
    assert_eq!(held_names(&scene, enemy), vec![SHOT]);
    assert!(scene.brain(enemy).attack_turns.request.is_none());
}

// An attack or a mark around a staggered activity does nothing while the enemy
// is down, so losing its weapon turns the enemy out only when it is not.
#[test]
fn losing_an_outer_attack_leaves_a_stagger_running() {
    for marked in [false, true] {
        for staggered in [true, false] {
            let label = format!("marked {marked}, staggered {staggered}");
            let mut graph = fixture_graph();
            graph.attacks.insert(BAD.to_string(), attack(RIFLE));
            let down = BehaviorActivityDescriptor {
                staggered,
                ..act("shoot", None)
            };
            let mut outer = act("shoot", (!marked).then(|| untimed(BAD)));
            outer.attack_turn = marked.then(|| BAD.to_string());
            outer.layers.insert(
                "combat".to_string(),
                BehaviorLayerDescriptor::Graph(BehaviorGraphEnvelope {
                    rest_exits: Default::default(),
                    initial: "down".to_string(),
                    activities: BTreeMap::from([("down".to_string(), down)]),
                    transitions: BTreeMap::new(),
                }),
            );
            graph.envelope.activities.insert("bad".to_string(), outer);
            let (mut scene, enemy) = scene(&graph, "bad");
            scene.tick();
            assert_eq!(held_names(&scene, enemy).is_empty(), staggered, "{label}");
            scene.descriptors.clear();
            tick_generation(&mut scene, 1, AiRun::Run);
            let expected = if staggered { "bad/combat/down" } else { "idle" };
            assert_eq!(enemy_state_path(&scene.reg, enemy), expected, "{label}");
        }
    }
}
