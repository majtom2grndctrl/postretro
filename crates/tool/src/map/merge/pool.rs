//! Merging to a fixpoint inside one entity, or inside the matching entities
//! of every instance of a linked group at once.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashMap;

use super::rule::{Shape, join};
use crate::map::geometry::Plane;

/// What became of one brush of the entity.
#[derive(Debug, Clone)]
pub(crate) enum Fate<'a> {
    Unchanged,
    /// Absorbed others: it is now this shape, whose faces name the lines
    /// they came from.
    Rewritten(Shape<'a>),
    /// Absorbed into an earlier brush.
    Removed,
}

impl Fate<'_> {
    pub(crate) fn is_removed(&self) -> bool {
        matches!(self, Self::Removed)
    }
}

/// A slot's fate while merging; every instance shares it.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Unchanged,
    Rewritten,
    Removed,
}

/// The brushes of one entity, in file order. With several instances, slot
/// `n` of each is the same brush of a linked group with its faces in the
/// same order, and a merge happens only when it is the same merge in all of
/// them.
pub(crate) struct Pool<'a> {
    /// `instances[instance][slot]`; `None` for a brush that takes no part.
    instances: Vec<Vec<Option<Shape<'a>>>>,
    /// Slots of the first instance by the plane a face lies on.
    by_plane: HashMap<PlaneKey, Vec<usize>>,
    /// One per slot.
    marks: Vec<Mark>,
}

/// A plane rounded to a grid, to find brushes that may abut without trying
/// every pair. Two abutting faces differ by up to the coplanar tolerance, so
/// their distances land in one cell or in neighbours, and the lookup probes
/// both neighbours. Their normals almost always land in one cell; a
/// component within the tolerance of a cell edge can fall either side, and
/// that pair is then never tried. Such a miss only loses a merge. It depends
/// on the two planes' numbers alone, which a merge copies through unchanged,
/// so a later run misses the same pair: a second run still changes nothing.
type PlaneKey = ([i64; 3], i64);

const NORMAL_CELLS: f64 = 1_000.0;
const DISTANCE_CELLS: f64 = 8.0;

fn plane_key(plane: &Plane) -> PlaneKey {
    let normal = (plane.normal * NORMAL_CELLS).round();
    (
        [normal.x as i64, normal.y as i64, normal.z as i64],
        (plane.distance * DISTANCE_CELLS).round() as i64,
    )
}

impl<'a> Pool<'a> {
    /// `instances` must be equally long. A slot that is not a shape in
    /// every instance takes no part in any.
    pub(crate) fn new(mut instances: Vec<Vec<Option<Shape<'a>>>>) -> Self {
        let slots = instances.first().map_or(0, Vec::len);
        debug_assert!(instances.iter().all(|instance| instance.len() == slots));
        for slot in 0..slots {
            if instances.iter().any(|instance| instance[slot].is_none()) {
                for instance in &mut instances {
                    instance[slot] = None;
                }
            }
        }
        let mut pool = Self {
            instances,
            by_plane: HashMap::new(),
            marks: vec![Mark::Unchanged; slots],
        };
        for slot in 0..slots {
            pool.index(slot);
        }
        pool
    }

    fn index(&mut self, slot: usize) {
        let Some(shape) = self
            .instances
            .first()
            .and_then(|first| first[slot].as_ref())
        else {
            return;
        };
        for plane in &shape.solid.planes {
            let slots = self.by_plane.entry(plane_key(plane)).or_default();
            if slots.last() != Some(&slot) {
                slots.push(slot);
            }
        }
    }

    /// Live slots with a face back to back with one of `slot`'s, ascending.
    /// May name slots that no longer qualify; the rule decides.
    fn candidates(&self, slot: usize) -> Vec<usize> {
        let Some(shape) = self.instances[0][slot].as_ref() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for plane in &shape.solid.planes {
            let (normal, distance) = plane_key(&Plane {
                normal: -plane.normal,
                distance: -plane.distance,
            });
            for near in distance - 1..=distance + 1 {
                if let Some(slots) = self.by_plane.get(&(normal, near)) {
                    found.extend(
                        slots
                            .iter()
                            .copied()
                            .filter(|&other| other != slot && self.instances[0][other].is_some()),
                    );
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Join `high` into `low` when every instance joins them the same way.
    fn try_join(&mut self, low: usize, high: usize) -> bool {
        let mut joined = Vec::with_capacity(self.instances.len());
        for instance in &self.instances {
            let (Some(first), Some(second)) = (&instance[low], &instance[high]) else {
                return false;
            };
            let Some(result) = join(first, second) else {
                return false;
            };
            joined.push(result);
        }
        if joined.iter().any(|(how, _)| *how != joined[0].0) {
            return false;
        }
        for (instance, (_, shape)) in self.instances.iter_mut().zip(joined) {
            instance[low] = Some(shape);
            instance[high] = None;
        }
        self.marks[low] = Mark::Rewritten;
        self.marks[high] = Mark::Removed;
        self.index(low);
        true
    }

    /// Merge until no pair merges. Brushes are visited in file order and
    /// candidates in file order, so the result depends on the file alone;
    /// the earlier brush of a pair survives and keeps its place.
    ///
    /// Returns one fate per brush for each instance. Instances share every
    /// fate but the shape of a rewritten brush, whose face lines are each
    /// instance's own.
    pub(crate) fn merge(mut self) -> Vec<Vec<Fate<'a>>> {
        let slots = self.instances.first().map_or(0, Vec::len);
        loop {
            let mut merged_any = false;
            for slot in 0..slots {
                // A brush that grew may now meet others: look again.
                'grow: loop {
                    for other in self.candidates(slot) {
                        if self.try_join(slot.min(other), slot.max(other)) {
                            merged_any = true;
                            continue 'grow;
                        }
                    }
                    break;
                }
            }
            if !merged_any {
                break;
            }
        }
        let marks = self.marks;
        self.instances
            .into_iter()
            .map(|instance| {
                instance
                    .into_iter()
                    .zip(&marks)
                    .map(|(shape, mark)| match (mark, shape) {
                        (Mark::Rewritten, Some(shape)) => Fate::Rewritten(shape),
                        (Mark::Removed, _) => Fate::Removed,
                        _ => Fate::Unchanged,
                    })
                    .collect()
            })
            .collect()
    }
}
