//! The lock test: an edit may not add, change or remove anything in a
//! locked region. Membership is the read surface's rule — positive-volume
//! overlap with a region brush, or an origin inside or on one — and it
//! fails closed: a brush that is not a closed solid counts by the bounds of
//! its face points, on either side of the test.
//!
//! `--force-lock` lifts the membership test, never the region clauses: a
//! locked region's own entities and brushes, and a locked region's name,
//! stay out of reach, and no run writes `locked`.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use crate::map::geometry::{Hull, ON_PLANE_EPSILON};
use crate::map::index::Index;
use crate::map::view::{Bounds, ObjectId, Owner};

/// How far a flat box is thickened so it still meets what it lies in.
const FLAT_SLACK: f64 = ON_PLANE_EPSILON * 10.0;

/// The locked regions of the map as read. Nothing a run may do changes
/// them, so the test reads them once.
pub(crate) struct Locks {
    regions: Vec<Locked>,
}

struct Locked {
    /// Index into `Meta::regions`.
    region: usize,
    /// Its name, or its descriptor when it has none.
    label: String,
    /// Each region brush's solid; one that is not closed stands as the box
    /// of its face points, with its descriptor.
    shapes: Vec<(Hull, Option<String>)>,
}

/// An object found in a locked region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) region: String,
    /// The region brush that is not a closed solid and was counted by its
    /// face points' bounds, when only such a brush made the hit.
    pub(crate) open_brush: Option<String>,
}

impl std::fmt::Display for Hit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "locked region `{}`", self.region)?;
        if let Some(brush) = &self.open_brush {
            write!(
                formatter,
                " (through {brush}, not a closed solid, counted by its face points' bounds)"
            )?;
        }
        Ok(())
    }
}

/// A box as a hull, thickened on any axis where it is flat.
fn box_hull(bounds: &Bounds) -> Option<Hull> {
    let (mut min, mut max) = (bounds.min, bounds.max);
    for axis in 0..3 {
        if max[axis] - min[axis] < FLAT_SLACK {
            min[axis] -= FLAT_SLACK;
            max[axis] += FLAT_SLACK;
        }
    }
    Hull::of_box(min, max)
}

/// A brush's solid, or the box of its face points when it has none.
pub(crate) fn brush_shape(index: &Index<'_>, brush: usize) -> Option<Hull> {
    let view = &index.view.brushes[brush];
    view.hull.cloned().or_else(|| box_hull(&view.bounds))
}

/// A working-tree brush's solid, or the box of its face points when it has
/// none: its shape for the lock test after an edit moved it.
pub(crate) fn shape_of(brush: &crate::map::document::Brush) -> Option<Hull> {
    shape_of_faces(&brush.faces)
}

/// [`shape_of`] for face lines not yet in a brush: a planned new brush.
pub(crate) fn shape_of_faces(faces: &[crate::map::document::Face]) -> Option<Hull> {
    let planes: Vec<Option<crate::map::geometry::Plane>> = faces
        .iter()
        .map(|face| crate::map::geometry::Plane::from_points(&face.points))
        .collect();
    Hull::of(&planes).or_else(|| {
        let points = faces.iter().flat_map(|face| face.points);
        box_hull(&Bounds::of_points(points)?)
    })
}

impl Locks {
    pub(crate) fn of(index: &Index<'_>) -> Self {
        let view = &index.view;
        let regions = index
            .meta
            .regions
            .iter()
            .enumerate()
            .filter(|(_, region)| region.locked)
            .map(|(number, region)| Locked {
                region: number,
                label: region
                    .name
                    .clone()
                    .unwrap_or_else(|| index.descriptor(region.object).to_string()),
                shapes: region
                    .entities
                    .iter()
                    .flat_map(|&entity| view.entities[entity].brushes.clone())
                    .filter_map(|brush| {
                        let held = &view.brushes[brush];
                        match held.hull {
                            Some(hull) => Some((hull.clone(), None)),
                            None => box_hull(&held.bounds).map(|hull| {
                                (
                                    hull,
                                    Some(index.descriptor(ObjectId::Brush(brush)).to_string()),
                                )
                            }),
                        }
                    })
                    .collect(),
            })
            .collect();
        Self { regions }
    }

