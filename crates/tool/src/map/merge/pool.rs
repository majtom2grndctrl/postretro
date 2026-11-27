//! Merging to a fixpoint inside one entity, or inside the matching entities
//! of every instance of a linked group at once.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashMap;

use super::rule::{FaceSource, Shape, join};
use crate::map::geometry::Plane;

/// What became of one brush of the entity.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Fate {
    Unchanged,
    /// Absorbed others: its faces are now these, in order.
    Rewritten(Vec<FaceSource>),
    /// Absorbed into an earlier brush.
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
    /// `fates[instance][slot]`. Instances share every fate but the face
    /// lines a rewritten brush names, which are each instance's own.
    fates: Vec<Vec<Fate>>,
}

/// A plane rounded to a grid coarse enough that one plane computed from two
/// brushes' points lands in one cell, or in a neighbouring distance cell.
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
            fates: Vec::new(),
        };
        pool.fates = vec![vec![Fate::Unchanged; slots]; pool.instances.len()];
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
        let instances = self.instances.iter_mut().zip(&mut self.fates);
        for ((instance, fates), (_, shape)) in instances.zip(joined) {
            fates[low] = Fate::Rewritten(shape.sources.clone());
            fates[high] = Fate::Removed;
            instance[low] = Some(shape);
            instance[high] = None;
        }
        self.index(low);
        true
    }

    /// Merge until no pair merges. Brushes are visited in file order and
    /// candidates in file order, so the result depends on the file alone;
    /// the earlier brush of a pair survives and keeps its place.
    ///
    /// Returns one fate per brush for each instance.
    pub(crate) fn merge(mut self) -> Vec<Vec<Fate>> {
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
                return self.fates;
            }
        }
    }
}
