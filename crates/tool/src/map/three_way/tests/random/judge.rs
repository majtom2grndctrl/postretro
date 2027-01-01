//! Two runs over one map, and what their merge may hold.
//!
//! See: context/lib/testing_guide.md

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::ControlFlow;
use std::path::PathBuf;

use super::listed::{self, Sides, Things};
use super::overlaps;
use super::steps::{Dice, Run, Step};
use super::tags::{self, BRUSHES};
use super::world::{self, ROOMS};
use crate::map::document::Document;
use crate::map::index::Index;
use crate::map::prefab::test_mod::Mod;
use crate::map::three_way::tests::bench::{Trio, brush_line, entity_line, held, renumbered};
use crate::map::three_way::{Locked, Merged, Outcome, Who};
use crate::map::verbs::edit::moves_tests::write_png;
use crate::map::view::ObjectId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CameTo {
    Merged,
    Refused,
    Doubled,
}

/// What the cases came to.
#[derive(Debug, Default)]
pub(super) struct Told {
    merged: usize,
    refused: usize,
    /// See [`Case::is_doubled`].
    doubled: usize,
    failed: BTreeMap<u64, String>,
}

impl Told {
    pub(super) fn take(&mut self, seed: u64, came_to: std::thread::Result<Result<CameTo, String>>) {
        match came_to {
            Ok(Ok(CameTo::Merged)) => self.merged += 1,
            Ok(Ok(CameTo::Refused)) => self.refused += 1,
            Ok(Ok(CameTo::Doubled)) => self.doubled += 1,
            Ok(Err(why)) => drop(self.failed.insert(seed, why)),
            Err(panic) => {
                let said = panic.downcast_ref::<String>().cloned();
                self.failed
                    .insert(seed, said.unwrap_or_else(|| "a panic".to_string()));
            }
        }
    }

    pub(super) fn and(mut self, other: Self) -> Self {
        self.failed.extend(other.failed);
        Self {
            merged: self.merged + other.merged,
            refused: self.refused + other.refused,
            doubled: self.doubled + other.doubled,
            failed: self.failed,
        }
    }

    /// No case failed, and the runs reach both ends.
    pub(super) fn expect(&self, apart: bool) {
        let (merged, refused) = (self.merged, self.refused);
        let told = self.failed.iter().take(6);
        let told: Vec<String> = told
            .map(|(seed, why)| format!("seed {seed}: {why}"))
            .collect();
        let seeds: Vec<&u64> = self.failed.keys().collect();
        assert!(
            seeds.is_empty(),
            "{}\n{merged} merged, {refused} refused, and these seeds failed: {seeds:?}",
            told.join("\n\n"),
        );
        assert!(merged > refused / 3, "{merged} merged, {refused} refused");
        assert!(
            apart || refused > merged / 20,
            "{merged} merged, {refused} refused"
        );
        let doubled = self.doubled;
        assert!(doubled <= merged / 50, "{merged} merged, {doubled} doubled");
    }
}

/// How much of a step a merge that prefers the other side keeps.
#[derive(Clone)]
enum Way {
    Whole,
    Out,
    Part(Step),
    /// A move of something whole, and the one that takes it back after what
    /// the run then did in it.
    Undone(Step),
}

pub(super) struct Case {
    apart: bool,
    hall: Mod,
    /// The one map both runs start from, and that map after what both did.
    base: String,
    start: String,
    /// What both did alike, before their runs.
    both: Vec<Step>,
    runs: [Vec<Step>; 2],
    /// What each run leaves.
    sides: [String; 2],
    /// Whose ids another tool wrote anew.
    renumbered: Option<usize>,
    /// What each step leaves of each map: orders meet on the way.
    left: RefCell<HashMap<(String, String), Option<String>>>,
}

