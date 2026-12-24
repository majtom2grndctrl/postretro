// The tick-start weapon-speed step's time by NPC count, beside the
// defense-layer step on the same entities. It bounds nothing and only prints.
// Run it on purpose, with nothing heavy beside it:
//   cargo test --release -p postretro-sim --lib -- --ignored --nocapture --test-threads=1 weapon_speed_step_stress
// See: context/lib/scripting.md §11 (Adopters)

use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::registry::Transform;
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::{IrNode, TICK_DURATION};

use super::super::defense_layers::recharge_defense_layers;
use super::super::defense_parameter_tests::{health, hit, layer};
use super::super::defense_parameters::DefenseParameters;
use super::*;

const NPCS: [usize; 4] = [0, 32, 128, 512];
/// Entities with neither component: both steps walk past them, so a run
/// without any tells that walk from the cost of each NPC.
const OTHERS: [usize; 2] = [0, 1_000];
const WARM_TICKS: usize = 600;
const SAMPLED_TICKS: usize = 20_000;
const HIT_EVERY: usize = 30;
const ROUNDS: usize = 3;

/// What the block's one expression reads, and the layer's capacity beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reads {
    /// One evaluation serves every NPC of the descriptor.
    Global,
    /// One evaluation each.
    OwnState,
}

struct Samples {
    speeds: Vec<Duration>,
    layers: Vec<Duration>,
}

/// `switch: read(x).plus(1)` beside a shield of capacity `read(x).times(50)`.
fn stressed_npc(reads: Reads) -> EntityTypeDescriptor {
    let name = match reads {
        Reads::Global => "tune.speed",
        Reads::OwnState => "@state.haste",
    };
    let switch = IrNode::Add {
        a: Box::new(input(name)),
        b: Box::new(constant(1.0)),
    };
    let mut shield = layer(expr(mul(input(name), constant(50.0))));
    shield.delay = Some(lit(0.0));
    shield.rate = Some(lit(60.0));
    let mut descriptor = npc("guard", speeds(Some(expr(switch)), None));
    descriptor.health = Some(health(vec![shield]));
    descriptor
}

/// The value NPC `index` reads on `tick`: new every tick, in [0.5, 1.6).
fn read_value(reads: Reads, tick: usize, index: usize) -> f32 {
    let shared = 0.5 + (tick as f32 * 0.618_034).fract();
    match reads {
        Reads::Global => shared,
        Reads::OwnState => shared + index as f32 * 1.0e-4,
    }
}

fn run(reads: Reads, npcs: usize, others: usize) -> Samples {
    let ctx = session(vec![stressed_npc(reads)]);
    ctx.registry
        .borrow_mut()
        .set_defense_vocabulary(Arc::new(DefenseVocabulary {
            layers: vec!["shield".to_string()],
            damage_types: Vec::new(),
            default_damage_type: None,
            statuses: Vec::new(),
        }));
    DefenseParameters::install(&ctx);
    for _ in 0..others {
        ctx.registry.borrow_mut().spawn(Transform::default());
    }
    let ids: Vec<_> = (0..npcs).map(|_| spawn_npc(&ctx, "guard")).collect();

    let evaluated = match (reads, npcs) {
        (_, 0) => 0,
        (Reads::Global, _) => 1,
        (Reads::OwnState, npcs) => npcs,
    };
    let mut samples = Samples {
        speeds: Vec::with_capacity(SAMPLED_TICKS),
        layers: Vec::with_capacity(SAMPLED_TICKS),
    };
    for tick in 0..WARM_TICKS + SAMPLED_TICKS {
        match reads {
            Reads::Global => set_global(&ctx, "tune.speed", read_value(reads, tick, 0)),
            Reads::OwnState => {
                let mut registry = ctx.registry.borrow_mut();
                for (index, &id) in ids.iter().enumerate() {
                    let state = registry.entity_state_mut(id).unwrap();
                    state.set("haste", read_value(reads, tick, index));
                }
            }
        }
        if tick % HIT_EVERY == 0 {
            for &id in &ids {
                hit(&ctx, id, 10.0, None);
            }
        }
        let mut registry = ctx.registry.borrow_mut();
        registry.advance_host_tick();
        let (mut layers, mut speeds) = (Duration::ZERO, Duration::ZERO);
        // The production order.
        let layer_evaluations = evaluations(|| {
            let start = Instant::now();
            recharge_defense_layers(&mut registry);
            layers = start.elapsed();
        });
        let speed_evaluations = evaluations(|| {
            let start = Instant::now();
            evaluate_weapon_speeds(&mut registry);
            speeds = start.elapsed();
        });
        assert_eq!(
            (layer_evaluations, speed_evaluations),
            (evaluated, evaluated)
        );
        for (index, &id) in ids.iter().enumerate() {
            let value = read_value(reads, tick, index);
            assert_eq!(switch_speed(&registry, id), value + 1.0);
            let layers = registry.get_component::<DefenseLayersComponent>(id);
            assert_eq!(layers.unwrap().layers[0].capacity, value * 50.0);
        }
        if tick >= WARM_TICKS {
            samples.layers.push(layers);
            samples.speeds.push(speeds);
        }
    }
    let registry = ctx.registry.borrow();
    for &id in &ids {
        let health = registry.get_component::<HealthComponent>(id).unwrap();
        assert!(health.current > 0.0, "only the living recharge");
    }
    samples
}

/// Median and p99 in microseconds, and the median and p99 shares of a tick.
fn summary(mut samples: Vec<Duration>) -> String {
    samples.sort_unstable();
    let at = |q: f64| {
        let index = ((samples.len() - 1) as f64 * q).round() as usize;
        samples[index].as_secs_f64() * 1.0e6
    };
    let share = |us: f64| us / (TICK_DURATION.as_secs_f64() * 1.0e6) * 100.0;
    let (median, p99) = (at(0.5), at(0.99));
    format!(
        "median {median:.2} us ({:.3}%), p99 {p99:.2} us ({:.3}%)",
        share(median),
        share(p99)
    )
}

#[test]
#[ignore = "measurement: run release with --ignored --nocapture --test-threads=1"]
fn weapon_speed_step_stress_by_npc_count() {
    let timer = (0..SAMPLED_TICKS).map(|_| Instant::now().elapsed());
    eprintln!(
        "[SpeedStep] {SAMPLED_TICKS} ticks a row, debug assertions {}; empty timer: {}",
        cfg!(debug_assertions),
        summary(timer.collect())
    );
    for round in 1..=ROUNDS {
        for others in OTHERS {
            for reads in [Reads::Global, Reads::OwnState] {
                for npcs in NPCS {
                    let samples = run(reads, npcs, others);
                    eprintln!(
                        "[SpeedStep] round {round} | {others} others | {reads:?} {npcs} NPCs | speeds {} | layers {}",
                        summary(samples.speeds),
                        summary(samples.layers),
                    );
                }
            }
        }
    }
}
