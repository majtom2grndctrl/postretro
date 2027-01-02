//! Where an instance may stand whose group does not say: each place at which
//! the boxes of what its prefab holds are those of what it holds.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::{DMat3, DVec3};

use super::contents::Contents;
use crate::map::merge_brushes::linked::Motion;
use crate::map::view::{Bounds, ObjectId};

/// How far apart two boxes may be and still be one.
const NEAR: f64 = 0.5;

/// What of a shift is noise of the corners it is read from, which lie on a
/// power of two of a unit.
const NOISE: f64 = 1e-6;
const GRID: f64 = 1024.0;

/// The quarter turns about the vertical, by the `--rotate` of each.
pub(super) fn quarters() -> [(DMat3, u32); 4] {
    [
        (DVec3::X, 0),
        (DVec3::Y, 90),
        (DVec3::NEG_X, 180),
        (DVec3::NEG_Y, 270),
    ]
    .map(|(x, degrees)| (DMat3::from_cols(x, DVec3::Z.cross(x), DVec3::Z), degrees))
}

/// A box for each brush and each point entity.
pub(super) struct Boxes(Vec<Bounds>);

impl Boxes {
    pub(super) fn of(contents: &Contents<'_, '_>) -> Self {
        let view = contents.view;
        let brushes = (0..view.brushes.len()).filter(|&at| contents.holds(ObjectId::Brush(at)));
        let brushes = brushes.map(|at| view.brushes[at].bounds);
        let points = contents
            .entities()
            .filter_map(|at| view.entities[at].origin);
        let points = points.map(Bounds::point);
        Self(brushes.chain(points).collect())
    }

    /// Whether these tell a whole moved from a part: one box alone may have
    /// been moved within its group.
    pub(super) fn tell(&self) -> bool {
        self.0.len() > 1
    }

    /// Each place on the quarter turns that puts these on `others`.
    pub(super) fn onto(&self, others: &Self) -> Vec<Motion> {
        let around = |boxes: &[Bounds]| boxes.iter().copied().reduce(Bounds::union);
        let Some(there) = around(&others.0).filter(|_| self.0.len() == others.0.len()) else {
            return Vec::new();
        };
        let places = quarters().into_iter().filter_map(|(rotation, _)| {
            let turn = Motion {
                rotation,
                translation: DVec3::ZERO,
            };
            let turned: Vec<Bounds> = self.0.iter().map(|own| carried(own, &turn)).collect();
            let shift = (there.min - around(&turned)?.min).map(|shift| {
                let round = (shift * GRID).round() / GRID;
                if (shift - round).abs() < NOISE {
                    round
                } else {
                    shift
                }
            });
            let mut left = others.0.clone();
            let fits = turned.iter().all(|own| {
                let stands = |other: &Bounds| {
                    (own.min + shift).abs_diff_eq(other.min, NEAR)
                        && (own.max + shift).abs_diff_eq(other.max, NEAR)
                };
                let at = left.iter().position(stands);
                at.map(|at| left.swap_remove(at)).is_some()
            });
            fits.then_some(Motion {
                rotation,
                translation: shift,
            })
        });
        places.collect()
    }
}

fn carried(own: &Bounds, by: &Motion) -> Bounds {
    let (a, b) = (by.point(own.min), by.point(own.max));
    Bounds {
        min: a.min(b),
        max: a.max(b),
    }
}
