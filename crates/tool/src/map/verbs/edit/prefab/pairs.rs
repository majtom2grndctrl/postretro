//! Which object of an instance each object of its prefab is, so that a
//! rebuild leaves it the object it was: its `_tb_id`, its protected values
//! and its line in the report.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::contents::{Contents, Kept};
use crate::map::document::Brush;
use crate::map::edit::facing::is_facing_key;
use crate::map::edit::lock::shape_of;
use crate::map::merge::linked::Motion;
use crate::map::prefab::{LABEL, protected_keys};
use crate::map::view::{Container, ObjectId, Owner};

/// How far apart two objects may be and still stand in one place, where
/// nothing hangs on the answer but which of two alike is which.
const NEAR: f64 = 0.5;

/// One of the two sets of objects paired.
pub(super) struct Side<'s, 'd> {
    pub(super) contents: Contents<'s, 'd>,
    /// From where they stand to the prefab's own frame.
    pub(super) back: Motion,
}

/// By an object's place in the first side's view, its counterpart's in the
/// second's.
#[derive(Default)]
pub(super) struct Pairs {
    pub(super) groups: HashMap<usize, usize>,
    pub(super) entities: HashMap<usize, usize>,
    pub(super) brushes: HashMap<usize, usize>,
    /// The entities of the first side paired though their labels differ and
    /// neither place nor keys tell the two from others.
    pub(super) unsure: HashSet<usize>,
    /// The entities that may stand for each other, set by set, where neither
    /// place nor keys tell which does.
    pub(super) unsettled: Vec<Unsettled>,
}

/// Entities of one class. None of the second side has a label: one that has
/// is found by that alone.
#[derive(Debug, Default)]
pub(super) struct Unsettled {
    pub(super) ours: Vec<usize>,
    pub(super) theirs: Vec<usize>,
    /// Whether they have only their class in common.
    pub(super) by_class: bool,
}

impl<'d> Side<'_, 'd> {
    /// The keys two copies of one entity agree on, sorted: none of
    /// `protected`, which either of them protects.
    fn plain(&self, at: usize, protected: &[String]) -> Vec<(&'d str, &'d str)> {
        let entity = self.contents.view.entity(at);
        let properties = entity.properties.iter();
        let mut plain: Vec<(&str, &str)> = properties
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .filter(|&(key, _)| {
                !(key == "origin"
                    || key.starts_with("_tb_")
                    || is_facing_key(key)
                    || protected.iter().any(|held| held == key))
            })
            .collect();
        plain.sort_unstable();
        plain
    }

    /// [`Side::plain`] without the label.
    fn unlabelled(&self, at: usize, protected: &[String]) -> Vec<(&'d str, &'d str)> {
        let mut plain = self.plain(at, protected);
        plain.retain(|&(key, _)| key != LABEL);
        plain
    }

    fn protected(&self, at: usize) -> Vec<String> {
        protected_keys(self.contents.view.entity(at))
    }

    fn label(&self, at: usize) -> Option<&'d str> {
        let label = self.contents.view.entity(at).property(LABEL)?;
        (!label.trim().is_empty()).then_some(label)
    }

    /// Where an entity stands: its origin, or the middle of its brushes.
    fn place(&self, at: usize) -> DVec3 {
        let entity = &self.contents.view.entities[at];
        let place = entity.origin.unwrap_or_else(|| entity.bounds.center());
        self.back.point(place)
    }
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
    pub(super) fn of(prefab: &Side<'_, '_>, held: &Side<'_, '_>) -> Self {
        let mut pairs = Self::default();
        pairs.pair_groups(prefab, held);
        pairs.pair_entities(prefab, held);
        pairs.pair_brushes(prefab, held);
        pairs
    }

    /// What `held` holds, by the node of `source` that takes its place.
    pub(super) fn kept(&self, source: &Contents<'_, '_>, held: &Contents<'_, '_>) -> Kept {
        let (ours, theirs) = (source.view, held.view);
        let mut kept = Kept::default();
        let entities = self.entities.iter();
        let entities =
            entities.map(|(&a, &b)| (ours.entities[a].source, theirs.entities[b].source));
        let groups = self.groups.iter();
        let groups = groups.map(|(&a, &b)| (ours.groups[a].source, theirs.groups[b].source));
        for (own, stood) in entities.chain(groups) {
            let own = ours.document.entities[own].id;
            kept.entities
                .insert(own, theirs.document.entities[stood].clone());
        }
        for (&own, &stood) in &self.brushes {
            let (entity, held) = ours.brushes[own].source;
            let own = ours.document.entities[entity].brushes[held].id;
            let (entity, held) = theirs.brushes[stood].source;
            let stood = &theirs.document.entities[entity].brushes[held];
            kept.brushes.insert(own, stood.clone());
        }
        kept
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
        let class = |a: usize, b: usize| {
            let (a, b) = (prefab.contents.view.entity(a), held.contents.view.entity(b));
            a.classname() == b.classname() && a.brushes.is_empty() == b.brushes.is_empty()
        };
        let near = |a: usize, b: usize| prefab.place(a).abs_diff_eq(held.place(b), NEAR);
        let mut found = HashMap::new();
        let together = |a: usize, b: usize| {
            let (ours, theirs) = (
                &prefab.contents.view.entities[a],
                &held.contents.view.entities[b],
            );
            self.same_group(prefab, ours.container, held, theirs.container)
        };
        // A mark one of the two lacks is no key they differ by.
        let protected = |a: usize, b: usize| [prefab.protected(a), held.protected(b)].concat();
        let same = |a: usize, b: usize| {
            let protected = protected(a, b);
            class(a, b) && prefab.plain(a, &protected) == held.plain(b, &protected)
        };
        // Its label is what a protected value is kept by.
        take(&mut left, &mut right, &mut found, |a, b| {
            let own = prefab.label(a);
            own.is_some() && own == held.label(b)
        });
        // One given another label since is still told by where it stands, or
        // by its other keys.
        let stands = |a: usize, b: usize| together(a, b) && class(a, b) && near(a, b);
        let holds = |a: usize, b: usize| {
            let protected = protected(a, b);
            let unlabelled = prefab.unlabelled(a, &protected);
            together(a, b) && class(a, b) && unlabelled == held.unlabelled(b, &protected)
        };
        // First those a label does not already part.
        let parted = |a: usize, b: usize| prefab.label(a).is_some() && held.label(b).is_some();
        let may_stand = |a: usize, b: usize| !parted(a, b) && stands(a, b);
        let may_hold = |a: usize, b: usize| !parted(a, b) && holds(a, b);
        take_told(&mut left, &mut right, &mut found, &may_stand, &may_hold);
        let mut unsure = left.clone();
        let blank = |right: &[usize]| -> Vec<usize> {
            let blank = right.iter().filter(|&&b| held.label(b).is_none());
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
            paired.is_some_and(|&b| prefab.label(*a) != held.label(b))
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
