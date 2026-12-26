use std::sync::Arc;

use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::pool_window_cost::PoolWindow;
use postretro_render_cpu::seam_window::{SeamWindow, SeamWindowCells};

use super::*;

const REGION: u32 = 1;
const OUTSIDE: u32 = 8;

fn window(layers: u32) -> Arc<SeamWindow> {
    Arc::new(SeamWindow {
        cells: SeamWindowCells {
            region: vec![REGION],
            window: vec![REGION, 2],
        },
        pools: PoolWindow {
            sh: Default::default(),
            lightmap: PerPool::both(layers),
        },
    })
}

fn size(window: &Arc<SeamWindow>) -> WindowSize {
    WindowSize {
        window: Arc::clone(window),
        least: NeedReached::default(),
    }
}

/// The renderer's side, scripted: what is open, and what each family answers.
#[derive(Default)]
struct Pools {
    open: Option<(Family, Ask)>,
    begun: bool,
    absent: Vec<Family>,
    end: Option<AskEnd>,
    /// What a withdrawal of an ask not begun comes to.
    part_changed: bool,
    demand_fell: bool,
    log: Vec<String>,
}

impl PoolAsks for Pools {
    fn ask(&mut self, family: Family, ask: &Ask) -> bool {
        if self.absent.contains(&family) {
            return false;
        }
        assert!(self.open.is_none(), "two families at once");
        self.open = Some((family, ask.clone()));
        let what = match ask {
            Ask::Shrink(size) => format!("shrink {}", size.window.pools.lightmap[LIGHT]),
            Ask::RegrowToWindow(window) => format!("regrow {}", window.pools.lightmap[LIGHT]),
            Ask::RegrowToWhole => "regrow whole".to_owned(),
        };
        self.log.push(format!("{family:?} {what}"));
        true
    }

    fn withdraw(&mut self, family: Family) -> Withdrawal {
        let (open, _) = self.open.as_ref().expect("nothing asked");
        assert_eq!(*open, family);
        if self.begun {
            return Withdrawal::Begun;
        }
        self.open = None;
        self.log.push(format!("{family:?} withdrawn"));
        match self.part_changed {
            true => Withdrawal::Partly,
            false => Withdrawal::Untouched,
        }
    }

    fn take_end(&mut self, family: Family) -> Option<AskEnd> {
        let end = self.end.take()?;
        let (open, _) = self.open.take().expect("nothing asked");
        assert_eq!(open, family);
        self.begun = false;
        Some(end)
    }

    fn worth_retrying(&self, _: Family, moved: bool) -> bool {
        self.demand_fell || moved
    }
}

const LIGHT: postretro_level_format::lightmap_pool::PoolKind =
    postretro_level_format::lightmap_pool::PoolKind::Lightmap;

struct Level {
    turns: Turns,
    pools: Pools,
}

impl Level {
    fn new(entered: Option<&Arc<SeamWindow>>) -> Self {
        Self {
            turns: Turns::of_level(entered),
            pools: Pools::default(),
        }
    }

    fn step(&mut self, want: &Want) {
        self.turns.step(want, true, false, &mut self.pools);
    }

    fn end(&mut self, end: AskEnd, want: &Want) {
        self.pools.end = Some(end);
        self.step(want);
    }

    /// Every ask done as it is made, until none is.
    fn settle(&mut self, want: &Want) {
        self.step(want);
        for _ in 0..8 {
            if self.pools.open.is_none() {
                return;
            }
            self.end(AskEnd::Done, want);
        }
        panic!("asks without end: {:?}", self.pools.log);
    }

    fn log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pools.log)
    }
}

#[test]
fn the_next_family_is_asked_only_once_the_last_ended() {
    let small = window(2);
    let want = Want::Window(size(&small));
    let mut level = Level::new(None);
    for _ in 0..3 {
        level.step(&want);
    }
    assert_eq!(level.log(), ["Lightmap shrink 2"]);
    level.end(AskEnd::Done, &want);
    assert_eq!(level.log(), ["Sh shrink 2"]);
    assert!(level.turns.below_whole_map(Family::Lightmap));
    assert!(!level.turns.below_whole_map(Family::Sh));
    level.settle(&want);
    assert!(level.log().is_empty());
    level.settle(&Want::WholeMap);
    let regrows = level.log();
    assert_eq!(regrows.len(), 2, "{regrows:?}");
    assert!(regrows.iter().all(|ask| ask.ends_with("regrow whole")));
    assert!(!level.turns.at_window_size());
}

#[test]
fn nothing_is_asked_while_a_level_that_left_still_holds_bytes() {
    let mut level = Level::new(Some(&window(2)));
    level
        .turns
        .step(&Want::WholeMap, false, false, &mut level.pools);
    assert!(level.log().is_empty());
    level.step(&Want::WholeMap);
    assert_eq!(level.log(), ["Lightmap regrow whole"]);
}

