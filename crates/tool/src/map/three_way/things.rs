//! What stands where: a loose brush, or an entity with all its brushes, as
//! one thing that can take another's place.
//!
//! See: context/lib/build_pipeline.md §Merge

use glam::DVec3;

use super::subject::{Subjects, Who};
use crate::map::edit::facing::{ANGLE, ANGLES, MANGLE};
use crate::map::geometry::Hull;
use crate::map::index::Index;
use crate::map::query::diff::content::keys_text;
use crate::map::view::{Bounds, ObjectId, Owner};

/// Under it, two lengths are one: what a carry leaves of a number.
const ALIKE: f64 = 0.05;

pub(super) struct Thing<'i> {
    pub(super) subject: usize,
    /// It, and the brushes that go with it.
    pub(super) parts: Vec<usize>,
    /// Its textures, or its class.
    kind: String,
    /// A point entity's keys but those that say where it stands.
    keys: String,
    /// `None` for a point entity.
    solids: Option<Vec<&'i Hull>>,
    /// How much its solids fill, and how far each one's farthest corners lie
    /// apart, in sum: what no turn changes.
    size: [f64; 2],
    bounds: Bounds,
}

fn size(solids: &[&Hull]) -> [f64; 2] {
    let span = |hull: &&Hull| {
        let corners: Vec<DVec3> = hull.vertices().collect();
        let apart = corners
            .iter()
            .flat_map(|a| corners.iter().map(|b| a.distance_squared(*b)));
        apart.fold(0.0, f64::max).sqrt()
    };
    [
        solids.iter().map(|hull| hull.volume).sum(),
        solids.iter().map(span).sum(),
    ]
}

impl Thing<'_> {
    /// Whether the two hold one space, or stand on one spot.
    pub(super) fn is_where(&self, other: &Self) -> bool {
        match (&self.solids, &other.solids) {
            (Some(a), Some(b)) => {
                meets(&self.bounds, &other.bounds)
                    && a.iter().any(|a| b.iter().any(|b| a.overlaps(b)))
            }
            (None, None) => self.bounds.min.abs_diff_eq(other.bounds.min, ALIKE),
            _ => false,
        }
    }

    pub(super) fn has_size_of(&self, other: &Self) -> bool {
        let [(volume, span), (others, other_span)] =
            [self.size, other.size].map(|[volume, span]| (volume, span));
        self.solids.is_some()
            && other.solids.is_some()
            && (span - other_span).abs() < ALIKE
            // What the corners' noise makes of a volume grows with it.
            && (volume - others).abs() < ALIKE + volume * 1e-4
    }

    /// Whether one may be the other, moved.
    pub(super) fn is_as(&self, other: &Self) -> bool {
        match self.solids {
            Some(_) => self.has_size_of(other),
            None => self.is_kind_of(other) && self.keys == other.keys,
        }
    }

    /// How far the middles of the two lie apart.
    pub(super) fn apart(&self, other: &Self) -> f64 {
        let middle = |thing: &Self| (thing.bounds.min + thing.bounds.max) / 2.0;
        middle(self).distance(middle(other))
    }

    pub(super) fn is_kind_of(&self, other: &Self) -> bool {
        self.solids.is_some() == other.solids.is_some() && self.kind == other.kind
    }
}

/// Whether two boxes share space. One flat along an axis, as that of a point
/// entity is, has to lie in the other there.
pub(super) fn meets(a: &Bounds, b: &Bounds) -> bool {
    let low = a.min.max(b.min);
    let high = a.max.min(b.max);
    let flat = (a.max - a.min).min(b.max - b.min);
    (0..3).all(|axis| {
        let shared = high[axis] - low[axis];
        match flat[axis] < ALIKE {
            true => shared > -ALIKE,
            false => shared > ALIKE,
        }
    })
}

/// The things `is` picks, in the map of `who`, or of the base.
pub(super) fn things<'i>(
    subjects: &Subjects<'i>,
    who: Option<Who>,
    is: impl Fn(usize) -> bool,
) -> Vec<Thing<'i>> {
    let index: &'i Index<'i> = subjects.read(who).index;
    let of = |object| subjects.subject_in(who, object);
    let view = &index.view;
    let mut found = Vec::new();
    for (at, entity) in view.entities.iter().enumerate() {
        let Some(subject) = of(ObjectId::Entity(at)).filter(|&subject| is(subject)) else {
            continue;
        };
        let brushes = entity.brushes.clone();
        let parts = brushes.clone().filter_map(|at| of(ObjectId::Brush(at)));
        let solids = entity.is_brush_entity().then(|| {
            let hulls = brushes.clone().filter_map(|at| view.brushes[at].hull);
            hulls.collect::<Vec<_>>()
        });
        found.push(Thing {
            subject,
            parts: std::iter::once(subject).chain(parts).collect(),
            kind: view.entity(at).classname().to_string(),
            keys: match solids {
                Some(_) => String::new(),
                None => keys_text(index, at, &["origin", ANGLE, ANGLES, MANGLE]),
            },
            size: solids.as_deref().map(size).unwrap_or_default(),
            solids,
            bounds: match entity.origin {
                Some(origin) => Bounds {
                    min: origin,
                    max: origin,
                },
                None => entity.bounds,
            },
        });
    }
    for (at, brush) in view.brushes.iter().enumerate() {
        let Some(subject) = of(ObjectId::Brush(at)).filter(|&subject| is(subject)) else {
            continue;
        };
        // Its entity stands for it.
        if let Owner::Entity(entity) = brush.owner
            && of(ObjectId::Entity(entity)).is_some_and(&is)
        {
            continue;
        }
        let (entity, line) = brush.source;
        let faces = &view.document.entities[entity].brushes[line].faces;
        let mut textures: Vec<&str> = faces
            .iter()
            .map(|face| face.surface.texture.as_str())
            .collect();
        textures.sort_unstable();
        textures.dedup();
        let solids: Vec<&Hull> = brush.hull.into_iter().collect();
        found.push(Thing {
            subject,
            parts: vec![subject],
            kind: textures.join("\n"),
            keys: String::new(),
            size: size(&solids),
            solids: Some(solids),
            bounds: brush.bounds,
        });
    }
    found
}

/// The box of a group of `who`'s map.
pub(super) fn group_bounds(subjects: &Subjects<'_>, who: Who, subject: usize) -> Option<Bounds> {
    let ObjectId::Group(group) = subjects.all[subject].of(who)? else {
        return None;
    };
    let index = subjects.read(Some(who)).index;
    let boxes = subjects.read(Some(who)).held.inside[group].iter();
    let boxes = boxes.filter_map(|&object| match object {
        ObjectId::Entity(entity) => {
            let entity = &index.view.entities[entity];
            Some(match entity.origin {
                Some(origin) => (origin, origin),
                None => (entity.bounds.min, entity.bounds.max),
            })
        }
        ObjectId::Brush(brush) => {
            let bounds = index.view.brushes[brush].bounds;
            Some((bounds.min, bounds.max))
        }
        _ => None,
    });
    let (min, max) =
        boxes.reduce(|(low, high): (DVec3, DVec3), (min, max)| (low.min(min), high.max(max)))?;
    Some(Bounds { min, max })
}
