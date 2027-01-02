//! Which object of an instance each object of its prefab is, so that a
//! rebuild leaves it the object it was: its `_tb_id`, its protected values
//! and its line in the report.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::content::protected_keys;
use super::contents::Contents;
use super::refused::LABEL;
use crate::map::document::{Brush, Entity};
use crate::map::edit::facing::is_facing_key;
use crate::map::edit::lock::shape_of;
use crate::map::merge_brushes::linked::Motion;
use crate::map::view::{Container, ObjectId, Owner, View};

/// How far apart two objects may be and still stand in one place, where
/// nothing hangs on the answer but which of two alike is which.
const NEAR: f64 = 0.5;

/// One of the two sets of objects paired.
pub(crate) struct Side<'s, 'd> {
    pub(crate) contents: Contents<'s, 'd>,
    /// From where they stand to the prefab's own frame.
    pub(crate) back: Motion,
}

impl<'s, 'd> Side<'s, 'd> {
    /// All the prefab file of `view` holds.
    pub(crate) fn prefab(view: &'s View<'d>) -> Self {
        Self {
            contents: Contents { view, group: None },
            back: Motion::shift(DVec3::ZERO),
        }
    }

    /// The instance `group` of `view`, which stands at `frame`.
    pub(crate) fn instance(view: &'s View<'d>, group: usize, frame: &Motion) -> Self {
        Self {
            contents: Contents {
                view,
                group: Some(group),
            },
            back: frame.inverse(),
        }
    }
}

/// By an object's place in the first side's view, its counterpart's in the
/// second's.
#[derive(Default)]
pub(crate) struct Pairs {
    pub(crate) groups: HashMap<usize, usize>,
    pub(crate) entities: HashMap<usize, usize>,
    pub(crate) brushes: HashMap<usize, usize>,
    /// The entities of the first side paired though their labels differ and
    /// neither place nor keys tell the two from others.
    pub(crate) unsure: HashSet<usize>,
    /// The entities that may stand for each other, set by set, where neither
    /// place nor keys tell which does.
    pub(crate) unsettled: Vec<Unsettled>,
}

/// Entities of one class. None of the second side has a label: one that has
/// is found by that alone.
#[derive(Debug, Default)]
pub(crate) struct Unsettled {
    pub(crate) ours: Vec<usize>,
    pub(crate) theirs: Vec<usize>,
    /// Whether they have only their class in common.
    pub(crate) by_class: bool,
}

/// What tells one entity from another, read once: a room of lights is held
/// each against each.
struct Facts<'d> {
    class: &'d str,
    is_solid: bool,
    label: Option<&'d str>,
    /// Its origin, or the middle of its brushes, in the prefab's frame.
    place: DVec3,
    protected: Vec<String>,
    /// The keys two copies of one entity agree on, sorted, but for those
    /// either protects.
    plain: Vec<(&'d str, &'d str)>,
}

impl<'d> Facts<'d> {
    fn all(side: &Side<'_, 'd>) -> HashMap<usize, Self> {
        let entities = side.contents.entities();
        entities.map(|at| (at, Self::of(side, at))).collect()
    }

    fn of(side: &Side<'_, 'd>, at: usize) -> Self {
        let (held, entity) = (
            &side.contents.view.entities[at],
            side.contents.view.entity(at),
        );
        let place = held.origin.unwrap_or_else(|| held.bounds.center());
        let label = entity.property(LABEL);
        Self {
            class: entity.classname(),
            is_solid: !entity.brushes.is_empty(),
            label: label.filter(|label| !label.trim().is_empty()),
            place: side.back.point(place),
            protected: protected_keys(entity),
            plain: plain(entity),
        }
    }

    fn is_class(&self, other: &Self) -> bool {
        self.class == other.class && self.is_solid == other.is_solid
    }

    /// Whether the two agree on each key neither protects: a mark one of them
    /// lacks is no key they differ by. The label counts where `labels` says.
    fn holds(&self, other: &Self, labels: bool) -> bool {
        let agreed = |&&(key, _): &&(&str, &str)| {
            let marks = self.protected.iter().chain(&other.protected);
            (labels || key != LABEL) && marks.into_iter().all(|held| held != key)
        };
        let (own, others) = (self.plain.iter(), other.plain.iter());
        own.filter(agreed).eq(others.filter(agreed))
    }
}

/// The keys of `entity` that neither its place nor the tool gives it, sorted.
fn plain(entity: &Entity) -> Vec<(&str, &str)> {
    let properties = entity.properties.iter();
    let mut plain: Vec<(&str, &str)> = properties
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .filter(|&(key, _)| !(key == "origin" || key.starts_with("_tb_") || is_facing_key(key)))
        .collect();
    plain.sort_unstable();
    plain
}