#[test]
fn an_ask_not_begun_is_taken_back_as_the_want_turns_and_the_other_family_never_starts() {
    let mut level = Level::new(None);
    level.step(&Want::Window(size(&window(2))));
    level.step(&Want::WholeMap);
    assert_eq!(level.log(), ["Lightmap shrink 2", "Lightmap withdrawn"]);
    level.step(&Want::WholeMap);
    assert!(level.log().is_empty());
    assert!(!level.turns.at_window_size());
}

#[test]
fn an_ask_begun_finishes_and_goes_back_before_the_other_family_moves() {
    let mut level = Level::new(None);
    level.step(&Want::Window(size(&window(2))));
    level.pools.begun = true;
    level.step(&Want::WholeMap);
    level.step(&Want::WholeMap);
    assert_eq!(level.log(), ["Lightmap shrink 2"]);
    level.end(AskEnd::Done, &Want::WholeMap);
    assert_eq!(level.log(), ["Lightmap regrow whole"]);
}

#[test]
fn a_regrow_begun_finishes_and_only_what_regrew_shrinks_back() {
    let small = window(2);
    let want = Want::Window(size(&small));
    let mut level = Level::new(None);
    level.settle(&want);
    level.log();
    level.step(&Want::WholeMap);
    let first = level.log();
    assert_eq!(first.len(), 1);
    level.pools.begun = true;
    level.step(&want);
    level.end(AskEnd::Done, &want);
    level.settle(&want);
    let back = level.log();
    assert_eq!(back.len(), 1, "{back:?}");
    let family = first[0].split(' ').next().unwrap();
    assert!(back[0].starts_with(family) && back[0].ends_with("shrink 2"));
}

#[test]
fn an_ask_taken_back_part_way_is_still_put_right() {
    let mut level = Level::new(None);
    level.step(&Want::Window(size(&window(2))));
    level.pools.part_changed = true;
    level.step(&Want::WholeMap);
    level.pools.part_changed = false;
    assert_eq!(
        level.log(),
        [
            "Lightmap shrink 2",
            "Lightmap withdrawn",
            "Lightmap regrow whole"
        ]
    );
}

#[test]
fn one_windows_size_becomes_anothers_without_the_whole_maps_between() {
    let (small, other) = (window(2), window(5));
    let mut level = Level::new(None);
    level.settle(&Want::Window(size(&small)));
    level.log();
    level.settle(&Want::Window(size(&other)));
    let asks = level.log();
    assert!(!asks.iter().any(|ask| ask.contains("whole")), "{asks:?}");
    // A shrink enlarges nothing, so what is under the new size regrows to it.
    for family in ["Lightmap", "Sh"] {
        let own: Vec<_> = asks.iter().filter(|ask| ask.starts_with(family)).collect();
        assert_eq!(own.len(), 2, "{asks:?}");
        assert!(own[0].ends_with("shrink 5") && own[1].ends_with("regrow 5"));
    }
}

#[test]
fn an_equal_window_read_again_asks_nothing() {
    let mut level = Level::new(Some(&window(2)));
    level.settle(&Want::Window(size(&window(2))));
    assert!(level.log().is_empty());
}

#[test]
fn a_level_is_at_window_size_from_the_first_shrinks_ask_until_every_family_is_whole_again() {
    let want = Want::Window(size(&window(2)));
    let mut level = Level::new(None);
    level.step(&Want::WholeMap);
    assert!(!level.turns.at_window_size(), "nothing has been asked");
    level.step(&want);
    assert!(!level.turns.below_whole_map(Family::Lightmap));
    assert!(level.turns.at_window_size(), "asked, and not begun");
    level.settle(&want);
    assert!(level.turns.at_window_size());
    level.step(&Want::WholeMap);
    level.end(AskEnd::Done, &Want::WholeMap);
    let below = Family::ALL.map(|family| level.turns.below_whole_map(family));
    assert_eq!(below.iter().filter(|&&below| below).count(), 1);
    assert!(level.turns.at_window_size(), "one family is still small");
    level.end(AskEnd::Done, &Want::WholeMap);
    assert!(!level.turns.at_window_size());
}

#[test]
fn an_entered_level_is_at_window_size_until_it_regrows() {
    let mut level = Level::new(Some(&window(2)));
    assert!(level.turns.at_window_size());
    level.step(&Want::AsTheyStand);
    assert!(level.turns.at_window_size());
    level.settle(&Want::WholeMap);
    assert!(!level.turns.at_window_size());
}

