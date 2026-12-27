// The target an NPC keeps through an attack, tell to recovery: against a
// nearer body and against one that hurts it; and where targets are ranked again.
// See: context/lib/entity_model.md §7c

use super::super::stance_lowering::behavior_from_typescript;
use super::*;

#[path = "kept_target_loss_tests.rs"]
mod loss;

/// The first target's place: every form of attack reaches it.
const FIRST_SPOT: Vec3 = Vec3::new(1.8, 0.0, -0.3);
/// Nearer than [`FIRST_SPOT`] by more than the switch margin, in no swing's
/// arc.
const NEARER: Vec3 = Vec3::new(-0.5, 0.0, -0.3);
/// In reach and arc, nearer by less than the switch margin.
const BESIDE_IT: Vec3 = Vec3::new(1.4, 0.0, -0.9);
/// Within every gun's range, far past the first target.
const FARTHER: Vec3 = Vec3::new(3.5, 0.0, -0.3);
const GUN: &str = "enemy.rifle";
const REST: &str = "ready";
const TELL: &str = "slam_ready";
const RELEASE: &str = "slam_release";
const RECOVER: &str = "slam_recover";
const SLAM: &str = "slam";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Form {
    Swing,
    Burst,
    Projectile,
}
const FORMS: [Form; 3] = [Form::Swing, Form::Burst, Form::Projectile];

impl Form {
    fn attack(self) -> AttackParams {
        match self {
            // Open past the release, into the recovery.
            Self::Swing => swinging(
                0.0,
                claw(json!({ "window": { "startMs": 0, "endMs": 100 } })),
            ),
            Self::Burst | Self::Projectile => shooting(),
        }
    }

    fn weapons(self) -> Vec<EntityTypeDescriptor> {
        match self {
            Self::Swing => vec![],
            Self::Burst => vec![burst_weapon(GUN, 3, 100.0)],
            Self::Projectile => vec![burst_weapon(GUN, 1, 100.0)],
        }
    }
}

fn shooting() -> AttackParams {
    AttackParams {
        weapon: Some(GUN.to_string()),
        damage: None,
        max_range: None,
        cooldown_ms: None,
        ..contact_attack(0.0)
    }
}

/// How the other player becomes the better target.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Better {
    Nearer,
    Hurts,
}

/// Provoked past its tolerance by 1 damage, for longer than any test runs.
fn provokable(graph: &mut BehaviorGraphDescriptor) {
    graph.retaliation = Some(RetaliationDescriptor {
        window_ms: 60_000.0,
        damage_weight: 1.0,
        recency_weight: 0.001,
    });
}

fn offer(scene: &mut Scene, enemy: EntityId, other: EntityId, better: Better) {
    match better {
        Better::Nearer => place(scene, other, NEARER),
        Better::Hurts => {
            let state = scene.reg.entity_state_mut(enemy).unwrap();
            state.set(ARCHETYPE_TOLERANCE_STATE_FIELD, 1.0);
            let mut brain = scene.brain(enemy);
            brain.record_attacker_damage(other, 20.0);
            scene.reg.set_component(enemy, brain).unwrap();
        }
    }
}

fn target(scene: &Scene, enemy: EntityId) -> Option<EntityId> {
    enemy_acquired_target(&scene.reg, enemy)
}

/// The states every attack here plays: a 0.2 s hold on a looping wind-up, a
/// release striking at 0.5 s, and a 0.4 s recovery.
fn clips() -> Vec<ClipSpec> {
    vec![
        looping("windup", 2.0, &[]),
        one_shot("strike", 0.6, &[("hit", 0.5)]),
        one_shot("recoil", 0.4, &[]),
    ]
}

/// A brute resting in `ready`, whose `slam` is an attack of `form` with a tell,
/// a release and a recovery, lowered from its script; its player at
/// [`FIRST_SPOT`] and another out of the way.
fn telegraphed(form: Form) -> (Scene, EntityId, EntityId) {
    let mut graph = behavior_from_typescript(
        &format!("kept-target-{form:?}"),
        r#"import { brain, defineAttack, defineEntity, defineMod, defineStance } from "postretro";
        const ready = defineStance({ animation: "windup", holdMs: 200 });
        const slam = defineAttack({
          damage: 8, maxRange: 3, cooldownMs: 1,
          beginningStance: ready, release: { animation: "strike" }, recover: { animation: "recoil" },
        });
        export default defineMod({ name: "Kept", id: "kept", version: "1", entities: [
          defineEntity({ canonicalName: "brute", components: { behavior: {
            initial: "approach", moveSpeed: 3,
            activities: { approach: { animation: "walk", motion: "hold" } },
            transitions: {
              approach: [{ to: ready }],
              ready: [{ to: slam }, { to: "approach", when: brain.timeInActivityMs.ge(90000) }],
            },
          } } }),
        ] });"#,
    );
    graph.attacks.insert(SLAM.to_string(), form.attack());
    provokable(&mut graph);
    let mut scene = Scene::new(clips());
    scene.descriptors = form.weapons();
    let (enemy, other) = engage(&mut scene, &graph, "approach");
    (scene, enemy, other)
}