    fn hits(&self, meets: impl Fn(&Hull) -> bool, own: Option<usize>) -> Vec<Hit> {
        let mut hits = Vec::new();
        for locked in &self.regions {
            if Some(locked.region) == own {
                continue;
            }
            let met: Vec<&Option<String>> = locked
                .shapes
                .iter()
                .filter(|(hull, _)| meets(hull))
                .map(|(_, open)| open)
                .collect();
            if met.is_empty() {
                continue;
            }
            hits.push(Hit {
                region: locked.label.clone(),
                open_brush: if met.iter().any(|open| open.is_none()) {
                    None
                } else {
                    met[0].clone()
                },
            });
        }
        hits
    }

    /// The locked regions a point entity at `origin` is in: inside a region
    /// brush or on its surface.
    pub(crate) fn point(&self, origin: DVec3) -> Vec<Hit> {
        self.hits(|hull| hull.holds(origin), None)
    }

    /// The locked regions `shape` shares positive volume with.
    pub(crate) fn solid(&self, shape: &Hull) -> Vec<Hit> {
        self.hits(|hull| hull.overlaps(shape), None)
    }

    /// The locked regions `object` is in, as read. A group is in every
    /// region any member is in, at any depth; a region's own brushes are
    /// never counted against itself.
    pub(crate) fn object(&self, index: &Index<'_>, object: ObjectId) -> Vec<Hit> {
        if self.regions.is_empty() {
            return Vec::new();
        }
        let view = &index.view;
        let mut hits = Vec::new();
        let mut add = |found: Vec<Hit>| {
            for hit in found {
                if !hits.contains(&hit) {
                    hits.push(hit);
                }
            }
        };
        let brush = |brush: usize| {
            let own = match view.brushes[brush].owner {
                Owner::Entity(entity) => index.meta.region_of_entity(entity),
                Owner::World => None,
            };
            brush_shape(index, brush)
                .map(|shape| self.hits(|hull| hull.overlaps(&shape), own))
                .unwrap_or_default()
        };
        let entity = |entity: usize| match view.entities[entity].origin {
            Some(origin) => self.point(origin),
            None => view.entities[entity]
                .brushes
                .clone()
                .flat_map(brush)
                .collect(),
        };
        match object {
            ObjectId::Worldspawn | ObjectId::Layer(_) => {}
            ObjectId::Entity(number) => add(entity(number)),
            ObjectId::Brush(number) => add(brush(number)),
            ObjectId::Face(face) => add(brush(view.faces[face].brush)),
            ObjectId::Region(region) => {
                for &number in &index.meta.regions[region].entities {
                    add(entity(number));
                }
            }
            ObjectId::Group(group) => {
                for number in 0..view.entities.len() {
                    if index.contains(group, ObjectId::Entity(number)) {
                        add(entity(number));
                    }
                }
                for (number, held) in view.brushes.iter().enumerate() {
                    if held.owner == Owner::World && index.contains(group, ObjectId::Brush(number))
                    {
                        add(brush(number));
                    }
                }
            }
        }
        hits
    }

    /// The locked region `object` belongs to as one of its own entities or
    /// brushes, or holds as a group member. `--force-lock` never lifts it.
    pub(crate) fn own(&self, index: &Index<'_>, object: ObjectId) -> Option<String> {
        let view = &index.view;
        let entity_region = |entity: usize| {
            let region = index.meta.region_of_entity(entity)?;
            self.regions
                .iter()
                .find(|locked| locked.region == region)
                .map(|locked| locked.label.clone())
        };
        let brush_region = |brush: usize| match view.brushes[brush].owner {
            Owner::Entity(entity) => entity_region(entity),
            Owner::World => None,
        };
        match object {
            ObjectId::Entity(entity) => entity_region(entity),
            ObjectId::Brush(brush) => brush_region(brush),
            ObjectId::Face(face) => brush_region(view.faces[face].brush),
            ObjectId::Region(region) => self
                .regions
                .iter()
                .find(|locked| locked.region == region)
                .map(|locked| locked.label.clone()),
            ObjectId::Group(group) => (0..view.entities.len())
                .filter(|&entity| index.contains(group, ObjectId::Entity(entity)))
                .find_map(entity_region),
            ObjectId::Worldspawn | ObjectId::Layer(_) => None,
        }
    }

    /// Whether `name` is a locked region's name, which no `map_region` the
    /// run writes may take.
    pub(crate) fn names_locked(&self, index: &Index<'_>, name: &str) -> bool {
        self.regions
            .iter()
            .any(|locked| index.meta.regions[locked.region].name.as_deref() == Some(name))
    }
}
