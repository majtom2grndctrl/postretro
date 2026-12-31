//! Two levels' pools under the fit guard: one change at a time, only within the
//! target, and what each peaks at against what it was projected to.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use postretro_level_format::memory_target::{
    SHARED_FRAME_STAGING_BYTES, SHARED_UPLOAD_BLOCK_BYTES,
};
use postretro_render_cpu::fit_guard::ChangeCause;
use postretro_render_cpu::lightmap_pool::GrowthHold;

use super::*;
use crate::render::fit_guard::{BesideRelease, GuardedChange, GuardedPools, WeighedChange};

mod awaited;
mod failed_jobs;
mod left_level;
mod loads;
mod needs;
mod stream_order;

const KIND: PoolKind = PoolKind::Lightmap;

/// Both sets as two levels play: `sets.published` runs, the other is beside.
struct Play {
    sets: Sets,
    /// Items in view that the pools may have no room for.
    lightmap_wants: Vec<(LevelSetId, u32)>,
    sh_wants: Vec<(LevelSetId, u32)>,
    /// Optional clusters an SH pool may let go of.
    sh_victims: Vec<(LevelSetId, u32)>,
    /// Sets whose SH pool a sizing holds: they take no cluster.
    sh_held: Vec<LevelSetId>,
    swap_queued: bool,
    /// Frames run and none ends: nothing dropped leaves the ledger.
    drops_held: bool,
    ended: Vec<WeighedChange>,
    releases: Vec<BesideRelease>,
}

impl Play {
    /// Each set holds block and cluster 0, its pools too small for a second.
    fn new(test: &str) -> Option<Self> {
        let mut sets = Sets::with_lightmap_blocks(test, 5)?;
        for set in [sets.published, sets.unpublished] {
            assert_eq!(sets.drain_lightmap(set, true, &[0]), [0]);
            assert_eq!(sets.drain_sh(set, true, &[0]), [0]);
            sets.land_in_later_drains(Resource::Lightmap, set);
            sets.land_in_later_drains(Resource::Sh, set);
        }
        let mut play = Self {
            sets,
            lightmap_wants: Vec::new(),
            sh_wants: Vec::new(),
            sh_victims: Vec::new(),
            sh_held: Vec::new(),
            swap_queued: false,
            drops_held: false,
            ended: Vec::new(),
            releases: Vec::new(),
        };
        // What the fixture grew leaves first.
        play.until("the fixture settles", |play| play.retiring() == 0);
        Some(play)
    }

    fn guarded(test: &str) -> Option<Self> {
        let mut play = Self::new(test)?;
        let beside = play.sets.unpublished;
        play.sets.renderer.guard_load_beside(beside);
        Some(play)
    }

    fn retiring(&self) -> u64 {
        let ledger = self.sets.renderer.device.ledger();
        ledger.lifetime_bytes(Lifetime::Retiring)
    }

    fn held(&self) -> u64 {
        self.sets.renderer.device.ledger().held_bytes()
    }

    /// What any change is weighed on top of: all that is held, and the shared
    /// staging not made yet.
    fn settled(&self) -> u64 {
        self.held() + self.staging_to_come()
    }

    fn staging_to_come(&self) -> u64 {
        let ledger = self.sets.renderer.device.ledger();
        let made = ledger.bytes_of(Family::Staging, Lifetime::Device);
        (SHARED_UPLOAD_BLOCK_BYTES + SHARED_FRAME_STAGING_BYTES).saturating_sub(made)
    }

    fn sets(&self) -> Vec<LevelSetId> {
        self.sets.renderer.guarded_sets()
    }

    /// Weigh, then drain every set, the running one first.
    fn frame(&mut self) {
        let renderer = &mut self.sets.renderer;
        renderer.begin_streaming_drains();
        let release = renderer.weigh_residency_changes(self.swap_queued);
        self.releases.extend(release);
        self.ended.extend(renderer.take_weighed_change());
        for set in self.sets() {
            self.drain(set);
        }
        self.sets.renderer.advance_awaited_resize().unwrap();
        if self.drops_held {
            self.run_jobs();
        } else {
            self.sets.settled_ledger();
        }
        self.assert_one_change();
    }

    /// Wait for every job out and what it submitted, and end no frame.
    fn run_jobs(&self) {
        let full = self.sets.renderer.full();
        full.stream_thread.wait_idle();
        self.sets.renderer.queue.flush_skipped_frame();
        let last = full.upload_thread.submit(|_| Ok(()));
        crate::render::upload_thread::tests::wait_for(last).expect("the upload thread is free");
        let device = &self.sets.renderer.device;
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
    }

