// Unit rows for the predicted-tick clock's base rule.
// See: context/lib/networking.md §Current contract (Predicted-tick clock)

use super::*;

const EPOCH: Option<u64> = Some(7);

/// A clock whose entry set has applied at snapshot `server_tick` with
/// `newest_sent` stamped and no ack yet.
fn entered(server_tick: u32, newest_sent: u32) -> PredictedTickClock {
    let mut clock = PredictedTickClock::default();
    clock.begin_receive(EPOCH);
    assert_eq!(
        clock.rebase_on_newest(server_tick, None, newest_sent),
        Rebase::EntrySet
    );
    clock
}

#[test]
fn clock_entry_set_counts_only_commands_sent_after_the_apply() {
    // A handshake backlog of 40 commands was sent before the entry's first
    // apply: none of it enters the clock.
    let clock = entered(500, 39);
    assert_eq!(clock.predicted_tick(39), Some(500));
    assert_eq!(clock.predicted_tick(40), Some(501));
    assert_eq!(clock.predicted_tick(45), Some(506));
}

#[test]
fn clock_later_pre_ack_snapshots_do_not_rebase() {
    let mut clock = entered(500, 39);
    clock.begin_receive(EPOCH);
    assert_eq!(clock.rebase_on_newest(503, None, 42), Rebase::None);
    assert_eq!(clock.predicted_tick(42), Some(503));
    assert_eq!(
        clock.base(),
        Some(ClockBase {
            server_tick: 500,
            client_tick: 39
        })
    );
}

#[test]
fn clock_two_snapshots_in_the_entry_frame_equal_the_newer_alone() {
    let mut both = PredictedTickClock::default();
    both.begin_receive(EPOCH);
    both.rebase_on_newest(500, None, 39);
    both.rebase_on_newest(503, None, 39);
    let only_newer = entered(503, 39);
    assert_eq!(both.base(), only_newer.base());
    assert_eq!(both.predicted_tick(39), only_newer.predicted_tick(39));
}

#[test]
fn clock_ack_mapping_names_snapshot_tick_plus_unacked_commands() {
    let mut clock = entered(500, 39);
    clock.begin_receive(EPOCH);
    assert_eq!(clock.rebase_on_newest(520, Some(50), 58), Rebase::Ack);
    assert_eq!(clock.predicted_tick(58), Some(528));
    assert_eq!(clock.server_tick_for_command(51), Some(521));
}

// Pin C4: after the first ack, a snapshot with no local-pawn record leaves the
// last ack standing, so a host tick that held the cursor re-times by one.
#[test]
fn clock_snapshot_without_a_local_record_keeps_the_last_ack() {
    let mut clock = entered(500, 39);
    clock.begin_receive(EPOCH);
    clock.rebase_on_newest(520, Some(50), 58);
    let before = clock.predicted_tick(60).unwrap();
    // Two ticks later the next snapshot carries no record: the host ran two
    // ticks, one of which held the client's cursor (ack still 50, not 51).
    clock.begin_receive(EPOCH);
    assert_eq!(clock.rebase_on_newest(522, None, 60), Rebase::Ack);
    assert_eq!(clock.last_ack(), Some(50));
    assert_eq!(clock.predicted_tick(60), Some(before + 2));
}

// AC 5 / pin C4: a host tick that advanced its cursor past a command that had
// not arrived (the gap policy filled it) moves the ack by one, as a tick that
// ran the command does. The ack mapping cannot tell them apart, so the clock
// does not re-time; only a tick that held the cursor does.
#[test]
fn clock_a_gap_filled_advance_retimes_nothing_and_a_hold_retimes_one() {
    let mut clock = entered(500, 39);
    clock.begin_receive(EPOCH);
    clock.rebase_on_newest(520, Some(50), 58);
    let before = clock.predicted_tick(62).unwrap();
    // Three host ticks: 51 real, 52 late (filled), 53 real. The ack moves 3.
    clock.begin_receive(EPOCH);
    clock.rebase_on_newest(523, Some(53), 62);
    assert_eq!(
        clock.predicted_tick(62),
        Some(before),
        "a filled advance re-times nothing"
    );
    // Three host ticks, one of which held the cursor: the ack moves 2.
    clock.begin_receive(EPOCH);
    clock.rebase_on_newest(526, Some(55), 62);
    assert_eq!(
        clock.predicted_tick(62),
        Some(before + 1),
        "a hold re-times by one"
    );
}

// Pin C7: a host cursor past the newest sent command names the snapshot's own
// tick, and every predicted tick after it names a later one.
#[test]
fn clock_unacked_count_floors_at_zero() {
    let mut clock = entered(500, 39);
    clock.begin_receive(EPOCH);
    clock.rebase_on_newest(600, Some(110), 100);
    assert_eq!(clock.predicted_tick(100), Some(600));
    assert_eq!(clock.predicted_tick(101), Some(601));
}

// Pin C15: the command tick and the server tick each wrap between the ack and
// the newest command; the clock advances one per tick and nothing re-times.
#[test]
fn clock_is_wrap_aware_on_both_axes() {
    let mut clock = PredictedTickClock::default();
    clock.begin_receive(EPOCH);
    clock.rebase_on_newest(u32::MAX - 1, Some(u32::MAX - 2), u32::MAX);
    assert_eq!(clock.predicted_tick(u32::MAX), Some(0));
    let mut previous = clock.predicted_tick(u32::MAX).unwrap();
    for newest in 0..6u32 {
        let tick = clock.predicted_tick(newest).unwrap();
        assert_eq!(tick, previous.wrapping_add(1));
        previous = tick;
    }
    // The next snapshot acks across the wrap with the host in step: no re-time.
    let expected = clock.predicted_tick(5).unwrap();
    clock.begin_receive(EPOCH);
    clock.rebase_on_newest(2, Some(1), 5);
    assert_eq!(clock.predicted_tick(5), Some(expected));
}

#[test]
fn clock_new_participation_epoch_sets_silently_and_forgets_the_old_ack() {
    let mut clock = entered(500, 39);
    clock.begin_receive(EPOCH);
    clock.rebase_on_newest(520, Some(50), 58);
    // A relevel: the next entry's first snapshot has no ack.
    clock.begin_receive(Some(8));
    assert_eq!(clock.rebase_on_newest(9_000, None, 300), Rebase::EntrySet);
    assert!(clock.in_entry_frame());
    assert_eq!(clock.last_ack(), None);
    assert_eq!(clock.predicted_tick(300), Some(9_000));
    // Its stream's first ack then re-times by the ack mapping.
    clock.begin_receive(Some(8));
    assert!(!clock.in_entry_frame());
    assert_eq!(clock.rebase_on_newest(9_010, Some(302), 310), Rebase::Ack);
    assert_eq!(clock.predicted_tick(310), Some(9_018));
}

#[test]
fn clock_entry_frame_with_an_ack_takes_the_ack_mapping() {
    let mut clock = PredictedTickClock::default();
    clock.begin_receive(EPOCH);
    assert_eq!(clock.rebase_on_newest(700, Some(20), 25), Rebase::EntrySet);
    assert_eq!(clock.predicted_tick(25), Some(705));
}
