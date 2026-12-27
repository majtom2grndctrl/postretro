// An NPC's attack speed through a whole strike: latched as the release is
// entered, it paces the release and recover clips, the window and the cooldown,
// and nothing else.
// See: context/lib/entity_model.md §7c

use super::*;
use crate::sim::update_npc_rate_scales;
use postretro_entities::components::mesh::{MeshAnimation, resolve_pending_animation_stamps};
use postretro_foundation::MotionVerb;

/// Where a body stands in an enemy's arc for one tick.
const IN_ARC: Vec3 = Vec3::new(1.4, 0.0, -0.9);
const FAR: Vec3 = Vec3::new(9.0, 0.0, 0.0);
const TELL_MS: f32 = 100.0;

/// A strike scene ticked with the pose stage's scale write and the animation
/// clock the renderer samples.
struct Run {
    scene: Scene,
    enemy: EntityId,
    now: f64,
}

/// What one tick left on screen.
#[derive(Debug, Clone, PartialEq)]
struct Drawn {
    activity: String,
    scale: f32,
}

/// A tell, a one-second release with a `hit` span from 0.5 s to 0.6 s, and a
/// half-second recover, over and over.
fn strike_loop(attack: AttackParams) -> (Vec<ClipSpec>, BehaviorGraphDescriptor) {
    let marked = |state: &str| {
        let mut activity = act(state, None);
        activity.attack_turn = Some(JAB.to_string());
        activity
    };
    let graph = clip_graph(
        "tell",
        vec![
            ("tell", marked("windup")),
            ("release", act("attack_jab", Some(hit_jab()))),
            ("recover", marked("settle")),
            ("rest", act("attack_jab", None)),
        ],
        vec![
            ("tell", vec![edge("release", after_ms(TELL_MS))]),
            (
                "release",
                vec![GuardedRow {
                    after_moment: true,
                    ..edge("recover", guard_done())
                }],
            ),
            ("recover", vec![edge("tell", guard_done())]),
        ],
        vec![(JAB, attack)],
    );
    let clips = vec![
        one_shot("windup", 1.0, &[]),
        spanning("attack_jab", &[("hit", 0.5, 0.6)]),
        one_shot("settle", 0.5, &[]),
    ];
    (clips, graph)
}

impl Run {
    fn new(clips: Vec<ClipSpec>, graph: &BehaviorGraphDescriptor, seat: &str, speed: f32) -> Self {
        let mut scene = Scene::new(clips);
        let enemy = scene.spawn(0, graph, seat);
        let pawn = scene.pawn;
        stand(&mut scene, enemy);
        stand(&mut scene, pawn);
        let mut run = Self {
            scene,
            enemy,
            now: -f64::from(DT),
        };
        run.set_speed(speed);
        run
    }

    fn set_speed(&mut self, attack: f32) {
        let speeds = WeaponSpeedComponent {
            descriptor: None,
            switch: 1.0,
            reload: 1.0,
            attack,
        };
        self.scene.reg.set_component(self.enemy, speeds).unwrap();
    }

    /// The AI, the pose stage, then the frame that stamps what the tick switched.
    fn tick(&mut self) -> Drawn {
        self.now += f64::from(DT);
        self.scene.tick();
        update_npc_rate_scales(&mut self.scene.reg, self.now);
        resolve_pending_animation_stamps(&mut self.scene.reg, self.now);
        Drawn {
            activity: self.scene.state(self.enemy),
            scale: self.animation().rate_scale,
        }
    }

    fn animation(&self) -> MeshAnimation {
        let mesh = self.scene.reg.get_component::<MeshComponent>(self.enemy);
        mesh.unwrap().animation.clone().unwrap()
    }

    /// How far the clip clock and the drawn clip are apart, in clip seconds.
    fn drift(&self) -> f64 {
        let clock = self.scene.brain(self.enemy).clip_clock.time;
        (clock - self.animation().scaled_elapsed(self.now)).abs()
    }
}

