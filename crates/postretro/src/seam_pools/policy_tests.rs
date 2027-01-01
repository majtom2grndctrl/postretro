use std::collections::BTreeMap;
use std::sync::Arc;

use postretro_foundation::Seat;
use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_format::pool_window_cost::PoolWindow;
use postretro_level_format::sh_pool_size::ShPoolBound;
use postretro_render_cpu::seam_window::{SeamWindow, SeamWindowCells};

use super::*;

// Two seams' regions a hall apart. Cells 1 and 2 are the first's region and 3
// its hop ring, which is also in the second's window; 4 and 5 are the second's
// region. 8 is in neither window.
const REGION: u32 = 1;
const REGION_EDGE: u32 = 2;
const HOP_RING: u32 = 3;
const OTHER_REGION: u32 = 4;
const OUTSIDE: u32 = 8;

fn window(region: &[u32], window: &[u32], layers: u32) -> Arc<SeamWindow> {
    Arc::new(SeamWindow {
        cells: SeamWindowCells {
            seam: region.to_vec(),
            region: region.to_vec(),
            window: window.to_vec(),
        },
        pools: PoolWindow {
            sh: ShPoolBound::default(),
            lightmap: PerPool::both(layers),
        },
    })
}

fn first_seam() -> Arc<SeamWindow> {
    window(&[1, 2], &[1, 2, 3], 2)
}

fn second_seam() -> Arc<SeamWindow> {
    window(&[4, 5], &[3, 4, 5], 3)
}

/// Whose eye, and its cell; `None` in one no player can stand in.
type Eye = (Viewer, Option<u32>);

fn local(cell: impl Into<Option<u32>>) -> Eye {
    (Viewer::Local, cell.into())
}

fn remote(seat: u8, cell: impl Into<Option<u32>>) -> Eye {
    (Viewer::Remote(Seat(seat.into())), cell.into())
}

fn need(layers: u32) -> NeedReached {
    NeedReached {
        lightmap: PerPool::both(layers),
        sh: None,
    }
}

/// A running level's policy with scripted facts, all quiet but for what a step
/// is told.
#[derive(Default)]
struct Script {
    policy: ResizePolicy,
    eyes: EyeCells,
    held: Option<(Arc<SeamWindow>, EntryWindow)>,
    superseded: bool,
    wait_open: bool,
    swap_queued: bool,
}

impl Script {
    fn entered(window: &Arc<SeamWindow>) -> Self {
        Self {
            policy: ResizePolicy::of_level(Some(Arc::clone(window))),
            ..Self::default()
        }
    }

    fn hold(&mut self, exit: &Arc<SeamWindow>, entry: EntryWindow) {
        self.held = Some((Arc::clone(exit), entry));
    }

    fn step(&mut self, eyes: &[Eye]) -> Decision {
        self.step_grown(eyes, NeedReached::default())
    }

    /// The App lets the level go as told.
    fn step_grown(&mut self, eyes: &[Eye], grown: NeedReached) -> Decision {
        self.eyes.follow(eyes.iter().copied());
        let decision = self.policy.step(&Facts {
            eyes: &self.eyes,
            held: self.held.as_ref().map(|(exit, entry)| HeldLevel {
                exit,
                entry: *entry,
            }),
            superseded: self.superseded,
            grown,
            wait_open: self.wait_open,
            swap_queued: self.swap_queued,
        });
        if decision.release.is_some() {
            self.held = None;
        }
        decision
    }
}

fn at(window: &Arc<SeamWindow>) -> Want {
    raised(window, NeedReached::default())
}

fn raised(window: &Arc<SeamWindow>, least: NeedReached) -> Want {
    Want::Window(WindowSize {
        window: Arc::clone(window),
        least,
    })
}

