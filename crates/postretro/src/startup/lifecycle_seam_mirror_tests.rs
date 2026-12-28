//! The planar mirror's own cells beside a held level: an optional demand from
//! the running level's first shrink until its pools stand whole again, and the
//! main view's equals at every other time.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use postretro_level_loader::LightmapBlockClass;

use super::*;
use crate::lightmap_streaming::controller::LightmapResidencyCounters;
use crate::render_preparation::planar_test_fixtures as planar;

/// The streamed cells that stand for the mirror's rooms: neither is in the
/// demand of the water room's cell, [`REGION`].
const ROOMS: [u32; 2] = [3, 4];
/// The one cell of [`REGION`]'s prefetch band.
const BAND: u32 = 2;

/// What only the mirror shows of the planar fixture from its water room, by
/// the app's real preparation, with `rooms` the streamed level's cells that
/// stand for its two rooms.
pub(super) fn mirror_rooms(rooms: [u32; 2]) -> Vec<u32> {
    let world = planar::world(planar::WATER_ROOM);
    let main = planar::main_view(&world);
    let mut mirror = planar::installed(&world);
    planar::prepare(&mut mirror, &world, &main, planar::PLANAR);
    assert_eq!(planar::cells(&main.visible_cells), [planar::WATER_ROOM]);
    let drawn = mirror.drawn_cells(&main.visible_cells);
    let shown = planar::cells(drawn).iter().filter_map(|cell| {
        let room = planar::MIRROR_ROOMS.iter().position(|room| room == cell)?;
        Some(rooms[room])
    });
    shown.collect()
}

impl Pair {
    fn counters(&self) -> LightmapResidencyCounters {
        self.controller().counters()
    }

    /// `(class, whether it has a lead)` of every block's target.
    fn targets(&self) -> Vec<Option<(LightmapBlockClass, bool)>> {
        let target = |block| self.controller().target(block);
        (0..FIXTURE_CELLS)
            .map(|block| target(block).map(|target| (target.class, target.lead > 0)))
            .collect()
    }

    fn installed(&self, blocks: &[u32]) -> usize {
        let phases = self.phases();
        let installed = |&&block: &&u32| phases[block as usize] == BlockPhase::Installed;
        blocks.iter().filter(installed).count()
    }

    /// Frames until `done`, the main view's demand resident through each.
    fn until_with_main_resident(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "{what}: never happened; {:?}, {} layers, {:?}, {:?}",
                self.app.level_loads,
                self.layers(),
                self.phases(),
                self.targets(),
            );
            self.frame();
            assert!(self.resident(), "{what}: {:?}", self.phases());
        }
    }
}

const MANDATORY: Option<(LightmapBlockClass, bool)> = Some((LightmapBlockClass::Mandatory, false));
const NEAR: Option<(LightmapBlockClass, bool)> = Some((LightmapBlockClass::Mandatory, true));
const VISIBLE: Option<(LightmapBlockClass, bool)> = Some((LightmapBlockClass::Visible, false));
const PREFETCHED: Option<(LightmapBlockClass, bool)> = Some((LightmapBlockClass::Band, true));
const OPTIONAL: Option<(LightmapBlockClass, bool)> = Some((LightmapBlockClass::Band, false));

/// The demand of a mirror view from [`REGION`] in any level alone.
const WHOLE_DEMAND: [Option<(LightmapBlockClass, bool)>; 5] =
    [MANDATORY, NEAR, PREFETCHED, VISIBLE, VISIBLE];
const WINDOW_DEMAND: [Option<(LightmapBlockClass, bool)>; 5] =
    [MANDATORY, NEAR, PREFETCHED, OPTIONAL, OPTIONAL];

/// A running level in the mirror's view with every block resident, at its
/// whole map's size.
fn mirrored(test: &str, running: &CommitCase) -> Option<Pair> {
    let mut pair = Pair::start(test, running)?;
    pair.mirrored = mirror_rooms(ROOMS);
    assert_eq!(pair.mirrored, ROOMS);
    pair.until("every block resident", |pair| {
        pair.installed(&[0, 1, 2, 3, 4]) == 5
    });
    Some(pair)
}

#[test]
fn a_mirror_past_the_windows_size_never_stops_the_shrink_and_what_is_missing_is_counted() {
    let test =
        "a_mirror_past_the_windows_size_never_stops_the_shrink_and_what_is_missing_is_counted";
    let (left, entered) = (exit_case(), entry_case());
    let Some(mut pair) = mirrored(test, &left) else {
        return;
    };
    assert_eq!(pair.layers(), WHOLE);
    let target = tight(&pair);
    pair.set_target(target);
    let before = pair.counters();

    let capture = LogCapture::start();
    assert!(pair.begin(&entered));
    // The size holds what the main view needs, and no block more.
    pair.until_with_main_resident("its window's size", |pair| pair.layers() == EXIT);
    pair.until_with_main_resident("the held bundle", |pair| held(&pair.app));
    assert_eq!(pair.targets(), WINDOW_DEMAND);
    // The band's block is read once too, after the mirror's: its turn is over
    // only when it is refused as well.
    pair.until_with_main_resident("the mirror's and the band's blocks refused", |pair| {
        let phases = pair.phases();
        let optional = [ROOMS[0], ROOMS[1], BAND];
        optional.map(|block| phases[block as usize]) == [BlockPhase::Refused; 3]
    });

    let refused = pair.counters();
    for _ in 0..10 {
        pair.frame();
        assert!(pair.resident(), "{:?}", pair.phases());
    }
    let after = pair.counters();
    assert_eq!(after.mirror_misses - refused.mirror_misses, 2 * 10);
    assert_eq!(after.reads_requested, refused.reads_requested);
    assert_eq!(after.drawn_not_resident, before.drawn_not_resident);
    assert_eq!(after.holds, refused.holds, "a refused block holds nothing");
    assert_eq!(pair.layers(), EXIT);
    assert_eq!(pair.need_growths(), 0);
    assert_eq!(warnings(&capture), [""; 0]);
    drop(pair);

    // The shrink holds the level by itself, with no mirror in view.
    let Some(mut alone) = Pair::start("the_same_shrink_with_no_mirror", &left) else {
        return;
    };
    alone.until("what the eye needs", |pair| pair.resident());
    alone.set_target(target);
    let unmirrored = alone.counters().holds;
    assert!(alone.begin(&entered));
    alone.until("its window's size", |pair| pair.layers() == EXIT);
    alone.until("the held bundle", |pair| held(&pair.app));
    alone.frames(10);
    let unmirrored = alone.counters().holds - unmirrored;
    assert_eq!(after.holds - before.holds, unmirrored);
}

