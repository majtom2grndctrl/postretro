//! Who a seat's player is to the items they take, and what the world is told of
//! them.

use postretro_entities::registry::Transform;
use postretro_net::wire::PlayerClaimId;

use super::*;

fn claim(id: u8) -> ConnectClaim {
    ConnectClaim {
        player_id: PlayerClaimId([id; 16]),
        display_name: "Runner".into(),
    }
}

fn table() -> SeatTable {
    SeatTable::from_test_session_id([1; 16])
}

fn join(seats: &mut SeatTable, client: u64, character: Option<u8>) -> Seat {
    let admission = seats.admit_or_reclaim(client, character.map(claim), false);
    admission.expect("a seat").seat
}

/// `client` drops and their hold runs out.
fn lose(seats: &mut SeatTable, client: u64) {
    seats.hold_disconnected_client(&mut EntityRegistry::new(), client);
    seats.advance_hold_clock(HOLD_WINDOW);
}

#[test]
fn a_player_is_their_character_or_else_their_seat() {
    let mut seats = table();
    let known = join(&mut seats, 41, Some(7));
    let nameless = join(&mut seats, 42, None);
    assert_eq!(seats.taker(known), Taker::Character([7; 16]));
    assert_eq!(seats.taker(nameless), Taker::Seat(nameless));

    // A second connection as somebody who already plays is somebody else.
    let copy = join(&mut seats, 43, Some(7));
    assert_eq!(seats.taker(copy), Taker::Seat(copy));
    assert_eq!(seats.taker(known), Taker::Character([7; 16]));
}

#[test]
fn a_released_player_is_forgotten_once_and_one_who_is_back_in_time_never() {
    let mut seats = table();
    let known = join(&mut seats, 41, Some(7));
    let nameless = join(&mut seats, 42, None);
    seats.hold_disconnected_client(&mut EntityRegistry::new(), 41);
    assert!(seats.take_player_news().is_empty(), "a held seat");
    assert_eq!(join(&mut seats, 51, Some(7)), known);
    assert!(seats.take_player_news().is_empty());

    lose(&mut seats, 42);
    seats.release_expired_holds();
    assert_eq!(
        seats.take_player_news(),
        [PlayerNews::Released(Taker::Seat(nameless))]
    );
    assert!(seats.take_player_news().is_empty(), "said once");
}

#[test]
fn a_character_who_returns_after_their_hold_and_before_its_sweep_is_forgotten_and_known() {
    let mut seats = table();
    let old = join(&mut seats, 41, Some(7));
    lose(&mut seats, 41);
    seats.advance_hold_clock(std::time::Duration::from_millis(1));
    let fresh = join(&mut seats, 51, Some(7));
    assert_ne!(fresh, old);
    assert_eq!(seats.taker(fresh), Taker::Character([7; 16]));
    seats.release_expired_holds();
    assert_eq!(seats.taker(fresh), Taker::Character([7; 16]));
    assert!(
        seats
            .take_player_news()
            .contains(&PlayerNews::Released(Taker::Character([7; 16])))
    );
}

#[test]
fn the_local_player_keeps_their_character_from_a_guest_who_asserts_it() {
    let mut seats = table();
    assert_eq!(seats.taker(Seat(0)), Taker::Seat(Seat(0)));
    seats.set_local_character(Some([7; 16]));
    assert_eq!(seats.taker(Seat(0)), Taker::Character([7; 16]));
    let copy = join(&mut seats, 41, Some(7));
    assert_eq!(seats.taker(copy), Taker::Seat(copy));
    seats.set_local_character(None);
    assert_eq!(seats.taker(Seat(0)), Taker::Seat(Seat(0)));
}

#[test]
fn a_character_who_is_back_before_their_old_connection_ends_is_known_once_it_has() {
    let mut registry = EntityRegistry::new();
    let mut seats = table();
    let old = join(&mut seats, 41, Some(7));
    let back = join(&mut seats, 51, Some(7));
    let pawn = registry.spawn(Transform::default());
    seats.bind_pawn(&mut registry, back, pawn);
    assert_eq!(seats.taker(old), Taker::Character([7; 16]), "still live");
    assert_eq!(Taker::of(&registry, pawn), Taker::Seat(back));
    assert!(seats.take_player_news().is_empty());

    seats.hold_disconnected_client(&mut registry, 41);
    assert_eq!(seats.taker(back), Taker::Character([7; 16]));
    assert_eq!(Taker::of(&registry, pawn), Taker::Character([7; 16]));
    assert_eq!(
        seats.take_player_news(),
        [
            PlayerNews::Released(Taker::Character([7; 16])),
            PlayerNews::Recognized {
                seat: back,
                character: [7; 16]
            },
        ]
    );

    // Nobody gets the old seat and what it carries beside them.
    let third = join(&mut seats, 61, Some(7));
    assert!(third != old && third != back);
    assert_eq!(seats.taker(third), Taker::Seat(third));
    assert_eq!(seats.release_expired_holds(), [old]);
    assert!(seats.contains_seat(back));
}

#[test]
fn no_player_gives_their_character_up_while_they_are_connected() {
    let mut registry = EntityRegistry::new();
    let mut seats = table();
    let known = join(&mut seats, 41, Some(7));
    let copy = join(&mut seats, 51, Some(7));
    seats.hold_disconnected_client(&mut registry, 51);
    assert_eq!(seats.taker(known), Taker::Character([7; 16]));
    assert!(seats.take_player_news().is_empty());
    assert_eq!(join(&mut seats, 52, Some(7)), copy, "held as any other");
    assert_eq!(seats.taker(copy), Taker::Seat(copy));
}
