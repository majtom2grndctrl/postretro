//! Pairing the objects of two versions of a map. Containers pair first,
//! then entities, then brushes; each step pairs only what earlier steps
//! left, and only like kinds. Every entity and brush step runs first among
//! objects whose parents pair with each other, then among all unpaired.
//!
//! See: context/lib/build_pipeline.md §Map editing

mod containers;
mod entities;

use std::collections::HashMap;
use std::hash::Hash;

use glam::DVec3;

use super::content;
use crate::map::index::Index;
use crate::map::index::number;
use crate::map::view::{Container, Owner};
use containers::pair_containers;
use entities::pair_entities;

/// One pairing step: the pairs it finds between two unpaired lists,
/// given their parents when it runs within a pair of paired parents.
type StepRun<'s> = dyn Fn(&[usize], &[usize], Option<(Parent, Parent)>) -> Vec<(usize, usize)> + 's;

/// Which object of `b` each object of `a` pairs with, and back.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Pairs {
    pub(crate) entities: Matches,
    pub(crate) groups: Matches,
    pub(crate) layers: Matches,
    pub(crate) brushes: Matches,
    /// Both files hold worldspawn.
    pub(crate) worldspawn: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Matches {
    pub(crate) forward: Vec<Option<usize>>,
    pub(crate) back: Vec<Option<usize>>,
}

impl Matches {
    pub(crate) fn new(a: usize, b: usize) -> Self {
        Self {
            forward: vec![None; a],
            back: vec![None; b],
        }
    }

    pub(crate) fn join(&mut self, a: usize, b: usize) {
        debug_assert!(self.forward[a].is_none() && self.back[b].is_none());
        self.forward[a] = Some(b);
        self.back[b] = Some(a);
    }

    /// Part `b` from what it is paired with.
    pub(crate) fn part(&mut self, b: usize) {
        if let Some(a) = self.back[b].take() {
            self.forward[a] = None;
        }
    }

    fn unpaired_a(&self) -> Vec<usize> {
        (0..self.forward.len())
            .filter(|&a| self.forward[a].is_none())
            .collect()
    }

    fn unpaired_b(&self) -> Vec<usize> {
        (0..self.back.len())
            .filter(|&b| self.back[b].is_none())
            .collect()
    }
}

impl Pairs {
    /// Nothing paired yet, but worldspawn with itself.
    pub(crate) fn none(a: &Index<'_>, b: &Index<'_>) -> Self {
        let (a, b) = (&a.view, &b.view);
        Self {
            entities: Matches::new(a.entities.len(), b.entities.len()),
            groups: Matches::new(a.groups.len(), b.groups.len()),
            layers: Matches::new(a.layers.len(), b.layers.len()),
            brushes: Matches::new(a.brushes.len(), b.brushes.len()),
            worldspawn: a.worldspawn.is_some() && b.worldspawn.is_some(),
        }
    }

    /// Whether container `a` pairs with container `b`.
    pub(crate) fn containers_pair(&self, a: Container, b: Container) -> bool {
        match (a, b) {
            (Container::Group(a), Container::Group(b)) => self.groups.forward[a] == Some(b),
            (Container::Layer(a), Container::Layer(b)) => self.layers.forward[a] == Some(b),
            _ => false,
        }
    }
}

/// Pair within one domain: objects sharing a key pair when the key is
/// unique on both sides, or with `ties`, in any number in file order.
pub(crate) fn by_key<K: Hash + Eq>(
    a: &[usize],
    b: &[usize],
    key_a: impl Fn(usize) -> Option<K>,
    key_b: impl Fn(usize) -> Option<K>,
    ties: bool,
) -> Vec<(usize, usize)> {
    let mut groups: HashMap<K, (Vec<usize>, Vec<usize>)> = HashMap::new();
    for &item in a {
        if let Some(key) = key_a(item) {
            groups.entry(key).or_default().0.push(item);
        }
    }
    for &item in b {
        if let Some(key) = key_b(item) {
            groups.entry(key).or_default().1.push(item);
        }
    }
    let mut pairs: Vec<(usize, usize)> = groups
        .into_values()
        .flat_map(|(left, right)| {
            if ties || (left.len() == 1 && right.len() == 1) {
                left.into_iter().zip(right).collect::<Vec<_>>()
            } else {
                Vec::new()
            }
        })
        .collect();
    pairs.sort_unstable();
    pairs
}

