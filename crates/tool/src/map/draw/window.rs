//! Where a render looks: the selection's bounds, clipped to each region an
//! `in:` term names, or the whole map; plus a margin, scaled to the image.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::DVec2;

use super::project::Projection;
use crate::map::index::Index;
use crate::map::query::bounds_of;
use crate::map::select::{self, Term};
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

    /// The window a view of `index` shows: around `selection`, the objects
    /// a selection's `terms` matched, or the whole map without one.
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

/// The selection's bounds, clipped to the box holding every region an
/// `in:` term names, so a floor spanning the map cannot widen the window.
/// The union keeps the window independent of term order and shows each
/// named region whole, even when two only share a wall. `None` when
/// nothing selected has bounds, an empty group say.
fn selection_bounds(index: &Index<'_>, objects: &[ObjectId], terms: &[Term]) -> Option<Bounds> {
    let bounds = objects
        .iter()
        .filter_map(|&object| bounds_of(index, object))
        .reduce(Bounds::union)?;
    let mut regions = Vec::new();
    for term in terms {
        regions_named(index, term, &mut regions);
    }
    let Some(clip) = regions
        .iter()
        .map(|&region| index.meta.regions[region].bounds)
        .reduce(Bounds::union)
    else {
        return Some(bounds);
    };
    let (min, max) = (bounds.min.max(clip.min), bounds.max.min(clip.max));
    Some(if min.cmple(max).all() {
        Bounds { min, max }
    } else {
        clip
    })
}

fn regions_named(index: &Index<'_>, term: &Term, out: &mut Vec<usize>) {
    match term {
        Term::In(text) => {
            if let Ok(Some(region)) = select::region_named_or_described(index, text) {
                out.push(region);
            }
        }
        Term::Scoped { inner, .. } => regions_named(index, inner, out),
        _ => {}
    }
}