    fn drain(&mut self, set: LevelSetId) {
        if self.sets.renderer.sh_pool_step(set).is_err() {
            return; // It streams nothing.
        }
        if self.sets.lightmap_held(set) {
            self.sets.drain_lightmap(set, false, &[]);
        } else {
            let wants = self.lightmap_wants.clone();
            let ready: Vec<_> = wants.iter().filter(|(of, _)| *of == set).collect();
            let ready: Vec<_> = ready.into_iter().map(|(_, block)| *block).collect();
            let landed = self.sets.drain_lightmap(set, false, &ready);
            self.lightmap_wants
                .retain(|(of, block)| *of != set || !landed.contains(block));
        }
        if !self.drops_held {
            self.sets.renderer.settle_lightmap_plan(set).unwrap();
        }
        let wants: Vec<_> = self
            .sh_wants
            .iter()
            .filter(|(of, _)| *of == set)
            .map(|(_, cluster)| *cluster)
            .collect();
        let held = self.sh_held.contains(&set);
        let victims = self.victims(set);
        // Victims go for mandatory clusters: 0, which stays, for one.
        let mandatory = match victims.is_empty() {
            true => wants.clone(),
            false => vec![0],
        };
        let batch = ShDrainBatch {
            target_add: wants.clone(),
            mandatory,
            victims,
            ..self.sets.sh_batch(set, if held { &[] } else { &wants })
        };
        let outcome = self.sets.renderer.drain_sh_residency(set, batch).unwrap();
        self.sh_held.retain(|of| *of != set);
        if outcome.pool_held {
            self.sh_held.push(set);
        }
        self.sh_wants
            .retain(|(of, cluster)| *of != set || !outcome.installed.contains(cluster));
    }

    /// Whether `set`'s SH shrink waits for the caller to name victims.
    fn wants_victims(&self, set: LevelSetId) -> bool {
        let level = self.sets.renderer.level_set(set).unwrap();
        let sh = level.sh_streaming.as_ref().unwrap();
        sh.shrink_waits_on_victims()
    }

    fn victims(&self, set: LevelSetId) -> Vec<u32> {
        if !self.wants_victims(set) {
            return Vec::new();
        }
        let of = self.sh_victims.iter().filter(|(of, _)| *of == set);
        of.map(|(_, cluster)| *cluster).collect()
    }

    /// The changes begun and not over.
    fn changing(&self) -> Vec<GuardedChange> {
        let running = self.sets.renderer.active_level_set();
        let of = |set| [GuardedChange::lightmap(set), GuardedChange::sh(set)];
        self.sets()
            .into_iter()
            .flat_map(of)
            .filter(|&change| {
                let renderer = &self.sets.renderer;
                renderer.changes_size(change, Some(change.set) == running)
            })
            .collect()
    }

    fn assert_one_change(&self) {
        let changing = self.changing();
        let alone = !self.sets.renderer.guards_residency();
        assert!(
            alone || changing.len() <= 1,
            "two changes at once: {changing:?}"
        );
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "{what}: never happened; under way {:?}, held {}",
                self.changing(),
                self.held(),
            );
            self.frame();
        }
    }

    /// Frames until `change` is weighed, let start and over.
    fn until_over(&mut self, change: GuardedChange) -> WeighedChange {
        self.until("the change's end", |play| {
            play.ended.iter().any(|ended| ended.change == change)
        });
        let at = self.ended.iter().position(|ended| ended.change == change);
        self.ended.remove(at.unwrap())
    }

    fn lightmap_hold(&self, set: LevelSetId) -> GrowthHold {
        let level = self.sets.renderer.level_set(set).unwrap();
        let stream = level.lightmap_resources.resizable_stream();
        stream.unwrap().model().growth_hold()
    }

    fn target(&mut self, bytes: u64) {
        self.sets.renderer.set_fit_guard_target(bytes);
    }

    fn ask_lightmap(&mut self, set: LevelSetId, resize: LightmapPoolResize) {
        self.ask_pool(set, KIND, resize);
    }

    fn ask_pool(&mut self, set: LevelSetId, kind: PoolKind, resize: LightmapPoolResize) {
        let renderer = &mut self.sets.renderer;
        assert_eq!(
            renderer.ask_lightmap_pool_resize(set, kind, resize),
            Ok(true)
        );
    }

    fn pool_layers(&self, set: LevelSetId) -> PerPool<u32> {
        let counters = self.sets.renderer.lightmap_stream_counters(set);
        counters.unwrap().pool_layers
    }

    fn whole_sh(&self, set: LevelSetId) -> ShPoolBound {
        let level = self.sets.renderer.level_set(set).unwrap();
        level.sh_streaming.as_ref().unwrap().whole_bound()
    }
}