/// The pairs of `left` and `right` that `by` tells, each from every other, and
/// that `other` does not give to another.
fn told_apart(
    left: &[usize],
    right: &[usize],
    by: &dyn Fn(usize, usize) -> bool,
    other: &dyn Fn(usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    let mut told = Vec::new();
    for &a in left {
        let mut alike = right.iter().copied().filter(|&b| by(a, b));
        let (Some(b), None) = (alike.next(), alike.next()) else {
            continue;
        };
        let alone = left.iter().filter(|&&a| by(a, b)).count() == 1;
        let elsewhere = !other(a, b)
            && (right.iter().any(|&b| other(a, b)) || left.iter().any(|&a| other(a, b)));
        if alone && !elsewhere {
            told.push((a, b));
        }
    }
    told
}

/// Take from `left` and `right` each pair `alike`, the first of the right for
/// each of the left.
fn take(
    left: &mut Vec<usize>,
    right: &mut Vec<usize>,
    pairs: &mut HashMap<usize, usize>,
    alike: impl Fn(usize, usize) -> bool,
) {
    left.retain(|&a| {
        let Some(at) = right.iter().position(|&b| alike(a, b)) else {
            return true;
        };
        pairs.insert(a, right.remove(at));
        false
    });
}

/// Take the pairs that either relation tells, and give their lefts.
fn take_told(
    left: &mut Vec<usize>,
    right: &mut Vec<usize>,
    pairs: &mut HashMap<usize, usize>,
    stands: &dyn Fn(usize, usize) -> bool,
    holds: &dyn Fn(usize, usize) -> bool,
) -> HashSet<usize> {
    let mut told = told_apart(left, right, stands, holds);
    told.extend(told_apart(left, right, holds, stands));
    let sure: HashMap<usize, usize> = told.into_iter().collect();
    take(left, right, pairs, |a, b| sure.get(&a) == Some(&b));
    sure.into_keys().collect()
}

/// The sets of `left` and `right` that place or keys tie together and do not
/// tell apart. Where both name something for one, what both name counts.
fn unsettled(
    left: &[usize],
    right: &[usize],
    stands: &dyn Fn(usize, usize) -> bool,
    holds: &dyn Fn(usize, usize) -> bool,
) -> Vec<Unsettled> {
    let mut sets: Vec<Unsettled> = Vec::new();
    for &a in left {
        let by = |is: &dyn Fn(usize, usize) -> bool| -> Vec<usize> {
            right.iter().copied().filter(|&b| is(a, b)).collect()
        };
        let (placed, alike) = (by(stands), by(holds));
        let both: Vec<usize> = placed
            .iter()
            .copied()
            .filter(|b| alike.contains(b))
            .collect();
        let named = match both.is_empty() {
            true => [placed, alike].concat(),
            false => both,
        };
        if named.is_empty() {
            continue;
        }
        let mut joined = Unsettled {
            ours: vec![a],
            theirs: named,
            by_class: false,
        };
        let tied = |set: &Unsettled| set.theirs.iter().any(|b| joined.theirs.contains(b));
        let (tied, apart): (Vec<_>, Vec<_>) = sets.into_iter().partition(tied);
        for set in tied {
            joined.ours.extend(set.ours);
            joined.theirs.extend(set.theirs);
        }
        for side in [&mut joined.ours, &mut joined.theirs] {
            side.sort_unstable();
            side.dedup();
        }
        sets = apart;
        sets.push(joined);
    }
    sets.sort_by_key(|set| set.ours[0]);
    sets
}

/// Those of one class on both sides, which nothing else ties.
fn by_class(
    left: &[usize],
    right: &[usize],
    class: &dyn Fn(usize, usize) -> bool,
) -> Vec<Unsettled> {
    let mut sets: Vec<Unsettled> = Vec::new();
    for &a in left {
        let theirs: Vec<usize> = right.iter().copied().filter(|&b| class(a, b)).collect();
        match sets.iter_mut().find(|set| set.theirs == theirs) {
            Some(set) => set.ours.push(a),
            None if theirs.is_empty() => {}
            None => sets.push(Unsettled {
                ours: vec![a],
                theirs,
                by_class: true,
            }),
        }
    }
    sets
}

impl Pairs {
    /// What each thing of `prefab` is in the instance `group` of `view`, which
    /// stands at `frame`.
    pub(crate) fn in_instance(
        prefab: &View<'_>,
        view: &View<'_>,
        group: usize,
        frame: &Motion,
    ) -> Self {
        Self::of(&Side::prefab(prefab), &Side::instance(view, group, frame))
    }

    pub(crate) fn of(prefab: &Side<'_, '_>, held: &Side<'_, '_>) -> Self {
        let mut pairs = Self::default();
        pairs.pair_groups(prefab, held);
        pairs.pair_entities(prefab, held);
        pairs.pair_brushes(prefab, held);
        pairs
    }

    /// By name where they stand, then by name anywhere, as one put into
    /// another group since. Those left in one place go in file order, as a
    /// group only renamed is the one it was.
    fn pair_groups(&mut self, prefab: &Side<'_, '_>, held: &Side<'_, '_>) {
        let (mut left, mut right): (Vec<_>, Vec<_>) = (
            prefab.contents.groups().collect(),
            held.contents.groups().collect(),
        );
        let (ours, theirs) = (prefab.contents.view, held.contents.view);
        let named = |a: usize, b: usize| ours.groups[a].name == theirs.groups[b].name;
        self.pair_levels(&mut left, &mut right, prefab, held, named);
        take(&mut left, &mut right, &mut self.groups, named);
        self.pair_levels(&mut left, &mut right, prefab, held, |_, _| true);
    }

    /// Those `alike` in groups that are each other's, until none are left.
    fn pair_levels(
        &mut self,
        left: &mut Vec<usize>,
        right: &mut Vec<usize>,
        prefab: &Side<'_, '_>,
        held: &Side<'_, '_>,
        alike: impl Fn(usize, usize) -> bool,
    ) {
        loop {
            let mut found = HashMap::new();
            take(left, right, &mut found, |a, b| {
                let ours = prefab.contents.view.groups[a].parent;
                let theirs = held.contents.view.groups[b].parent;
                self.same_group(prefab, ours, held, theirs) && alike(a, b)
            });
            if found.is_empty() {
                return;
            }
            self.groups.extend(found);
        }
    }

    fn same_group(
        &self,
        prefab: &Side<'_, '_>,
        ours: Container,
        held: &Side<'_, '_>,
        theirs: Container,
    ) -> bool {
        match (prefab.contents.inner(ours), held.contents.inner(theirs)) {
            (None, None) => true,
            (Some(ours), Some(theirs)) => self.groups.get(&ours) == Some(&theirs),
            _ => false,
        }
    }

    fn pair_entities(&mut self, prefab: &Side<'_, '_>, held: &Side<'_, '_>) {
        let entities = |side: &Side<'_, '_>| -> Vec<usize> { side.contents.entities().collect() };
        let (mut left, mut right) = (entities(prefab), entities(held));
        let (ours, theirs) = (Facts::all(prefab), Facts::all(held));
        let class = |a: usize, b: usize| ours[&a].is_class(&theirs[&b]);
        let near = |a: usize, b: usize| ours[&a].place.abs_diff_eq(theirs[&b].place, NEAR);
        let mut found = HashMap::new();
        let together = |a: usize, b: usize| {
            let (ours, theirs) = (
                &prefab.contents.view.entities[a],
                &held.contents.view.entities[b],
            );
            self.same_group(prefab, ours.container, held, theirs.container)
        };
        let same = |a: usize, b: usize| class(a, b) && ours[&a].holds(&theirs[&b], true);
        // Its label is what a protected value is kept by.
        take(&mut left, &mut right, &mut found, |a, b| {
            let own = ours[&a].label;
            own.is_some() && own == theirs[&b].label
        });
        // One given another label since is still told by where it stands, or
        // by its other keys.
        let stands = |a: usize, b: usize| class(a, b) && near(a, b) && together(a, b);
        let holds = |a: usize, b: usize| {
            class(a, b) && together(a, b) && ours[&a].holds(&theirs[&b], false)
        };
        // First those a label does not already part.
        let parted = |a: usize, b: usize| ours[&a].label.is_some() && theirs[&b].label.is_some();
        let may_stand = |a: usize, b: usize| !parted(a, b) && stands(a, b);
        let may_hold = |a: usize, b: usize| !parted(a, b) && holds(a, b);
        take_told(&mut left, &mut right, &mut found, &may_stand, &may_hold);
        let mut unsure = left.clone();
        let blank = |right: &[usize]| -> Vec<usize> {
            let blank = right.iter().filter(|&&b| theirs[&b].label.is_none());
            blank.copied().collect()
        };
        let mut unsettled = unsettled(&left, &blank(&right), &may_stand, &may_hold);
        for set in &unsettled {
            let within = |a: usize, b: usize| set.ours.contains(&a) && set.theirs.contains(&b);
            for by in [&may_stand as &dyn Fn(usize, usize) -> bool, &may_hold] {
                take(&mut left, &mut right, &mut found, |a, b| {
                    within(a, b) && by(a, b)
                });
            }
            take(&mut left, &mut right, &mut found, within);
        }
        let told = take_told(&mut left, &mut right, &mut found, &stands, &holds);
        unsure.retain(|a| !told.contains(a));
        let in_sets = |at: usize, side: fn(&Unsettled) -> &Vec<usize>| {
            unsettled.iter().any(|set| side(set).contains(&at))
        };
        let apart: Vec<usize> = left
            .iter()
            .copied()
            .filter(|&a| !in_sets(a, |set| &set.ours))
            .collect();
        let blanks = blank(&right)
            .into_iter()
            .filter(|&b| !in_sets(b, |set| &set.theirs))
            .collect::<Vec<_>>();
        unsettled.extend(by_class(&apart, &blanks, &class));
        take(&mut left, &mut right, &mut found, |a, b| {
            together(a, b) && near(a, b) && same(a, b)
        });
        take(&mut left, &mut right, &mut found, |a, b| {
            together(a, b) && same(a, b)
        });
        take(&mut left, &mut right, &mut found, same);
        take(&mut left, &mut right, &mut found, |a, b| {
            together(a, b) && class(a, b)
        });
        take(&mut left, &mut right, &mut found, class);
        let unsure = unsure.into_iter().filter(|a| {
            let paired = found.get(a);
            paired.is_some_and(|&b| ours[a].label != theirs[&b].label)
        });
        self.unsure = unsure.collect();
        self.unsettled = unsettled;
        self.entities = found;
    }

    fn pair_brushes(&mut self, prefab: &Side<'_, '_>, held: &Side<'_, '_>) {
        let (ours, theirs) = (Drawn::all(prefab), Drawn::all(held));
        let mut left: Vec<usize> = ours.keys().copied().collect();
        let mut right: Vec<usize> = theirs.keys().copied().collect();
        left.sort_unstable();
        right.sort_unstable();
        let mut found = HashMap::new();
        let owned = |a: usize, b: usize| {
            let (ours, theirs) = (
                &prefab.contents.view.brushes[a],
                &held.contents.view.brushes[b],
            );
            match (ours.owner, theirs.owner) {
                (Owner::Entity(ours), Owner::Entity(theirs)) => {
                    self.entities.get(&ours) == Some(&theirs)
                }
                (Owner::World, Owner::World) => {
                    self.same_group(prefab, ours.container, held, theirs.container)
                }
                _ => false,
            }
        };
        let same = |a: usize, b: usize| ours[&a].is(&theirs[&b]);
        take(&mut left, &mut right, &mut found, |a, b| {
            same(a, b) && owned(a, b)
        });
        take(&mut left, &mut right, &mut found, same);
        take(&mut left, &mut right, &mut found, owned);
        self.brushes = found;
    }
}

/// What tells one brush from another without a proof.
struct Drawn<'d> {
    textures: Vec<&'d str>,
    middle: Option<DVec3>,
}