impl Case {
    pub(super) fn new(seed: u64, apart: bool) -> Self {
        let mut dice = Dice::new(seed);
        let hall = Mod::new();
        for brush in 0..BRUSHES {
            let (width, height) = if tags::is_wide(brush) {
                (128, 32)
            } else {
                (64, 64)
            };
            let file = hall.path(&format!("textures/{}.png", tags::texture(brush)));
            write_png(&file, width, height);
        }
        let base = world::base(&hall, &mut dice);
        let all: Vec<usize> = (0..ROOMS).collect();
        let (west, east) = all.split_at(ROOMS / 2);
        let take = |side: usize, rooms: &[usize], count: usize, from: &str, dice: &mut Dice| {
            let mut text = from.to_string();
            let mut steps = Vec::new();
            for taken in 0..count {
                let run = Run { side, rooms, taken };
                let Some(step) = run.step(&text, dice) else {
                    continue;
                };
                if let Some(next) = step.run(&hall, &text, false) {
                    text = next;
                    steps.push(step);
                }
            }
            (steps, text)
        };
        // What both did alike.
        let alike = usize::from(!apart && dice.one_in(4));
        let (both, start) = take(2, &all, alike, &base, &mut dice);
        let rooms = if apart {
            [west, east]
        } else {
            [&all[..], &all[..]]
        };
        let counts = [1 + dice.below(3), 1 + dice.below(3)];
        let (ours, left) = take(0, rooms[0], counts[0], &start, &mut dice);
        let (theirs, right) = take(1, rooms[1], counts[1], &start, &mut dice);
        let renumbered = [None, None, Some(0), Some(1)][dice.below(4)];
        Self {
            apart,
            hall,
            base,
            start,
            both,
            runs: [ours, theirs],
            sides: [left, right],
            renumbered,
            left: RefCell::default(),
        }
    }

    fn taken(&self, step: &Step, text: &str) -> Option<String> {
        let key = (text.to_string(), format!("{step:?}"));
        if let Some(left) = self.left.borrow().get(&key) {
            return left.clone();
        }
        let left = step.run(&self.hall, text, true);
        self.left.borrow_mut().insert(key, left.clone());
        left
    }

    /// `Err` says what the merge got wrong.
    pub(super) fn check(self) -> Result<CameTo, String> {
        let mut came_to = CameTo::Merged;
        for tagged in [true, false] {
            let bare = |text: &str| match tagged {
                true => text.to_string(),
                false => tags::without(text),
            };
            let mut sides = [&self.sides[0], &self.sides[1]].map(|text| bare(text));
            if let Some(side) = self.renumbered {
                sides[side] = renumbered(&sides[side], |id| match id {
                    0 => 0,
                    id => 900 - id,
                });
            }
            let hall = Mod::new();
            for brush in 0..if tagged { BRUSHES } else { 0 } {
                let file = format!("textures/{}.png", tags::texture(brush));
                let (from, to) = (self.hall.path(&file), hall.path(&file));
                std::fs::create_dir_all(to.parent().expect("a folder")).expect("a folder");
                std::fs::copy(from, to).expect("copies");
            }
            let trio = Trio::texts(hall, &bare(&self.base), &sides[0], &sides[1]);
            dump(&trio, if tagged { "tagged" } else { "bare" });
            let told = tagged.then(|| Sides {
                base: Things::of(&trio.base),
                start: Things::of(&self.start),
                sides: [&trio.ours, &trio.theirs].map(|text| Things::of(text)),
            });
            let now = match trio.outcome(None) {
                Outcome::Merged(merged) if self.is_doubled(&[self.whole()], &merged) => {
                    if tagged {
                        self.expect_piles(&merged)?;
                    }
                    CameTo::Doubled
                }
                Outcome::Merged(merged) => {
                    self.expect_all(&merged)?;
                    self.expect_locks(&merged)?;
                    if tagged {
                        self.expect_piles(&merged)?;
                    }
                    CameTo::Merged
                }
                Outcome::Conflicts(conflicts, report) => {
                    if self.apart {
                        return self.fail(&format!("runs that share nothing: {conflicts:?}"));
                    }
                    if let Some(told) = &told {
                        let mut listed = listed::did(&report, Who::Theirs);
                        listed.push(&report.lacking);
                        let left = told.unlisted(Who::Theirs, &told.sides[0], &listed);
                        if !left.is_empty() {
                            return self.fail(&format!("a refusal lists nothing of {left:?}"));
                        }
                    }
                    for who in Who::BOTH {
                        let merged = match trio.outcome(Some(who)) {
                            Outcome::Merged(merged) => merged,
                            Outcome::Conflicts(left, _) => return self.fail(&format!("{left:?}")),
                        };
                        self.expect_preferred(who, &merged)?;
                        self.expect_written(who, &trio, &merged)?;
                        if let Some(told) = &told {
                            self.expect_piles(&merged)?;
                            self.expect_listed(who.other(), told, &merged)?;
                        }
                    }
                    CameTo::Refused
                }
            };
            if came_to != CameTo::Doubled {
                came_to = now;
            }
        }
        Ok(came_to)
    }