#[test]
fn what_of_the_mirror_fits_the_window_is_resident_and_the_rest_comes_back_with_the_regrow() {
    let test =
        "what_of_the_mirror_fits_the_window_is_resident_and_the_rest_comes_back_with_the_regrow";
    // A layer past what the main view needs.
    let left = case("left", |world| add_window(world, 2));
    let entered = entry_case();
    let Some(mut pair) = mirrored(test, &left) else {
        return;
    };
    let capture = LogCapture::start();
    let before = pair.counters();
    assert!(pair.begin(&entered));
    pair.until_with_main_resident("its window's size", |pair| pair.layers() == OTHER_EXIT);
    pair.until_with_main_resident("the held bundle", |pair| held(&pair.app));
    pair.until_with_main_resident("one of the mirror's blocks", |pair| {
        pair.installed(&ROOMS) == 1
    });
    pair.frames(10);
    assert_eq!(pair.installed(&ROOMS), 1);
    assert_eq!(pair.installed(&[BAND]), 0, "the band serves no pixel");
    assert_eq!(pair.targets(), WINDOW_DEMAND);
    assert!(pair.counters().mirror_misses > before.mirror_misses);

    // Released, the level regrows, and the mirror's cells are optional to the
    // last frame of it.
    assert!(pair.app.cancel_beside_level_load());
    pair.until_with_main_resident("its whole map's size", |pair| {
        let whole = pair.layers() == WHOLE;
        let demand = pair.targets();
        assert!(demand == WINDOW_DEMAND || whole, "{demand:?}");
        whole && !pair.app.seam_pools.at_window_size()
    });
    pair.until_with_main_resident("every block resident", |pair| {
        pair.installed(&[0, 1, 2, 3, 4]) == 5
    });
    assert_eq!(pair.targets(), WHOLE_DEMAND);
    let missed = pair.counters().mirror_misses;
    pair.frames(4);
    assert_eq!(pair.counters().mirror_misses, missed);
    assert_eq!(pair.need_growths(), 0);
    assert_eq!(warnings(&capture), [""; 0]);
}

#[test]
fn a_level_alone_demands_its_mirrors_cells_as_it_does_the_main_views() {
    let test = "a_level_alone_demands_its_mirrors_cells_as_it_does_the_main_views";
    let Some(mut pair) = mirrored(test, &exit_case()) else {
        return;
    };
    pair.frames(10);
    assert!(!pair.app.seam_pools.at_window_size());
    assert_eq!(pair.targets(), WHOLE_DEMAND);
    assert_eq!(pair.counters().mirror_misses, 0);
    // A mirror block that comes late is a miss like any other.
    assert!(pair.counters().drawn_not_resident > 0);
    assert_eq!(pair.layers(), WHOLE);
}

#[test]
fn a_level_entered_at_its_windows_size_takes_its_mirrors_cells_as_optional_until_it_regrows() {
    let test =
        "a_level_entered_at_its_windows_size_takes_its_mirrors_cells_as_optional_until_it_regrows";
    let (left, entered) = (exit_case(), case("entered", |world| add_window(world, 1)));
    let Some(mut pair) = Pair::start(test, &left) else {
        return;
    };
    assert!(pair.begin(&entered));
    pair.until("the held bundle", |pair| held(&pair.app));
    commit_held(&mut pair.app);
    pair.until("what the eye needs", |pair| pair.resident());
    pair.mirrored = mirror_rooms(ROOMS);
    pair.frames(20);
    assert!(pair.app.seam_pools.at_window_size());
    assert_eq!(pair.targets(), WINDOW_DEMAND);
    assert_eq!(pair.layers(), EXIT);
    assert!(pair.counters().mirror_misses > 0);
    // Its hop ring's own mirror shows the region.
    pair.eye = HOP_RING;
    pair.mirrored = vec![REGION, CROWDED];
    pair.until("its whole map's size", |pair| {
        pair.layers() == WHOLE && !pair.app.seam_pools.at_window_size()
    });
    pair.until("all drawn resident", |pair| {
        pair.installed(&[REGION, CROWDED, HOP_RING]) == 3
    });
    assert_eq!(pair.targets()[..2], [VISIBLE, VISIBLE]);
    assert_eq!(pair.need_growths(), 0);
}
