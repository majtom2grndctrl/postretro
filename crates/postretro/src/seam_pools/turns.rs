//! One family of the running level's pools at a time, from where each stands
//! to the size wanted. Nothing else orders them once no other level is left,
//! and each change holds an old generation beside a new one.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use std::sync::Arc;

use postretro_render_cpu::seam_window::SeamWindow;

use super::policy::{NeedReached, Want, WindowSize};

/// Pools that change size together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    /// The lightmap's and the masks'.
    Lightmap,
    Sh,
}

impl Family {
    pub(crate) const ALL: [Self; 2] = [Self::Lightmap, Self::Sh];
}

/// One planned change of one family's size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    Shrink(WindowSize),
    /// Up to a window's size from another's: a shrink enlarges nothing.
    RegrowToWindow(Arc<SeamWindow>),
    RegrowToWhole,
}

/// How an ask ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AskEnd {
    /// The family stands at the size asked. Its old generation may still be
    /// held: whoever steps the turns says when they may ask.
    Done,
    /// Part of it does: the rest was taken back.
    Partly,
    /// Some of it could not change.
    Short,
}

/// What taking an ask back came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Withdrawal {
    /// It has begun, and is heard of when it ends.
    Begun,
    /// It is gone, and changed nothing.
    Untouched,
    /// It is gone, with one of the family's pools changed.
    Partly,
}

/// The renderer, as the turns ask it.
pub(crate) trait PoolAsks {
    /// False for a family the level does not stream.
    fn ask(&mut self, family: Family, ask: &Ask) -> bool;
    fn withdraw(&mut self, family: Family) -> Withdrawal;
    fn take_end(&mut self, family: Family) -> Option<AskEnd>;
    /// Whether an ask that came up short may end otherwise by now. `moved`
    /// says the local eye's cell changed since the last frame.
    fn worth_retrying(&self, family: Family, moved: bool) -> bool;
}

/// Where a family stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    WholeMap,
    Below(Arc<SeamWindow>, Reach),
}

/// How a family that stands below the whole map's size stands to a window's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// At it, or past it by what a need took.
    Exact,
    /// At it or under: another window's size came first.
    AtMost,
    /// Part of it went elsewhere.
    Unknown,
}

#[derive(Debug)]
struct Standing {
    place: Place,
    /// The level does not stream it, or gave up streaming it.
    absent: bool,
    /// Its last ask came up short: the other family goes first.
    short: bool,
    /// Nothing has changed since it did, so asking again would end the same.
    waits: bool,
}

/// Where every family stands, and whose turn it is.
#[derive(Debug)]
pub(crate) struct Turns {
    lightmap: Standing,
    sh: Standing,
    turn: Option<Turn>,
    /// The family asked last, which goes last among equals.
    last: Option<Family>,
}

#[derive(Debug)]
struct Turn {
    family: Family,
    ask: Ask,
}

impl Turns {
    /// For a level whose pools were first sized for `entered`, or else for its
    /// whole map.
    pub(crate) fn of_level(entered: Option<&Arc<SeamWindow>>) -> Self {
        let standing = || Standing {
            place: entered.map_or(Place::WholeMap, |window| {
                Place::Below(Arc::clone(window), Reach::Exact)
            }),
            absent: false,
            short: false,
            waits: false,
        };
        Self {
            lightmap: standing(),
            sh: standing(),
            turn: None,
            last: None,
        }
    }

    /// Whether `family` stands below the whole map's size on purpose.
    pub(crate) fn below_whole_map(&self, family: Family) -> bool {
        let standing = self.standing(family);
        !standing.absent && standing.place != Place::WholeMap
    }

    /// Of `grown`, what pools that stand below the whole map's size on purpose
    /// grew to: any other growth is past every compiled size.
    pub(crate) fn below_whole_map_only(&self, mut grown: NeedReached) -> NeedReached {
        if !self.below_whole_map(Family::Lightmap) {
            grown.lightmap = Default::default();
        }
        if !self.below_whole_map(Family::Sh) {
            grown.sh = None;
        }
        grown
    }

    /// Whether any family stands below the whole map's size, or is asked to
    /// shrink there. An ask counts before it begins: what does not fit the
    /// smaller size would keep it from beginning.
    pub(crate) fn at_window_size(&self) -> bool {
        let shrinks = matches!(&self.turn, Some(turn) if matches!(turn.ask, Ask::Shrink(_)));
        shrinks || Family::ALL.iter().any(|&f| self.below_whole_map(f))
    }

    /// Whether a growth `family`'s demand needs is expected: the local eye is
    /// outside the window the family stands at.
    pub(crate) fn expects_growth(&self, family: Family, local: Option<u32>) -> bool {
        let standing = self.standing(family);
        match (&standing.place, local) {
            (Place::Below(window, _), Some(cell)) => {
                !standing.absent && !window.cells.in_window(cell)
            }
            (Place::Below(..), None) | (Place::WholeMap, _) => false,
        }
    }

