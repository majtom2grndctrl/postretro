//! Which groups of a side moved, and how.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::cell::OnceCell;

use super::contents::Contents;
use super::motion::{self, Held, Moved, Parts, STILL};
use super::side::around;
use crate::map::document::Entity;
use crate::map::index::Index;
use crate::map::merge_brushes::linked::Motion;
use crate::map::query::diff::pair::Pairs;
use crate::map::view::{Container, ObjectId, Owner};

/// The base and a side, each with what its groups hold.
type Sides<'s, 'd> = [(&'s Index<'d>, &'s Contents); 2];

/// The motion of each group of `side`, and the groups of `base` in doubt.
pub(super) fn moved_groups(
    base: &Index<'_>,
    side: &Index<'_>,
    (base_held, side_held): (&Contents, &Contents),
    pairs: &Pairs,
) -> (Vec<Motion>, Vec<usize>) {
    let sides = [(base, base_held), (side, side_held)];
    let mut motions = vec![STILL; side.view.groups.len()];
    let mut unsure = Vec::new();
    let loose = OnceCell::new();
    let mut queue: Vec<usize> = (0..side.view.groups.len())
        .filter(|&at| matches!(side.view.groups[at].parent, Container::Layer(_)))
        .collect();
    while let Some(at) = queue.pop() {
        let held = &side.view.groups[at];
        queue.extend(&held.children);
        let around = around(&motions, held.parent);
        motions[at] = around;
        let Some(from) = pairs.groups.back[at] else {
            continue;
        };
        let [old, new] = entities(&sides, (from, at));
        let stated = stated(&sides, (from, at));
        let is_new = motion::became_instance(old, new);
        let has_moved_inside = is_one_inside_stated(&sides, pairs, at);
        let is_still =
            base_held.members[from] == side_held.members[at] || !is_new && has_moved_inside;
        if is_still && stated.is_none_or(|motion| motion.is_still()) {
            motions[at] = STILL;
            continue;
        }
        let [stood, stands] = [(base, base_held, from), (side, side_held, at)]
            .map(|(index, held, group)| held_by(index, held, group));
        let moved = motion::of_group(&stood, &stands, stated, &around);
        let is_renumbered = base.view.groups[from].id != side.view.groups[at].id;
        if is_renumbered
            && let Moved::By(motion) = moved
            && moved != Moved::by(&around)
        {
            let beside = match held.parent {
                Container::Layer(_) => loose.get_or_init(|| in_no_group(side)),
                Container::Group(group) => &own(side, side_held, group),
            };
            let is_torn = stated.is_some() && !stood.all.takes_some(&stands.all, &motion);
            if is_torn || stood.all.all_stand_in(beside) {
                unsure.push(from);
                continue;
            }
        }
        match moved {
            moved
                if is_new
                    && moved == Moved::by(&around)
                    && stood.may_have_moved(&stands, &around, has_moved_inside) =>
            {
                unsure.push(from);
            }
            Moved::Not => motions[at] = STILL,
            Moved::By(motion) => motions[at] = motion,
            Moved::Unsure => unsure.push(from),
        }
    }
    (motions, unsure)
}

/// The entity of a group, `from` in the base and `at` in the side.
fn entities<'d>(sides: &Sides<'_, 'd>, (from, at): (usize, usize)) -> [&'d Entity; 2] {
    let [(base, _), (side, _)] = *sides;
    [(base, from), (side, at)]
        .map(|(index, group)| &index.view.document.entities[index.view.groups[group].source])
}

/// The motion that the placements of a group state, `from` in the base and `at`
/// in the side. One that lost its placement may have been grouped anew where it
/// stood, so that says nothing unless it takes along something the group holds.
fn stated(sides: &Sides<'_, '_>, (from, at): (usize, usize)) -> Option<Motion> {
    let [(base, base_held), (side, side_held)] = *sides;
    let [old, new] = entities(sides, (from, at));
    motion::stated(old, new).filter(|motion| {
        let stood = || Parts::of(base, &base_held.inside[from]);
        let stands = || Parts::of(side, &side_held.inside[at]);
        let has_lost_it = motion::lost_its_place(old, new) && !side_held.inside[at].is_empty();
        !has_lost_it || stood().takes_some(&stands(), motion)
    })
}

/// Whether the placement of a group in the one at `at` says that it moved. What
/// wrote that would have written it of `at` too, had that moved: TrenchBroom
/// writes it of linked groups. Nothing says it of a new instance.
fn is_one_inside_stated(sides: &Sides<'_, '_>, pairs: &Pairs, at: usize) -> bool {
    let groups = &sides[1].0.view.groups;
    let is_linked = |group: usize| groups[group].link_id.is_some();
    groups[at].children.iter().any(|&child| {
        let moved = pairs.groups.back[child].and_then(|from| stated(sides, (from, child)));
        moved.is_some_and(|motion| !motion.is_still()) && (is_linked(at) || !is_linked(child))
    })
}

fn own<'d>(index: &Index<'d>, held: &Contents, group: usize) -> Parts<'d> {
    Parts::of(index, &held.inside[group][..held.own[group]])
}

fn in_no_group<'d>(index: &Index<'d>) -> Parts<'d> {
    let view = &index.view;
    let is_loose = |container: Container| matches!(container, Container::Layer(_));
    let entities = view.entities.iter().enumerate();
    let entities = entities.filter(|(_, held)| is_loose(held.container));
    let brushes = view.brushes.iter().enumerate();
    let brushes =
        brushes.filter(|(_, held)| matches!(held.owner, Owner::World) && is_loose(held.container));
    let held: Vec<ObjectId> = entities
        .map(|(at, _)| ObjectId::Entity(at))
        .chain(brushes.map(|(at, _)| ObjectId::Brush(at)))
        .collect();
    Parts::of(index, &held)
}

fn held_by<'d>(index: &Index<'d>, held: &Contents, group: usize) -> Held<'d> {
    let inside = &held.inside[group];
    let inner = index.view.groups[group].children.iter();
    Held {
        all: Parts::of(index, inside),
        own: own(index, held, group),
        inner: inner
            .map(|&at| Parts::of(index, &held.inside[at]))
            .collect(),
    }
}