/// An enemy on `graph` before the scene's player at [`FIRST_SPOT`], and another
/// player at [`FARTHER`].
fn engage(scene: &mut Scene, graph: &BehaviorGraphDescriptor, state: &str) -> (EntityId, EntityId) {
    let enemy = scene.spawn(0, graph, state);
    let pawn = scene.pawn;
    stand(scene, enemy);
    stand(scene, pawn);
    place(scene, pawn, FIRST_SPOT);
    let other = second_player(scene, FARTHER);
    (enemy, other)
}

/// What one tick left: the state, the target, and shots launched or swings
/// started.
#[derive(Debug, Clone, PartialEq)]
struct Step {
    state: String,
    target: Option<EntityId>,
    fired: usize,
}

fn step(scene: &mut Scene, enemy: EntityId) -> Step {
    let result = scene.tick();
    Step {
        state: scene.state(enemy),
        target: target(scene, enemy),
        fired: result
            .projectile_spawns
            .len()
            .max(usize::from(attacked(&result))),
    }
}

/// Tick until `enemy` stands in `state`.
fn reach(scene: &mut Scene, enemy: EntityId, state: &str) {
    assert!(
        tick_until(scene, 120, |scene| scene.state(enemy) == state),
        "fixture: it reaches `{state}`, not `{}`",
        scene.state(enemy)
    );
}

fn tick_until(scene: &mut Scene, limit: usize, done: impl Fn(&Scene) -> bool) -> bool {
    (0..limit).any(|_| {
        scene.tick();
        done(scene)
    })
}

/// The steps from `scene` now to the first back at rest.
fn to_rest(scene: &mut Scene, enemy: EntityId) -> Vec<Step> {
    let mut steps = Vec::new();
    for _ in 0..200 {
        steps.push(step(scene, enemy));
        if steps.last().unwrap().state == REST {
            return steps;
        }
    }
    panic!("fixture: the attack ends: {steps:?}");
}

// ---------------------------------------------------------------------------
// A better target
// ---------------------------------------------------------------------------

// P40. The first decide after the attack is the tick after its recovery leaves
// for the rest; with no cooldown the next attack begins there, on the other.
#[test]
fn a_better_target_mid_attack_is_taken_only_after_it() {
    for form in FORMS {
        for phase in [TELL, RELEASE, RECOVER] {
            let undisturbed = {
                let (mut scene, enemy, _) = telegraphed(form);
                reach(&mut scene, enemy, phase);
                to_rest(&mut scene, enemy)
            };
            assert!(
                phase == RECOVER || undisturbed.iter().any(|step| step.fired > 0),
                "fixture: {form:?} fires"
            );
            for better in [Better::Nearer, Better::Hurts] {
                let label = format!("{form:?}, {better:?} in `{phase}`");
                let (mut scene, enemy, other) = telegraphed(form);
                let first = scene.pawn;
                reach(&mut scene, enemy, phase);
                assert_eq!(target(&scene, enemy), Some(first), "fixture: {label}");
                offer(&mut scene, enemy, other, better);
                let steps = to_rest(&mut scene, enemy);
                assert_eq!(steps, undisturbed, "{label}: nothing changes or is cut");
                assert!(
                    steps.iter().all(|step| step.target == Some(first)),
                    "{label}: {steps:?}"
                );
                assert_eq!(
                    step(&mut scene, enemy).target,
                    Some(other),
                    "{label}: the first decide after it"
                );
            }
        }
    }
}

// The same between decides that come every fourth tick: no tick of the attack
// has another target, and a decide at rest takes it.
#[test]
fn a_better_target_waits_out_an_attack_at_the_production_cadence() {
    for form in FORMS {
        let (mut scene, enemy, other) = telegraphed(form);
        scene.runtime = AiRuntime::noticing_on_sight();
        let first = scene.pawn;
        reach(&mut scene, enemy, TELL);
        offer(&mut scene, enemy, other, Better::Nearer);
        let steps = to_rest(&mut scene, enemy);
        assert!(
            steps.iter().all(|step| step.target == Some(first)),
            "{form:?}: {steps:?}"
        );
        assert!(
            tick_until(
                &mut scene,
                crate::decide::DECIDE_INTERVAL_TICKS as usize,
                |scene| { target(scene, enemy) == Some(other) }
            ),
            "{form:?}: the first decide after it"
        );
    }
}

