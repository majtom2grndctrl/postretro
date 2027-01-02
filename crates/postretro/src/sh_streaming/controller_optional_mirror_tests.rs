//! The planar mirror's own clusters as an optional demand: their place among
//! the classes, the room made for them, and the switch either way.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Cluster SH residency)

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::tests::{controller, prepared, topology};
use super::waits::SH_WAIT_CEILING_DRAINS;
use super::*;
use crate::lightmap_streaming::test_fixtures::{PORTAL, residency_set};
use crate::streaming::cell_demand::{CellDemand, DemandFrame};

/// One cluster a cell. From camera cell 0, cluster 1 is within lead L, and 2
/// and 3 are in the band, 3 the farther.
struct Level {
    c: ShResidencyController,
    set: CellResidencySetSection,
    now: f64,
}

impl Level {
    fn new() -> Self {
        Self::reaching(&[(0, 0, 0), (0, 1, 4), (0, 2, 20), (0, 3, 28)])
    }

    fn reaching(rows: &[(u32, u32, u32)]) -> Self {
        Self {
            c: controller(topology((0..8).collect(), vec![Vec::new(); 8])),
            set: residency_set(8, rows, 32),
            now: 0.0,
        }
    }

    /// One frame that draws `drawn`, of which the main view draws `main`, or
    /// all of it where the mirror's cells are no optional demand.
    fn view(&mut self, path: VisibilityPath, drawn: &[u32], main: Option<&[u32]>) {
        self.view_targeting(drawn, path, drawn, main);
    }

    /// [`Self::view`] targeting only `targeted` of what it draws, as while the
    /// mirror's walk falls back.
    fn view_targeting(
        &mut self,
        targeted: &[u32],
        path: VisibilityPath,
        drawn: &[u32],
        main: Option<&[u32]>,
    ) {
        self.now += 0.1;
        let same = targeted == drawn;
        let targeted = VisibleCells::Culled(targeted.to_vec());
        let cells = VisibleCells::Culled(drawn.to_vec());
        let main = main.map(|main| VisibleCells::Culled(main.to_vec()));
        let stage = CellDemand::new(self.set.max_lead);
        let frame = DemandFrame {
            main_view_cells: main.as_ref(),
            ..stage.frame(&self.set, 0, path, &cells)
        };
        let visible = if same { &cells } else { &targeted };
        self.c
            .update_targets(visible, Some(frame), self.now)
            .unwrap();
    }

    /// Reads all it asks for.
    fn read(&mut self) -> Vec<u32> {
        let requests = self.c.take_requests().unwrap();
        let ids: Vec<u32> = requests.iter().map(|r| r.cluster_id).collect();
        for &id in &ids {
            let ready = prepared(&self.c, id);
            assert_eq!(
                self.c.admit_prepared(ready).unwrap(),
                ShDrainAdmission::Ready
            );
        }
        ids
    }

    /// One drain that evicts every departure, refuses `refused` and lands the
    /// rest. Returns the departures.
    fn drain(&mut self, refused: &[u32]) -> Vec<u32> {
        let batch = self.c.take_async_drain_batch().unwrap();
        let ready = batch.ready.iter().map(|p| p.chunk.cluster_id);
        let (pool_refused, placed): (Vec<u32>, Vec<u32>) =
            ready.partition(|id| refused.contains(id));
        let evicted = batch.evictions.clone();
        self.c
            .apply_drain_outcome(ShDrainOutcome {
                placed: placed.clone(),
                installed: placed,
                pool_refused,
                evicted: evicted.clone(),
                ..ShDrainOutcome::default()
            })
            .unwrap();
        self.c.promote_composed_clusters();
        evicted
    }

    /// Resident: what cell 0 sees and reaches, and clusters 5 and 6.
    fn settled() -> Self {
        let mut level = Self::new();
        level.settle();
        for id in [0, 1, 2, 3, 5, 6] {
            assert_eq!(level.c.state(id), Some(ClusterResidencyState::Sampleable));
        }
        level
    }

    fn settle(&mut self) {
        self.view(PORTAL, &[0, 5, 6], None);
        while !self.read().is_empty() {
            self.drain(&[]);
        }
    }

    fn class(&self, id: u32) -> Option<TargetClass> {
        self.c.states[id as usize].class
    }
}

#[test]
fn an_optional_mirror_cluster_outranks_every_class_that_serves_no_pixel() {
    for behind in [
        TargetClass::SeamWarm,
        TargetClass::Band,
        TargetClass::Hysteresis,
    ] {
        assert!(TargetClass::Mirror < behind, "{behind:?}");
    }
    assert!(TargetClass::Lead < TargetClass::Mirror);
}

