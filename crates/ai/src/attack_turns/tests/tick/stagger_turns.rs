// Turns under a stagger: the one held ends as the enemy falls, whatever kept
// it, owing its refresh; an activity around the staggered one asks for nothing
// until it ends; and the enemy then waits in line as a new one.
// See: context/lib/entity_model.md §7c (Attack budget)

use super::*;

const DOWN: &str = "knockdown";
const ENGAGE: &str = "engage";
/// The flag that puts an enemy down, and holds it there.
const BROKEN: &str = "broken";

fn knockdown() -> BehaviorActivityDescriptor {
    BehaviorActivityDescriptor {
        staggered: true,
        ..idle()
    }
}

fn set_broken(reg: &mut EntityRegistry, enemy: EntityId, broken: bool) {
    reg.entity_state_mut(enemy)
        .unwrap()
        .set(BROKEN, if broken { 1.0 } else { 0.0 });
}

fn is_down(reg: &EntityRegistry, enemy: EntityId) -> bool {
    brain(reg, enemy).is_staggered()
}

/// `graph` with a root knockdown its `"*"` row enters while broken, and which
/// leaves for `back`.
fn breakable(mut graph: BehaviorGraphDescriptor, back: &str) -> BehaviorGraphDescriptor {
    let envelope = &mut graph.envelope;
    envelope.activities.insert(DOWN.to_string(), knockdown());
    envelope
        .transitions
        .insert("*".to_string(), vec![edge(DOWN, flag(BROKEN))]);
    envelope
        .transitions
        .insert(DOWN.to_string(), vec![edge(back, unflagged(BROKEN))]);
    graph.validate().expect("the graph validates")
}

/// A strike from the stance, held forever.
fn holding() -> BehaviorGraphDescriptor {
    breakable(
        unvalidated_queue_graph(
            vec![queued(SLAM, always())],
            vec![(SLAM, strike(2.0, 1.0, vec![token("melee")]))],
            NEVER,
        ),
        REST,
    )
}

/// A standing strike that then waits out a long cooldown, turn and all.
fn cooling() -> BehaviorGraphDescriptor {
    breakable(
        graph(
            "strike",
            vec![("strike", striking(SLAM)), (REST, idle())],
            vec![(
                "strike",
                vec![edge(REST, ge(BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT, 1.0))],
            )],
            vec![(SLAM, strike(2.0, 60_000.0, vec![token("melee")]))],
        ),
        REST,
    )
}

#[test]
fn a_turn_a_stagger_ends_frees_once_its_refresh_is_over() {
    for (kept_by, graph, initial) in [
        ("its mark", holding(), REST),
        ("its cooldown", cooling(), "strike"),
    ] {
        // The refresh, and the ticks of 16 ms until another may have the turn.
        for (refresh_ms, waits) in [(0.0, 0), (160.0, 10)] {
            let label = format!("kept by {kept_by}, refresh {refresh_ms}");
            let mut reg = EntityRegistry::new();
            budgets(&mut reg, (1, refresh_ms), (1, 0.0));
            let mut runtime = AiRuntime::deciding_every_tick();
            let pawn = spawn_player(&mut reg, player_spot());
            let holder = spawn_at(&mut reg, 0, &graph, initial);
            for _ in 0..8 {
                tick(&mut reg, &mut runtime);
            }
            let waiter = spawn_resting(&mut reg, 1, &holding());
            for _ in 0..8 {
                tick(&mut reg, &mut runtime);
            }
            assert_eq!(held(&reg, holder), [SLAM], "{label}: fixture");
            assert_eq!(requested(&reg, waiter).as_deref(), Some(SLAM), "{label}");
            let cooling = cooldown(&reg, holder, SLAM);

            set_broken(&mut reg, holder, true);
            for since in 0..=waits {
                assert!(held(&reg, waiter).is_empty(), "{label}: tick {since}");
                tick(&mut reg, &mut runtime);
                assert!(is_down(&reg, holder), "{label}: tick {since}");
                assert!(held(&reg, holder).is_empty(), "{label}: tick {since}");
            }
            assert_eq!(held(&reg, waiter), [SLAM], "{label}: after {waits} ticks");
            assert_eq!(melee_refreshing(&runtime, pawn), 0, "{label}");
            if cooling > 0.0 {
                let ran = cooling - cooldown(&reg, holder, SLAM);
                let expected = DT * 1000.0 * (waits + 1) as f32;
                assert!((ran - expected).abs() < 0.1, "{label}: it runs on: {ran}");
            }
        }
    }
}

/// How an activity around the staggered one concerns itself with an attack.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Outer {
    /// An action of its own, which only a graph built in Rust can hold beside
    /// a layer.
    Attack,
    /// A row of its `offense` selector.
    Selector,
    Mark,
}

