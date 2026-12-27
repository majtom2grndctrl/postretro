//! A guarded load's first pools: priced, held back while they do not fit, made
//! once room exists, and let go of with the load.
//! See: context/lib/rendering_pipeline.md §3 (Per-load sets), §4 (Seam windows)

use postretro_level_format::pool_window_cost::WindowRoleBytes;

use super::*;
use crate::render::fit_guard::{GuardedPools, LoadBytes, LoadPrice};
use crate::render::level_build::tests::{LegacyFixture, legacy_fixture};
use crate::render::level_load_price_tests::legacy_price;
use crate::render::{LevelSetBuilder, PendingLevelSet};

/// A load beside the running level, its geometry parked, nothing queued yet.
struct Load {
    fixture: LegacyFixture,
    builder: LevelSetBuilder,
    pending: PendingLevelSet,
    set: LevelSetId,
}

impl Load {
    fn begin(play: &mut Play) -> Self {
        let renderer = &mut play.sets.renderer;
        let (builder, pending) = renderer.begin_level_set_build(renderer.level_build_tiers());
        builder.park_geometry();
        let set = pending.id();
        renderer.guard_load_beside(set);
        Self {
            fixture: legacy_fixture(0x5A),
            builder,
            pending,
            set,
        }
    }

    fn price(&self, play: &mut Play) -> LoadBytes {
        // Its SH and lightmap do not stream: whole, and no pool beside them.
        let bytes = play.sets.renderer.load_bytes(LoadPrice {
            own: &legacy_price(&self.fixture),
            first_pools: WindowRoleBytes::default(),
            streams_lightmap: false,
            fog_pixel_scale: 1,
            draws_fluid: false,
        });
        play.sets.renderer.price_load_beside(self.set, bytes);
        bytes
    }

    fn queue(&self) {
        self.fixture.queue(&self.builder, true);
        self.builder.finish();
    }

    /// Wait for every part queued so far, a parked one excepted.
    fn run_queued(&self, play: &Play) {
        let upload = &play.sets.renderer.full().upload_thread;
        let job = upload.submit(|_| Ok(()));
        crate::render::upload_thread::tests::wait_for(job).expect("the upload thread is free");
    }

    fn received(&mut self, play: &mut Play) -> bool {
        match self.pending.try_take(&mut play.sets.renderer) {
            Some(built) => {
                assert_eq!(built.expect("the load builds"), self.set);
                true
            }
            None => false,
        }
    }
}

/// The running level alone, in a pool with room to give up.
fn regrown_alone(test: &str) -> Option<Play> {
    let mut play = Play::new(test)?;
    let (running, other) = (play.sets.published, play.sets.unpublished);
    assert!(play.sets.renderer.release_level_set(other));
    play.ask_lightmap(running, LightmapPoolResize::Regrow(4));
    play.until("the regrow", |play| {
        let renderer = &mut play.sets.renderer;
        let end = renderer.take_lightmap_pool_resize_end(running, KIND);
        end.unwrap().is_some()
    });
    play.until("the old pool leaves", |play| {
        play.retiring() == 0 && play.sets.renderer.level_set_has_left(other)
    });
    Some(play)
}

// The load's pools wait for the room the running level's shrink makes on the
// upload thread. The load's parts are queued ahead of that shrink, so anything
// of the load's that waited in a job would never let it run.
#[test]
fn a_load_waits_parked_for_the_shrink_that_makes_its_room_and_then_builds() {
    let test = "a_load_waits_parked_for_the_shrink_that_makes_its_room_and_then_builds";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let running = play.sets.published;
    let mut load = Load::begin(&mut play);
    let price = load.price(&mut play);
    load.queue();
    load.run_queued(&play);
    let shrink = GuardedChange::lightmap(running);
    play.target(0);
    play.ask_lightmap(running, LightmapPoolResize::Shrink(1));
    play_on(&mut play, 2);
    // Room for the shrink's own peak. The fixture's level is small: priced
    // that much larger, it fits only in what the shrink then frees.
    let transient = play.waiting(shrink).unwrap().1;
    let target = play.settled() + transient;
    let larger = LoadBytes {
        total: price.total + transient,
        ..price
    };
    play.sets.renderer.price_load_beside(load.set, larger);
    let projected = |play: &Play| play.sets.renderer.projected_first_allocation().unwrap();
    assert!(projected(&play) > target);
    play.target(target);
    let over = play.until_over(shrink);
    assert!(over.peak_bytes <= target);

    let first = GuardedChange {
        set: load.set,
        pools: GuardedPools::First,
    };
    let mut received = false;
    play.until("the load builds", |play| {
        received |= load.received(play);
        received
    });
    let over = play.until_over(first);
    assert_eq!(over.cause, ChangeCause::FirstAllocation);
    assert!(over.projected_bytes <= target);
    assert!(
        over.peak_bytes + transient <= over.projected_bytes,
        "held {} of {} projected",
        over.peak_bytes,
        over.projected_bytes
    );
    assert!(play.releases.is_empty());
}