/// Translated copies: groups of equal shape, equal in number on both
/// sides, pair when one translation carries every one in `a` onto one in
/// `b`.
fn translated<K: Hash + Eq>(
    a: &[usize],
    b: &[usize],
    shape_a: impl Fn(usize) -> K,
    shape_b: impl Fn(usize) -> K,
    place_a: impl Fn(usize) -> DVec3,
    place_b: impl Fn(usize) -> DVec3,
) -> Vec<(usize, usize)> {
    let mut groups: HashMap<K, (Vec<usize>, Vec<usize>)> = HashMap::new();
    for &item in a {
        groups.entry(shape_a(item)).or_default().0.push(item);
    }
    for &item in b {
        groups.entry(shape_b(item)).or_default().1.push(item);
    }
    let mut pairs = Vec::new();
    for (left, right) in groups.into_values() {
        if left.is_empty() || left.len() != right.len() {
            continue;
        }
        let places_b: Vec<String> = right
            .iter()
            .map(|&item| number::point(place_b(item)))
            .collect();
        let mut sorted_b = places_b.clone();
        sorted_b.sort();
        let carries = |offset: DVec3| {
            let mut moved: Vec<String> = left
                .iter()
                .map(|&item| number::point(place_a(item) + offset))
                .collect();
            moved.sort();
            moved == sorted_b
        };
        let first_b = place_b(right[0]);
        let Some(offset) = left
            .iter()
            .map(|&item| first_b - place_a(item))
            .find(|&offset| carries(offset))
        else {
            continue;
        };
        // Each moved place to the `b` objects there, in file order.
        let mut at: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, place) in places_b.iter().enumerate() {
            at.entry(place.clone()).or_default().push(right[index]);
        }
        for &item in &left {
            let place = number::point(place_a(item) + offset);
            if let Some(waiting) = at.get_mut(&place)
                && !waiting.is_empty()
            {
                pairs.push((item, waiting.remove(0)));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

/// The parent an entity or brush steps run under first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Parent {
    Group(usize),
    Layer(usize),
    Entity(usize),
}

fn container_parent(container: Container) -> Parent {
    match container {
        Container::Group(group) => Parent::Group(group),
        Container::Layer(layer) => Parent::Layer(layer),
    }
}

struct Pairing<'x, 'd> {
    a: &'x Index<'d>,
    b: &'x Index<'d>,
    pairs: Pairs,
}

impl Pairing<'_, '_> {
    fn parent_partner(&self, parent: Parent) -> Option<Parent> {
        match parent {
            Parent::Group(at) => self.pairs.groups.forward[at].map(Parent::Group),
            Parent::Layer(at) => self.pairs.layers.forward[at].map(Parent::Layer),
            Parent::Entity(at) => self.pairs.entities.forward[at].map(Parent::Entity),
        }
    }

    /// Run a pairing step within each pair of paired parents and, unless
    /// `parents_only`, then over everything still unpaired.
    fn step(
        &self,
        unpaired_a: Vec<usize>,
        unpaired_b: Vec<usize>,
        parent_a: &dyn Fn(usize) -> Parent,
        parent_b: &dyn Fn(usize) -> Parent,
        run: &StepRun<'_>,
        parents_only: bool,
    ) -> Vec<(usize, usize)> {
        let mut under: HashMap<Parent, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for &item in &unpaired_a {
            if let Some(partner) = self.parent_partner(parent_a(item)) {
                under.entry(partner).or_default().0.push(item);
            }
        }
        for &item in &unpaired_b {
            under.entry(parent_b(item)).or_default().1.push(item);
        }
        let mut pairs = Vec::new();
        let mut taken_a = std::collections::HashSet::new();
        let mut taken_b = std::collections::HashSet::new();
        let mut parents: Vec<Parent> = under.keys().copied().collect();
        // Visit order cannot change the result. Each item sits under exactly
        // one parent, so the per-parent runs see disjoint items, and a run
        // reads only the state from before this step; sorting just keeps the
        // output deterministic.
        parents.sort_unstable();
        for parent in parents {
            let (left, right) = &under[&parent];
            if left.is_empty() || right.is_empty() {
                continue;
            }
            let parent_in_a = parent_a(left[0]);
            for (x, y) in run(left, right, Some((parent_in_a, parent))) {
                taken_a.insert(x);
                taken_b.insert(y);
                pairs.push((x, y));
            }
        }
        if parents_only {
            return pairs;
        }
        let rest_a: Vec<usize> = unpaired_a
            .into_iter()
            .filter(|x| !taken_a.contains(x))
            .collect();
        let rest_b: Vec<usize> = unpaired_b
            .into_iter()
            .filter(|y| !taken_b.contains(y))
            .collect();
        pairs.extend(run(&rest_a, &rest_b, None));
        pairs
    }
}

/// Pair two versions of a map.
pub(crate) fn pair(a: &Index<'_>, b: &Index<'_>) -> Pairs {
    let mut pairing = Pairing {
        a,
        b,
        pairs: Pairs::none(a, b),
    };
    pair_containers(&mut pairing);
    pair_entities(&mut pairing);
    pair_brushes(&mut pairing);
    pairing.pairs
}

/// `pairs`, which pairs the groups and layers of two versions, with their
/// entities paired too, by the steps of [`pair`].
pub(crate) fn with_entities(a: &Index<'_>, b: &Index<'_>, pairs: Pairs) -> Pairs {
    let mut pairing = Pairing { a, b, pairs };
    pair_entities(&mut pairing);
    pairing.pairs
}

/// [`with_entities`], for the brushes of two versions whose entities are
/// paired.
pub(crate) fn with_brushes(a: &Index<'_>, b: &Index<'_>, pairs: Pairs) -> Pairs {
    let mut pairing = Pairing { a, b, pairs };
    pair_brushes(&mut pairing);
    pairing.pairs
}

/// Run the step list over one kind of item. Identity steps run parents-first,
/// then map-wide, each before the next. The remaining steps pair by place and
/// run parents-first all together before any runs map-wide, so a twin found in
/// its own parent is never taken by a stranger that only shares its place,
/// while one that only changed parent still pairs by content.
fn run_schedule(
    pairing: &mut Pairing<'_, '_>,
    identity_steps: usize,
    steps: &[Box<StepRun<'_>>],
    parent_a: &dyn Fn(usize) -> Parent,
    parent_b: &dyn Fn(usize) -> Parent,
    matches: impl Fn(&Pairs) -> &Matches,
    matches_mut: impl Fn(&mut Pairs) -> &mut Matches,
) {
    let schedule = (0..identity_steps)
        .map(|step| (step, false))
        .chain((identity_steps..steps.len()).map(|step| (step, true)))
        .chain((identity_steps..steps.len()).map(|step| (step, false)));
    for (step, parents_only) in schedule {
        let found = pairing.step(
            matches(&pairing.pairs).unpaired_a(),
            matches(&pairing.pairs).unpaired_b(),
            parent_a,
            parent_b,
            steps[step].as_ref(),
            parents_only,
        );
        for (x, y) in found {
            matches_mut(&mut pairing.pairs).join(x, y);
        }
    }
}

/// An entity's parent: its innermost group, else its layer.
fn entity_parent(index: &Index<'_>, entity: usize) -> Parent {
    container_parent(index.view.entities[entity].container)
}

/// A brush's parent: its brush entity, else its innermost group, else its
/// layer.
fn brush_parent(index: &Index<'_>, brush: usize) -> Parent {
    let held = &index.view.brushes[brush];
    match held.owner {
        Owner::Entity(entity) => Parent::Entity(entity),
        Owner::World => container_parent(held.container),
    }
}

fn pair_brushes(pairing: &mut Pairing<'_, '_>) {
    let (a, b) = (pairing.a, pairing.b);
    let parent_a = |brush: usize| brush_parent(a, brush);
    let parent_b = |brush: usize| brush_parent(b, brush);
    let content_a: Vec<String> = (0..a.view.brushes.len())
        .map(|x| content::brush_content(a, x))
        .collect();
    let content_b: Vec<String> = (0..b.view.brushes.len())
        .map(|x| content::brush_content(b, x))
        .collect();
    type Run<'r> =
        Box<dyn Fn(&[usize], &[usize], Option<(Parent, Parent)>) -> Vec<(usize, usize)> + 'r>;
    let steps: Vec<Run<'_>> = vec![
        Box::new(|left: &[usize], right: &[usize], _| {
            by_key(
                left,
                right,
                |x| Some(content_a[x].clone()),
                |x| Some(content_b[x].clone()),
                true,
            )
        }),
        Box::new(|left: &[usize], right: &[usize], _| {
            by_key(
                left,
                right,
                |x| Some(content::bounds_text(&a.view.brushes[x].bounds)),
                |x| Some(content::bounds_text(&b.view.brushes[x].bounds)),
                false,
            )
        }),
        Box::new(|left: &[usize], right: &[usize], _| {
            translated(
                left,
                right,
                |x| content::brush_shape(a, x, a.view.brushes[x].bounds.min),
                |x| content::brush_shape(b, x, b.view.brushes[x].bounds.min),
                |x| a.view.brushes[x].bounds.min,
                |x| b.view.brushes[x].bounds.min,
            )
        }),
    ];
    run_schedule(
        pairing,
        1,
        &steps,
        &parent_a,
        &parent_b,
        |pairs| &pairs.brushes,
        |pairs| &mut pairs.brushes,
    );
}
