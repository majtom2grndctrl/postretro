// A host's swings timed by the clips of its loaded viewmodel, through whole
// ticks: when each sweeps, when the next strike may start, and what a reload
// that points a strike at another clip does to a swing.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::*;
use crate::sim::strike_timings::test_models::add_model;

const VIEW: &str = "models/blade/view.gltf";

/// A clip's length in seconds and its `hit` span.
type Clip = (&'static str, f32, Option<(f32, f32)>);

fn models(clips: &[Clip]) -> HitZoneStore {
    let mut models = HitZoneStore::new();
    let clips: Vec<_> = clips
        .iter()
        .map(|&(name, length, hit)| (name, length, hit.map(|(start, end)| (start, Some(end)))))
        .collect();
    add_model(&mut models, VIEW, 1, &clips);
    models
}

/// The blade seen as [`VIEW`], its first strike playing `clip` ahead of a chain
/// from 260 ms to 400 ms.
fn seen(clip: &str) -> Value {
    blade_with(|blade| {
        blade["viewmodel"] = json!(VIEW);
        let slash = &mut blade["primary"]["steps"][0];
        slash["view"] = json!({ "clip": clip });
        slash["chain"]["endMs"] = json!(400);
    })
}

fn host(blade: Value, models: &HitZoneStore) -> Host {
    let host = Host::new(blade);
    install_strike_timings(&host.ctx, Some(models));
    host
}

#[test]
fn a_swing_sweeps_on_the_ticks_its_clips_span_covers() {
    // The span of 100 ms to 250 ms stands in for the authored 120 to 200.
    let models = models(&[("cut", 0.8, Some((0.1, 0.25)))]);
    let mut host = host(seen("cut"), &models);
    let swept = host.sweeps(30, taps(&[0], &[]));
    assert_eq!(swept, (6..=15).collect::<Vec<_>>());
    let slash = host.weapon(BLADE).activation_programs.primary.unwrap();
    assert_eq!(slash.strikes[0].timing.swing_ms, 800);
}

#[test]
fn a_press_in_the_chain_waits_for_a_span_that_ends_after_it_opens() {
    // The chain opens at 260 ms. A span to 250 ms sweeps through tick 15, one to
    // 350 ms through tick 21.
    for (end, opens) in [(0.25, 16), (0.35, 22)] {
        let models = models(&[("cut", 0.8, Some((0.1, end)))]);
        let mut early = host(seen("cut"), &models);
        early.tap(30, &[0, 16]);
        assert_eq!(early.started(), [(0, 0), (opens, 1)], "{end}");
        // Swept through its end all the same.
        let mut swept = host(seen("cut"), &models);
        let ticks = swept.sweeps(opens, taps(&[0, 16], &[]));
        assert_eq!(ticks, (6..opens).collect::<Vec<_>>(), "{end}");
    }
}

#[test]
fn a_span_that_ends_after_the_chain_closes_leaves_no_chain() {
    // The chain closes at 400 ms, tick 24; the span ends at 450.
    let models = models(&[("cut", 0.8, Some((0.1, 0.45)))]);
    for press in [20, 25, 28, RECOVERY + 5] {
        let mut host = host(seen("cut"), &models);
        host.tap(RECOVERY + 10, &[0, press]);
        let started = host.started();
        assert!(
            started.iter().all(|&(_, strike)| strike == 0),
            "pressed on {press}: {started:?}"
        );
        assert_eq!(started.len(), if press > RECOVERY { 2 } else { 1 });
    }
}

// Pinned ordering P28, on the host.
#[test]
fn a_reload_to_another_clip_cuts_the_swing_and_one_that_changes_no_number_does_not() {
    let models = models(&[
        ("cut", 0.4, Some((0.1, 0.2))),
        ("cleave", 0.8, Some((0.2, 0.5))),
        ("twin", 0.4, Some((0.1, 0.2))),
    ]);
    let mut host = host(seen("cut"), &models);
    host.tap(8, &[0]);
    assert!(host.weapon(BLADE).state.activation_cursor().is_some());
    install_strike_timings(&host.ctx, Some(&models));
    assert!(
        host.weapon(BLADE).state.activation_cursor().is_some(),
        "the same numbers again"
    );

    host.ctx
        .data_registry
        .borrow_mut()
        .upsert_entity_type(weapon_type("blade", seen("cleave")));
    install_strike_timings(&host.ctx, Some(&models));
    assert_eq!(host.weapon(BLADE).state, WieldableState::Idle, "cut");

    // A press the old chain would have continued starts nothing before the
    // recovery, and then the first strike, on the new clip's span.
    let next = RECOVERY + 5;
    let swept = host.sweeps(next + 40, taps(&[17, next], &[]));
    assert_eq!(host.started(), [(0, 0), (next, 0)]);
    assert_eq!(swept, (next + 12..=next + 30).collect::<Vec<_>>());
}