#[test]
fn an_ask_that_came_up_short_lets_the_other_family_go_and_waits_for_demand() {
    let want = Want::Window(size(&window(2)));
    let mut level = Level::new(None);
    level.step(&want);
    level.end(AskEnd::Short, &want);
    assert_eq!(level.log(), ["Lightmap shrink 2", "Sh shrink 2"]);
    level.end(AskEnd::Done, &want);
    level.step(&want);
    assert!(level.log().is_empty());
    level.pools.demand_fell = true;
    level.step(&want);
    assert_eq!(level.log(), ["Lightmap shrink 2"]);
}

#[test]
fn an_ask_that_came_up_short_gives_way_to_a_family_with_something_new_to_ask() {
    let mut level = Level::new(None);
    let want = Want::Window(size(&window(2)));
    level.pools.demand_fell = true;
    level.step(&want);
    level.end(AskEnd::Short, &want);
    level.end(AskEnd::Done, &want);
    assert_eq!(
        level.log(),
        ["Lightmap shrink 2", "Sh shrink 2", "Lightmap shrink 2"]
    );
    // The SH pools have a size to go back to, and the lightmap has not moved.
    let mut raised = size(&window(2));
    raised.window = window(3);
    level.step(&Want::Window(raised));
    assert_eq!(level.log(), ["Lightmap withdrawn", "Sh shrink 3"]);
}

#[test]
fn two_families_both_short_take_turns_that_each_end() {
    let want = Want::Window(size(&window(2)));
    let mut level = Level::new(None);
    level.pools.demand_fell = true;
    level.step(&want);
    level.end(AskEnd::Short, &want);
    level.end(AskEnd::Short, &want);
    level.log();
    for _ in 0..4 {
        level.step(&want);
    }
    assert!(
        level.log().is_empty(),
        "one of two short asks was taken back"
    );
    level.end(AskEnd::Short, &want);
    assert_eq!(level.log(), ["Sh shrink 2"]);
}

#[test]
fn a_family_the_level_does_not_stream_is_never_waited_for() {
    let want = Want::Window(size(&window(2)));
    let mut level = Level::new(None);
    level.pools.absent = vec![Family::Lightmap];
    level.step(&want);
    assert_eq!(level.log(), ["Sh shrink 2"]);
    level.settle(&want);
    // Nor asked again, whatever the demand does.
    level.pools.absent.clear();
    level.pools.demand_fell = true;
    level.step(&want);
    assert!(level.log().is_empty());
    assert!(!level.turns.below_whole_map(Family::Lightmap));
    assert!(level.turns.below_whole_map(Family::Sh));
    level.settle(&Want::WholeMap);
    assert_eq!(level.log(), ["Sh regrow whole"]);
    assert!(!level.turns.at_window_size());
}

#[test]
fn a_need_that_raises_one_family_leaves_the_others_ask_alone() {
    let small = window(2);
    let mut level = Level::new(None);
    level.step(&Want::Window(size(&small)));
    let mut grown = size(&small);
    grown.least.sh = Some(Default::default());
    level.step(&Want::Window(grown.clone()));
    assert_eq!(level.log(), ["Lightmap shrink 2"]);
    grown.least.lightmap = PerPool::both(4);
    level.step(&Want::Window(grown));
    assert_eq!(
        level.log(),
        ["Lightmap withdrawn", "Lightmap shrink 2"],
        "its own need asks it again"
    );
}

#[test]
fn a_growth_is_expected_only_below_the_whole_maps_size_and_outside_the_window() {
    let mut level = Level::new(None);
    assert!(!level.turns.expects_growth(Family::Lightmap, Some(OUTSIDE)));
    level.settle(&Want::Window(size(&window(2))));
    for family in Family::ALL {
        assert!(level.turns.expects_growth(family, Some(OUTSIDE)));
        // The hop ring is in the window: its demand was sized for.
        for inside in [Some(REGION), Some(2), None] {
            assert!(!level.turns.expects_growth(family, inside), "{inside:?}");
        }
    }
}

#[test]
fn only_a_growth_below_the_whole_maps_size_counts_as_a_needed_one() {
    let grown = NeedReached {
        lightmap: PerPool::both(9),
        sh: Some(Default::default()),
    };
    let mut level = Level::new(None);
    let counted = level.turns.below_whole_map_only(grown.clone());
    assert_eq!(counted, NeedReached::default());

    let want = Want::Window(size(&window(2)));
    level.step(&want);
    level.end(AskEnd::Done, &want);
    let counted = level.turns.below_whole_map_only(grown.clone());
    let lightmap_only = NeedReached {
        sh: None,
        ..grown.clone()
    };
    assert_eq!(counted, lightmap_only, "the SH pools have yet to shrink");
    level.end(AskEnd::Done, &want);
    assert_eq!(level.turns.below_whole_map_only(grown.clone()), grown);
}
