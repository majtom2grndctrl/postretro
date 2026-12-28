//! A growth the running level needs under the fit guard: ahead of every resize
//! that has not begun, and one release asked where it does not fit.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use super::*;

// Too little room for the growth beside the other level: one release asked
// however long it waits, nothing made for it, and what fits still lands. Once
// the other level has left, and not before, it grows with nothing to permit it.
#[test]
fn a_growth_that_does_not_fit_asks_one_release_and_starts_once_the_level_beside_left() {
    let test = "a_growth_that_does_not_fit_asks_one_release_and_starts_once_the_level_beside_left";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    let growth = GuardedChange::lightmap(running);
    assert_eq!(play.lightmap_hold(running), GrowthHold::OnceBegun);
    play.target(play.held());
    // Beside's own growth and a planned regrow wait too, and ask nothing.
    play.lightmap_wants.push((beside, 1));
    play.ask_lightmap(running, LightmapPoolResize::Regrow(4));
    play_on(&mut play, 24);
    assert!(play.releases.is_empty() && play.changing().is_empty());

    play.lightmap_wants.push((running, 1));
    play.until("the release", |play| !play.releases.is_empty());
    let projected = play.settled() + play.waiting(growth).unwrap().1;
    assert_eq!(play.releases[0].growth, growth);
    assert_eq!(play.releases[0].projected_bytes, projected);
    play.sh_wants.push((running, 0));
    play_on(&mut play, 24);
    assert_eq!(play.releases.len(), 1, "asked once");
    assert!(play.changing().is_empty(), "and nothing starts meanwhile");

    // The level beside goes, and a job of its keeps its bytes from leaving.
    let hold = hold_bytes(&play, beside.lifetime());
    play.lightmap_wants.retain(|(set, _)| *set == running);
    assert!(play.sets.renderer.release_level_set(beside));
    play_on(&mut play, 12);
    assert!(play.sets.renderer.guards_residency());
    assert!(play.changing().is_empty(), "its bytes have not left");
    drop(hold);
    // Alone, it grows however little the target leaves.
    play.target(0);
    play.until("the block lands", |play| play.lightmap_wants.is_empty());
    assert!(!play.sets.renderer.guards_residency());
    assert_eq!(play.releases.len(), 1);
    play.until("the old pool leaves", |play| play.retiring() == 0);
    play.frame();
    assert_eq!(play.lightmap_hold(running), GrowthHold::ThroughSwap);
}

// The same growth with the swap queued: nobody is released, and nothing grows
// until the swap retires the level that needed it.
#[test]
fn a_growth_that_does_not_fit_before_a_queued_swap_is_refused_and_releases_nothing() {
    let test = "a_growth_that_does_not_fit_before_a_queued_swap_is_refused_and_releases_nothing";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    play.target(play.held());
    play.swap_queued = true;
    play.lightmap_wants.push((running, 1));
    play.until("the growth waits", |play| {
        play.waiting(GuardedChange::lightmap(running)).is_some()
    });
    play_on(&mut play, 24);
    assert!(play.releases.is_empty() && play.changing().is_empty());

    play.lightmap_wants.clear();
    play.swap_queued = false;
    play.sets
        .renderer
        .publish_level_set(beside, PreviousLevelSet::Retire);
    play.until("one level is left", |play| {
        !play.sets.renderer.guards_residency()
    });
    // It runs alone now, and grows with no room asked.
    play.target(0);
    play.lightmap_wants.push((beside, 1));
    play.sh_wants.push((beside, 1));
    play.until("the growths land", |play| {
        play.lightmap_wants.is_empty() && play.sh_wants.is_empty()
    });
}

