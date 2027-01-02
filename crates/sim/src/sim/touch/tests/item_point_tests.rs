//! Item points among several players: who a point still hands its item to, and
//! when each of them may have it again.

use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::item_spawn::{ItemPointKeys, ItemSpawnComponent};
use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{ComponentKind, EntityId, TouchMode, Transform};
use postretro_foundation::{Credits, ItemSpawns, Seat};
use postretro_test_log_capture::LogCapture;

use super::dropped_scene::{Press, REACH, Scene};
use super::{health_give, non_weapon_descriptor};
use crate::item_spawner::{fire_item_spawn_member, resolve_item_spawns_for_level};
use crate::sim::touch::ItemTaken;

const HERE: Vec3 = Vec3::new(0.0, 1.0, 0.5);
const AWAY: Vec3 = Vec3::new(40.0, 1.3, 0.0);

const PER_PLAYER: ItemPointKeys = ItemPointKeys {
    respawn_ms: None,
    per_player: Some(true),
    keep_taken: None,
};

/// A level whose one point hands out `item` at `HERE`.
fn point(scene: &mut Scene, item: &str, keys: ItemPointKeys) -> EntityId {
    let mut registry = scene.ctx.registry.borrow_mut();
    let id = registry.spawn(Transform {
        position: HERE,
        ..Transform::default()
    });
    registry
        .set_component(
            id,
            ItemSpawnComponent {
                item_name: item.into(),
                keys,
                ..ItemSpawnComponent::default()
            },
        )
        .unwrap();
    let found =
        resolve_item_spawns_for_level(&mut registry, &scene.descriptors, None, &scene.spawns, true);
    assert_eq!(found.invalid_total(), 0);
    id
}

fn with_medkit(scene: &mut Scene, credits: Credits) {
    let mut medkit =
        non_weapon_descriptor("medkit", TouchMode::Auto, REACH, vec![health_give(10.0)]);
    medkit.touchable.as_mut().unwrap().credits = credits;
    scene.descriptors.push(medkit);
}

pub(super) fn hurt(scene: &Scene, pawn: EntityId) {
    let health = HealthComponent {
        max: 100.0,
        current: 50.0,
        hitbox: None,
        death_handled: false,
        pending_kill_credit: None,
        zone_multipliers: Default::default(),
        contributor_ledger: Default::default(),
    };
    let mut registry = scene.ctx.registry.borrow_mut();
    registry.set_component(pawn, health).unwrap();
}

pub(super) fn health(scene: &Scene, pawn: EntityId) -> f32 {
    let registry = scene.ctx.registry.borrow();
    registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .current
}

fn active_item(scene: &Scene, point: EntityId) -> Option<EntityId> {
    let registry = scene.ctx.registry.borrow();
    registry
        .get_component::<ItemSpawnComponent>(point)
        .unwrap()
        .active_item
}

/// Who took something this tick.
fn takers(taken: &[ItemTaken]) -> Vec<EntityId> {
    taken.iter().map(|taken| taken.pawn).collect()
}

fn lying(scene: &Scene) -> usize {
    let registry = scene.ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::Touchable)
        .filter(|&(id, _)| registry.is_marked_for_end_of_frame_removal(id) == Ok(false))
        .count()
}

#[test]
fn p29_every_player_on_one_tick_takes_their_own_weapon_once_and_one_stays_for_the_others() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let first = scene.pawns[0];
    let second = scene.add_player(Vec3::new(0.0, 1.3, 1.0), 2);
    let late = scene.add_player(AWAY, 2);
    let point = point(&mut scene, "auto", PER_PLAYER);

    let events = scene.tick(&[]);

    let mut took = takers(&events.taken);
    took.sort_unstable();
    assert_eq!(took, [first, second], "no contest for what both may have");
    assert!(
        events
            .taken
            .iter()
            .all(|taken| taken.point == Some(point) && taken.item == "auto")
    );
    let standing = active_item(&scene, point).expect("one stays for the third player");
    let held = [first, second].map(|pawn| scene.carried(pawn));
    assert!(held.iter().all(|held| held.len() == 1));
    assert!(held[0] != held[1] && !held.concat().contains(&standing));

    for _ in 0..3 {
        assert!(scene.tick(&[]).taken.is_empty(), "each takes once");
    }
    scene.move_to(late, Vec3::new(0.5, 1.3, 0.5));
    assert_eq!(takers(&scene.tick(&[]).taken), [late]);
    assert_eq!(lying(&scene), 1);
}

