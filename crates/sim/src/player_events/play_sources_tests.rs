//! The discrete `pickedUp` / `shotFired` sources at the head of the player-event
//! pass: whose they are, which descriptor they answer to, and their place before
//! the tick's conditions.
//! See: context/lib/scripting.md §12 (Player events)

use postretro_entities::{Emitter, WeaponEmission};
use postretro_foundation::Seat;
use postretro_scripting_core::data_descriptors::{PlayerEventDescriptor, PlayerEventTrigger};
use postretro_test_log_capture::LogCapture;
use serde_json::json;

use super::assist_sources_tests::{discrete, take_fires};
use super::tests::{World, input, lt, number, on_player, play_sound, player_event};
use super::*;
use crate::trigger_system::PlayerId;

fn picked_up(item: Option<&str>) -> PlayerEventTrigger {
    PlayerEventTrigger::PickedUp {
        item: item.map(str::to_owned),
    }
}

fn shot_fired(weapon: Option<&str>) -> PlayerEventTrigger {
    PlayerEventTrigger::ShotFired {
        weapon: weapon.map(str::to_owned),
    }
}

fn taken(pawn: EntityId, item: &str) -> ItemTaken {
    ItemTaken {
        player: PlayerId::Local(pawn),
        pawn,
        item: item.to_string(),
        point: None,
    }
}

fn weapon_event(shooter: EntityId, weapon: &str, address: &'static str) -> WeaponEmission {
    WeaponEmission {
        sounds: None,
        action: None,
        shot_id: None,
        address,
        emitter: Emitter::Entity {
            id: shooter,
            origin: glam::Vec3::ZERO,
        },
        weapon: Some(weapon.to_string()),
        shooter: None,
        damage_type: None,
        origin: None,
    }
}

fn run(world: &mut World, items_taken: &[ItemTaken], weapon: &[WeaponEmission]) {
    let tick = TickOccurrences {
        items_taken,
        weapon,
        ..TickOccurrences::default()
    };
    world
        .table
        .run_tick(&world.script_ctx, tick, &mut world.residuals);
}

fn fires(fired: &[(&str, EntityId)]) -> Vec<(String, EntityId)> {
    fired
        .iter()
        .map(|&(name, pawn)| (name.to_string(), pawn))
        .collect()
}

#[test]
fn takes_and_shots_fire_for_who_made_them_and_answer_to_the_descriptor_named() {
    let mut world = World::new();
    let first = world.spawn_player(Some(Seat(1)), 80.0);
    let second = world.spawn_player(Some(Seat(2)), 80.0);
    let trap = world
        .script_ctx
        .registry
        .borrow_mut()
        .spawn(Default::default());
    world.install(
        ["medkit", "any_item", "shotgun", "any_shot"]
            .map(|name| play_sound(name, "ui/ping"))
            .into(),
        vec![
            discrete(shot_fired(None), &["any_shot"]),
            discrete(picked_up(Some("medkit")), &["medkit"]),
            discrete(picked_up(None), &["any_item"]),
            discrete(shot_fired(Some("shotgun")), &["shotgun"]),
        ],
    );

    run(
        &mut world,
        &[taken(second, "medkit"), taken(first, "shells")],
        &[
            weapon_event(first, "shotgun", "activate"),
            weapon_event(first, "shotgun", "impact"),
            weapon_event(second, "pistol", "activate"),
            weapon_event(second, "pistol", "dry_fire"),
            weapon_event(trap, "shotgun", "activate"),
        ],
    );

    assert_eq!(
        take_fires(&mut world),
        fires(&[
            ("medkit", second),
            ("any_item", second),
            ("any_item", first),
            ("any_shot", first),
            ("shotgun", first),
            ("any_shot", second),
        ]),
        "takes first, then shots, each in composed order; a trap's shot is nobody's"
    );
}

#[test]
fn a_condition_reads_the_tick_after_its_takes_have_applied() {
    let mut world = World::new();
    let pawn = world.spawn_player(Some(Seat(1)), 60.0);
    world.install(
        vec![
            on_player("sting", "applyDamage", json!({ "amount": 20.0 })),
            play_sound("low", "ui/low"),
        ],
        vec![
            player_event(
                PlayerEventEdge::Becomes,
                lt(input("player.health"), number(50.0)),
                &["low"],
            ),
            discrete(picked_up(None), &["sting"]),
        ],
    );

    run(&mut world, &[taken(pawn, "nettle")], &[]);

    assert_eq!(world.health(pawn), 40.0);
    assert_eq!(
        take_fires(&mut world),
        fires(&[("low", pawn)]),
        "the edge sees the take's write on the take's own tick"
    );
}

#[test]
fn a_reaction_named_twice_for_one_item_binds_once_and_for_two_items_binds_for_each() {
    let mut world = World::new();
    let pawn = world.spawn_player(Some(Seat(1)), 80.0);
    let capture = LogCapture::start();
    world.install(
        vec![play_sound("ping", "ui/ping")],
        vec![
            discrete(picked_up(Some("medkit")), &["ping"]),
            PlayerEventDescriptor {
                authored_index: 1,
                ..discrete(picked_up(Some("medkit")), &["ping"])
            },
            discrete(picked_up(Some("shells")), &["ping"]),
        ],
    );
    capture.assert_logged_once(log::Level::Warn, "`pickedUp(medkit)`; it binds once");

    run(
        &mut world,
        &[taken(pawn, "medkit"), taken(pawn, "shells")],
        &[],
    );
    assert_eq!(
        take_fires(&mut world),
        fires(&[("ping", pawn), ("ping", pawn)])
    );
}