/// Budget one turn a target, and have a neighbour on the first player's far side
/// hold the one on it.
fn take_the_one_turn(scene: &mut Scene) {
    one_token(scene, 1);
    let first = scene.pawn;
    place(scene, first, FIRST_SPOT);
    let mut graph = blocker_graph();
    graph.candidate_filter = Some(IrNode::Le {
        a: Box::new(brain_input(CANDIDATE_DISTANCE_INPUT)),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(2.0),
        }),
    });
    let holder = scene.spawn(1, &graph, "guard");
    place(scene, holder, FARTHER);
    draw_token_zero(scene, holder, SLAM);
    scene.tick();
    assert_eq!(target(scene, holder), Some(first), "fixture");
    assert!(holds_turn(scene, holder), "fixture: the one turn is taken");
}

// Waiting in the stance's rest is no attack: the better target is taken there.
#[test]
fn a_better_target_is_taken_at_a_rest_waiting_for_its_turn() {
    for better in [Better::Nearer, Better::Hurts] {
        let (mut scene, enemy, other) = telegraphed(Form::Swing);
        place(&mut scene, other, AWAY * 1.5);
        take_the_one_turn(&mut scene);
        draw_token_zero(&mut scene, enemy, SLAM);
        reach(&mut scene, enemy, REST);
        for _ in 0..5 {
            scene.tick();
            assert!(!holds_turn(&scene, enemy), "fixture: no room");
        }
        offer(&mut scene, enemy, other, better);
        assert_eq!(step(&mut scene, enemy).target, Some(other), "{better:?}");
    }
}

// Row 68, with no tell and no recovery: the attack is its shots or its window,
// and its 6000 ms cooldown is no part of it.
#[test]
fn an_attack_with_no_tell_or_recovery_ends_with_its_last_shot_or_window_tick() {
    let window = claw(json!({ "window": { "startMs": 0, "endMs": 200 } }));
    for (label, attack, weapons) in [
        ("a swing", swinging(6000.0, window), vec![]),
        ("a burst", shooting(), vec![slow_burst()]),
    ] {
        let graph = clip_graph(
            "jab",
            vec![("jab", act("idle", Some(untimed(JAB))))],
            vec![],
            vec![(JAB, attack)],
        );
        let mut scene = Scene::new(vec![]);
        scene.descriptors = weapons;
        let (enemy, other) = engage(&mut scene, &graph, "jab");
        let first = scene.pawn;
        assert_eq!(step(&mut scene, enemy).fired, 1, "{label}: it starts");
        place(&mut scene, other, NEARER);
        // 200 ms after the start on tick 0, whichever it is.
        for tick in 1..=12 {
            assert_eq!(
                step(&mut scene, enemy).target,
                Some(first),
                "{label}: tick {tick}"
            );
        }
        assert_eq!(step(&mut scene, enemy).target, Some(other), "{label}");
        let left = cooldown(&scene, enemy, JAB);
        assert!(left > 5000.0, "{label}: on cooldown, {left}");
    }
}

/// Three shots 100 ms apart, then six seconds.
fn slow_burst() -> EntityTypeDescriptor {
    let mut descriptor = burst_weapon(GUN, 3, 100.0);
    let primary = &mut descriptor.weapon.as_mut().unwrap().primary;
    let mut fields = serde_json::to_value(&*primary).unwrap();
    fields["recoveryMs"] = json!(6000);
    *primary = serde_json::from_value(fields).unwrap();
    descriptor
}

// Row 68: a hand-written wind-up without its turn only waits, so the better
// target, on whom there is room, is taken and the turn granted there.
#[test]
fn a_hand_written_wind_up_waiting_for_its_turn_takes_the_better_target() {
    let mut windup = act("windup", None);
    windup.attack_turn = Some(JAB.to_string());
    let graph = clip_graph(
        "windup",
        vec![("windup", windup)],
        vec![],
        vec![(JAB, swinging(1000.0, claw(json!({}))))],
    );
    let mut scene = Scene::new(clips());
    let first = scene.pawn;
    take_the_one_turn(&mut scene);
    let (enemy, other) = engage(&mut scene, &graph, "windup");
    place(&mut scene, other, AWAY * 1.5);
    draw_token_zero(&mut scene, enemy, JAB);
    for _ in 0..5 {
        scene.tick();
        assert_eq!(target(&scene, enemy), Some(first));
        assert!(!holds_turn(&scene, enemy), "fixture: no room");
    }
    place(&mut scene, other, NEARER);
    scene.tick();
    assert_eq!(target(&scene, enemy), Some(other));
    assert!(holds_turn(&scene, enemy), "granted where there is room");
}