/// Refused one byte short of what it says it will hold, it starts nothing; given
/// that byte it runs, and never holds more than it said.
fn peaks_within_projection(play: &mut Play, change: GuardedChange, cause: ChangeCause) {
    let held = play.held();
    assert!(play.staging_to_come() > 0, "no staging is left to count");
    let over = starts_at_the_last_byte(play, change, cause);
    assert!(
        over.peak_bytes <= over.projected_bytes,
        "{change:?} held {} of {} projected",
        over.peak_bytes,
        over.projected_bytes
    );
    assert!(over.peak_bytes > held, "{change:?} was measured");
}

/// It is weighed at all that is held, all the shared staging and its own bytes:
/// a byte short of that nothing starts, and there it runs.
fn starts_at_the_last_byte(
    play: &mut Play,
    change: GuardedChange,
    cause: ChangeCause,
) -> WeighedChange {
    play.target(0);
    play.until("the change waits", |play| {
        play.waiting(change).is_some_and(|(of, _)| of == cause)
    });
    let (_, transient) = play.waiting(change).unwrap();
    let exact = play.settled() + transient;
    play.target(exact - 1);
    for _ in 0..12 {
        play.frame();
        assert!(
            play.changing().is_empty(),
            "{change:?} began past the target"
        );
    }
    assert_eq!(play.settled() + transient, exact, "and made nothing");
    play.target(exact);
    let over = play.until_over(change);
    assert_eq!((over.cause, over.projected_bytes), (cause, exact));
    over
}

impl Play {
    fn waiting(&self, change: GuardedChange) -> Option<(ChangeCause, u64)> {
        let running = self.sets.renderer.active_level_set() == Some(change.set);
        self.sets.renderer.waiting_change(change, running)
    }
}

#[test]
fn every_kind_of_change_waits_a_byte_short_and_peaks_within_its_projection() {
    let test = "every_kind_of_change_waits_a_byte_short_and_peaks_within_its_projection";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    for set in [play.sets.published, play.sets.unpublished] {
        let need = match set == play.sets.published {
            true => ChangeCause::RunningNeed,
            false => ChangeCause::BesideNeed,
        };
        let (lightmap, sh) = (GuardedChange::lightmap(set), GuardedChange::sh(set));
        // Neither pool has room for a second block: one change grows both.
        let small = play.pool_layers(set);
        play.lightmap_wants.push((set, 1));
        peaks_within_projection(&mut play, lightmap, need);
        play.until("the block lands", |play| play.lightmap_wants.is_empty());
        let grown = play.pool_layers(set);
        for kind in PoolKind::ALL {
            assert!(
                grown[kind] > small[kind],
                "{kind:?}: {small:?} to {grown:?}"
            );
        }
        // No mask pool this small shrinks: it takes no less than its floor.
        play.ask_pool(set, PoolKind::Mask, LightmapPoolResize::Regrow(8));
        peaks_within_projection(&mut play, lightmap, ChangeCause::Regrow);
        play.ask_lightmap(set, LightmapPoolResize::Regrow(4));
        peaks_within_projection(&mut play, lightmap, ChangeCause::Regrow);
        play.ask_lightmap(set, LightmapPoolResize::Shrink(3));
        peaks_within_projection(&mut play, lightmap, ChangeCause::Shrink);

        play.sh_wants.push((set, 1));
        peaks_within_projection(&mut play, sh, need);
        play.until("the cluster lands", |play| play.sh_wants.is_empty());
        let held = play.sets.renderer.sh_pool_held(set).unwrap();
        let whole = play.whole_sh(set);
        for (resize, cause) in [
            (ShPoolResize::Regrow(whole), ChangeCause::Regrow),
            (ShPoolResize::Shrink(held), ChangeCause::Shrink),
        ] {
            play.sets.renderer.ask_sh_pool_resize(set, resize).unwrap();
            peaks_within_projection(&mut play, sh, cause);
        }
    }
    // The running level's needs were each answered with a release: one a wait.
    let growths = play.releases.iter().map(|release| release.growth);
    let running = play.sets.published;
    assert_eq!(
        growths.collect::<Vec<_>>(),
        [GuardedChange::lightmap(running), GuardedChange::sh(running)]
    );
}