    /// One frame: hear how the last ask ended, take back one no longer wanted,
    /// and ask the next. `may_ask` is false while a level that left, or a pool
    /// replaced, still holds bytes; `moved` says the local eye's cell changed.
    pub(crate) fn step(
        &mut self,
        want: &Want,
        may_ask: bool,
        moved: bool,
        asks: &mut impl PoolAsks,
    ) {
        self.hear_end(asks);
        for family in Family::ALL {
            if self.standing(family).waits && asks.worth_retrying(family, moved) {
                self.standing_mut(family).waits = false;
            }
        }
        self.take_back(want, asks);
        if self.turn.is_none() && may_ask {
            self.ask_next(want, asks);
        }
    }

    fn hear_end(&mut self, asks: &mut impl PoolAsks) {
        let Some(turn) = &self.turn else {
            return;
        };
        let family = turn.family;
        let Some(end) = asks.take_end(family) else {
            return;
        };
        let Turn { ask, .. } = self.turn.take().expect("read above");
        self.last = Some(family);
        let standing = self.standing_mut(family);
        standing.short = end == AskEnd::Short;
        standing.waits = standing.short;
        standing.place = match (end, ask) {
            (AskEnd::Done, Ask::RegrowToWhole) => Place::WholeMap,
            (AskEnd::Done, Ask::RegrowToWindow(window)) => Place::Below(window, Reach::Exact),
            (AskEnd::Done, Ask::Shrink(size)) => {
                let reach = match standing.place {
                    Place::WholeMap => Reach::Exact,
                    Place::Below(..) => Reach::AtMost,
                };
                Place::Below(size.window, reach)
            }
            (AskEnd::Partly | AskEnd::Short, ask) => standing.place.part_way(&ask),
        };
    }

    /// An ask not begun goes once it is no longer what its family needs.
    fn take_back(&mut self, want: &Want, asks: &mut impl PoolAsks) {
        let Some(turn) = &self.turn else {
            return;
        };
        let family = turn.family;
        let wanted = self.standing(family).next(want, family).as_ref() == Some(&turn.ask);
        if wanted {
            return;
        }
        let withdrawal = asks.withdraw(family);
        if withdrawal == Withdrawal::Begun {
            return;
        }
        let Turn { ask, .. } = self.turn.take().expect("read above");
        if withdrawal == Withdrawal::Partly {
            let standing = self.standing_mut(family);
            standing.place = standing.place.part_way(&ask);
        }
    }

    fn ask_next(&mut self, want: &Want, asks: &mut impl PoolAsks) {
        while let Some((family, ask)) = Family::ALL
            .into_iter()
            .filter_map(|family| Some((family, self.may_ask(family, want)?)))
            .min_by_key(|&(family, _)| (self.standing(family).short, self.last == Some(family)))
        {
            if asks.ask(family, &ask) {
                self.turn = Some(Turn { family, ask });
                return;
            }
            self.standing_mut(family).absent = true;
        }
    }

    /// What `family` asks next, unless it waits.
    fn may_ask(&self, family: Family, want: &Want) -> Option<Ask> {
        let standing = self.standing(family);
        (!standing.waits).then(|| standing.next(want, family))?
    }

    fn standing(&self, family: Family) -> &Standing {
        match family {
            Family::Lightmap => &self.lightmap,
            Family::Sh => &self.sh,
        }
    }

    fn standing_mut(&mut self, family: Family) -> &mut Standing {
        match family {
            Family::Lightmap => &mut self.lightmap,
            Family::Sh => &mut self.sh,
        }
    }
}

impl Place {
    /// Where an ask that changed part of the family leaves it.
    fn part_way(&self, ask: &Ask) -> Self {
        let window = match (self, ask) {
            (_, Ask::Shrink(size)) => &size.window,
            (Self::Below(window, _), _) => window,
            // Nothing regrows from the whole map's size.
            (Self::WholeMap, _) => return Self::WholeMap,
        };
        Self::Below(Arc::clone(window), Reach::Unknown)
    }
}

impl Standing {
    fn next(&self, want: &Want, family: Family) -> Option<Ask> {
        if self.absent {
            return None;
        }
        match (want, &self.place) {
            (Want::AsTheyStand, _) | (Want::WholeMap, Place::WholeMap) => None,
            (Want::WholeMap, Place::Below(..)) => Some(Ask::RegrowToWhole),
            (Want::Window(size), Place::Below(window, reach)) if *window == size.window => {
                match reach {
                    Reach::Exact => None,
                    Reach::AtMost => Some(Ask::RegrowToWindow(Arc::clone(window))),
                    Reach::Unknown => Some(Ask::Shrink(size.of_family(family))),
                }
            }
            (Want::Window(size), _) => Some(Ask::Shrink(size.of_family(family))),
        }
    }
}

impl WindowSize {
    /// The size with only `family`'s own needs in it, so another family's
    /// changes no ask.
    fn of_family(&self, family: Family) -> Self {
        let least = match family {
            Family::Lightmap => NeedReached {
                lightmap: self.least.lightmap,
                sh: None,
            },
            Family::Sh => NeedReached {
                sh: self.least.sh.clone(),
                ..NeedReached::default()
            },
        };
        Self {
            window: Arc::clone(&self.window),
            least,
        }
    }
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
