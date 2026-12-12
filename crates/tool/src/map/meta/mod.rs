//! Map metadata authors write for tooling: regions (`map_region`), their
//! locks, and notes (`map_note`). Membership is by positive volume: an
//! object is in a region when its own solid overlaps a region brush.
//!
//! See: context/lib/build_pipeline.md §Map editing

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use glam::DVec3;

use crate::map::view::{Bounds, ObjectId, Owner, View};

pub(crate) const REGION_CLASS: &str = "map_region";
pub(crate) const NOTE_CLASS: &str = "map_note";
const LOCKED_KEY: &str = "locked";
pub(crate) const NAME_KEY: &str = "name";

/// One region: a lone `map_region`, or every `map_region` sharing a name.
#[derive(Debug)]
pub(crate) struct Region {
    /// View entity indices, file order.
    pub(crate) entities: Vec<usize>,
    /// `None` for a `map_region` with no name or an empty one.
    pub(crate) name: Option<String>,
    /// Any of its entities says `locked "1"`. The edit verbs refuse to
    /// change what lies in it (`edit::lock`).
    pub(crate) locked: bool,
    /// What stands for it: the entity when it is alone, else
    /// [`ObjectId::Region`].
    pub(crate) object: ObjectId,
    pub(crate) bounds: Bounds,
}

#[derive(Debug, Default)]
pub(crate) struct Meta {
    /// File order of each region's first entity.
    pub(crate) regions: Vec<Region>,
    /// View entity indices of `map_note`s, file order.
    pub(crate) notes: Vec<usize>,
    /// Regions each brush is in, by region index.
    brush_regions: Vec<Vec<usize>>,
    /// Regions each entity is in.
    entity_regions: Vec<Vec<usize>>,
    /// The region a `map_region` entity belongs to.
    region_of_entity: HashMap<usize, usize>,
    by_name: HashMap<String, usize>,
}

impl Meta {
    pub(crate) fn of(view: &View<'_>) -> Self {
        let mut meta = Self::default();
        let mut by_name = std::mem::take(&mut meta.by_name);
        for index in 0..view.entities.len() {
            let entity = view.entity(index);
            match entity.classname() {
                NOTE_CLASS => meta.notes.push(index),
                REGION_CLASS => {
                    let name = entity
                        .property(NAME_KEY)
                        .filter(|name| !name.is_empty())
                        .map(str::to_string);
                    let locked = entity.property(LOCKED_KEY).map(str::trim) == Some("1");
                    let bounds = view.entities[index].bounds;
                    let existing = name.as_ref().and_then(|name| by_name.get(name).copied());
                    let region = match existing {
                        Some(region) => {
                            let held = &mut meta.regions[region];
                            held.entities.push(index);
                            held.locked |= locked;
                            held.bounds = held.bounds.union(bounds);
                            held.object = ObjectId::Region(region);
                            region
                        }
                        None => {
                            let region = meta.regions.len();
                            if let Some(name) = &name {
                                by_name.insert(name.clone(), region);
                            }
                            meta.regions.push(Region {
                                entities: vec![index],
                                name,
                                locked,
                                object: ObjectId::Entity(index),
                                bounds,
                            });
                            region
                        }
                    };
                    meta.region_of_entity.insert(index, region);
                }
                _ => {}
            }
        }

        meta.by_name = by_name;

        // Each region's brushes that bound a solid.
        let region_brushes: Vec<Vec<usize>> = meta
            .regions
            .iter()
            .map(|region| {
                region
                    .entities
                    .iter()
                    .flat_map(|&entity| view.entities[entity].brushes.clone())
                    .filter(|&brush| view.brushes[brush].hull.is_some())
                    .collect()
            })
            .collect();

        meta.brush_regions = view
            .brushes
            .iter()
            .map(|brush| {
                let Some(hull) = &brush.hull else {
                    return Vec::new();
                };
                let own = match brush.owner {
                    Owner::Entity(entity) => meta.region_of_entity.get(&entity).copied(),
                    Owner::World => None,
                };
                (0..meta.regions.len())
                    .filter(|&region| Some(region) != own)
                    .filter(|&region| overlap(&brush.bounds, &meta.regions[region].bounds))
                    .filter(|&region| {
                        region_brushes[region].iter().any(|&other| {
                            let theirs = &view.brushes[other];
                            overlap(&brush.bounds, &theirs.bounds)
                                && hull.overlaps(theirs.hull.as_ref().expect("filtered to solids"))
                        })
                    })
                    .collect()
            })
            .collect();

        meta.entity_regions = (0..view.entities.len())
            .map(|index| {
                let entity = &view.entities[index];
                let own = meta.region_of_entity.get(&index).copied();
                match entity.origin {
                    Some(origin) => (0..meta.regions.len())
                        .filter(|&region| Some(region) != own)
                        .filter(|&region| {
                            region_brushes[region].iter().any(|&brush| {
                                view.brushes[brush]
                                    .hull
                                    .as_ref()
                                    .is_some_and(|hull| hull.holds(origin))
                            })
                        })
                        .collect(),
                    None => {
                        let mut regions: Vec<usize> = entity
                            .brushes
                            .clone()
                            .flat_map(|brush| meta.brush_regions[brush].iter().copied())
                            .filter(|&region| Some(region) != own)
                            .collect();
                        regions.sort_unstable();
                        regions.dedup();
                        regions
                    }
                }
            })
            .collect();
        meta
    }

