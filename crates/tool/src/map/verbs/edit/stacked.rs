//! The exact-duplicate refusal: a copy equal to another object in kind,
//! keys and place stacks on it, where nothing in the map tells the two
//! apart. A rerun of a `clone` would do it to every copy.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};
use std::mem::{Discriminant, discriminant};

use glam::DVec3;

use super::Session;
use super::copies::{Copied, Copier};
use super::face_carry;
use crate::map::document::{Entity, NodeId};
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::edit::report::objects;
use crate::map::edit::transform::centres;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::{Bounds, Container, Group, ObjectId, Owner, View};

/// How far apart two objects, points or planes at one place may lie:
/// TrenchBroom writes a coordinate this near a whole number as that number.
const SAME_PLACE: f64 = 0.001;
/// How far apart the unit normals of one plane may lie.
const SAME_NORMAL: f64 = 1e-6;

/// Refuse each copy `copier` made that exactly duplicates another object of
/// the result, one line per object copied: its first such copy, and what
/// that lands on.
pub(super) fn refuse(session: &mut Session<'_>, copier: &Copier<'_>, sizes: &TextureSizes) {
    let view = View::of(&session.run.doc);
    let placed = objects(&view);
    let mut nodes: Vec<(ObjectId, NodeId)> = placed
        .iter()
        .map(|(&node, &object)| (object, node))
        .collect();
    // An object as read is named before a copy.
    nodes.sort_unstable_by_key(|&(_, node)| node);
    let compare = Compare { view: &view, sizes };
    let mut cells: HashMap<Cell, Vec<(ObjectId, NodeId)>> = HashMap::new();
    for &(object, node) in &nodes {
        if let Some(corner) = compare.corner(object) {
            let cell = (discriminant(&object), corner.map(whole));
            cells.entry(cell).or_default().push((object, node));
        }
    }
    let mut said = HashSet::new();
    let mut problems = Vec::new();
    for node in &copier.outermost {
        let Copied { number, source, .. } = copier.copies[node];
        if said.contains(&source) {
            continue;
        }
        let Some(&copy) = placed.get(node) else {
            continue;
        };
        let Some(corner) = compare.corner(copy) else {
            continue;
        };
        let other = cells_near(discriminant(&copy), corner)
            .iter()
            .filter_map(|cell| cells.get(cell))
            .flatten()
            .filter(|&&(object, other)| other != *node && compare.same(copy, object))
            .map(|(_, other)| other)
            .min();
        let Some(other) = other else {
            continue;
        };
        said.insert(source);
        let other = match copier.copies.get(other) {
            Some(copied) => copied.named(session),
            None => session.describe(copier.read_object(*other)),
        };
        problems.push(format!(
            "copy {number} of {} would exactly duplicate {other}: same keys, same place",
            session.describe(source)
        ));
    }
    session.problems.append(&mut problems);
}

/// A kind of object, and the unit cube its least corner is in: what stands
/// on a copy is in the copy's own cell or, within [`SAME_PLACE`], beside it.
type Cell = (Discriminant<ObjectId>, Option<[i64; 3]>);

fn whole(corner: DVec3) -> [i64; 3] {
    corner.to_array().map(|value| value.floor() as i64)
}

/// The cells an object of `kind` may be in to stand where one with least
/// corner `corner` does, each once.
fn cells_near(kind: Discriminant<ObjectId>, corner: Option<DVec3>) -> Vec<Cell> {
    let Some(corner) = corner else {
        return vec![(kind, None)];
    };
    let (low, high) = (whole(corner - SAME_PLACE), whole(corner + SAME_PLACE));
    let along = |axis: usize| low[axis]..=high[axis];
    along(0)
        .flat_map(|x| along(1).flat_map(move |y| along(2).map(move |z| [x, y, z])))
        .map(|cell| (kind, Some(cell)))
        .collect()
}

struct Compare<'v> {
    view: &'v View<'v>,
    sizes: &'v TextureSizes,
}