#[test]
fn a_press_item_prompts_no_one_who_has_taken_it() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let first = scene.pawns[0];
    let second = scene.add_player(Vec3::new(0.0, 1.3, 1.0), 2);
    let point = point(&mut scene, "pistol", PER_PLAYER);

    scene.tick(&[(first, Press::Use)]);

    let standing = active_item(&scene, point).unwrap();
    for _ in 0..2 {
        assert_eq!(scene.use_prompt(first), None);
        assert_eq!(scene.use_prompt(second), Some(standing));
        scene.tick(&[]);
    }
}

#[test]
fn a_press_passes_over_what_the_player_has_taken_from_its_point() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let first = scene.pawns[0];
    let second = scene.add_player(Vec3::new(0.0, 1.3, 1.5), 2);
    let point = point(&mut scene, "pistol", PER_PLAYER);
    // Each looks down at the point, and the rifle is off to the side of both.
    let rifle = scene.place("rifle", HERE + Vec3::new(1.5, 0.0, 0.0));
    scene.looks.insert(first, (-1.0, std::f32::consts::PI));
    scene.looks.insert(second, (-0.7, 0.0));
    scene.tick(&[(first, Press::Use)]);
    let standing = active_item(&scene, point).unwrap();
    assert_ne!(scene.carried(first), [rifle], "fixture: the point's first");
    assert_eq!(scene.use_prompt(first), Some(rifle));
    assert_eq!(scene.use_prompt(second), Some(standing));

    scene.tick(&[(first, Press::Use), (second, Press::Use)]);

    assert!(scene.carried(first).contains(&rifle));
    assert_eq!(scene.carried(second), [standing]);
}

#[test]
fn a_press_item_prompts_its_taker_again_on_the_tick_their_wait_ends() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let medkit = non_weapon_descriptor("medkit", TouchMode::Press, REACH, vec![health_give(10.0)]);
    scene.descriptors.push(medkit);
    let pawn = scene.pawns[0];
    hurt(&scene, pawn);
    let keys = ItemPointKeys {
        respawn_ms: Some(10_000.0 / 60.0),
        ..PER_PLAYER
    };
    let point = point(&mut scene, "medkit", keys);
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(health(&scene, pawn), 60.0);
    for tick in 1..10 {
        scene.tick(&[(pawn, Press::Use)]);
        assert_eq!(scene.use_prompt(pawn), None, "tick {tick}");
    }
    scene.tick(&[]);
    assert_eq!(scene.use_prompt(pawn), active_item(&scene, point));
    scene.tick(&[(pawn, Press::Use)]);
    assert_eq!(health(&scene, pawn), 70.0);
}

#[test]
fn a_taker_is_known_by_their_seat_through_a_new_pawn() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    let first = scene.pawns[0];
    let seat = |scene: &Scene, pawn, seat| {
        let mut registry = scene.ctx.registry.borrow_mut();
        registry.bind_pawn_seat(pawn, Seat(seat));
    };
    seat(&scene, first, 1);
    point(&mut scene, "auto", PER_PLAYER);
    assert_eq!(takers(&scene.tick(&[]).taken), [first]);

    scene.ctx.registry.borrow_mut().despawn(first).unwrap();
    scene.pawns.clear();
    let again = scene.add_player(Vec3::new(0.0, 1.3, 0.0), 2);
    seat(&scene, again, 1);
    assert!(scene.tick(&[]).taken.is_empty(), "the same player");

    let other = scene.add_player(Vec3::new(0.0, 1.3, 1.0), 2);
    seat(&scene, other, 2);
    assert_eq!(takers(&scene.tick(&[]).taken), [other]);
}