// A byte short, and with no price said, the pools are not made; given either,
// they are.
#[test]
fn a_loads_pools_wait_for_their_price_and_for_the_last_byte_of_room() {
    let test = "a_loads_pools_wait_for_their_price_and_for_the_last_byte_of_room";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let models = |play: &Play| {
        let ledger = play.sets.renderer.device.ledger();
        ledger.bytes_of(Family::Models, Lifetime::Device)
    };
    let models_before = models(&play);
    let mut load = Load::begin(&mut play);
    let bytes = load.price(&mut play);
    play.target(u64::MAX);
    play_on(&mut play, 8);
    assert_eq!(
        play.sets.renderer.projected_first_allocation(),
        None,
        "its parts are to come"
    );

    // The same load, all of it queued, with no price said.
    play.sets.renderer.guard_load_beside(load.set);
    load.queue();
    load.run_queued(&play);
    play_on(&mut play, 8);
    assert!(!load.received(&mut play), "no price said");

    play.sets.renderer.price_load_beside(load.set, bytes);
    // What it is weighed at is what a target of it lets start.
    let weighed = |play: &mut Play| play.sets.renderer.projected_first_allocation().unwrap();
    let exact = weighed(&mut play);
    // All of the load, the part it has made counted as held, and the shared
    // staging once.
    let ledger = play.sets.renderer.device.ledger();
    let made = ledger.lifetime_bytes(load.set.lifetime()) + models(&play) - models_before;
    assert!(made > 0 && play.staging_to_come() > 0);
    assert_eq!(exact, play.settled() + bytes.total - made);
    play.target(exact - 1);
    play_on(&mut play, 8);
    assert_eq!(weighed(&mut play), exact);
    load.run_queued(&play);
    assert!(!load.received(&mut play), "a byte short");
    play.target(exact);
    play.until("the load builds", |play| load.received(play));
}

// A second load begun as the first is let go of waits until the first's bytes
// have left, however much room there is; and a cancelled load ends the guard.
#[test]
fn a_loads_pools_wait_until_the_load_it_replaces_has_left() {
    let test = "a_loads_pools_wait_until_the_load_it_replaces_has_left";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let gone = play.sets.unpublished;
    let hold = hold_bytes(&play, gone.lifetime());
    assert!(play.sets.renderer.release_level_set(gone));
    let mut load = Load::begin(&mut play);
    load.price(&mut play);
    load.queue();
    play_on(&mut play, 12);
    load.run_queued(&play);
    assert!(
        !load.received(&mut play),
        "the released level still holds bytes"
    );
    drop(hold);
    play.until("the load builds", |play| load.received(play));

    assert!(play.sets.renderer.release_level_set(load.set));
    drop(load);
    let cancelled = Load::begin(&mut play);
    cancelled.price(&mut play);
    cancelled.queue();
    play.target(0);
    play_on(&mut play, 8);
    assert!(play.sets.renderer.guards_residency());
    cancelled.builder.cancel();
    drop(cancelled);
    play.until("one level is left", |play| {
        !play.sets.renderer.guards_residency()
    });
}

