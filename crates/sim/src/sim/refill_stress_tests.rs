// Refill stress run: what the self-refill of carried resources costs per tick,
// with every carrier spending on every tick. `#[ignore]`d: run it on purpose with
//   cargo test --release -p postretro-sim --lib -- --ignored --nocapture refill_four
// See: context/lib/items.md §1

use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_entities::ScriptCtx;
use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::registry::{EntityId, Transform};
use postretro_foundation::resources::{
    ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
};
use postretro_foundation::{NumberOrIr, Seat};

use super::resource_limits_tests::{belt_max_expr, belt_slot, spawn_player};
use super::resource_parameters::{
    ResourceParameters, evaluate_resource_parameters, tick_carrier_resources,
};

const PLAYERS: u16 = 4;
const ENEMIES: usize = 200;
const WARM_TICKS: usize = 60;
const TICKS: usize = 2_000;
const TICK_DT: f32 = 1.0 / 60.0;
/// One whole unit a tick, so a carrier spends one on each and never runs out.
const PER_SECOND: f32 = 60.0;

struct Run {
    per_tick: Duration,
    allocations: usize,
}

fn run(max: NumberOrIr) -> Run {
    let ctx = ScriptCtx::new();
    ctx.slot_table
        .borrow_mut()
        .insert("skills.belt".to_string(), belt_slot(0.0))
        .unwrap();
    let plain = |name: &str| ResourceDeclaration {
        name: name.to_string(),
        max: NumberOrIr::Literal(250.0),
        refill: None,
    };
    let refilling = ResourceDeclaration {
        name: "plasma".to_string(),
        max,
        refill: Some(ResourceRefillDeclaration {
            per_second: NumberOrIr::Literal(PER_SECOND),
            delay_ms: NumberOrIr::Literal(0.0),
        }),
    };
    let vocabulary = ResourceVocabulary {
        resources: vec![plain("bullets"), plain("shells"), refilling],
    };
    ctx.registry
        .borrow_mut()
        .set_resource_vocabulary(Arc::new(vocabulary.clone()));
    ResourceParameters::install(&ctx);

    let mut carriers: Vec<EntityId> = (0..PLAYERS).map(|_| spawn_player(&ctx)).collect();
    let mut registry = ctx.registry.borrow_mut();
    for (seat, &pawn) in (0..PLAYERS).zip(&carriers) {
        registry.bind_pawn_seat(pawn, Seat(seat));
    }
    carriers.extend((0..ENEMIES).map(|_| {
        let enemy = registry.spawn(Transform::default());
        registry
            .set_component(enemy, AmmoReserve::from_vocabulary(&vocabulary))
            .unwrap();
        enemy
    }));

    let mut took = Duration::ZERO;
    let mut allocations = 0;
    for tick in 0..WARM_TICKS + TICKS {
        let mut spent = 0;
        let probe = crate::alloc_probe::AllocSnapshot::arm();
        let start = Instant::now();
        evaluate_resource_parameters(&mut registry);
        registry.for_each_ammo_reserve_lent(|_, _, reserve| spent += reserve.spend("plasma", 1));
        tick_carrier_resources(&mut registry, TICK_DT);
        if tick >= WARM_TICKS {
            took += start.elapsed();
            allocations += probe.allocs_since();
        }
        assert_eq!(
            spent as usize,
            carriers.len(),
            "every carrier spends one on every tick"
        );
    }
    Run {
        per_tick: took / TICKS as u32,
        allocations,
    }
}

#[test]
#[ignore = "stress measurement: run with --release --ignored --nocapture"]
fn refill_four_players_two_hundred_enemies_tick_time() {
    let literal = run(NumberOrIr::Literal(50.0));
    let expression = run(belt_max_expr());
    eprintln!(
        "resource limits, one spend per carrier and refill, {PLAYERS} players + {ENEMIES} enemies, \
         3 resources each, {TICKS} ticks:\n  \
         literal max: {:?}/tick, {} allocations\n  \
         max read from a per-player value: {:?}/tick, {} allocations",
        literal.per_tick, literal.allocations, expression.per_tick, expression.allocations,
    );
}