impl<'d> Drawn<'d> {
    fn all(side: &Side<'_, 'd>) -> HashMap<usize, Self> {
        let brushes = 0..side.contents.view.brushes.len();
        brushes
            .filter(|&at| side.contents.holds(ObjectId::Brush(at)))
            .map(|at| {
                let (entity, held) = side.contents.view.brushes[at].source;
                let brush = &side.contents.view.document.entities[entity].brushes[held];
                (at, Self::of(brush, &side.back))
            })
            .collect()
    }

    fn of(brush: &'d Brush, back: &Motion) -> Self {
        let faces = brush.faces.iter();
        let mut textures: Vec<&str> = faces.map(|face| face.surface.texture.as_str()).collect();
        textures.sort_unstable();
        let middle = shape_of(brush).map(|shape| {
            let corners: Vec<DVec3> = shape.vertices().collect();
            let sum: DVec3 = corners.iter().sum();
            back.point(sum / corners.len().max(1) as f64)
        });
        Self { textures, middle }
    }

    fn is(&self, other: &Self) -> bool {
        self.textures == other.textures
            && match (self.middle, other.middle) {
                (Some(a), Some(b)) => a.abs_diff_eq(b, NEAR),
                (a, b) => a.is_none() && b.is_none(),
            }
    }
}