// Beside's regrow is under way when the running level needs a growth, and a
// regrow of the running level's waits already: the one begun finishes, then the
// growth goes, then the regrow.
#[test]
fn a_needed_growth_waits_for_the_change_in_flight_and_goes_ahead_of_the_rest() {
    let test = "a_needed_growth_waits_for_the_change_in_flight_and_goes_ahead_of_the_rest";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    play.ask_lightmap(beside, LightmapPoolResize::Regrow(4));
    play.until("the regrow begins", |play| !play.changing().is_empty());
    let whole = play.whole_sh(running);
    let ask = ShPoolResize::Regrow(whole);
    play.sets.renderer.ask_sh_pool_resize(running, ask).unwrap();
    play.lightmap_wants.push((running, 1));
    play.until("all three end", |play| play.ended.len() == 3);
    let ended: Vec<_> = play
        .ended
        .iter()
        .map(|over| (over.change, over.cause))
        .collect();
    assert_eq!(
        ended,
        [
            (GuardedChange::lightmap(beside), ChangeCause::Regrow),
            (GuardedChange::lightmap(running), ChangeCause::RunningNeed),
            (GuardedChange::sh(running), ChangeCause::Regrow),
        ]
    );
    assert!(play.releases.is_empty());
}

// A level's lightmap and mask pools resize one after the other. That the first
// is over gives the second no lower place than its own cost does.
#[test]
fn a_levels_second_pool_goes_ahead_of_a_costlier_regrow_once_its_first_is_over() {
    let test = "a_levels_second_pool_goes_ahead_of_a_costlier_regrow_once_its_first_is_over";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let [running, beside] =
        [play.sets.published, play.sets.unpublished].map(GuardedChange::lightmap);
    for kind in PoolKind::ALL {
        play.ask_pool(running.set, kind, LightmapPoolResize::Regrow(4));
    }
    play.ask_lightmap(beside.set, LightmapPoolResize::Regrow(8));
    let cost = |play: &Play, change| play.waiting(change).unwrap().1;
    assert!(cost(&play, running) < cost(&play, beside));
    play.until("all three end", |play| play.ended.len() == 3);
    let ended: Vec<_> = play.ended.iter().map(|over| over.change).collect();
    assert_eq!(ended, [running, running, beside]);
}

// Beside's shrink has made nothing yet, and only a drain of that level's can
// name the optional clusters that must leave first. It steps aside for the
// running level's growth, then goes on.
#[test]
fn a_shrink_that_waits_for_clusters_to_leave_steps_aside_for_a_needed_growth() {
    let test = "a_shrink_that_waits_for_clusters_to_leave_steps_aside_for_a_needed_growth";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    let shrink = GuardedChange::sh(beside);
    let small = play.sets.renderer.sh_pool_held(beside).unwrap();
    play.sh_wants.push((beside, 1));
    play.until_over(shrink);
    play.until("the cluster lands", |play| play.sh_wants.is_empty());
    let grown = play.sets.renderer.sh_pool_held(beside).unwrap();
    let ask = ShPoolResize::Shrink(small.clone());
    play.sets.renderer.ask_sh_pool_resize(beside, ask).unwrap();
    play.until("the shrink is short of room", |play| {
        play.wants_victims(beside)
    });
    play_on(&mut play, 12);
    assert!(play.ended.is_empty() && play.wants_victims(beside));

    let regrow = GuardedChange::lightmap(running);
    play.ask_lightmap(running, LightmapPoolResize::Regrow(4));
    play.sh_wants.push((running, 1));
    let over = play.until_over(GuardedChange::sh(running));
    assert_eq!(over.cause, ChangeCause::RunningNeed);
    play.until("the cluster lands", |play| play.sh_wants.is_empty());
    // Set aside, it had its turn: it holds back no other change either.
    assert_eq!(play.until_over(regrow).cause, ChangeCause::Regrow);
    assert!(play.ended.is_empty(), "the shrink is not over");
    assert_eq!(play.sets.renderer.sh_pool_held(beside), Ok(grown));
    assert!(play.releases.is_empty());

    play.sh_victims = vec![(beside, 1)];
    play.until_over(shrink);
    assert_eq!(play.sets.renderer.sh_pool_held(beside), Ok(small));
}