    /// Whether the merge holds all that the runs leave, and more: what both
    /// added alike and one then moved or took out, which to the merge the
    /// other alone added.
    fn is_doubled(&self, orders: &[[Vec<&Step>; 2]], merged: &Merged) -> bool {
        if self.both.is_empty() {
            return false;
        }
        // Which container holds it may hang on the same doubt.
        let things = |text: &str| -> BTreeSet<String> {
            let held = held(&tags::without(text)).into_iter();
            let things = held.filter(|line| !line.starts_with("linked: "));
            let things = things.filter(|line| !line.starts_with("group "));
            things
                .map(|line| match line.rsplit_once(" in ") {
                    Some((what, _)) => what.to_string(),
                    None => line,
                })
                .collect()
        };
        let found = things(merged.text());
        let mut judge = |text: &str| match things(text).is_subset(&found) {
            true => ControlFlow::Break(()),
            false => ControlFlow::Continue(()),
        };
        !self.leaves_in_order(&self.whole(), &held(&tags::without(merged.text())))
            && orders.iter().any(|runs| {
                self.each_order(runs, [0, 0], &self.start, &mut judge)
                    .is_break()
            })
    }

    /// All steps of both runs.
    fn whole(&self) -> [Vec<&Step>; 2] {
        [0, 1].map(|side| self.runs[side].iter().collect())
    }

    /// The command writes what was judged, over locks by force alone.
    fn expect_written(&self, who: Who, trio: &Trio, merged: &Merged) -> Result<(), String> {
        if !merged.locked.is_empty() && trio.run(who, &[]).is_ok() {
            return self.fail("written over a lock without --force-lock");
        }
        match trio.run(who, &["--force-lock"]) {
            Ok(text) if text == merged.text() => Ok(()),
            Ok(_) => self.fail("the command leaves another map"),
            Err(why) => self.fail(&why),
        }
    }

    /// What the merge took of the side not preferred is there, and the rest
    /// of what that one changed is listed.
    fn expect_listed(&self, dropped: Who, told: &Sides, merged: &Merged) -> Result<(), String> {
        let listed = listed::did(&merged.report, dropped);
        let left = told.unlisted(dropped, &Things::of(merged.text()), &listed);
        if !left.is_empty() {
            return self.fail(&format!(
                "dropped of {dropped:?}, and not listed: {left:?}\n{:?}\n{:#?}",
                merged.settled, merged.report.conflicts,
            ));
        }
        Ok(())
    }

    /// Where the steps of one side refuse after the other's lock, the merge
    /// says that it writes over that lock.
    fn expect_locks(&self, merged: &Merged) -> Result<(), String> {
        for (side, who) in Who::BOTH.into_iter().enumerate() {
            let is_told = |held: &Locked| held.by == Some(who);
            let is_told = merged.locked.iter().any(is_told);
            let locks = self.runs[side].iter().chain(&self.both).any(Step::locks);
            if is_told && !locks {
                return self.fail(&format!("no lock of {who:?}: {:?}", merged.locked));
            }
            if locks && !is_told && self.is_over_a_lock(side) {
                return self.fail(&format!("written over a lock of {who:?}, and not told"));
            }
        }
        Ok(())
    }

    /// Whether a step of the other side runs after those of `side` by force
    /// alone.
    fn is_over_a_lock(&self, side: usize) -> bool {
        let mut text = self.sides[side].clone();
        for step in &self.runs[1 - side] {
            let Some(next) = self.taken(step, &text) else {
                return false;
            };
            if next != text && step.run(&self.hall, &text, false).is_none() {
                return true;
            }
            text = next;
        }
        false
    }

    /// The merge holds what both runs leave, in one order or another.
    fn expect_all(&self, merged: &Merged) -> Result<(), String> {
        let found = held(&tags::without(merged.text()));
        let all = self.whole();
        if !self.leaves(&all, &found) && !self.leaves_beside(&all, &found, &doubts(merged)) {
            return self.tell(&[all], &found, &format!("{:?}", merged.warnings));
        }
        Ok(())
    }