/// `engage` offers `slam`, or is marked for it, around a stand and a knockdown.
fn nested(outer: Outer) -> BehaviorGraphDescriptor {
    let mut engage = match outer {
        Outer::Attack => striking(SLAM),
        Outer::Selector => {
            let mut engage = idle();
            engage.motion = None;
            engage.layers.insert(
                "offense".to_string(),
                BehaviorLayerDescriptor::Selector(vec![BehaviorSelectorEntry::Row(
                    BehaviorSelectorRow {
                        when: None,
                        motion: None,
                        action: striking(SLAM).action,
                    },
                )]),
            );
            engage
        }
        Outer::Mark => marked(idle(), SLAM),
    };
    let mut stand = idle();
    if outer == Outer::Mark {
        // A mark needs an engaged path under it.
        stand = striking(SWEEP);
        stand.attack_turn = Some(SLAM.to_string());
    }
    engage.layers.insert(
        "combat".to_string(),
        BehaviorLayerDescriptor::Graph(BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "stand".to_string(),
            activities: BTreeMap::from([
                ("stand".to_string(), stand),
                (DOWN.to_string(), knockdown()),
            ]),
            transitions: BTreeMap::from([
                ("*".to_string(), vec![edge(DOWN, flag(BROKEN))]),
                (DOWN.to_string(), vec![edge("stand", unflagged(BROKEN))]),
            ]),
        }),
    );
    graph(
        ENGAGE,
        vec![(ENGAGE, engage)],
        vec![],
        vec![
            (SLAM, strike(2.0, 100.0, vec![token("melee")])),
            (SWEEP, strike(0.01, 100.0, vec![token("heavy")])),
        ],
    )
}

#[test]
fn an_outer_attack_waits_for_the_stagger_to_end() {
    for outer in [Outer::Attack, Outer::Selector, Outer::Mark] {
        let mut reg = EntityRegistry::new();
        budgets(&mut reg, (1, 0.0), (1, 0.0));
        let mut runtime = AiRuntime::deciding_every_tick();
        let pawn = spawn_player(&mut reg, player_spot());
        let enemy = spawn_at(&mut reg, 0, &nested(outer), ENGAGE);
        let mut held_one = false;
        for _ in 0..4 {
            tick(&mut reg, &mut runtime);
            held_one |= held(&reg, enemy).contains(&SLAM.to_string());
        }
        assert!(held_one, "{outer:?}: fixture: it has the turn");
        assert_eq!(
            player_hp(&reg, pawn) < 100.0,
            outer != Outer::Mark,
            "{outer:?}: fixture"
        );

        // Well past its cooldown, and nothing else wants the turn.
        set_broken(&mut reg, enemy, true);
        let health = player_hp(&reg, pawn);
        for since in 0..200 {
            tick(&mut reg, &mut runtime);
            assert!(is_down(&reg, enemy), "{outer:?}: tick {since}");
            assert!(held(&reg, enemy).is_empty(), "{outer:?}: tick {since}");
            assert_eq!(requested(&reg, enemy), None, "{outer:?}: tick {since}");
        }
        assert_eq!(cooldown(&reg, enemy, SLAM), 0.0, "{outer:?}: fixture");
        assert_eq!(player_hp(&reg, pawn), health, "{outer:?}: struck nothing");

        set_broken(&mut reg, enemy, false);
        let mut held_again = false;
        for _ in 0..4 {
            tick(&mut reg, &mut runtime);
            held_again |= held(&reg, enemy).contains(&SLAM.to_string());
        }
        assert!(held_again, "{outer:?}: once it is up");
        assert_eq!(
            player_hp(&reg, pawn) < health,
            outer != Outer::Mark,
            "{outer:?}"
        );
    }
}

// First in line for a taken turn, broken, and up again before the turn frees:
// the enemy that stood behind it is served first.
#[test]
fn a_stagger_costs_the_place_in_line() {
    for outer in [
        None,
        Some(Outer::Attack),
        Some(Outer::Selector),
        Some(Outer::Mark),
    ] {
        let graph = outer.map_or_else(holding, nested);
        let initial = if outer.is_some() { ENGAGE } else { REST };
        let mut reg = EntityRegistry::new();
        budgets(&mut reg, (1, 0.0), (1, 0.0));
        let mut runtime = AiRuntime::deciding_every_tick();
        spawn_player(&mut reg, player_spot());
        let hog = spawn_at(
            &mut reg,
            0,
            &hog_graph("hog", vec![token("melee")]),
            "hog_act",
        );
        let mut settle = |reg: &mut EntityRegistry| {
            for _ in 0..8 {
                tick(reg, &mut runtime);
            }
        };
        settle(&mut reg);
        let first = spawn_at(&mut reg, 1, &graph, initial);
        settle(&mut reg);
        let second = spawn_at(&mut reg, 2, &graph, initial);
        settle(&mut reg);
        assert_eq!(held(&reg, hog), ["hog"], "{outer:?}: fixture");
        assert!(
            wait_since(&reg, first).unwrap() < wait_since(&reg, second).unwrap(),
            "{outer:?}: fixture: the first is ahead"
        );

        set_broken(&mut reg, first, true);
        settle(&mut reg);
        assert!(is_down(&reg, first), "{outer:?}: fixture");
        assert_eq!(wait_since(&reg, first), None, "{outer:?}: out of the line");
        set_broken(&mut reg, first, false);
        settle(&mut reg);
        assert_eq!(requested(&reg, first).as_deref(), Some(SLAM), "{outer:?}");
        assert!(
            wait_since(&reg, first).unwrap() > wait_since(&reg, second).unwrap(),
            "{outer:?}: back in it, behind the second"
        );

        reg.despawn(hog).unwrap();
        tick(&mut reg, &mut runtime);
        assert_eq!(held(&reg, second), [SLAM], "{outer:?}");
        assert!(held(&reg, first).is_empty(), "{outer:?}");
    }
}