// The running level goes while a load beside it still waits for room. Nothing
// is left to weigh its pools against, so it builds however little the target
// leaves, once the level's bytes have left and not before.
#[test]
fn a_load_still_parked_builds_unweighed_once_the_running_level_has_left() {
    let test = "a_load_still_parked_builds_unweighed_once_the_running_level_has_left";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let running = play.sets.published;
    play.target(0);
    let mut load = Load::begin(&mut play);
    load.price(&mut play);
    load.queue();
    play_on(&mut play, 12);
    load.run_queued(&play);
    assert!(!load.received(&mut play), "it waits for room");

    let hold = hold_bytes(&play, running.lifetime());
    assert!(play.sets.renderer.release_level_set(running));
    play_on(&mut play, 12);
    load.run_queued(&play);
    assert!(
        !load.received(&mut play),
        "the released level still holds bytes"
    );
    drop(hold);
    play.until("the load builds", |play| load.received(play));
    assert!(!play.sets.renderer.guards_residency());
    assert!(play.ended.is_empty() && play.releases.is_empty());
}

// The level beside is let go of for a growth, and another load begins before
// the growth could start: with no room beside that one either, it is named too.
#[test]
fn a_growth_that_still_waits_as_another_load_begins_asks_its_release_too() {
    let test = "a_growth_that_still_waits_as_another_load_begins_asks_its_release_too";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, gone) = (play.sets.published, play.sets.unpublished);
    play.target(0);
    play.lightmap_wants.push((running, 1));
    play.until("the first release", |play| play.releases.len() == 1);
    assert!(play.sets.renderer.release_level_set(gone));
    let load = Load::begin(&mut play);
    play.until("the second", |play| play.releases.len() == 2);
    play_on(&mut play, 12);
    assert_eq!(play.releases.len(), 2, "each load once");
    load.builder.cancel();
    drop(load);
    play.until("the block lands", |play| play.lightmap_wants.is_empty());
}

// Nothing weighs a parked load's textures and models, so every other change is
// weighed with what they have yet to take.
#[test]
fn a_change_is_weighed_with_what_a_parked_load_has_yet_to_make() {
    let test = "a_change_is_weighed_with_what_a_parked_load_has_yet_to_make";
    let Some(mut play) = regrown_alone(test) else {
        return;
    };
    let running = play.sets.published;
    let load = Load::begin(&mut play);
    let parked = load.price(&mut play).parked;
    assert!(parked > 0);
    let change = GuardedChange::lightmap(running);
    play.ask_lightmap(running, LightmapPoolResize::Shrink(1));
    play.target(0);
    play_on(&mut play, 12);
    let exact = play.settled() + play.waiting(change).unwrap().1 + parked;
    play.target(exact - 1);
    play_on(&mut play, 12);
    assert!(play.changing().is_empty());
    assert_eq!(
        play.settled() + play.waiting(change).unwrap().1 + parked,
        exact
    );
    play.target(exact);
    assert_eq!(play.until_over(change).projected_bytes, exact);
    drop(load);
}

// A level that streams none of its pools has nothing to resize, and one whose
// streaming declined no more: neither is waited for.
#[test]
fn a_level_with_no_pool_to_resize_holds_no_other_back() {
    let test = "a_level_with_no_pool_to_resize_holds_no_other_back";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, declined) = (play.sets.published, play.sets.unpublished);
    play.ask_lightmap(declined, LightmapPoolResize::Regrow(4));
    play.sets.renderer.drop_lightmap_batches(declined).unwrap();
    assert_eq!(play.waiting(GuardedChange::lightmap(declined)), None);
    let whole = play.whole_sh(running);
    let ask = ShPoolResize::Regrow(whole);
    play.sets.renderer.ask_sh_pool_resize(running, ask).unwrap();
    play.until("the regrow ends", |play| {
        play.sets.renderer.begin_streaming_drains();
        play.releases
            .extend(play.sets.renderer.weigh_residency_changes(false));
        play.ended.extend(play.sets.renderer.take_weighed_change());
        play.sets.drain_sh(running, false, &[]);
        play.sets.settled_ledger();
        !play.ended.is_empty()
    });
    assert_eq!(play.ended[0].change, GuardedChange::sh(running));
}