    /// The merge holds all that `who` did, and what the other did besides,
    /// but for some steps.
    fn expect_preferred(&self, who: Who, merged: &Merged) -> Result<(), String> {
        let found = held(&tags::without(merged.text()));
        let (own, other) = match who {
            Who::Ours => (0, 1),
            Who::Theirs => (1, 0),
        };
        let others = &self.runs[other];
        let mut some: Vec<Vec<Way>> = vec![Vec::new()];
        for step in others {
            let mut ways = vec![Way::Whole, Way::Out];
            ways.extend(step.parts().into_iter().map(Way::Part));
            ways.extend(step.undone().map(Way::Undone));
            let more = some.iter().flat_map(|set| {
                ways.iter()
                    .map(|way| set.iter().cloned().chain([way.clone()]).collect())
            });
            some = more.collect();
        }
        // Most first.
        some.sort_by_key(|set| set.iter().filter(|way| !matches!(way, Way::Whole)).count());
        let orders: Vec<[Vec<&Step>; 2]> = some
            .iter()
            .map(|set| {
                let mut runs = [Vec::new(), Vec::new()];
                runs[own] = self.runs[own].iter().collect();
                let taken = others.iter().zip(set).filter_map(|(step, way)| match way {
                    Way::Whole | Way::Undone(_) => Some(step),
                    Way::Part(part) => Some(part),
                    Way::Out => None,
                });
                runs[other] = taken.collect();
                runs[other].extend(set.iter().rev().filter_map(|way| match way {
                    Way::Undone(back) => Some(back),
                    _ => None,
                }));
                runs
            })
            .collect();
        if orders.iter().any(|runs| self.leaves_in_order(runs, &found))
            || self.made_of(&orders, &self.sides[other], &found)
        {
            return Ok(());
        }
        let doubts = doubts(merged);
        let leaves = |runs| self.leaves_beside(runs, &found, &doubts);
        if !doubts.is_empty() && orders.iter().any(leaves)
            || orders.iter().any(|runs| self.leaves(runs, &found))
        {
            return Ok(());
        }
        if !merged.warnings.piles.is_empty() && self.is_doubled(&orders, merged) {
            return Ok(());
        }
        let settled = format!("preferring {who:?}, settled {:?}", merged.settled);
        self.tell(&orders, &found, &settled)
    }

    /// Whether each thing found is as one of `orders` leaves it, and all that
    /// every one of them leaves is there: a conflict over one linked copy
    /// drops half of a step, which no run of whole steps does. What the side
    /// not preferred made stays as `other` has it.
    fn made_of(&self, orders: &[[Vec<&Step>; 2]], other: &str, found: &[String]) -> bool {
        let count = |lines: &[String]| {
            let mut count: BTreeMap<String, usize> = BTreeMap::new();
            for line in lines.iter().filter(|line| !line.starts_with("linked: ")) {
                *count.entry(line.clone()).or_default() += 1;
            }
            count
        };
        let mut most = count(&held(&tags::without(other)));
        let mut least: Option<BTreeMap<String, usize>> = None;
        for runs in orders {
            let _ = self.each_order(runs, [0, 0], &self.start, &mut |text| {
                let left = count(&held(&tags::without(text)));
                for (line, &times) in &left {
                    let most = most.entry(line.clone()).or_default();
                    *most = times.max(*most);
                }
                match &mut least {
                    None => least = Some(left),
                    Some(least) => {
                        for (line, times) in least.iter_mut() {
                            *times = left.get(line).copied().unwrap_or(0).min(*times);
                        }
                    }
                }
                ControlFlow::Continue(())
            });
        }
        let found = count(found);
        let times =
            |held: &BTreeMap<String, usize>, line: &str| held.get(line).copied().unwrap_or(0);
        found.iter().all(|(line, &held)| held <= times(&most, line))
            && least.is_some_and(|least| {
                least
                    .iter()
                    .all(|(line, &held)| held <= times(&found, line))
            })
    }

