// An emitter's effect over shown time: rates, reloads and a moving source.
// See: context/lib/entity_model.md §8.

use glam::Quat;

use super::tests::{by_lifetime, close_vec, coast, effect};
use super::*;
use postretro_foundation::{DrawRange, ParticleDirection};

fn resting() -> EffectSource {
    EffectSource {
        point: Vec3::ZERO,
        normal: Vec3::Y,
        struck: false,
        shot: None,
        axes: Quat::IDENTITY,
        velocity: Vec3::ZERO,
    }
}

fn layer(sprite: &str) -> ParticleLayer {
    ParticleLayer::new(
        ParticleBlend::Additive,
        sprite,
        DrawRange::new(4000.0, 6000.0),
    )
}

/// An emitter and the pool it throws into. A sprite's collection is its
/// name's length.
struct Emitter {
    pool: ParticlePool,
    run: EffectRun,
}

impl Emitter {
    fn new(layers: Vec<ParticleLayer>) -> Self {
        Self {
            pool: ParticlePool::new(),
            run: EffectRun::new(&effect("vent", layers), 7, |sprite| Some(sprite.len())),
        }
    }

    fn reload(&mut self, layers: Vec<ParticleLayer>) {
        self.run
            .adopt(&effect("vent", layers), |sprite| Some(sprite.len()));
    }

    /// Show it for this many hundredths of a second, a frame each.
    fn show(&mut self, hundredths: usize, rate_scale: f32) {
        for _ in 0..hundredths {
            let step = RunStep {
                from: resting(),
                to: resting(),
                delta: 0.01,
                rate_scale,
            };
            self.run.advance(&mut self.pool, &step);
            coast(&mut self.pool, 0.01);
        }
    }

    fn count(&self, sprite: &str) -> usize {
        self.pool
            .iter()
            .filter(|view| view.collection == sprite.len())
            .count()
    }
}

#[test]
fn a_moving_turning_emitter_throws_the_same_particles_at_every_frame_rate() {
    let smoke = effect(
        "smoke",
        vec![
            ParticleLayer {
                delay_ms: DrawRange::fixed(110.0),
                burst: [5, 5],
                rate: 30.0,
                direction: ParticleDirection::Along([1.0, 0.0, 0.0]),
                speed: DrawRange::new(0.5, 1.0),
                inherit_velocity: 0.5,
                ..layer("smoke")
            },
            ParticleLayer {
                rate: 25.0,
                duration_ms: Some(333.0),
                speed: DrawRange::fixed(1.0),
                ..layer("spark")
            },
        ],
    );
    let velocity = Vec3::new(3.0, 0.0, -1.0);
    let source_at = |time: f32| {
        let axes = Quat::from_rotation_z(time);
        EffectSource {
            point: velocity * time,
            normal: axes * Vec3::Y,
            struck: false,
            shot: None,
            axes,
            velocity,
        }
    };
    let runs = [(0.05_f32, 20), (1.0 / 240.0, 240)].map(|(delta, frames)| {
        let mut pool = ParticlePool::new();
        let mut run = EffectRun::new(&smoke, 3, |_| Some(0));
        for frame in 0..frames {
            let step = RunStep {
                from: source_at(frame as f32 * delta),
                to: source_at((frame + 1) as f32 * delta),
                delta,
                rate_scale: 1.0,
            };
            run.advance(&mut pool, &step);
            coast(&mut pool, delta);
        }
        assert_eq!(run.live(&pool), pool.len());
        by_lifetime(&pool)
    });
    // A burst and 0.89 s at 30, beside a third of a second at 25.
    assert_eq!(runs[0].len(), 5 + 27 + 9);
    assert_eq!(runs[1].len(), runs[0].len());
    for (slow, fast) in runs[0].iter().zip(&runs[1]) {
        // The turn between two frames is not quite an arc.
        assert!((slow.velocity - fast.velocity).length() < 2e-3);
        assert!((slow.position - fast.position).length() < 5e-3);
        assert!((slow.age - fast.age).abs() < 1e-3);
    }
}

#[test]
fn a_layer_passes_on_only_the_share_of_the_sources_velocity_it_names() {
    for (inherit_velocity, expected) in [(0.0, Vec3::Y), (0.5, Vec3::new(2.0, 1.0, 0.0))] {
        let puff = effect(
            "puff",
            vec![ParticleLayer {
                burst: [1, 1],
                speed: DrawRange::fixed(1.0),
                inherit_velocity,
                ..layer("puff")
            }],
        );
        let moving = EffectSource {
            velocity: Vec3::X * 4.0,
            ..resting()
        };
        let mut pool = ParticlePool::new();
        let step = RunStep {
            from: moving,
            to: moving,
            delta: 0.01,
            rate_scale: 1.0,
        };
        EffectRun::new(&puff, 0, |_| Some(0)).advance(&mut pool, &step);
        close_vec(pool.iter().next().unwrap().velocity, expected);
    }
}

#[test]
fn a_rate_scale_of_zero_stops_rates_while_time_and_bursts_run_on() {
    let mut vent = Emitter::new(vec![
        ParticleLayer {
            rate: 10.0,
            ..layer("endless")
        },
        ParticleLayer {
            delay_ms: DrawRange::fixed(205.0),
            burst: [3, 3],
            ..layer("late")
        },
        ParticleLayer {
            rate: 20.0,
            duration_ms: Some(300.0),
            ..layer("timed")
        },
    ]);
    vent.show(50, 0.0);
    assert_eq!(vent.count("late"), 3, "a burst falls due at any scale");
    assert_eq!(vent.pool.len(), 3);
    vent.show(45, 1.0);
    assert_eq!(vent.count("endless"), 5);
    assert_eq!(vent.count("timed"), 0, "its window passed unused");
    assert_eq!(vent.count("late"), 3);
    // Half the rate from here.
    vent.show(100, 0.5);
    assert_eq!(vent.count("endless"), 10);
}