#[test]
fn each_taker_waits_their_own_respawn_and_a_fire_ends_every_wait() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    with_medkit(&mut scene, Credits::Taker);
    let first = scene.pawns[0];
    let second = scene.add_player(AWAY, 2);
    hurt(&scene, first);
    hurt(&scene, second);
    // Ten ticks, near enough.
    let keys = ItemPointKeys {
        respawn_ms: Some(10_000.0 / 60.0),
        ..PER_PLAYER
    };
    let point = point(&mut scene, "medkit", keys);

    let mut ticks: Vec<Vec<EntityId>> = Vec::new();
    for tick in 0..14 {
        if tick == 3 {
            scene.move_to(second, Vec3::new(0.0, 1.3, 1.0));
        }
        ticks.push(takers(&scene.tick(&[]).taken));
    }
    let took = |pawn| {
        let at = ticks.iter().enumerate();
        at.filter(|(_, took)| took.contains(&pawn))
            .map(|(tick, _)| tick)
            .collect::<Vec<_>>()
    };
    assert_eq!(took(first), [0, 10]);
    assert_eq!(took(second), [3, 13]);

    let spawns = scene.spawns.clone();
    fire_item_spawn_member(&mut scene.ctx.registry.borrow_mut(), point, &spawns);
    let mut took = takers(&scene.tick(&[]).taken);
    took.sort_unstable();
    assert_eq!(took, [first, second], "both mid-wait");
    assert_eq!(lying(&scene), 1);
}

#[test]
fn a_respawn_ms_that_comes_later_counts_what_a_take_has_waited() {
    let mut scene = Scene::new(WhenFull::Leave, 2);
    with_medkit(&mut scene, Credits::Taker);
    let pawn = scene.pawns[0];
    hurt(&scene, pawn);
    point(&mut scene, "medkit", PER_PLAYER);
    assert_eq!(takers(&scene.tick(&[]).taken), [pawn]);
    for _ in 0..7 {
        assert!(scene.tick(&[]).taken.is_empty(), "it never returns");
    }
    // Ten ticks, near enough: two more.
    scene.ctx.data_registry.borrow_mut().item_spawns.respawn_ms = 10_000.0 / 60.0;
    assert!(scene.tick(&[]).taken.is_empty());
    assert!(scene.tick(&[]).taken.is_empty());
    assert_eq!(takers(&scene.tick(&[]).taken), [pawn]);
}

#[test]
fn what_credits_everyone_is_handed_out_once_and_warns_only_where_the_point_says_per_player() {
    let log = LogCapture::start();
    for (own, game) in [(None, true), (Some(true), false)] {
        let mut scene = Scene::new(WhenFull::Leave, 2);
        with_medkit(&mut scene, Credits::Everyone);
        scene.ctx.data_registry.borrow_mut().item_spawns = ItemSpawns {
            per_player: game,
            ..ItemSpawns::default()
        };
        let first = scene.pawns[0];
        let second = scene.add_player(AWAY, 2);
        hurt(&scene, first);
        hurt(&scene, second);
        let keys = ItemPointKeys {
            per_player: own,
            ..ItemPointKeys::default()
        };
        let point = point(&mut scene, "medkit", keys);
        let warned = "`per_player` does nothing for `medkit`";
        if own.is_some() {
            log.assert_logged_once(log::Level::Warn, warned);
        } else {
            log.assert_not_logged(log::Level::Warn, warned);
        }

        assert_eq!(takers(&scene.tick(&[]).taken), [first]);
        assert_eq!([first, second].map(|pawn| health(&scene, pawn)), [60.0; 2]);
        assert_eq!(active_item(&scene, point), None);
        assert_eq!(lying(&scene), 0);
    }
}

#[test]
fn a_traded_weapon_never_returns_and_the_point_it_was_traded_at_refills_once() {
    let mut scene = Scene::new(WhenFull::Trade, 1);
    let pawn = scene.pawns[0];
    let pistol = scene.give(pawn, "pistol");
    let keys = ItemPointKeys {
        respawn_ms: Some(10_000.0 / 60.0),
        ..ItemPointKeys::default()
    };
    let point = point(&mut scene, "rifle", keys);
    let rifle = active_item(&scene, point).unwrap();

    let events = scene.tick(&[(pawn, Press::Trade)]);
    assert_eq!(takers(&events.taken), [pawn]);
    assert_eq!(scene.in_hand(pawn), Some(rifle));
    scene.move_to(pawn, AWAY);
    for _ in 0..9 {
        scene.tick(&[]);
    }
    assert_eq!(lying(&scene), 1, "the pistol, where it was put down");
    for _ in 0..30 {
        scene.tick(&[]);
    }
    assert!(scene.on_floor(pistol));
    assert_eq!(lying(&scene), 2, "the pistol, and one more rifle");
}