/// The length of each unbroken stay in an activity, and the scales it drew at.
fn stays(drawn: &[Drawn]) -> Vec<(&str, usize, f32)> {
    let mut stays: Vec<(&str, usize, f32)> = Vec::new();
    for tick in drawn {
        match stays.last_mut() {
            Some((activity, ticks, scale)) if *activity == tick.activity => {
                assert_eq!(*scale, tick.scale, "{activity} changed pace: {drawn:?}");
                *ticks += 1;
            }
            _ => stays.push((&tick.activity, 1, tick.scale)),
        }
    }
    stays
}

// Pinned ordering P27.
#[test]
fn a_release_and_its_recover_run_at_the_speed_the_release_was_entered_at() {
    let strike = || swinging(1000.0, claw(json!({})));
    let run_with = |enters: Option<usize>| {
        let (clips, graph) = strike_loop(strike());
        let mut run = Run::new(clips, &graph, "tell", 2.0);
        let other = second_player(&mut run.scene, FAR);
        let mut drawn = Vec::new();
        let mut release = None;
        let mut hit = false;
        for tick in 0..110 {
            // Ticks counted from the release's entry tick.
            let since = release.map(|entry: usize| tick - entry);
            // Slowed to 1 with the clip under way.
            if since == Some(5) {
                run.set_speed(1.0);
            }
            let here = since.is_some() && since == enters;
            place(&mut run.scene, other, if here { IN_ARC } else { FAR });
            let seen = run.tick();
            assert!(run.drift() < 1.0e-6, "tick {tick}: {}", run.drift());
            if release.is_none() && seen.activity == "release" {
                release = Some(tick);
            }
            if since == Some(15) {
                let left = cooldown(&run.scene, run.enemy, JAB);
                assert!((left - 500.0).abs() < 1.0, "{left} ms");
            }
            hit |= since.is_some_and(|since| since < 30) && health(&run.scene, other) < 100.0;
            drawn.push(seen);
        }
        (drawn, hit)
    };

    let (drawn, _) = run_with(None);
    let stays = stays(&drawn);
    let names: Vec<_> = stays
        .iter()
        .map(|(name, _, scale)| (*name, *scale))
        .collect();
    assert_eq!(
        names,
        [
            ("tell", 1.0),
            ("release", 2.0),
            ("recover", 2.0),
            ("tell", 1.0),
            ("release", 1.0),
        ],
        "a tell never, and the next release at the speed it finds"
    );
    // Each clip's length over its speed, and the tick that sees it ended.
    assert_eq!((stays[1].1, stays[2].1), (31, 16), "{stays:?}");

    // The span is 500 ms to 600 ms of clip time: halved, ticks 15 to 18.
    let open: Vec<usize> = (0..30).filter(|&tick| run_with(Some(tick)).1).collect();
    assert_eq!(open, [15, 16, 17, 18]);
}

#[test]
fn an_attack_that_swings_no_strike_plays_at_its_own_rate() {
    let (clips, graph) = strike_loop(crate::weapon_attack("enemy.rifle"));
    let mut run = Run::new(clips, &graph, "tell", 2.0);
    run.scene.descriptors = vec![projectile_weapon_descriptor(
        "enemy.rifle",
        2.0,
        13.0,
        300.0,
    )];
    let drawn: Vec<_> = (0..110).map(|_| run.tick()).collect();
    assert!(drawn.iter().any(|tick| tick.activity == "recover"));
    assert!(drawn.iter().all(|tick| tick.scale == 1.0), "{drawn:?}");
    assert!(run.scene.brain(run.enemy).attack_pace.is_none());
}