    /// Whether the steps leave `wanted`, each run's in its order or, where
    /// none does so, in any: a merge takes each change by itself.
    fn leaves(&self, runs: &[Vec<&Step>; 2], wanted: &[String]) -> bool {
        self.leaves_in_order(runs, wanted) || {
            let [ours, theirs] = [0, 1].map(|side| shuffled(&runs[side]));
            let mut both = ours.iter().flat_map(|ours| {
                theirs
                    .iter()
                    .map(move |theirs| [ours.clone(), theirs.clone()])
            });
            both.any(|runs| self.leaves_in_order(&runs, wanted))
        }
    }

    fn leaves_in_order(&self, runs: &[Vec<&Step>; 2], wanted: &[String]) -> bool {
        let steps = || runs.iter().flatten();
        // A copy made of a group that the other run dissolves: whether the
        // groups in the two stay one link hangs on which came first.
        let links = (0..2).all(|does| steps().any(|step| step.links()[does]));
        let is_it = |left: &[String]| match links {
            true => left == wanted || is_linked_as(left, wanted),
            false => left == wanted,
        };
        self.each_order(
            runs,
            [0, 0],
            &self.start,
            &mut |text| match is_it(&held(&tags::without(text))) {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            },
        )
        .is_break()
    }

    /// Whether an order of the steps leaves what was found, but for some of
    /// `doubts`.
    fn leaves_beside(&self, runs: &[Vec<&Step>; 2], found: &[String], doubts: &[String]) -> bool {
        self.each_order(runs, [0, 0], &self.start, &mut |text| {
            let mut more = found.to_vec();
            for line in held(&tags::without(text)) {
                match more.iter().position(|held| *held == line) {
                    Some(at) => more.remove(at),
                    None => return ControlFlow::Continue(()),
                };
            }
            match more.iter().all(|line| doubts.contains(line)) {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        })
        .is_break()
    }

    fn each_order(
        &self,
        runs: &[Vec<&Step>; 2],
        taken: [usize; 2],
        text: &str,
        judge: &mut dyn FnMut(&str) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if (0..2).all(|side| taken[side] == runs[side].len()) {
            return judge(text);
        }
        for side in 0..2 {
            let Some(step) = runs[side].get(taken[side]) else {
                continue;
            };
            let mut next_taken = taken;
            next_taken[side] += 1;
            // What both did lands once.
            let other = &runs[1 - side][..taken[1 - side]];
            if other.iter().any(|done| done.is_as(step)) {
                self.each_order(runs, next_taken, text, judge)?;
            } else if let Some(next) = self.taken(step, text) {
                self.each_order(runs, next_taken, &next, judge)?;
            }
        }
        ControlFlow::Continue(())
    }

    /// Each pair in one place, and in one place on neither side, is told.
    fn expect_piles(&self, merged: &Merged) -> Result<(), String> {
        let pairs = |text: &str| {
            let document = Document::parse(text.to_string()).expect("a map");
            overlaps::pairs(&Index::build(&document))
        };
        let stood: BTreeSet<[String; 2]> = self.sides.iter().flat_map(|side| pairs(side)).collect();
        // One side may have taken the group away that is in a brush's name.
        let bare = |pair: &[String; 2]| {
            let word = |name: &String| name.split(' ').next().unwrap_or_default().to_string();
            pair.each_ref().map(word)
        };
        let parted = self.runs.iter().flatten().any(|step| step.links()[1]);
        let stood_bare: BTreeSet<[String; 2]> = match parted {
            true => stood.iter().map(bare).collect(),
            false => BTreeSet::new(),
        };
        let index = Index::build(merged.document());
        let told: BTreeSet<[String; 2]> = merged
            .warnings
            .piles
            .iter()
            .map(|pile| {
                let mut pair = [pile.0, pile.1].map(|subject| {
                    let object = merged.object(&index, subject);
                    overlaps::told(&index, object.expect("the result holds it"))
                });
                pair.sort();
                pair
            })
            .collect();
        let new: BTreeSet<[String; 2]> = overlaps::pairs(&index)
            .into_iter()
            .filter(|pair| !stood.contains(pair) && !stood_bare.contains(&bare(pair)))
            .collect();
        let missed: Vec<&[String; 2]> = new.difference(&told).collect();
        if !missed.is_empty() {
            return self.fail(&format!("piles not told: {missed:?}"));
        }
        Ok(())
    }

    /// Fails with what the nearest order would leave beside what was found.
    fn tell<T>(
        &self,
        orders: &[[Vec<&Step>; 2]],
        found: &[String],
        why: &str,
    ) -> Result<T, String> {
        let mut nearest: Option<(usize, String)> = None;
        let width = std::env::var("WIDTH").map_or(140, |width| width.parse().expect("a width"));
        let mut judge = |text: &str| {
            let wanted = held(&tags::without(text));
            let short = |line: &&String| line.chars().take(width).collect::<String>();
            let missing: Vec<String> = wanted
                .iter()
                .filter(|line| !found.contains(line))
                .map(|line| short(&line))
                .collect();
            let more: Vec<String> = found
                .iter()
                .filter(|line| !wanted.contains(line))
                .map(|line| short(&line))
                .collect();
            let apart = missing.len() + more.len();
            if nearest.as_ref().is_none_or(|(least, _)| apart <= *least) {
                nearest = Some((apart, format!("missing: {missing:#?}\nmore: {more:#?}")));
            }
            ControlFlow::Continue(())
        };
        for runs in orders {
            let _ = self.each_order(runs, [0, 0], &self.start, &mut judge);
        }
        let nearest = nearest.map_or("no order runs".to_string(), |(_, text)| text);
        self.fail(&format!(
            "no order of the runs leaves the merge\n{nearest}\n{why}"
        ))
    }

    fn fail<T>(&self, why: &str) -> Result<T, String> {
        Err(format!("{why}\n{}", self.story()))
    }

    fn story(&self) -> String {
        format!(
            "both: {:?}\nours: {:#?}\ntheirs: {:#?}\nrenumbered: {:?}",
            self.both, self.runs[0], self.runs[1], self.renumbered
        )
    }
}

/// Writes the three maps into `DUMP`, where it names a folder.
fn dump(trio: &Trio, name: &str) {
    let Some(folder) = std::env::var_os("DUMP") else {
        return;
    };
    let folder = PathBuf::from(folder).join(name);
    std::fs::create_dir_all(&folder).expect("a folder");
    let maps = [&trio.base, &trio.ours, &trio.theirs];
    for (name, text) in ["base.map", "ours.map", "theirs.map"].iter().zip(maps) {
        std::fs::write(folder.join(name), text).expect("a file writes");
    }
}

/// Every order of `steps`.
fn shuffled<'s>(steps: &[&'s Step]) -> Vec<Vec<&'s Step>> {
    if steps.len() < 2 {
        return vec![steps.to_vec()];
    }
    let first = 0..steps.len();
    first
        .flat_map(|at| {
            let mut rest = steps.to_vec();
            let first = rest.remove(at);
            let rest = shuffled(&rest).into_iter();
            rest.map(move |rest| [vec![first], rest].concat())
        })
        .collect()
}