#[test]
fn a_held_level_with_a_window_shrinks_the_running_one_while_the_local_eye_is_in_the_region() {
    let seam = first_seam();
    let mut script = Script::default();
    assert_eq!(script.step(&[local(REGION)]).want, Want::WholeMap);
    script.hold(&seam, EntryWindow::Known);
    for cell in [REGION, REGION_EDGE] {
        let decision = script.step(&[local(cell)]);
        assert_eq!(decision.want, at(&seam), "{cell}");
        assert_eq!(decision.release, None);
    }
    // The hop ring keeps the held level and wants the whole map's size back.
    let ring = script.step(&[local(HOP_RING)]);
    assert_eq!((ring.want, ring.release), (Want::WholeMap, None));
    assert_eq!(script.step(&[local(REGION)]).want, at(&seam));
}

#[test]
fn a_held_level_only_a_remote_player_wants_leaves_the_running_one_whole_until_the_local_eye_enters()
{
    let seam = first_seam();
    let mut script = Script::default();
    script.hold(&seam, EntryWindow::Known);
    let decision = script.step(&[local(OUTSIDE), remote(1, REGION)]);
    assert_eq!((decision.want, decision.release), (Want::WholeMap, None));
    let decision = script.step(&[local(REGION), remote(1, REGION)]);
    assert_eq!((decision.want, decision.release), (at(&seam), None));
}

#[test]
fn the_held_level_goes_once_no_players_eye_is_in_the_window() {
    let seam = first_seam();
    let mut script = Script::default();
    script.hold(&seam, EntryWindow::Known);
    let kept = [
        [local(HOP_RING), remote(1, OUTSIDE)],
        [local(OUTSIDE), remote(1, HOP_RING)],
    ];
    for eyes in kept {
        assert_eq!(script.step(&eyes).release, None, "{eyes:?}");
    }
    let empty = script.step(&[local(OUTSIDE), remote(1, OUTSIDE)]);
    assert_eq!(empty.release, Some(Release::WindowEmpty));
    assert_eq!(empty.want, Want::WholeMap);
}

#[test]
fn a_player_who_left_the_session_keeps_no_level() {
    let mut script = Script::default();
    script.hold(&first_seam(), EntryWindow::Known);
    let kept = script.step(&[local(OUTSIDE), remote(1, REGION)]);
    assert_eq!(kept.release, None);
    let gone = script.step(&[local(OUTSIDE)]);
    assert_eq!(gone.release, Some(Release::WindowEmpty));
}

#[test]
fn a_level_whose_window_is_unread_goes_too_once_the_window_is_empty() {
    let mut script = Script::default();
    script.hold(&first_seam(), EntryWindow::Unread);
    assert_eq!(script.step(&[local(REGION)]).release, None);
    let gone = script.step(&[local(OUTSIDE)]);
    assert_eq!(gone.release, Some(Release::WindowEmpty));
}

#[test]
fn an_open_wait_or_a_queued_swap_keeps_the_held_level_with_the_window_empty() {
    for (wait_open, swap_queued) in [(true, false), (false, true)] {
        let mut script = Script::default();
        script.hold(&first_seam(), EntryWindow::Known);
        script.step(&[local(REGION)]);
        (script.wait_open, script.swap_queued) = (wait_open, swap_queued);
        let kept = script.step(&[local(OUTSIDE)]);
        assert_eq!(kept.release, None, "{wait_open} {swap_queued}");
        // The size follows the eye all the same.
        assert_eq!(kept.want, Want::WholeMap);
        (script.wait_open, script.swap_queued) = (false, false);
        let released = script.step(&[local(OUTSIDE)]);
        assert_eq!(released.release, Some(Release::WindowEmpty));
    }
}

