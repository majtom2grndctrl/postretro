//! What a side changed, and whether a report lists what was not taken.
//!
//! See: context/lib/testing_guide.md

use std::collections::{BTreeMap, BTreeSet};

use super::overlaps;
use super::tags::brush_tag;
use crate::map::document::Document;
use crate::map::index::Index;
use crate::map::query::diff::content::keys_text;
use crate::map::three_way::tests::bench::{brush_line, entity_line};
use crate::map::three_way::{Changes, Report, Who};
use crate::map::view::{ObjectId, Owner};

/// One object of a map.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Thing {
    /// What it holds, and where.
    line: String,
    /// What a move of the group around it leaves of that.
    still: String,
    /// What a report may name it by: itself, or what holds it.
    names: BTreeSet<String>,
}

/// The objects of a tagged map, by what tells each in every version of it.
/// One that no tag tells from another is left out.
pub(super) struct Things(BTreeMap<String, Thing>);

impl Things {
    pub(super) fn of(text: &str) -> Self {
        let document = Document::parse(text.to_string()).expect("a map");
        let index = Index::build(&document);
        let view = &index.view;
        let mut found: BTreeMap<String, Option<Thing>> = BTreeMap::new();
        let entities = (0..view.entities.len())
            .map(|entity| (ObjectId::Entity(entity), entity_line(&index, entity)));
        let brushes = (0..view.brushes.len())
            .map(|brush| (ObjectId::Brush(brush), brush_line(&index, brush)));
        for (object, line) in entities.chain(brushes) {
            let groups = view.enclosing_groups(object).map(ObjectId::Group);
            let owner = match object {
                ObjectId::Brush(brush) => match view.brushes[brush].owner {
                    Owner::Entity(entity) => Some(ObjectId::Entity(entity)),
                    Owner::World => None,
                },
                _ => None,
            };
            let held = [object].into_iter().chain(owner).chain(groups);
            let names = held.map(|object| index.descriptor(object).to_string());
            let thing = Thing {
                line,
                still: match object {
                    ObjectId::Entity(entity) => {
                        let placed = ["origin", "angle", "angles", "mangle"];
                        keys_text(&index, entity, &placed)
                    }
                    ObjectId::Brush(brush) => {
                        let size = view.brushes[brush].bounds;
                        let size = size.max - size.min;
                        let mut size = [size.x, size.y, size.z].map(|side| side.round() as i64);
                        size.sort_unstable();
                        format!("{} {size:?}", brush_tag(&index, brush).unwrap_or("?"))
                    }
                    _ => String::new(),
                },
                names: names.collect(),
            };
            found
                .entry(overlaps::told(&index, object))
                .and_modify(|held| *held = None)
                .or_insert(Some(thing));
        }
        let told = found.into_iter();
        Self(
            told.filter_map(|(name, thing)| Some((name, thing?)))
                .collect(),
        )
    }

    fn line(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(|thing| thing.line.as_str())
    }

    /// Whether anything here is what `line` says, in any container.
    fn holds(&self, line: &str) -> bool {
        let what = |line: &str| line.rsplit_once(" in ").map(|(what, _)| what.to_string());
        self.0.values().any(|thing| what(&thing.line) == what(line))
    }
}

/// The tagged maps of one merge.
pub(super) struct Sides {
    pub(super) base: Things,
    /// After what both did alike.
    pub(super) start: Things,
    pub(super) sides: [Things; 2],
}

impl Sides {
    /// What `who` changed that `result` has as the other side does, and that
    /// none of `changes` names.
    pub(super) fn unlisted(&self, who: Who, result: &Things, changes: &[&Changes]) -> Vec<String> {
        let [side, other] = match who {
            Who::Ours => [&self.sides[0], &self.sides[1]],
            Who::Theirs => [&self.sides[1], &self.sides[0]],
        };
        let names: BTreeSet<&String> = self.base.0.keys().chain(side.0.keys()).collect();
        let dropped = names.into_iter().filter(|name| {
            let (now, its) = (result.line(name), side.line(name));
            its != self.start.line(name)
                && its != self.base.line(name)
                && now != its
                && now == other.line(name)
                // Put where the result has it too, as it was.
                && !its.zip(now).is_some_and(|(its, now)| self.start.holds(its) && in_one(its, now))
                // Moved with its group, and taken out by the other side.
                && !(now.is_none() && moved_with_group(name, &self.base, side))
                // A brush is told by its group, which a side may take away.
                && !its.is_some_and(|line| now.is_none() && result.holds(line))
        });
        let is_listed = |name: &&String| {
            let held = [&self.base, side];
            let held = held.iter().filter_map(|things| things.0.get(*name));
            let mut names = held.flat_map(|thing| &thing.names);
            names.any(|name| changes.iter().any(|changes| changes.text.contains(name)))
        };
        dropped.filter(|name| !is_listed(name)).cloned().collect()
    }
}

/// Whether `line` and `other` say one container.
fn in_one(line: &str, other: &str) -> bool {
    let container = |line: &str| line.rsplit_once(" in ").map(|(_, held)| held.to_string());
    container(line) == container(other)
}

/// Whether all that became of a thing in a group from `base` to `side` may be
/// a move of that group.
fn moved_with_group(name: &str, base: &Things, side: &Things) -> bool {
    match (base.0.get(name), side.0.get(name)) {
        (Some(from), Some(to)) => {
            from.still == to.still && from.names.len() > 1 && to.names.len() > 1
        }
        _ => false,
    }
}

/// What a report says `who` did in its conflicts.
pub(super) fn did(report: &Report, who: Who) -> Vec<&Changes> {
    let at = match who {
        Who::Ours => 0,
        Who::Theirs => 1,
    };
    let conflicts = report.conflicts.iter();
    conflicts.map(|stuck| &stuck.did[at]).collect()
}