impl Compare<'_> {
    /// The least corner of `object`'s bounds, `Some(None)` for a group with
    /// nothing in it. `None` for what no copy is compared with.
    fn corner(&self, object: ObjectId) -> Option<Option<DVec3>> {
        match object {
            ObjectId::Entity(entity) => Some(Some(self.view.entities[entity].bounds.min)),
            ObjectId::Brush(brush) => Some(Some(self.view.brushes[brush].bounds.min)),
            ObjectId::Group(group) => Some(self.view.groups[group].bounds.map(|held| held.min)),
            _ => None,
        }
    }

    /// Whether two objects are alike in kind, class, keys and place. The
    /// `_tb_*` keys say where an object sits in TrenchBroom's tree, not what
    /// it is.
    fn same(&self, a: ObjectId, b: ObjectId) -> bool {
        match (a, b) {
            (ObjectId::Entity(a), ObjectId::Entity(b)) => self.entities(a, b),
            (ObjectId::Brush(a), ObjectId::Brush(b)) => {
                let world = |brush: usize| self.view.brushes[brush].owner == Owner::World;
                world(a) && world(b) && self.brushes(a, b)
            }
            (ObjectId::Group(a), ObjectId::Group(b)) => self.groups(a, b),
            _ => false,
        }
    }

    fn entities(&self, a: usize, b: usize) -> bool {
        let (one, other) = (&self.view.entities[a], &self.view.entities[b]);
        if !near(&one.bounds, &other.bounds) {
            return false;
        }
        let point = match (one.origin, other.origin) {
            (Some(one), Some(other)) if apart(one, other) <= SAME_PLACE => true,
            (None, None) => false,
            _ => return false,
        };
        keys(self.view.entity(a), point) == keys(self.view.entity(b), point)
            && one_for_one(
                &one.brushes.clone().collect::<Vec<_>>(),
                &other.brushes.clone().collect::<Vec<_>>(),
                |a, b| self.brushes(a, b),
            )
    }

    fn brushes(&self, a: usize, b: usize) -> bool {
        let (one, other) = (&self.view.brushes[a], &self.view.brushes[b]);
        if !near(&one.bounds, &other.bounds) {
            return false;
        }
        let faces = |brush: usize| {
            let (entity, held) = self.view.brushes[brush].source;
            &self.view.document.entities[entity].brushes[held].faces
        };
        let (ours, theirs) = (faces(a), faces(b));
        let (our_centres, their_centres) = (centres(ours), centres(theirs));
        one_for_one(
            &one.faces.clone().collect::<Vec<_>>(),
            &other.faces.clone().collect::<Vec<_>>(),
            |a, b| {
                let planes = (self.view.plane(a), self.view.plane(b));
                let (a, b) = (&self.view.faces[a], &self.view.faces[b]);
                let same_plane = match planes {
                    (Some(a), Some(b)) => {
                        apart(a.normal, b.normal) <= SAME_NORMAL
                            && (a.distance - b.distance).abs() <= SAME_PLACE
                    }
                    // Three points on a line state no plane.
                    (None, None) => {
                        let points = ours[a.line].points.iter().zip(&theirs[b.line].points);
                        points.into_iter().all(|(&a, &b)| apart(a, b) <= SAME_PLACE)
                    }
                    _ => false,
                };
                same_plane
                    && face_carry::alike(
                        (&ours[a.line], our_centres[a.line]),
                        (&theirs[b.line], their_centres[b.line]),
                        self.sizes,
                    )
            },
        )
    }

    fn groups(&self, a: usize, b: usize) -> bool {
        let (one, other) = (&self.view.groups[a], &self.view.groups[b]);
        let place = match (&one.bounds, &other.bounds) {
            (Some(one), Some(other)) => near(one, other),
            // Nothing in it says where an empty group stands but this.
            (None, None) => {
                let stands = |held: &Group| {
                    self.view.document.entities[held.source].property(TRANSFORMATION_KEY)
                };
                stands(one) == stands(other)
            }
            _ => false,
        };
        place
            && one.name == other.name
            && one_for_one(&self.members(a), &self.members(b), |a, b| self.same(a, b))
    }

    /// The objects directly in group `group`.
    fn members(&self, group: usize) -> Vec<ObjectId> {
        let inside = |container: Container| container == Container::Group(group);
        let entities = self.view.entities.iter().enumerate();
        let brushes = self.view.brushes.iter().enumerate();
        entities
            .filter(|(_, held)| inside(held.container))
            .map(|(entity, _)| ObjectId::Entity(entity))
            .chain(
                brushes
                    .filter(|(_, held)| held.owner == Owner::World && inside(held.container))
                    .map(|(brush, _)| ObjectId::Brush(brush)),
            )
            .chain(
                self.view.groups[group]
                    .children
                    .iter()
                    .map(|&child| ObjectId::Group(child)),
            )
            .collect()
    }
}

/// `entity`'s keys in name order without TrenchBroom's own, and without the
/// `origin` of a point entity, whose place is compared as a point.
fn keys(entity: &Entity, point: bool) -> Vec<(&str, &str)> {
    let mut keys: Vec<(&str, &str)> = entity
        .properties
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .filter(|(key, _)| !key.starts_with("_tb_") && !(point && *key == "origin"))
        .collect();
    keys.sort_unstable();
    keys
}

/// Whether `ours` and `theirs` pair off, each with one that is the `same`.
fn one_for_one<T: Copy>(ours: &[T], theirs: &[T], same: impl Fn(T, T) -> bool) -> bool {
    let mut left = theirs.to_vec();
    ours.len() == theirs.len()
        && ours.iter().all(|&one| {
            let found = left.iter().position(|&other| same(one, other));
            found.map(|at| left.swap_remove(at)).is_some()
        })
}

fn apart(a: DVec3, b: DVec3) -> f64 {
    (a - b).abs().max_element()
}

fn near(a: &Bounds, b: &Bounds) -> bool {
    apart(a.min, b.min) <= SAME_PLACE && apart(a.max, b.max) <= SAME_PLACE
}
