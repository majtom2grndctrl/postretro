// No player setting names a streaming time budget (P19, AC 41): the drains' budgets and shares are engine mechanism, never a player's or a modder's control.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds) · context/lib/player_options.md

use super::drain_cap_tests::player_facing_offenders;

// P19 (AC 41): nothing in the options, settings, persistence or save code,
// nor in the engine-owned UI and SDK trees a player-facing menu is built
// from, names a drain's time budget, its frame budget, the probe plan's
// budget, a resource's CPU share or the target slice allotment (the frame
// thread's time share the lightmap's slices are sized to). The drain cap's
// own gate is `no_player_setting_names_the_drain_cap`, which also covers
// `drain_budget`.
#[test]
fn no_player_setting_names_a_streaming_time_budget() {
    let needles = [
        "time_budget",
        "time budget",
        "timebudget",
        "time-budget",
        "frame_budget",
        "frame budget",
        "framebudget",
        "frame-budget",
        "plan_budget",
        "plan budget",
        "streaming_budget",
        "streaming budget",
        "lightmap_budget",
        "lightmap budget",
        "probe_budget",
        "probe budget",
        "budget_us",
        "budget_ns",
        "budget_ms",
        "cpu_share",
        "cpu share",
        "allotment",
        "budget_limits",
        "budgetlimits",
    ];
    let offenders = player_facing_offenders(&needles, &[]);
    assert!(offenders.is_empty(), "{offenders:#?}");
}