#[test]
fn a_reload_restarts_nothing_and_a_new_place_begins_now() {
    let spent = ParticleLayer {
        burst: [4, 4],
        rate: 20.0,
        duration_ms: Some(245.0),
        ..layer("spent")
    };
    let waiting = ParticleLayer {
        delay_ms: DrawRange::fixed(1000.0),
        burst: [2, 2],
        ..layer("waiting")
    };
    let running = ParticleLayer {
        rate: 10.0,
        ..layer("run")
    };
    let mut vent = Emitter::new(vec![spent.clone(), waiting.clone(), running.clone()]);
    vent.show(55, 1.0);
    assert_eq!(vent.count("spent"), 4 + 5);
    assert_eq!(vent.count("waiting"), 0);
    assert_eq!(vent.count("run"), 6);

    let reloaded = vec![
        ParticleLayer {
            delay_ms: DrawRange::fixed(300.0),
            burst: [6, 6],
            duration_ms: Some(5000.0),
            sprite: "spent again".to_owned(),
            ..spent
        },
        ParticleLayer {
            delay_ms: DrawRange::fixed(700.0),
            ..waiting
        },
        ParticleLayer {
            sprite: "running on".to_owned(),
            ..running
        },
        ParticleLayer {
            burst: [8, 8],
            ..layer("newcomer!")
        },
    ];
    vent.reload(reloaded.clone());
    vent.show(10, 1.0);
    assert_eq!(vent.count("spent"), 9, "live particles keep their layer");
    assert_eq!(vent.count("spent again"), 0);
    assert_eq!(vent.count("waiting"), 0);
    assert_eq!(vent.count("newcomer!"), 8);
    // Its delay counts from when the emitter was first shown.
    vent.show(10, 1.0);
    assert_eq!(vent.count("waiting"), 2);
    assert_eq!(vent.run.live(&vent.pool), vent.pool.len());

    // A layer taken away and put back is still spent.
    vent.reload(vec![reloaded[0].clone()]);
    vent.show(5, 1.0);
    vent.reload(reloaded);
    vent.show(100, 1.0);
    assert_eq!(vent.count("spent again"), 0);
    assert_eq!(vent.count("newcomer!"), 8);
    assert_eq!(vent.count("waiting"), 2);
    // Ten a second for the 1.75 s its layer was there, less the six before.
    assert_eq!(vent.count("running on"), 18 - 6);
}

#[test]
fn a_reload_that_moves_layers_neither_stops_a_running_one_nor_repeats_a_spent_one() {
    let flash = ParticleLayer {
        burst: [4, 4],
        rate: 20.0,
        duration_ms: Some(100.0),
        ..layer("flash")
    };
    let smoke = ParticleLayer {
        rate: 10.0,
        ..layer("smoking")
    };
    let mut vent = Emitter::new(vec![flash.clone(), smoke.clone()]);
    vent.show(35, 1.0);
    assert_eq!((vent.count("flash"), vent.count("smoking")), (4 + 2, 4));

    // The layer before it goes.
    vent.reload(vec![smoke.clone()]);
    vent.show(20, 1.0);
    assert_eq!((vent.count("flash"), vent.count("smoking")), (6, 6));
    // One comes in before both.
    let newcomer = ParticleLayer {
        burst: [3, 3],
        ..layer("new")
    };
    vent.reload(vec![newcomer, flash.clone(), smoke]);
    vent.show(20, 1.0);
    assert_eq!((vent.count("flash"), vent.count("smoking")), (6, 8));
    assert_eq!(vent.count("new"), 3);
    assert_eq!(vent.run.live(&vent.pool), vent.pool.len());

    // An edit that takes the end off a spent rate starts it again, not its
    // burst.
    let endless = ParticleLayer {
        duration_ms: None,
        ..flash.clone()
    };
    let mut vent = Emitter::new(vec![flash]);
    vent.show(35, 1.0);
    vent.reload(vec![endless]);
    vent.show(20, 1.0);
    assert!((6 + 3..=6 + 5).contains(&vent.count("flash")));
}

#[test]
fn an_emitters_cap_counts_its_particles_from_before_a_reload() {
    let crowd = ParticleLayer {
        burst: [MAX_EMITTER_PARTICLES as u32 - 10; 2],
        ..layer("crowd")
    };
    let more = ParticleLayer {
        burst: [100, 100],
        ..layer("more")
    };
    let mut vent = Emitter::new(vec![crowd.clone()]);
    vent.show(1, 1.0);
    vent.reload(vec![crowd, more]);
    vent.show(1, 1.0);
    assert_eq!(vent.count("more"), 10);
    assert_eq!(vent.pool.len(), MAX_EMITTER_PARTICLES);
}

#[test]
fn an_endless_rate_runs_on_from_an_emitter() {
    let mut vent = Emitter::new(vec![ParticleLayer {
        rate: 10.0,
        ..layer("puff")
    }]);
    vent.show(395, 1.0);
    assert_eq!(vent.count("puff"), 40);
}