// A mark over a whole fight holds its turn through the approach below it, which
// is no attack either: the better target is taken and the turn moves to it.
#[test]
fn a_better_target_is_taken_on_an_approach_under_a_marked_fight() {
    let mut fight = act("idle", None);
    fight.motion = None;
    fight.attack_turn = Some(JAB.to_string());
    let approach = authored_state("walk", MotionVerb::ChaseTarget, None);
    fight.layers.insert(
        "moves".to_string(),
        BehaviorLayerDescriptor::Graph(BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "approach".to_string(),
            activities: BTreeMap::from([("approach".to_string(), approach)]),
            transitions: BTreeMap::new(),
        }),
    );
    let graph = clip_graph(
        "fight",
        vec![("fight", fight)],
        vec![],
        vec![(JAB, swinging(1000.0, claw(json!({}))))],
    );
    let mut scene = Scene::new(vec![]);
    let (enemy, other) = engage(&mut scene, &graph, "fight");
    for _ in 0..5 {
        scene.tick();
    }
    assert_eq!(target(&scene, enemy), Some(scene.pawn));
    assert!(holds_turn(&scene, enemy), "fixture: the mark holds a turn");
    place(&mut scene, other, NEARER);
    scene.tick();
    assert_eq!(target(&scene, enemy), Some(other));
    let brain = scene.brain(enemy);
    assert!(brain.attack_turns.held().all(|turn| turn.target == other));
}

// ---------------------------------------------------------------------------
// One attack into the next
// ---------------------------------------------------------------------------

type Named<T> = Vec<(String, T)>;

/// A hand-written attack: a marked tell, a release and a marked recovery, each
/// named with `name`, the recovery leaving for `next`'s tell with no rest
/// between.
fn link(
    name: &'static str,
    next: &'static str,
) -> (Named<BehaviorActivityDescriptor>, Named<Vec<GuardedRow>>) {
    let marked = |state| {
        let mut activity = act(state, None);
        activity.attack_turn = Some(name.to_string());
        activity
    };
    let leave = GuardedRow {
        after_moment: true,
        ..edge(&format!("{name}_recover"), after_ms(0.0))
    };
    (
        vec![
            (format!("{name}_tell"), marked("windup")),
            (
                format!("{name}_release"),
                act("strike", Some(timed(name, "hit"))),
            ),
            (format!("{name}_recover"), marked("recoil")),
        ],
        vec![
            (
                format!("{name}_tell"),
                vec![edge(&format!("{name}_release"), after_ms(150.0))],
            ),
            (format!("{name}_release"), vec![leave]),
            (
                format!("{name}_recover"),
                vec![edge(&format!("{next}_tell"), after_ms(200.0))],
            ),
        ],
    )
}

// P43: a chain through two attacks and back, and an attack that runs into its
// own tell. The other player becomes the better target in each release, and the
// tell after its recovery begins on it, with its turn.
#[test]
fn a_chain_of_attacks_ranks_targets_between_them() {
    for chain in [&["one", "two"][..], &["one"][..]] {
        let (mut activities, mut rows) = (Vec::new(), Vec::new());
        for (index, name) in chain.iter().enumerate() {
            let (states, edges) = link(name, chain[(index + 1) % chain.len()]);
            activities.extend(states);
            rows.extend(edges);
        }
        let graph = clip_graph(
            "one_tell",
            activities
                .iter()
                .map(|(name, activity)| (name.as_str(), activity.clone()))
                .collect(),
            rows.iter()
                .map(|(name, rows)| (name.as_str(), rows.clone()))
                .collect(),
            chain
                .iter()
                .map(|name| (*name, swinging(0.0, claw(json!({ "arc": 360 })))))
                .collect(),
        );
        let mut scene = Scene::new(clips());
        let (enemy, other) = engage(&mut scene, &graph, "one_tell");
        let mut better = [other, scene.pawn].into_iter().cycle();
        let mut on = scene.pawn;
        for (link, name) in chain.iter().cycle().take(4).enumerate() {
            let label = format!("{chain:?}, attack {link}");
            reach(&mut scene, enemy, &format!("{name}_release"));
            assert_eq!(target(&scene, enemy), Some(on), "{label}");
            let next = better.next().unwrap();
            place(&mut scene, on, FIRST_SPOT);
            place(&mut scene, next, NEARER);
            let tell = format!("{}_tell", chain[(link + 1) % chain.len()]);
            for _ in 0..120 {
                let step = step(&mut scene, enemy);
                if step.state == tell {
                    break;
                }
                assert_eq!(step.target, Some(on), "{label}: `{}`", step.state);
            }
            assert_eq!(scene.state(enemy), tell, "fixture: {label}");
            assert_eq!(target(&scene, enemy), Some(next), "{label}: ranked between");
            let turns: Vec<_> = scene
                .brain(enemy)
                .attack_turns
                .held()
                .map(|turn| turn.target)
                .collect();
            assert_eq!(turns, vec![next], "{label}: its turn is on the new target");
            on = next;
        }
    }
}