#[test]
fn only_the_mirrors_own_clusters_are_optional_and_they_go_ahead_of_the_band() {
    let mut level = Level::new();
    level.view(PORTAL, &[0, 1, 2, 5, 6], Some(&[0, 5]));
    assert_eq!(level.class(5), Some(TargetClass::Visible));
    assert_eq!(level.class(1), Some(TargetClass::Lead));
    assert_eq!(level.class(6), Some(TargetClass::Mirror));
    assert_eq!(level.class(2), Some(TargetClass::Mirror), "ahead of band");
    assert_eq!(level.class(3), Some(TargetClass::Band));
    assert_eq!(level.c.mandatory_targets(), [0, 1, 5]);
    // As many as there are permits, twice.
    assert_eq!(level.read(), [0, 5, 1, 2]);
    level.drain(&[]);
    assert_eq!(level.read(), [6, 3]);
}

#[test]
fn an_optional_mirror_cluster_goes_last_of_what_serves_no_pixel() {
    let mut level = Level::settled();
    // 7 is new and mandatory, so the drain names its victims.
    level.view(PORTAL, &[0, 6, 7], Some(&[0, 7]));
    assert_eq!(level.class(5), Some(TargetClass::Hysteresis));
    assert_eq!(level.read(), [7]);
    let batch = level.c.take_async_drain_batch().unwrap();
    assert_eq!(batch.victims, [3, 2, 5, 6]);
}

#[test]
fn a_refused_mirror_cluster_takes_the_place_of_one_that_serves_no_pixel() {
    let mut level = Level::settled();
    level.view(PORTAL, &[0, 5, 6, 7], Some(&[0]));
    assert_eq!(level.read(), [7]);
    assert!(level.drain(&[7]).is_empty());
    level.view(PORTAL, &[0, 5, 6, 7], Some(&[0]));
    assert!(level.c.is_targeted(7) && level.c.is_targeted(2));
    assert!(!level.c.is_targeted(3), "the farthest band cluster goes");
    assert_eq!(level.read(), [7]);
    assert_eq!(level.drain(&[]), [3]);
    assert_eq!(level.c.state(7), Some(ClusterResidencyState::Sampleable));
    for id in [0, 1, 2, 5, 6] {
        assert_eq!(level.c.state(id), Some(ClusterResidencyState::Sampleable));
    }
}

#[test]
fn a_mirror_cluster_refused_again_yields_and_empties_the_pool_of_nothing_more() {
    let mut level = Level::settled();
    let view = |level: &mut Level| level.view(PORTAL, &[0, 5, 6, 7], Some(&[0]));
    view(&mut level);
    level.read();
    level.drain(&[7]);
    view(&mut level);
    level.read();
    assert_eq!(level.drain(&[7]), [3]);
    for _ in 0..3 {
        view(&mut level);
        assert!(level.read().is_empty());
        assert!(level.drain(&[]).is_empty());
    }
    assert!(!level.c.is_targeted(7) && level.c.is_targeted(2));
}

#[test]
fn a_mirror_cluster_never_takes_another_ones_place() {
    let mut level = Level::reaching(&[(0, 0, 0), (0, 1, 4)]);
    level.settle();
    level.view(PORTAL, &[0, 5, 6, 7], Some(&[0]));
    assert_eq!(level.read(), [7]);
    level.drain(&[7]);
    level.view(PORTAL, &[0, 5, 6, 7], Some(&[0]));
    assert!(level.read().is_empty() && level.drain(&[]).is_empty());
    assert!(level.c.is_targeted(5) && level.c.is_targeted(6));
}

// Regression: a shrink evicts victims one by one until what is left fits, so
// one may go that the new size has room for. It stayed out while the view held
// still.
#[test]
fn what_yielded_to_a_pool_resized_since_is_read_again_once() {
    let mut level = Level::settled();
    let view = |level: &mut Level| level.view(PORTAL, &[0, 5, 6], Some(&[0]));
    view(&mut level);
    // The shrink takes the band, then both of the mirror's.
    let wanting = ShDrainOutcome {
        victims_wanted: true,
        ..ShDrainOutcome::default()
    };
    level.c.take_async_drain_batch().unwrap();
    level.c.apply_drain_outcome(wanting).unwrap();
    let batch = level.c.take_async_drain_batch().unwrap();
    assert_eq!(batch.victims, [3, 2, 5, 6]);
    let shrunk = ShDrainOutcome {
        evicted: batch.victims,
        ..ShDrainOutcome::default()
    };
    level.c.apply_drain_outcome(shrunk).unwrap();
    for _ in 0..3 {
        view(&mut level);
        assert!(level.read().is_empty(), "the pool it yielded to stands");
        level.drain(&[]);
    }

    level.c.take_async_drain_batch().unwrap();
    let resized = ShDrainOutcome {
        pool_resized: true,
        ..ShDrainOutcome::default()
    };
    level.c.apply_drain_outcome(resized).unwrap();
    view(&mut level);
    assert_eq!(level.read(), [5, 6, 2, 3]);
    // No room for 6, nor in the band's place: it yields to this size too.
    level.drain(&[2, 3, 6]);
    for _ in 0..3 {
        view(&mut level);
        assert!(level.read().is_empty());
        level.drain(&[]);
    }
    assert!(level.c.is_targeted(5) && !level.c.is_targeted(6));
    assert_eq!(level.c.state(5), Some(ClusterResidencyState::Sampleable));
}

