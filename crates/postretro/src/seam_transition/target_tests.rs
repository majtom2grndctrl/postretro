use super::*;

const FIRST: u16 = 1;
const SECOND: u16 = 4;
const THIRD: u16 = 6;

/// The seam loaded for, whether it waits, the seams stood at, another that
/// waits, the failed ones; the pick.
type Row<'a> = (
    &'a str,
    Option<u16>,
    bool,
    &'a [u16],
    Option<u16>,
    &'a [u16],
    Option<u16>,
);

#[test]
fn a_pick_takes_the_first_rule_that_holds() {
    let rows: &[Row<'_>] = &[
        // An open wait holds its load, whoever stands where.
        (
            "waits",
            Some(SECOND),
            true,
            &[FIRST],
            None,
            &[],
            Some(SECOND),
        ),
        (
            "waits, left",
            Some(SECOND),
            true,
            &[],
            Some(FIRST),
            &[],
            Some(SECOND),
        ),
        // Another seam's wait takes over.
        (
            "waits elsewhere",
            Some(SECOND),
            false,
            &[SECOND],
            Some(THIRD),
            &[],
            Some(THIRD),
        ),
        (
            "waits, none loaded",
            None,
            false,
            &[FIRST],
            Some(THIRD),
            &[],
            Some(THIRD),
        ),
        // The first region entered keeps its load.
        (
            "stands",
            Some(SECOND),
            false,
            &[SECOND],
            None,
            &[],
            Some(SECOND),
        ),
        (
            "two stood at",
            Some(SECOND),
            false,
            &[FIRST, SECOND],
            None,
            &[],
            Some(SECOND),
        ),
        // A failed seam's region asks for nothing.
        ("only failed", None, false, &[FIRST], None, &[FIRST], None),
        (
            "left for failed",
            Some(SECOND),
            false,
            &[FIRST],
            None,
            &[FIRST],
            Some(SECOND),
        ),
        // Else the first region stood at, in map order.
        (
            "none loaded",
            None,
            false,
            &[FIRST, SECOND],
            None,
            &[],
            Some(FIRST),
        ),
        (
            "left for another",
            Some(SECOND),
            false,
            &[FIRST, THIRD],
            None,
            &[],
            Some(FIRST),
        ),
        (
            "past failed",
            Some(SECOND),
            false,
            &[FIRST, THIRD],
            None,
            &[FIRST],
            Some(THIRD),
        ),
        // With nobody at a region the load stays: its window lets it go.
        ("left", Some(SECOND), false, &[], None, &[], Some(SECOND)),
        ("nothing", None, false, &[], None, &[], None),
    ];
    for &(row, current, current_waits_or_queued, occupied, waiting_elsewhere, failed, picks) in rows
    {
        let picked = pick_target(&TargetFacts {
            current,
            current_waits_or_queued,
            occupied,
            waiting_elsewhere,
            failed,
        });
        assert_eq!(picked, picks, "{row}");
    }
}