    /// The region named `name`.
    pub(crate) fn region_named(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    /// The region a `map_region` entity belongs to.
    pub(crate) fn region_of_entity(&self, entity: usize) -> Option<usize> {
        self.region_of_entity.get(&entity).copied()
    }

    /// The region `object` stands for, if it is one.
    pub(crate) fn region_for(&self, object: ObjectId) -> Option<usize> {
        match object {
            ObjectId::Region(region) => Some(region),
            ObjectId::Entity(entity) => self
                .region_of_entity
                .get(&entity)
                .copied()
                .filter(|&region| self.regions[region].object == object),
            _ => None,
        }
    }

    /// The regions `object` is in, by index, ascending. Worldspawn, groups
    /// and layers are never in one; their members are.
    pub(crate) fn regions_of(&self, view: &View<'_>, object: ObjectId) -> Vec<usize> {
        match object {
            ObjectId::Entity(entity) => self.entity_regions[entity].clone(),
            ObjectId::Brush(brush) => self.brush_regions[brush].clone(),
            ObjectId::Face(face) => self.brush_regions[view.faces[face].brush].clone(),
            ObjectId::Region(region) => {
                let mut regions: Vec<usize> = self.regions[region]
                    .entities
                    .iter()
                    .flat_map(|&entity| self.entity_regions[entity].iter().copied())
                    .filter(|&other| other != region)
                    .collect();
                regions.sort_unstable();
                regions.dedup();
                regions
            }
            ObjectId::Worldspawn | ObjectId::Group(_) | ObjectId::Layer(_) => Vec::new(),
        }
    }

    /// The regions whose solid holds `point`, by index, ascending: the rule
    /// a point entity's origin follows.
    pub(crate) fn regions_holding(&self, view: &View<'_>, point: DVec3) -> Vec<usize> {
        (0..self.regions.len())
            .filter(|&region| {
                self.regions[region]
                    .entities
                    .iter()
                    .flat_map(|&entity| view.entities[entity].brushes.clone())
                    .any(|brush| {
                        view.brushes[brush]
                            .hull
                            .as_ref()
                            .is_some_and(|hull| hull.holds(point))
                    })
            })
            .collect()
    }

    /// The objects standing for regions that several entities form.
    pub(crate) fn region_objects(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.regions
            .iter()
            .map(|region| region.object)
            .filter(|object| matches!(object, ObjectId::Region(_)))
    }
}

/// Whether two boxes share positive volume.
fn overlap(a: &Bounds, b: &Bounds) -> bool {
    const SLACK: f64 = crate::map::geometry::ON_PLANE_EPSILON;
    (0..3).all(|axis| a.max[axis] > b.min[axis] + SLACK && b.max[axis] > a.min[axis] + SLACK)
}
