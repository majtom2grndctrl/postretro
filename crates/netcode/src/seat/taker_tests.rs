//! Who a seat's player is to the items they take, and when the world is told to
//! forget them.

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
    assert!(seats.take_released_players().is_empty(), "a held seat");
    assert_eq!(join(&mut seats, 51, Some(7)), known);
    assert!(seats.take_released_players().is_empty());

    lose(&mut seats, 42);
    seats.release_expired_holds();
    assert_eq!(seats.take_released_players(), [Taker::Seat(nameless)]);
    assert!(seats.take_released_players().is_empty(), "said once");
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
            .take_released_players()
            .contains(&Taker::Character([7; 16]))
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
