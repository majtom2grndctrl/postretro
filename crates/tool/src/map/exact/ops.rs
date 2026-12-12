//! What the geometry verbs ask of exact solids: which side of a plane, a
//! split, an overlap, containment, a translation, the hull of points, the
//! grid.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use num_bigint::BigInt;
use num_traits::{Signed, Zero};

use super::{Plane, Point, Q, Solid, Unsound};

/// Where a solid lies against a plane. A solid that only touches the plane
/// lies on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// Wholly where `normal · p <= distance`.
    Back,
    /// Wholly where `normal · p >= distance`.
    Front,
    /// The plane crosses it with volume on both sides.
    Both,
}

impl Plane {
    /// The plane facing the other way.
    pub(crate) fn flipped(&self) -> Self {
        Self {
            normal: self.normal.clone().map(|n| -n),
            distance: -&self.distance,
        }
    }

    /// The plane `axis = value`, facing toward the axis's growth.
    pub(crate) fn axial(axis: usize, value: &Q) -> Self {
        let mut normal = [BigInt::zero(), BigInt::zero(), BigInt::zero()];
        normal[axis] = value.denom().clone();
        Self {
            normal,
            distance: value.numer().clone(),
        }
        .reduced()
    }

    /// The plane moved by `by`.
    pub(crate) fn translated(&self, by: &Point) -> Self {
        // n·(p − by) = d  ⇔  n·p = d + n·by.
        let shift = self.normal_point().dot(by) + Q::from_integer(self.distance.clone());
        let denominator = shift.denom().clone();
        Self {
            normal: self.normal.clone().map(|n| n * &denominator),
            distance: shift.numer().clone(),
        }
        .reduced()
    }

    /// The axis this plane is perpendicular to, if any.
    pub(crate) fn axis(&self) -> Option<usize> {
        let nonzero: Vec<usize> = (0..3)
            .filter(|&axis| !self.normal[axis].is_zero())
            .collect();
        match nonzero[..] {
            [axis] => Some(axis),
            _ => None,
        }
    }

    fn reduced(self) -> Self {
        use num_integer::Integer;
        let common = self
            .normal
            .iter()
            .chain(std::iter::once(&self.distance))
            .fold(BigInt::zero(), |gcd, value| gcd.gcd(value));
        Self {
            normal: self.normal.map(|n| n / &common),
            distance: self.distance / common,
        }
    }
}

impl Solid {
    pub(crate) fn side(&self, plane: &Plane) -> Side {
        let (mut back, mut front) = (false, false);
        for vertex in self.vertices() {
            let offset = plane.offset(vertex);
            back |= offset.is_negative();
            front |= offset.is_positive();
        }
        match (back, front) {
            (true, true) => Side::Both,
            (false, true) => Side::Front,
            _ => Side::Back,
        }
    }

    /// The pieces behind and in front of `plane`. A piece is `None` when
    /// the solid has no volume on that side.
    pub(crate) fn split(&self, plane: &Plane) -> (Option<Solid>, Option<Solid>) {
        match self.side(plane) {
            Side::Back => (Some(self.clone()), None),
            Side::Front => (None, Some(self.clone())),
            Side::Both => {
                let piece = |cut: Plane| {
                    let mut planes = self.planes.clone();
                    planes.push(cut);
                    Solid::trimmed(planes).ok()
                };
                (piece(plane.clone()), piece(plane.flipped()))
            }
        }
    }

    /// The overlap of two solids, when it has volume.
    pub(crate) fn intersection(&self, other: &Solid) -> Option<Solid> {
        let mut planes = self.planes.clone();
        planes.extend(other.planes.iter().cloned());
        Solid::trimmed(planes).ok()
    }

    /// Whether every point of `self` lies in `other`.
    pub(crate) fn within(&self, other: &Solid) -> bool {
        self.vertices().iter().all(|vertex| {
            other
                .planes
                .iter()
                .all(|plane| !plane.offset(vertex).is_positive())
        })
    }

    pub(crate) fn translated(&self, by: &Point) -> Solid {
        Solid {
            planes: self
                .planes
                .iter()
                .map(|plane| plane.translated(by))
                .collect(),
            faces: self
                .faces
                .iter()
                .map(|face| face.iter().map(|vertex| vertex.add(by)).collect())
                .collect(),
            volume: self.volume.clone(),
        }
    }

    /// The same solid: the same planes, in any order.
    pub(crate) fn same_as(&self, other: &Solid) -> bool {
        self.planes.len() == other.planes.len()
            && self.planes.iter().all(|plane| other.planes.contains(plane))
            && self.volume == other.volume
    }
}

/// The convex hull of `points`, and the indices of the points that are not
/// its vertices: inside it or within one of its faces. It tests every triple
/// against every point (O(n^4) exact operations), so it suits the handful of
/// typed points a `brush` run gives, not large inputs.
pub(crate) fn hull(points: &[Point]) -> Result<(Solid, Vec<usize>), Unsound> {
    let mut planes: Vec<Plane> = Vec::new();
    let n = points.len();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let triple = [points[i].clone(), points[j].clone(), points[k].clone()];
                let Some(plane) = Plane::from_points(&triple) else {
                    continue;
                };
                let offsets: Vec<Q> = points.iter().map(|point| plane.offset(point)).collect();
                let facet = if offsets.iter().all(|o| !o.is_positive()) {
                    Some(plane)
                } else if offsets.iter().all(|o| !o.is_negative()) {
                    Some(plane.flipped())
                } else {
                    None
                };
                if let Some(facet) = facet
                    && !planes.contains(&facet)
                {
                    planes.push(facet);
                }
            }
        }
    }
    let solid = Solid::from_planes(planes)?;
    let vertices = solid.vertices();
    let dropped = (0..n)
        .filter(|&at| !vertices.contains(&points[at]))
        .collect();
    Ok((solid, dropped))
}

/// Whether `value` is a whole multiple of `step`.
pub(crate) fn on_grid(value: &Q, step: &Q) -> bool {
    (value / step).is_integer()
}
