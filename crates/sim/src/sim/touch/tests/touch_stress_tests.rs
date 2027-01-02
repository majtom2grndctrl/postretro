//! What a level full of items costs the touch pass. The timed run is
//! `#[ignore]`d: run it on purpose with
//!   cargo test --release -p postretro-sim --lib -- --ignored --nocapture touch_thousand

use std::time::{Duration, Instant};

use glam::Vec3;
use postretro_entities::components::item_spawn::{
    ItemPointKeys, ItemSpawnComponent, ItemTake, PointPrice,
};
use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, Taker, Transform};

use super::dropped_scene::Scene;
use super::install_resource_limits;
use crate::item_spawner::resolve_item_spawns_for_level;

const ITEMS: usize = 1_000;
const PLAYERS: usize = 4;
/// Ticks that let every buffer reach its size.
const WARM_TICKS: usize = 4;

/// Four players some way apart, each with two slots.
fn four_players() -> Scene {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    for player in 1..PLAYERS {
        scene.add_player(stand(player), 2);
    }
    install_resource_limits(&mut scene.ctx.registry.borrow_mut(), &[("cash", 999.0)]);
    scene
}

fn stand(player: usize) -> Vec3 {
    Vec3::new(player as f32 * 10.0, 1.3, 0.0)
}

/// The `index`th place, of more than a thousand, where nobody is.
fn out_of_reach(index: usize) -> Vec3 {
    const COLUMNS: usize = 40;
    let (column, row) = (index % COLUMNS, index / COLUMNS);
    Vec3::new(column as f32 * 4.0 - 80.0, 1.0, row as f32 * 3.0 + 20.0)
}

/// Lay `count` items where nobody is: one lying loose, one on a point, one on a
/// point that hands one to each, and one for sale, over and over.
fn place_out_of_reach(scene: &mut Scene, count: usize) {
    for index in 0..count {
        let at = out_of_reach(index);
        let name = ["pistol", "auto"][index / 4 % 2];
        let point = match index % 4 {
            0 => {
                scene.place(name, at);
                continue;
            }
            1 => ItemSpawnComponent::default(),
            2 => ItemSpawnComponent {
                keys: ItemPointKeys {
                    per_player: Some(true),
                    ..ItemPointKeys::default()
                },
                ..ItemSpawnComponent::default()
            },
            _ => ItemSpawnComponent {
                price: PointPrice::Asks {
                    amount: 50,
                    resource: "cash".into(),
                },
                ..ItemSpawnComponent::default()
            },
        };
        let mut registry = scene.ctx.registry.borrow_mut();
        let id = registry.spawn(Transform {
            position: at,
            ..Transform::default()
        });
        let point = ItemSpawnComponent {
            item_name: name.into(),
            ..point
        };
        registry.set_component(id, point).unwrap();
    }
    let mut registry = scene.ctx.registry.borrow_mut();
    let found =
        resolve_item_spawns_for_level(&mut registry, &scene.descriptors, None, &scene.spawns, true);
    assert_eq!(found.invalid_total(), 0);
    let lying = registry.iter_with_kind(ComponentKind::Touchable).count();
    assert_eq!(lying, count, "fixture: every item lies there");
}

/// Put `count` points that hand one to each where nobody is. Where `taken`,
/// every player has had theirs, and without a `respawnMs` that is for good.
fn place_points_for_each(scene: &mut Scene, count: usize, taken: bool) {
    let mut registry = scene.ctx.registry.borrow_mut();
    for index in 0..count {
        let id = registry.spawn(Transform {
            position: out_of_reach(index),
            ..Transform::default()
        });
        let point = ItemSpawnComponent {
            item_name: "auto".into(),
            keys: ItemPointKeys {
                respawn_ms: Some(0.0),
                per_player: Some(true),
                ..ItemPointKeys::default()
            },
            ..ItemSpawnComponent::default()
        };
        registry.set_component(id, point).unwrap();
    }
    let found =
        resolve_item_spawns_for_level(&mut registry, &scene.descriptors, None, &scene.spawns, true);
    assert_eq!(found.invalid_total(), 0);
    if !taken {
        return;
    }
    let takers: Vec<Taker> = scene
        .pawns
        .iter()
        .map(|&pawn| Taker::of(&registry, pawn))
        .collect();
    registry.for_each_with_kind_mut(ComponentKind::ItemSpawn, |_, value| {
        if let ComponentValue::ItemSpawn(point) = value {
            point.takes.extend(takers.iter().map(|&taker| ItemTake {
                taker,
                waited_ticks: 0,
                released: false,
            }));
        }
    });
}