#[test]
fn an_eye_in_a_wall_counts_as_in_the_cell_it_was_last_in() {
    let seam = first_seam();
    let mut script = Script::default();
    script.hold(&seam, EntryWindow::Known);
    script.step(&[local(REGION)]);
    let clipped = script.step(&[local(None)]);
    assert_eq!((clipped.want, clipped.release), (at(&seam), None));
    script.step(&[local(OUTSIDE), remote(1, HOP_RING)]);
    let clipped = script.step(&[local(OUTSIDE), remote(1, None)]);
    assert_eq!(clipped.release, None);
    // Nor does a wall bring back an eye that left.
    let gone = script.step(&[local(None), remote(1, OUTSIDE)]);
    assert_eq!(gone.release, Some(Release::WindowEmpty));
}

#[test]
fn a_level_without_a_window_at_the_seam_is_let_go_and_shrinks_nothing() {
    let mut script = Script::default();
    script.hold(&first_seam(), EntryWindow::Unread);
    assert_eq!(script.step(&[local(REGION)]).want, Want::AsTheyStand);
    script.wait_open = true;
    script.hold(&first_seam(), EntryWindow::Missing);
    let decision = script.step(&[local(REGION)]);
    assert_eq!(decision.release, Some(Release::NoEntryWindow));
    assert_eq!(decision.want, Want::WholeMap);
    assert_eq!(script.step(&[local(REGION)]).want, Want::WholeMap);
}

#[test]
fn a_level_held_at_a_second_seam_from_the_firsts_hop_ring_starts_no_regrow() {
    let (first, second) = (first_seam(), second_seam());
    let mut script = Script::default();
    script.hold(&first, EntryWindow::Known);
    script.step(&[local(REGION)]);
    // The frame it is picked on still holds the first's.
    script.superseded = true;
    let picked = script.step(&[local(HOP_RING)]);
    assert_eq!((picked.want, picked.release), (Want::AsTheyStand, None));
    script.superseded = false;
    script.hold(&second, EntryWindow::Unread);
    let unread = script.step(&[local(OTHER_REGION)]);
    assert_eq!((unread.want, unread.release), (Want::AsTheyStand, None));
    script.hold(&second, EntryWindow::Known);
    assert_eq!(script.step(&[local(OTHER_REGION)]).want, at(&second));
}

#[test]
fn a_superseding_load_that_failed_leaves_the_whole_maps_size_wanted_wherever_the_eye_is() {
    let (first, second) = (first_seam(), second_seam());
    for cell in [REGION, HOP_RING, OTHER_REGION, OUTSIDE] {
        let mut script = Script::default();
        script.hold(&first, EntryWindow::Known);
        script.step(&[local(REGION)]);
        script.hold(&second, EntryWindow::Unread);
        script.step(&[local(OTHER_REGION)]);
        script.held = None;
        assert_eq!(script.step(&[local(cell)]).want, Want::WholeMap, "{cell}");
    }
}

#[test]
fn a_need_raises_the_windows_size_until_the_window_is_empty() {
    let seam = first_seam();
    let mut script = Script::default();
    script.hold(&seam, EntryWindow::Known);
    script.step(&[local(REGION)]);
    // The need releases the level beside, and lands once its pools have left.
    script.held = None;
    script.step(&[local(REGION)]);
    let grown = script.step_grown(&[local(REGION)], need(5));
    assert_eq!(grown.want, Want::WholeMap);
    // The next one held undoes none of it, nor does a smaller need lower it.
    script.hold(&seam, EntryWindow::Known);
    let again = script.step(&[local(REGION)]);
    assert_eq!(again.want, raised(&seam, need(5)));
    let less = script.step_grown(&[local(REGION)], need(4));
    assert_eq!(less.want, raised(&seam, need(5)));
    // The window rule ends it.
    let gone = script.step(&[local(OUTSIDE)]);
    assert_eq!(gone.release, Some(Release::WindowEmpty));
    script.hold(&seam, EntryWindow::Known);
    assert_eq!(script.step(&[local(REGION)]).want, at(&seam));
}