/// Each thing that the merge says may be another, moved.
fn doubts(merged: &Merged) -> Vec<String> {
    let document = Document::parse(tags::without(merged.text())).expect("a map");
    let index = Index::build(&document);
    let told = &merged.warnings.replaced;
    let told: BTreeSet<usize> = told.iter().flat_map(|held| held.added.clone()).collect();
    told.into_iter()
        .filter_map(|subject| match merged.object(&index, subject)? {
            ObjectId::Entity(entity) => Some(entity_line(&index, entity)),
            ObjectId::Brush(brush) => Some(brush_line(&index, brush)),
            _ => None,
        })
        .collect()
}

/// Whether `found` is `left` but for links that it holds together.
fn is_linked_as(left: &[String], found: &[String]) -> bool {
    let parted = |lines: &[String]| {
        let (links, things): (Vec<String>, Vec<String>) = lines
            .iter()
            .cloned()
            .partition(|line| line.starts_with("linked: "));
        let links = links.iter().map(|line| {
            let copies = line["linked: ".len()..].split(" | ");
            copies.map(str::to_string).collect::<BTreeSet<_>>()
        });
        (links.collect::<Vec<_>>(), things)
    };
    let ((left, things), (found, held)) = (parted(left), parted(found));
    things == held
        && left
            .iter()
            .all(|link| found.iter().any(|held| link.is_subset(held)))
}
