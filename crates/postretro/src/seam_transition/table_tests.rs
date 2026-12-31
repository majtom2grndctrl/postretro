//! The door's tables, row by row. Rows are data, checked against the one
//! function each table is.
//! See: context/lib/testing_guide.md

use postretro_foundation::Seat;

use super::PrefetchReading::{Failed, Loading, Ready};
use super::*;

const HOST: Viewer = Viewer::Local;
const GUEST: Viewer = Viewer::Remote(Seat(3));

fn reading(inside: &[Viewer], armed: bool, prefetch: PrefetchReading) -> SeamReading {
    SeamReading {
        inside: inside.to_vec(),
        armed,
        prefetch,
        holders: Holders::new(),
    }
}

fn held_by(prefetch: PrefetchReading, holders: &[Holder]) -> SeamReading {
    SeamReading {
        holders: holders.iter().copied().collect(),
        ..reading(&[HOST], true, prefetch)
    }
}

const EVERY_READING: [PrefetchReading; 3] = [Failed, Loading, Ready];
const BOTH: [bool; 2] = [false, true];

/// What makes a ready seam not blind and clear.
fn seen_or_entered() -> [Holder; 5] {
    let eye = |viewer, side| Holder::Eye { viewer, side };
    [
        eye(HOST, Side::Running),
        eye(HOST, Side::Held),
        eye(GUEST, Side::Running),
        eye(GUEST, Side::Held),
        Holder::Npc,
    ]
}

#[test]
fn the_doors_table_answers_its_first_row_that_matches() {
    // Nobody inside, or disarmed: before all else.
    for prefetch in EVERY_READING {
        for (inside, armed) in [(&[][..], true), (&[HOST][..], false), (&[][..], false)] {
            for expired in BOTH {
                let mut seam = reading(inside, armed, prefetch);
                seam.holders.insert(Holder::Npc);
                let answers = BOTH.map(|open| door_outcome(&seam, open, expired));
                let expected = [Outcome::Nothing, Outcome::Cancelled];
                assert_eq!(answers, expected, "{seam:?}");
            }
        }
    }
    let every_holder = [Holder::NotReady, Holder::ScriptVm, Holder::BlockedArrival]
        .into_iter()
        .chain(seen_or_entered());
    let holders: Vec<Vec<Holder>> = std::iter::once(vec![])
        .chain(every_holder.map(|holder| vec![holder]))
        .collect();
    for held in &holders {
        for open in BOTH {
            // Failed, or loading past the clock: whatever anyone sees.
            for expired in BOTH {
                let failed = door_outcome(&held_by(Failed, held), open, expired);
                assert_eq!(failed, Outcome::Fallback, "{held:?}");
            }
            let late = door_outcome(&held_by(Loading, held), open, true);
            assert_eq!(late, Outcome::Fallback, "{held:?}");
            // Loading in time: whatever anyone sees.
            let waits = match open {
                true => Outcome::Hold,
                false => Outcome::Waiting,
            };
            let loading = door_outcome(&held_by(Loading, held), open, false);
            assert_eq!(loading, waits, "{held:?}");
        }
    }
    // Ready: a spent clock counts for nothing.
    for expired in BOTH {
        for open in BOTH {
            let swap = Outcome::Swap { ready_event: open };
            assert_eq!(door_outcome(&held_by(Ready, &[]), open, expired), swap);
        }
        for holder in seen_or_entered() {
            let seam = held_by(Ready, &[holder]);
            let answers = BOTH.map(|open| door_outcome(&seam, open, expired));
            assert_eq!(answers, [Outcome::Waiting, Outcome::Hold], "{holder:?}");
        }
    }
}

// A guest alone in the seam, or a guest's eye, counts as the host's does.
#[test]
fn a_joined_player_takes_the_table_as_the_host_does() {
    let alone = reading(&[GUEST], true, Ready);
    assert_eq!(
        door_outcome(&alone, false, false),
        Outcome::Swap { ready_event: false }
    );
    let both = reading(&[HOST, GUEST], true, Ready);
    let seen = |viewer| {
        let mut seam = both.clone();
        let side = Side::Running;
        seam.holders.insert(Holder::Eye { viewer, side });
        door_outcome(&seam, true, false)
    };
    assert_eq!([seen(HOST), seen(GUEST)], [Outcome::Hold; 2]);
}

#[test]
fn one_seam_of_several_takes_the_table() {
    type Row<'a> = (&'a [u16], Option<u16>, &'a [u16], Option<u16>);
    let rows: [Row<'_>; 8] = [
        // One seam, whoever is in it.
        (&[2], None, &[], Some(2)),
        (&[2], Some(1), &[1], Some(2)),
        // The seam loaded for, with a player in it.
        (&[0, 2], Some(2), &[0, 2], Some(2)),
        // Loaded for, and empty; or not among them.
        (&[0, 2], Some(2), &[0], Some(0)),
        (&[1, 2], Some(0), &[0, 1, 2], Some(1)),
        // The first in map order with a player inside.
        (&[0, 1, 2], None, &[2, 1], Some(1)),
        // Nobody in any: each for itself.
        (&[0, 1], Some(1), &[], None),
        (&[0, 1], None, &[7], None),
    ];
    for (evaluating, loaded_for, occupied, taker) in rows {
        let took = takes_the_table(evaluating, loaded_for, |seam| occupied.contains(&seam));
        assert_eq!(took, taker, "{evaluating:?} {loaded_for:?} {occupied:?}");
    }
}
