// Every item a level's unload clears has a row, and so a verdict for a swap.

use std::collections::BTreeSet;

use super::super::lifecycle::lifecycle_test_fixtures::method_source;
use super::*;

/// Each `self.` name in `source`.
fn named(source: &str) -> BTreeSet<&str> {
    let after = source.split("self").skip(1);
    after
        .filter_map(|rest| rest.trim_start().strip_prefix('.'))
        .map(|rest| {
            let end = rest.find(|it: char| !it.is_alphanumeric() && it != '_');
            &rest[..end.unwrap_or(rest.len())]
        })
        .collect()
}

#[test]
fn an_unload_clears_nothing_the_table_does_not_name() {
    let unload = method_source(include_str!("lifecycle_net.rs"), "release_level").unwrap();
    let whole_level = BTreeSet::from([
        // What the level was, for the rows to read, and what leaves it.
        "backdrop_installed",
        "harvest_seam_crossing",
        "clear_what_ends_with_the_level",
        // Where the App stands with no level, and where what it held waits.
        "boot_state",
        "stage_retirements",
    ]);
    let named = named(unload);
    let strays: Vec<_> = named.difference(&whole_level).collect();
    assert!(strays.is_empty(), "give each a row in `UNLOAD`: {strays:?}");

    // A session's own state may be cleared by no name of the App's.
    for by_hand in [".clear()", "Default::default()", ".reset()", "session"] {
        assert!(!unload.contains(by_hand), "`{by_hand}` belongs in a row");
    }
}

#[test]
fn a_swap_clears_nothing_the_table_does_not_name() {
    let swap = method_source(include_str!("lifecycle_swap.rs"), "swap_through_seam").unwrap();
    for by_hand in [".clear", "Default::default()", ".reset", "take("] {
        assert!(!swap.contains(by_hand), "`{by_hand}` belongs in a row");
    }
    // The commit's own resets are the table's too.
    let stages = include_str!("lifecycle_commit_stages.rs");
    let resets = stages.split("app(\"presentation_resets\"").nth(1).unwrap();
    let resets = &resets[..resets.find("}),").unwrap()];
    assert!(resets.contains("clear_what_the_last_level_showed(state.installed.entry)"));
}

#[test]
fn each_item_has_one_row() {
    let mut items: Vec<_> = UNLOAD.iter().map(|row| row.item).collect();
    items.sort_unstable();
    let mut once = items.clone();
    once.dedup();
    assert_eq!(once, items);
}

// The other way into a level keeps none of it.
#[test]
fn every_row_a_swap_keeps_says_what_a_loading_screen_clears() {
    let table = include_str!("unload_table.rs");
    let rows = &table[table.find("const UNLOAD").unwrap()..table.find("\nimpl App").unwrap()];
    let kept = UNLOAD
        .iter()
        .filter(|row| matches!(row.on_swap, OnSwap::Keep(_) | OnSwap::KeepAlive(_)));
    for row in kept {
        let after = rows.split(&format!("\"{}\"", row.item)).nth(1).unwrap();
        let clear = after.trim_start_matches(',').trim_start();
        assert!(!clear.starts_with("left_alone"), "{}", row.item);
    }
}

// No test here has a sound device, so the carry itself is `postretro-audio`'s to
// prove, and this that a swap asks for it.
#[test]
fn a_swap_takes_sounds_through_where_a_loading_screen_fades_them() {
    let row = UNLOAD.iter().find(|row| row.item == "voices in the world");
    assert!(matches!(row.unwrap().on_swap, OnSwap::Keep(_)));
    let step = include_str!("../seam_carry/voices.rs");
    assert!(step.contains("audio.carry_positional(past(mapping), comes_along("));
}