#[test]
fn a_release_cut_short_leaves_no_scale_behind() {
    // Each ends the release ten ticks in, before its moment.
    type Cut = fn(&mut Run);
    let cuts: [(&str, Cut); 3] = [
        ("another activity on the same clip", |run| {
            run.scene.enter(run.enemy, "rest");
        }),
        ("a flinch", |run| {
            run.scene.switch(run.enemy, "hit_reaction");
        }),
        ("death", |run| {
            let health = run.scene.reg.get_component::<HealthComponent>(run.enemy);
            let mut health = health.unwrap().clone();
            health.current = 0.0;
            run.scene.reg.set_component(run.enemy, health).unwrap();
        }),
    ];
    for (what, cut) in cuts {
        let (clips, graph) = strike_loop(swinging(1000.0, claw(json!({}))));
        let mut run = Run::new(clips, &graph, "release", 2.0);
        for _ in 0..10 {
            assert_eq!(run.tick().scale, 2.0, "fixture: {what}");
        }
        cut(&mut run);
        for _ in 0..5 {
            assert_eq!(run.tick().scale, 1.0, "{what}");
        }
    }
}

#[test]
fn a_release_that_whiffs_costs_the_cooldown_its_swing_would_have() {
    let (clips, graph) = strike_loop(swinging(1000.0, claw(json!({}))));
    let mut run = Run::new(clips, &graph, "rest", 2.0);
    one_token(&mut run.scene, 1);
    draw_token_zero(&mut run.scene, run.enemy, JAB);
    // Another enemy holds the only turn, so the moment passes unstruck.
    let blocker = run.scene.spawn(1, &blocker_graph(), "guard");
    draw_token_zero(&mut run.scene, blocker, "slam");
    for _ in 0..3 {
        run.tick();
    }
    assert!(holds_turn(&run.scene, blocker), "fixture");
    run.scene.enter(run.enemy, "release");
    let mut held = false;
    for tick in 0..60 {
        let seen = run.tick();
        held |= holds_turn(&run.scene, run.enemy);
        // The NPC speeds up inside it: the cooldown keeps the latch.
        if tick == 5 {
            run.set_speed(4.0);
        }
        if seen.activity == "recover" {
            assert!(!held, "fixture: it never had a turn");
            let left = cooldown(&run.scene, run.enemy, JAB);
            assert!((left - 500.0).abs() < 1.0, "{left} ms");
            return;
        }
    }
    panic!("fixture: the release ends");
}

// Regression: a cooldown past 60 s left the built-in weapon with no program.
#[test]
fn a_cooldown_past_a_minute_is_kept_whole_and_paced() {
    for (speed, expected) in [(1.0, 90_000.0), (2.0, 45_000.0), (0.5, 180_000.0)] {
        let attack = swinging(90_000.0, claw(json!({})));
        let (clips, graph) = strike_loop(attack);
        graph.clone().validate().expect("the attack loads");
        let mut run = Run::new(clips, &graph, "tell", speed);
        let left = (0..200)
            .find_map(|_| {
                run.tick();
                Some(cooldown(&run.scene, run.enemy, JAB)).filter(|left| *left > 0.0)
            })
            .unwrap_or_else(|| panic!("speed {speed}: it swings"));
        assert!((left - expected).abs() < 20.0, "speed {speed}: {left} ms");
        assert!(health(&run.scene, run.scene.pawn) < 100.0, "speed {speed}");
    }
}

#[test]
fn a_leap_that_strikes_arrives_by_its_moment_at_its_latched_speed() {
    let (clips, mut graph) = strike_loop(swinging(1000.0, claw(json!({}))));
    let release = graph.envelope.activities.get_mut("release").unwrap();
    release.motion = Some(MotionVerb::Leap);
    let mut run = Run::new(clips, &graph, "release", 2.0);
    place(&mut run.scene, run.enemy, Vec3::new(-6.0, 0.0, -0.3));
    for tick in 0..14 {
        run.tick();
        // The moment is at 500 ms of clip time.
        let expected = 0.25 - tick as f32 * DT;
        let arrive = run.scene.agent(run.enemy).arrive_in_s.unwrap();
        assert!((arrive - expected).abs() < 1.0e-3, "tick {tick}: {arrive}");
    }
}
