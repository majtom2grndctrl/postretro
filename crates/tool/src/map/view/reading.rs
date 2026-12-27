//! What a view reads of one node whatever else the map holds: a brush's
//! solid, an entity's box, and how each prints as a descriptor. A node keeps
//! its reading, so a map one edit changed is read again only where it did.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::cell::OnceCell;

use glam::DVec3;

use super::Bounds;
use crate::map::document::{Block, Body};
use crate::map::geometry::{Hull, Plane};
use crate::map::index::number;

pub(crate) struct BrushReading {
    /// One per face line; `None` when its three points are collinear.
    pub(crate) planes: Box<[Option<Plane>]>,
    pub(crate) hull: Option<Hull>,
    /// The hull's bounds; without a hull, the bounds of its face points.
    pub(crate) bounds: Bounds,
    /// Its descriptor, `~N` aside.
    pub(crate) text: String,
    normals: OnceCell<Box<[String]>>,
}

impl BrushReading {
    pub(crate) fn of(block: &Block) -> Self {
        let planes: Vec<Option<Plane>> = block
            .faces
            .iter()
            .map(|face| Plane::from_points(&face.points))
            .collect();
        let hull = Hull::of(&planes);
        let bounds = match &hull {
            Some(hull) => Bounds::of_points(hull.vertices()),
            None => Bounds::of_points(block.faces.iter().flat_map(|face| face.points)),
        }
        .unwrap_or(Bounds::point(DVec3::ZERO));
        Self {
            planes: planes.into(),
            hull,
            bounds,
            text: format!("brush[{}]", number::bounds(&bounds)),
            normals: OnceCell::new(),
        }
    }

    /// Face line `line`'s outward unit normal, zero for a face with no
    /// plane.
    pub(crate) fn normal(&self, line: usize) -> DVec3 {
        self.planes[line].map_or(DVec3::ZERO, |plane| plane.normal)
    }

    /// Each face line's normal as its descriptor prints it.
    pub(crate) fn normals(&self) -> &[String] {
        self.normals.get_or_init(|| {
            (0..self.planes.len())
                .map(|line| number::normal(self.normal(line)))
                .collect()
        })
    }
}

pub(crate) struct EntityReading {
    /// A point entity's `origin`, `0 0 0` when absent; `None` for a brush
    /// entity.
    pub(crate) origin: Option<DVec3>,
    pub(crate) bounds: Bounds,
    /// Its geometric descriptor, `~N` aside.
    pub(crate) text: String,
}

impl EntityReading {
    pub(crate) fn of(body: &Body) -> Self {
        let class = body.classname();
        let boxes = body.brushes.iter().map(|brush| brush.reading().bounds);
        match boxes.reduce(Bounds::union) {
            Some(bounds) => Self {
                origin: None,
                bounds,
                text: format!("{class}[{}]", number::bounds(&bounds)),
            },
            None => {
                let origin = parse_origin(body.property("origin"));
                Self {
                    origin: Some(origin),
                    bounds: Bounds::point(origin),
                    text: format!("{class}@{}", number::point(origin)),
                }
            }
        }
    }
}

/// An `origin` value; a missing or unreadable component reads as 0.
pub(crate) fn parse_origin(value: Option<&str>) -> DVec3 {
    let mut components = value.unwrap_or_default().split_whitespace().map(|token| {
        token
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    });
    let mut next = || components.next().unwrap_or(0.0);
    DVec3::new(next(), next(), next())
}