fn run_with_points_for_each(taken: bool, ticks: usize) -> Run {
    let mut scene = four_players();
    place_points_for_each(&mut scene, ITEMS, taken);
    run(&mut scene, ticks)
}

struct Run {
    per_tick: Duration,
    allocations: usize,
}

/// Both halves of a tick, the choice and the takes, with nobody pressing.
fn run(scene: &mut Scene, ticks: usize) -> Run {
    for _ in 0..WARM_TICKS {
        scene.tick(&[]);
    }
    let probe = crate::alloc_probe::AllocSnapshot::arm();
    let start = Instant::now();
    for _ in 0..ticks {
        let events = scene.tick(&[]);
        assert!(events.taken.is_empty(), "nothing is there to be taken");
    }
    let took = start.elapsed();
    Run {
        per_tick: took / ticks as u32,
        allocations: probe.allocs_since(),
    }
}

fn run_with_items_out_of_reach(items: usize, ticks: usize) -> Run {
    let mut scene = four_players();
    place_out_of_reach(&mut scene, items);
    run(&mut scene, ticks)
}

/// The players' own bookkeeping allocates. What lies about adds nothing to it.
#[test]
fn a_thousand_items_that_nobody_is_on_add_no_allocation_to_the_touch_pass() {
    let bare = run_with_items_out_of_reach(0, 8);
    let full = run_with_items_out_of_reach(ITEMS, 8);
    assert!(bare.allocations > 0, "fixture: the probe counts this pass");
    assert_eq!(full.allocations, bare.allocations);
}

// Each taken point was copied and written back every tick, for good.
#[test]
fn a_thousand_points_taken_for_good_add_no_allocation_to_the_touch_pass() {
    let untaken = run_with_points_for_each(false, 8);
    let taken = run_with_points_for_each(true, 8);
    assert_eq!(taken.allocations, untaken.allocations);
}

#[test]
#[ignore = "stress measurement: run with --release --ignored --nocapture"]
fn touch_thousand_items_four_players_zero_non_overlap_allocs_and_tick_time() {
    const TICKS: usize = 2_000;
    let bare = run_with_items_out_of_reach(0, TICKS);
    let full = run_with_items_out_of_reach(ITEMS, TICKS);
    let taken = run_with_points_for_each(true, TICKS);
    let (on_one_each, prompted) = {
        let mut scene = four_players();
        place_out_of_reach(&mut scene, ITEMS - PLAYERS);
        for player in 0..PLAYERS {
            scene.place("pistol", stand(player));
        }
        let run = run(&mut scene, TICKS);
        let pawns: Vec<EntityId> = scene.pawns.clone();
        let prompted = pawns
            .into_iter()
            .filter(|&pawn| scene.use_prompt(pawn).is_some())
            .count();
        (run, prompted)
    };
    assert_eq!(prompted, PLAYERS, "fixture: each player is on an item");
    let per_tick = |run: &Run| run.allocations as f32 / TICKS as f32;
    eprintln!(
        "touch pass (choice and takes), {PLAYERS} players, {TICKS} ticks:\n  \
         no items: {:?}/tick, {:.1} allocations/tick\n  \
         {ITEMS} items, nobody on one: {:?}/tick, {:.1} allocations/tick\n  \
         {ITEMS} points all four took from for good: {:?}/tick, {:.1} allocations/tick\n  \
         {ITEMS} items, each player on one: {:?}/tick, {:.1} allocations/tick",
        bare.per_tick,
        per_tick(&bare),
        full.per_tick,
        per_tick(&full),
        taken.per_tick,
        per_tick(&taken),
        on_one_each.per_tick,
        per_tick(&on_one_each),
    );
    assert_eq!(full.allocations, bare.allocations);
    assert_eq!(taken.allocations, bare.allocations);
}