// None of it is counted a second time, and more than all of it is not taken off.
#[test]
fn a_change_is_weighed_with_no_staging_to_come_once_all_of_it_stands() {
    let test = "a_change_is_weighed_with_no_staging_to_come_once_all_of_it_stands";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let all = SHARED_UPLOAD_BLOCK_BYTES + SHARED_FRAME_STAGING_BYTES;
    let _made = hold_row(&play, Family::Staging, Lifetime::Device, all);
    let running = play.sets.published;
    let lightmap = GuardedChange::lightmap(running);
    play.lightmap_wants.push((running, 1));
    starts_at_the_last_byte(&mut play, lightmap, ChangeCause::RunningNeed);
    play.until("the block lands", |play| play.lightmap_wants.is_empty());
    for (resize, cause) in [
        (LightmapPoolResize::Regrow(4), ChangeCause::Regrow),
        (LightmapPoolResize::Shrink(3), ChangeCause::Shrink),
    ] {
        play.ask_lightmap(running, resize);
        assert_eq!(play.settled(), play.held());
        starts_at_the_last_byte(&mut play, lightmap, cause);
    }
}

/// Frames enough for anything permitted to have begun.
fn play_on(play: &mut Play, frames: usize) {
    for _ in 0..frames {
        play.frame();
    }
}

