//! A rigid motion that carries exact geometry exactly: axes permuted and
//! signed, then a shift. Quarter turns about an axis and mirrors across one
//! are these, and no other rotation keeps every decimal a decimal.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::{DMat3, DVec3};
use num_bigint::BigInt;
use num_traits::Zero;

use super::{Plane, Point, Q, Solid};
use crate::map::merge_brushes::linked::Motion;

/// How far a matrix entry may sit from the whole number it is read as: a
/// quarter turn TrenchBroom composed holds `6e-17` for 0. The caller proves
/// what the motion carries, so a wrong reading refuses rather than misplaces.
const ENTRY_EPSILON: f64 = 1e-6;

const UNTURNED: [(usize, bool); 3] = [(0, false), (1, false), (2, false)];

/// `p → axes · p + shift`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExactMotion {
    /// Per output axis, the input axis it reads and whether it negates it.
    axes: [(usize, bool); 3],
    pub(crate) shift: Point,
}

impl ExactMotion {
    /// The motion that only shifts, by `shift`.
    pub(crate) fn translation(shift: Point) -> Self {
        Self {
            axes: UNTURNED,
            shift,
        }
    }

    /// The motion of linear part `linear` and no shift. `None` unless
    /// `linear` is a signed permutation of the axes.
    pub(crate) fn turning(linear: &DMat3) -> Option<Self> {
        let mut axes = [(0, false); 3];
        let mut taken = [false; 3];
        for (output, slot) in axes.iter_mut().enumerate() {
            let row = linear.row(output).to_array();
            let near = |value: f64, whole: f64| (value - whole).abs() <= ENTRY_EPSILON;
            let input = (0..3).find(|&input| near(row[input].abs(), 1.0))?;
            let others = (0..3).all(|other| other == input || near(row[other], 0.0));
            if taken[input] || !others {
                return None;
            }
            taken[input] = true;
            *slot = (input, row[input] < 0.0);
        }
        Some(Self {
            axes,
            shift: Point([Q::zero(), Q::zero(), Q::zero()]),
        })
    }

    pub(crate) fn shifted_by(mut self, shift: Point) -> Self {
        self.shift = shift;
        self
    }

    /// Whether it only shifts.
    pub(crate) fn is_translation(&self) -> bool {
        self.axes == UNTURNED
    }

    /// `vector` turned, without the shift.
    pub(crate) fn vector(&self, vector: &Point) -> Point {
        Point(self.turn(&vector.0))
    }

    pub(crate) fn point(&self, point: &Point) -> Point {
        self.vector(point).add(&self.shift)
    }

    pub(crate) fn inverse(&self) -> Self {
        let mut axes = [(0, false); 3];
        for (output, &(input, negated)) in self.axes.iter().enumerate() {
            axes[input] = (output, negated);
        }
        let turned = Self {
            axes,
            shift: self.shift.clone(),
        };
        let shift = turned.vector(&self.shift).negated();
        turned.shifted_by(shift)
    }

    /// Whether it turns a clockwise winding counter-clockwise.
    pub(crate) fn mirrors(&self) -> bool {
        let odd_order = (0..3)
            .flat_map(|a| (a + 1..3).map(move |b| (a, b)))
            .filter(|&(a, b)| self.axes[a].0 > self.axes[b].0)
            .count();
        let negations = self.axes.iter().filter(|(_, negated)| *negated).count();
        (odd_order + negations) % 2 == 1
    }

    /// The same motion in `f64`, for texture lock.
    pub(crate) fn approx(&self) -> Motion {
        let mut rows = [DVec3::ZERO; 3];
        for (row, &(input, negated)) in rows.iter_mut().zip(&self.axes) {
            row[input] = if negated { -1.0 } else { 1.0 };
        }
        Motion {
            rotation: DMat3::from_cols(rows[0], rows[1], rows[2]).transpose(),
            translation: self.shift.approx(),
        }
    }

    fn turn<T: Clone + std::ops::Neg<Output = T>>(&self, values: &[T; 3]) -> [T; 3] {
        self.axes.map(|(input, negated)| {
            let value = values[input].clone();
            if negated { -value } else { value }
        })
    }
}

impl Plane {
    /// The plane `motion` carries this one onto.
    pub(crate) fn moved(&self, motion: &ExactMotion) -> Self {
        let turned: [BigInt; 3] = motion.turn(&self.normal);
        Self {
            normal: turned,
            distance: self.distance.clone(),
        }
        .translated(&motion.shift)
    }
}

impl Solid {
    /// The solid `motion` carries this one onto, its faces still wound
    /// counter-clockwise seen from outside.
    pub(crate) fn moved(&self, motion: &ExactMotion) -> Self {
        let face = |face: &Vec<Point>| -> Vec<Point> {
            let points = face.iter().map(|vertex| motion.point(vertex));
            if motion.mirrors() {
                points.rev().collect()
            } else {
                points.collect()
            }
        };
        Self {
            planes: self
                .planes
                .iter()
                .map(|plane| plane.moved(motion))
                .collect(),
            faces: self.faces.iter().map(face).collect(),
            volume: self.volume.clone(),
        }
    }
}