#[test]
fn an_optional_mirrors_misses_are_counted_apart() {
    let mut level = Level::settled();
    let before = level.c.counters();
    let gauge = |level: &Level| level.c.counters().last_frame_drawn_not_resident;
    level.view(PORTAL, &[0, 4, 7], Some(&[0, 4]));
    level.view(PORTAL, &[0, 4, 7], Some(&[0, 4]));
    let counters = level.c.counters();
    assert_eq!(counters.misses - before.misses, 1, "the main view's, 4");
    assert_eq!(counters.mirror_misses - before.mirror_misses, 1, "7");
    assert_eq!(gauge(&level), 1);
    // The switch goes off: the cluster is missed as any drawn one is.
    level.view(PORTAL, &[0, 4, 7], None);
    let counters = level.c.counters();
    assert_eq!(counters.misses - before.misses, 2);
    assert_eq!(counters.mirror_misses - before.mirror_misses, 1);
    assert_eq!(gauge(&level), 2);
}

#[test]
fn turning_the_mirror_optional_and_back_keeps_every_cluster_and_reads_none_twice() {
    let mut level = Level::settled();
    level.view(PORTAL, &[0, 5, 6, 7], None);
    // 7 is being read as the mirror turns.
    let request = level.c.take_requests().unwrap();
    assert_eq!(request.len(), 1);
    for main in [Some(&[0][..]), None, Some(&[0]), None] {
        level.view(PORTAL, &[0, 5, 6, 7], main);
        let wanted = match main {
            Some(_) => TargetClass::Mirror,
            None => TargetClass::Visible,
        };
        for id in [5, 6, 7] {
            assert_eq!(level.class(id), Some(wanted));
        }
        assert!(level.c.take_requests().unwrap().is_empty());
        assert!(level.drain(&[]).is_empty());
    }
    let ready = prepared(&level.c, 7);
    assert_eq!(
        level.c.admit_prepared(ready).unwrap(),
        ShDrainAdmission::Ready
    );
    level.drain(&[]);
    for id in [0, 1, 2, 3, 5, 6, 7] {
        assert_eq!(level.c.state(id), Some(ClusterResidencyState::Sampleable));
    }
}

#[test]
fn a_held_frame_reads_nothing_for_the_mirror_and_keeps_no_room_for_it() {
    let mut level = Level::settled();
    level.view(VisibilityPath::SolidCellFallback, &[5, 6, 7], Some(&[5]));
    assert!(level.c.is_held());
    assert_eq!(level.class(5), Some(TargetClass::Held));
    assert_eq!(level.class(6), Some(TargetClass::Mirror));
    assert_eq!(level.class(7), None);
    assert!(level.read().is_empty());
}

#[test]
fn a_mirror_drawn_outside_the_targets_holds_its_room_only_as_a_demand() {
    let cases = [(None, true, (1, 0)), (Some(&[0, 5][..]), false, (0, 1))];
    for (main, kept, misses) in cases {
        let mut level = Level::settled();
        // The near cluster is wanted again, so a drain names its victims.
        level.c.force_state(1, ClusterResidencyState::Absent);
        let before = level.c.counters();
        level.view_targeting(&[0, 5], PORTAL, &[0, 5, 6, 7], main);
        let counters = level.c.counters();
        let missed = (
            counters.misses - before.misses,
            counters.mirror_misses - before.mirror_misses,
        );
        assert_eq!(missed, misses, "7, drawn and absent");
        assert_eq!(level.read(), [1]);
        let batch = level.c.take_async_drain_batch().unwrap();
        assert_eq!(!batch.victims.contains(&6), kept, "{:?}", batch.victims);
    }
}

#[test]
fn an_optional_mirror_cluster_starts_no_ceiling_until_it_is_demanded() {
    let mut level = Level::settled();
    let drawn = [0, 7];
    level.view(PORTAL, &drawn, Some(&[0]));
    assert_eq!(level.read(), [7]);
    // The renderer hands it back to wait, drain after drain.
    let wait = |level: &mut Level| {
        let batch = level.c.take_async_drain_batch().unwrap();
        assert_eq!(batch.ready.len(), 1);
        level
            .c
            .apply_drain_outcome(ShDrainOutcome {
                waiting: batch.ready,
                evicted: batch.evictions,
                ..ShDrainOutcome::default()
            })
            .unwrap();
        level.c.stream_facts.longest_wait_drains
    };
    for _ in 0..SH_WAIT_CEILING_DRAINS + 4 {
        level.view(PORTAL, &drawn, Some(&[0]));
        assert_eq!(wait(&mut level), 1);
    }
    level.view(PORTAL, &drawn, None);
    assert_eq!(wait(&mut level), 2);
    level.view(PORTAL, &drawn, None);
    assert_eq!(wait(&mut level), 3);
}