// Regression: a queued row of the activity around a staggered one asked for its
// turn all through the stagger. Loading takes `queue` on a posed activity's rows
// alone, which no composite is, so the graph is built by hand.
#[test]
fn a_queued_row_around_a_stagger_asks_for_no_turn() {
    let run = |staggered: bool| {
        let mut graph = nested(Outer::Selector);
        let envelope = &mut graph.envelope;
        envelope.activities.insert("out".to_string(), idle());
        envelope.transitions.insert(
            ENGAGE.to_string(),
            vec![GuardedRow {
                queue: Some(SWEEP.to_string()),
                ..edge("out", always())
            }],
        );
        let engage = envelope.activities.get_mut(ENGAGE).unwrap();
        engage.layers.remove("offense").unwrap();
        let Some(BehaviorLayerDescriptor::Graph(combat)) = engage.layers.get_mut("combat") else {
            panic!("fixture: the combat layer");
        };
        combat.initial = DOWN.to_string();
        combat.activities.get_mut(DOWN).unwrap().staggered = staggered;
        combat.transitions.clear();
        graph
            .attacks
            .insert(SWEEP.to_string(), strike(2.0, 100.0, vec![token("heavy")]));
        let mut reg = EntityRegistry::new();
        budgets(&mut reg, (1, 0.0), (1, 0.0));
        let mut runtime = AiRuntime::deciding_every_tick();
        spawn_player(&mut reg, player_spot());
        // Another enemy has the one turn, so a request stands.
        let hog = hog_graph("hog", vec![token("heavy")]);
        spawn_at(&mut reg, 0, &hog, "hog_act");
        tick(&mut reg, &mut runtime);
        let enemy = spawn_at(&mut reg, 1, &graph, ENGAGE);
        let mut asked = Vec::new();
        for _ in 0..8 {
            tick(&mut reg, &mut runtime);
            asked.push((requested(&reg, enemy), wait_since(&reg, enemy).is_some()));
        }
        assert_eq!(is_down(&reg, enemy), staggered, "fixture");
        asked
    };
    assert!(
        run(false).contains(&(Some(SWEEP.to_string()), true)),
        "fixture: around any other activity it asks"
    );
    assert!(run(true).iter().all(|asked| *asked == (None, false)));
}

// A stagger closes the outer attack, not the rows around it: one that waits on
// that attack's cooldown opens when it would around any other activity.
#[test]
fn a_row_around_a_stagger_reads_the_outer_attacks_cooldown() {
    let leaves = |staggered: bool| {
        let mut graph = nested(Outer::Attack);
        let envelope = &mut graph.envelope;
        envelope.activities.insert("out".to_string(), idle());
        envelope.transitions.insert(
            ENGAGE.to_string(),
            vec![edge(
                "out",
                IrNode::Le {
                    a: Box::new(brain_input(BRAIN_ATTACK_COOLDOWN_MS_INPUT)),
                    b: number(0.0),
                },
            )],
        );
        let engage = envelope.activities.get_mut(ENGAGE).unwrap();
        let Some(BehaviorLayerDescriptor::Graph(combat)) = engage.layers.get_mut("combat") else {
            panic!("fixture: the combat layer");
        };
        combat.initial = DOWN.to_string();
        combat.activities.get_mut(DOWN).unwrap().staggered = staggered;
        combat
            .transitions
            .insert(DOWN.to_string(), vec![edge("stand", flag("never"))]);
        let mut reg = EntityRegistry::new();
        budgets(&mut reg, (1, 0.0), (1, 0.0));
        let mut runtime = AiRuntime::deciding_every_tick();
        // Out of reach, so only the cooldown set here ever runs.
        spawn_player(&mut reg, Vec3::new(5.0, 0.0, 0.0));
        let enemy = spawn_at(&mut reg, 0, &graph, ENGAGE);
        assert_eq!(is_down(&reg, enemy), staggered, "fixture");
        set_cooldown(&mut reg, enemy, SLAM, 160.0);
        (0..30).position(|_| {
            tick(&mut reg, &mut runtime);
            state(&reg, enemy) == "out"
        })
    };
    let around_another = leaves(false);
    assert!(
        around_another.is_some_and(|tick| tick > 5),
        "fixture: {around_another:?}"
    );
    assert_eq!(leaves(true), around_another);
}
