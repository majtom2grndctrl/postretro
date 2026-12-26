//! Where a render looks: the regions the selection's `in:` terms name, the
//! selection's bounds without one, or the whole map; plus a margin, scaled
//! to the image.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::DVec2;

use super::PixelBox;
use super::project::Projection;
use super::raster;
use crate::map::index::Index;
use crate::map::query::bounds_of;
use crate::map::select::matcher;
use crate::map::select::term::Term;
use crate::map::view::{Bounds, ObjectId};

/// Pixels along the longer side of every image.
const IMAGE_SIDE: f64 = 1024.0;
/// The margin around a window, as a share of its longer side.
const MARGIN_SHARE: f64 = 0.05;
/// The least margin, in map units.
const MIN_MARGIN: f64 = 32.0;

/// The part of the image plane a render shows, in map units along the
/// image's right and up axes, and its size in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Window {
    pub(crate) min: DVec2,
    pub(crate) max: DVec2,
    /// Pixels per map unit.
    scale: f64,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Window {
    /// The box `low..high` plus a margin, scaled so its longer side fills
    /// the image.
    pub(crate) fn around(low: DVec2, high: DVec2) -> Self {
        let margin = ((high - low).max_element() * MARGIN_SHARE).max(MIN_MARGIN);
        let (min, max) = (low - margin, high + margin);
        let extent = max - min;
        let scale = IMAGE_SIDE / extent.max_element();
        let pixels = |length: f64| (length * scale).round().max(1.0) as u32;
        Self {
            min,
            max,
            scale,
            width: pixels(extent.x),
            height: pixels(extent.y),
        }
    }

    /// The window a view of `index` shows: from `selection`, the objects a
    /// selection's `terms` matched, as [`selection_bounds`] reads them, or
    /// the whole map without one.
    pub(crate) fn of(
        index: &Index<'_>,
        projection: &Projection,
        selection: Option<(&[ObjectId], &[Term])>,
    ) -> Self {
        let bounds = selection
            .and_then(|(objects, terms)| selection_bounds(index, objects, terms))
            .or_else(|| whole_map(index));
        let (low, high) = bounds.map_or((DVec2::ZERO, DVec2::ZERO), |bounds| {
            projection.flatten_bounds(&bounds)
        });
        Self::around(low, high)
    }

    /// A map point's place in the image, to a hundredth of a pixel, so the
    /// SVG prints exactly the coordinates the PNG fills from.
    pub(crate) fn pixel(&self, point: DVec2) -> [f64; 2] {
        let hundredth = |value: f64| (value * 100.0).round() / 100.0 + 0.0;
        [
            hundredth((point.x - self.min.x) * self.scale),
            hundredth((self.max.y - point.y) * self.scale),
        ]
    }

    /// Whether the box `low..high` reaches into the window.
    pub(crate) fn meets(&self, low: DVec2, high: DVec2) -> bool {
        low.x <= self.max.x && high.x >= self.min.x && low.y <= self.max.y && high.y >= self.min.y
    }

    /// The box of the part of a convex pixel polygon the image shows, to a
    /// hundredth of a pixel; `None` when the polygon paints no pixel of the
    /// image, by the rasterizer's own rule. A box reaching the window can
    /// still miss the image: an angled brush past a corner, or one grazing
    /// it with a sliver that covers no pixel centre and no outline sample,
    /// or an outline around the whole image. A polygon painting only along
    /// the image's left or top edge from outside gets a box of zero width or
    /// height on that edge: the part of its shape the image holds.
    pub(crate) fn shown(&self, points: &[[f64; 2]], filled: bool) -> Option<PixelBox> {
        if !raster::shows(points, filled, self.width, self.height) {
            return None;
        }
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let mut part = points.to_vec();
        // Sutherland–Hodgman against each image edge: the axis, the edge's
        // coordinate, and whether inside lies below it.
        for (axis, edge, below) in [
            (0, 0.0, false),
            (0, width, true),
            (1, 0.0, false),
            (1, height, true),
        ] {
            let inside = |point: &[f64; 2]| {
                if below {
                    point[axis] <= edge
                } else {
                    point[axis] >= edge
                }
            };
            let mut kept = Vec::with_capacity(part.len() + 1);
            for index in 0..part.len() {
                let (a, b) = (part[index], part[(index + 1) % part.len()]);
                if inside(&a) {
                    kept.push(a);
                }
                if inside(&a) != inside(&b) {
                    let along = (edge - a[axis]) / (b[axis] - a[axis]);
                    let mut point = [a[0] + (b[0] - a[0]) * along, a[1] + (b[1] - a[1]) * along];
                    point[axis] = edge;
                    kept.push(point);
                }
            }
            part = kept;
        }
        if part.is_empty() {
            return None;
        }
        let hundredth = |value: f64| (value * 100.0).round() / 100.0 + 0.0;
        let fold = |pick: fn(f64, f64) -> f64, axis: usize, start: f64| {
            hundredth(part.iter().map(|point| point[axis]).fold(start, pick))
        };
        Some([
            fold(f64::min, 0, f64::INFINITY),
            fold(f64::min, 1, f64::INFINITY),
            fold(f64::max, 0, f64::NEG_INFINITY),
            fold(f64::max, 1, f64::NEG_INFINITY),
        ])
    }
}

/// Every brush and entity.
fn whole_map(index: &Index<'_>) -> Option<Bounds> {
    let view = &index.view;
    view.brushes
        .iter()
        .map(|brush| brush.bounds)
        .chain(view.entities.iter().map(|entity| entity.bounds))
        .reduce(Bounds::union)
}

/// With an `in:` term, the box holding every region the `in:` terms name,
/// whatever else the selection holds, so `class:light in:hall` shows the
/// whole hall and a floor spanning the map cannot widen the window. The
/// union keeps it independent of term order. Without one, the selection's
/// bounds. `None` when nothing selected has bounds, an empty group say.
fn selection_bounds(index: &Index<'_>, objects: &[ObjectId], terms: &[Term]) -> Option<Bounds> {
    let mut regions = Vec::new();
    for term in terms {
        regions_named(index, term, &mut regions);
    }
    regions
        .iter()
        .map(|&region| index.meta.regions[region].bounds)
        .reduce(Bounds::union)
        .or_else(|| {
            objects
                .iter()
                .filter_map(|&object| bounds_of(index, object))
                .reduce(Bounds::union)
        })
}

fn regions_named(index: &Index<'_>, term: &Term, out: &mut Vec<usize>) {
    match term {
        Term::In(text) => {
            if let Ok(Some(region)) = matcher::region_named_or_described(index, text) {
                out.push(region);
            }
        }
        Term::Scoped { inner, .. } => regions_named(index, inner, out),
        _ => {}
    }
}