// Asked before the guard begins and drained in the same frame, ahead of any
// weighing.
#[test]
fn nothing_starts_between_the_guards_start_and_its_first_weighing() {
    let test = "nothing_starts_between_the_guards_start_and_its_first_weighing";
    let Some(mut play) = Play::new(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    play.ask_lightmap(running, LightmapPoolResize::Regrow(4));
    let ask = ShPoolResize::Regrow(play.whole_sh(beside));
    play.sets.renderer.ask_sh_pool_resize(beside, ask).unwrap();
    play.sets.renderer.guard_load_beside(beside);
    for _ in 0..4 {
        play.drain(running);
        play.drain(beside);
    }
    assert!(play.changing().is_empty());
    play.until("both regrow", |play| play.ended.len() == 2);
}

/// A row under `lifetime`, as GPU work not yet done keeps one.
fn hold_bytes(play: &Play, lifetime: Lifetime) -> postretro_memory::LedgerEntry {
    hold_row(play, Family::Lightmap, lifetime, 64)
}

fn hold_row(
    play: &Play,
    family: Family,
    lifetime: Lifetime,
    bytes: u64,
) -> postretro_memory::LedgerEntry {
    let _claim = postretro_memory::scope(family, lifetime);
    let ledger = play.sets.renderer.device.ledger();
    ledger.record(postretro_memory::Allocation {
        kind: postretro_memory::ResourceKind::Buffer,
        bytes,
        bytes_assumed: false,
        label: Some("held back"),
    })
}

// The running level's shrink is under way when the swap retires it: beside's
// growth waits until every byte of it has left, then runs alone.
#[test]
fn a_growth_waits_until_a_level_retired_mid_shrink_has_left() {
    let test = "a_growth_waits_until_a_level_retired_mid_shrink_has_left";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    play.ask_lightmap(running, LightmapPoolResize::Regrow(4));
    play.until_over(GuardedChange::lightmap(running));
    play.ask_lightmap(running, LightmapPoolResize::Shrink(1));
    play.lightmap_wants.push((beside, 1));
    play.until("the shrink begins", |play| {
        play.changing() == [GuardedChange::lightmap(running)]
    });
    let hold = hold_bytes(&play, running.lifetime());
    play.sets
        .renderer
        .publish_level_set(beside, PreviousLevelSet::Retire);
    play_on(&mut play, 16);
    assert!(play.changing().is_empty() && play.sets.renderer.guards_residency());
    drop(hold);
    play.target(0);
    play.until("the block lands", |play| play.lightmap_wants.is_empty());
    assert!(!play.sets.renderer.guards_residency());
}

// A replaced pool the GPU still reads holds its bytes: a change that would fit
// is not weighed against them, and starts once they have gone.
#[test]
fn nothing_starts_while_a_replaced_pool_holds_its_bytes() {
    let test = "nothing_starts_while_a_replaced_pool_holds_its_bytes";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let running = play.sets.published;
    let hold = hold_bytes(&play, Lifetime::Retiring);
    play.target(play.held());
    play.lightmap_wants.push((running, 1));
    play_on(&mut play, 24);
    assert!(play.changing().is_empty() && play.releases.is_empty());
    play.target(u64::MAX);
    play_on(&mut play, 24);
    assert!(play.changing().is_empty());
    drop(hold);
    play.until("the block lands", |play| play.lightmap_wants.is_empty());
}

// A growth begun before the second level counts as the change in flight, and
// finishes as it began though the target would refuse it.
#[test]
fn a_growth_open_as_the_guard_begins_finishes_and_holds_back_the_rest() {
    let test = "a_growth_open_as_the_guard_begins_finishes_and_holds_back_the_rest";
    let Some(mut play) = Play::new(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    play.lightmap_wants.push((running, 1));
    play.until("the growth begins", |play| {
        play.changing() == [GuardedChange::lightmap(running)]
    });
    play.sets.renderer.guard_load_beside(beside);
    play.ask_lightmap(beside, LightmapPoolResize::Regrow(4));
    // `assert_one_change` watches every frame of it.
    play.until("the block lands", |play| play.lightmap_wants.is_empty());
    play.until("the regrow ends", |play| !play.ended.is_empty());
    assert_eq!(play.ended[0].change, GuardedChange::lightmap(beside));
    assert!(play.releases.is_empty());
}

// With no load guarded nothing is weighed, whatever the target.
#[test]
fn a_level_whose_neighbour_is_not_guarded_grows_past_any_target() {
    let test = "a_level_whose_neighbour_is_not_guarded_grows_past_any_target";
    let Some(mut play) = Play::new(test) else {
        return;
    };
    play.target(0);
    let running = play.sets.published;
    play.lightmap_wants.push((running, 1));
    play.sh_wants.push((running, 1));
    play.until("both land", |play| {
        play.lightmap_wants.is_empty() && play.sh_wants.is_empty()
    });
    assert!(play.releases.is_empty() && play.ended.is_empty());
}

// The bytes weighed are the ask's that was let start: another in its place, or
// a shrink its level does not fit, starts nothing and holds nothing back.
#[test]
fn a_replaced_ask_is_weighed_again_and_one_that_never_begins_lets_the_rest_go() {
    let test = "a_replaced_ask_is_weighed_again_and_one_that_never_begins_lets_the_rest_go";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let (running, beside) = (play.sets.published, play.sets.unpublished);
    let change = GuardedChange::lightmap(running);
    play.target(0);
    play.ask_lightmap(running, LightmapPoolResize::Regrow(2));
    play_on(&mut play, 2);
    let small = play.settled() + play.waiting(change).unwrap().1;

    // Let start at the small size, then asked for at the whole map's.
    play.target(small);
    let renderer = &mut play.sets.renderer;
    renderer.begin_streaming_drains();
    assert!(renderer.weigh_residency_changes(false).is_none());
    play.ask_lightmap(running, LightmapPoolResize::Regrow(4));
    for _ in 0..2 {
        play.drain(running);
    }
    assert!(play.changing().is_empty(), "nor in the frame of the ask");
    play_on(&mut play, 24);
    assert!(play.changing().is_empty(), "weighed at another size");

    // More blocks than one layer holds: laid out once, it does not fit, and
    // from then on this shrink never begins.
    play.target(u64::MAX);
    play.until_over(change);
    play.lightmap_wants = (1..5).map(|block| (running, block)).collect();
    play.until("the blocks land", |play| play.lightmap_wants.is_empty());
    play.until("nothing changes", |play| play.changing().is_empty());
    let layers = play.pool_layers(running);
    let shrink = LightmapPoolResize::Shrink(1);
    play.ask_lightmap(running, shrink);
    let whole = play.whole_sh(beside);
    let ask = ShPoolResize::Regrow(whole);
    play.sets.renderer.ask_sh_pool_resize(beside, ask).unwrap();
    play.until_over(GuardedChange::sh(beside));
    assert_eq!(play.pool_layers(running), layers);
    let asked = play.sets.renderer.asked_lightmap_pool_resize(running, KIND);
    assert_eq!(asked, Ok(Some(shrink)), "it still waits");
}