#[test]
fn a_need_past_the_window_edge_keeps_its_size_while_a_client_keeps_the_region() {
    let seam = first_seam();
    let client = remote(1, REGION);
    let mut script = Script::default();
    script.hold(&seam, EntryWindow::Known);
    script.step(&[local(REGION), client]);
    script.step(&[local(OUTSIDE), client]);
    script.held = None;
    script.step_grown(&[local(OUTSIDE), client], need(6));
    script.hold(&seam, EntryWindow::Known);
    let back = script.step(&[local(REGION), client]);
    assert_eq!(back.want, raised(&seam, need(6)));
}

#[test]
fn a_need_ends_with_the_window_empty_and_no_level_held() {
    let seam = first_seam();
    let mut script = Script::default();
    script.hold(&seam, EntryWindow::Known);
    script.step(&[local(REGION)]);
    script.held = None;
    script.step_grown(&[local(REGION)], need(5));
    script.step(&[local(OUTSIDE)]);
    script.hold(&seam, EntryWindow::Known);
    assert_eq!(script.step(&[local(REGION)]).want, at(&seam));
}

#[test]
fn a_need_is_kept_per_family_and_per_pool() {
    let sh = |slots, entries, tiles| ShPoolBound {
        dense_slots: slots,
        sparse: BTreeMap::from([(24, (entries, tiles))]),
    };
    let mut least = NeedReached::default();
    let mut lightmap = PerPool::both(0);
    lightmap[PoolKind::Lightmap] = 7;
    least.raise(&NeedReached { lightmap, sh: None });
    least.raise(&NeedReached {
        lightmap: PerPool::both(3),
        sh: Some(sh(10, 4, 9)),
    });
    least.raise(&NeedReached {
        lightmap: PerPool::both(0),
        sh: Some(sh(8, 6, 2)),
    });
    assert_eq!(least.lightmap[PoolKind::Lightmap], 7);
    assert_eq!(least.lightmap[PoolKind::Mask], 3);
    assert_eq!(least.sh, Some(sh(10, 6, 9)));
}

#[test]
fn a_level_entered_at_its_window_regrows_once_the_local_eye_leaves_the_region() {
    let seam = first_seam();
    let mut script = Script::entered(&seam);
    // A client past the seam regrows nothing.
    let eyes = [local(REGION), remote(1, OUTSIDE)];
    assert_eq!(script.step(&eyes).want, Want::AsTheyStand);
    assert_eq!(script.step(&[local(HOP_RING)]).want, Want::WholeMap);
    // Coming back is no reason to shrink with nothing held.
    assert_eq!(script.step(&[local(REGION)]).want, Want::WholeMap);
}

#[test]
fn a_level_entered_outside_its_region_regrows_at_once() {
    let mut script = Script::entered(&first_seam());
    assert_eq!(script.step(&[local(OUTSIDE)]).want, Want::WholeMap);
}

#[test]
fn the_way_back_held_from_the_first_frame_keeps_the_entered_window() {
    let seam = first_seam();
    let mut script = Script::entered(&seam);
    script.hold(&seam, EntryWindow::Unread);
    assert_eq!(script.step(&[local(REGION)]).want, Want::AsTheyStand);
    script.hold(&seam, EntryWindow::Known);
    assert_eq!(script.step(&[local(REGION)]).want, at(&seam));
    // Let go of with the eye still in the region, it changes no size.
    script.held = None;
    assert_eq!(script.step(&[local(REGION)]).want, Want::AsTheyStand);
}

#[test]
fn a_level_shrunk_for_another_seam_no_longer_stands_at_the_window_it_was_entered_at() {
    let entered = first_seam();
    let next = window(&[REGION_EDGE, HOP_RING], &[1, 2, 3, 4], 3);
    let mut script = Script::entered(&entered);
    script.hold(&next, EntryWindow::Known);
    assert_eq!(script.step(&[local(REGION_EDGE)]).want, at(&next));
    // Let go of with the eye still in the first region.
    script.held = None;
    assert_eq!(script.step(&[local(REGION_EDGE)]).want, Want::WholeMap);
}
