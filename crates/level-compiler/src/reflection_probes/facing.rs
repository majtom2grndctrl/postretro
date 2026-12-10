// Reflector facings: which way a probe's faces look, and the plane frame placement measures them in.
// See: context/lib/resource_management.md §5.1, §5.4

use std::fmt;

use glam::{DVec2, DVec3};

use super::fit_frame::FitFrame;
use super::placement::{FaceGeometry, UP_FACING_MIN_COS};
use super::plane_basis::PlaneBasis;

/// Which way a probe's faces look. A probe binds faces of one facing, and its
/// capture point lifts off them along its normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Facing {
    /// Within 1° of up: water and glossy floors. Heights are `y` and plane
    /// coordinates `(x, z)`, the vertical projection water's placement has
    /// always measured, so up-facing placement is unchanged by the others.
    Up,
    /// Any other facing: walls, ceilings and slopes, in the frame of the
    /// normal of the facing's first face in content order
    /// ([`Facings::assign`]).
    Other(PlaneBasis),
}

impl Facing {
    /// The facing's unit normal: exactly +Y when up.
    pub(crate) fn normal(&self) -> DVec3 {
        match self {
            Self::Up => DVec3::Y,
            Self::Other(basis) => basis.normal,
        }
    }

    pub(crate) fn is_up(&self) -> bool {
        matches!(self, Self::Up)
    }

    /// `p`'s height along the normal.
    pub(crate) fn height(&self, p: DVec3) -> f64 {
        match self {
            Self::Up => p.y,
            Self::Other(basis) => basis.height(p),
        }
    }

    /// `p`'s coordinates in the facing's plane.
    pub(crate) fn project(&self, p: DVec3) -> DVec2 {
        match self {
            Self::Up => DVec2::new(p.x, p.z),
            Self::Other(basis) => basis.project(p),
        }
    }

    /// The point at plane coordinates `q` and `height` along the normal.
    pub(crate) fn lift(&self, q: DVec2, height: f64) -> DVec3 {
        match self {
            Self::Up => DVec3::new(q.x, height, q.y),
            Self::Other(basis) => basis.lift(q, height),
        }
    }

    /// The two unit axes of the facing's plane: X and Z when up.
    pub(crate) fn in_plane_axes(&self) -> [DVec3; 2] {
        match self {
            Self::Up => [DVec3::X, DVec3::Z],
            Self::Other(basis) => basis.axes(),
        }
    }

    /// The frame the facing's box fit runs in.
    pub(crate) fn fit_frame(&self) -> FitFrame {
        match self {
            Self::Up => FitFrame::UP,
            Self::Other(basis) => FitFrame::nearest(basis.normal),
        }
    }
}

impl fmt::Display for Facing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Up => write!(f, "facing up"),
            Self::Other(basis) => {
                let n = basis.normal;
                write!(f, "facing ({:.3}, {:.3}, {:.3})", n.x, n.y, n.z)
            }
        }
    }
}

/// Assigns facings to normals in the order they come: a normal within 1° of
/// up ([`UP_FACING_MIN_COS`]) is [`Facing::Up`]; any other joins the first
/// facing seen whose normal lies within 1° of it, or starts its own in its
/// own normal's frame. Faces go through [`Self::assign`], which fixes that
/// order by content.
#[derive(Debug, Default)]
pub(crate) struct Facings {
    others: Vec<PlaneBasis>,
}

impl Facings {
    /// Each face's facing, by index, assigned over the faces in content
    /// order ([`FaceGeometry::content_cmp`]), never id order. Fragments of
    /// one sloped wall carry Newell normals a rounding apart, and the first
    /// face of a facing sets its frame, which lifts the capture point, bounds
    /// the shares and the prefilter, and keys the probe's rays. In id order a
    /// re-save that renumbers faces would pick another fragment, and chained
    /// facings under 1° apart would group another way: in content order the
    /// facings follow the faces' geometry alone.
    pub(crate) fn assign(faces: &[FaceGeometry]) -> Vec<Facing> {
        let mut order: Vec<usize> = (0..faces.len()).collect();
        order.sort_by(|&a, &b| faces[a].content_cmp(&faces[b]));
        let mut facings = Self::default();
        let mut out = vec![Facing::Up; faces.len()];
        for face in order {
            out[face] = facings.facing_of(faces[face].normal);
        }
        out
    }

    pub(crate) fn facing_of(&mut self, normal: DVec3) -> Facing {
        if normal.y >= UP_FACING_MIN_COS {
            return Facing::Up;
        }
        if let Some(basis) = self
            .others
            .iter()
            .find(|basis| basis.normal.dot(normal) >= UP_FACING_MIN_COS)
        {
            return Facing::Other(*basis);
        }
        let basis = PlaneBasis::new(normal);
        self.others.push(basis);
        Facing::Other(basis)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normals_within_a_degree_share_a_facing_and_opposite_ones_never_do() {
        let mut facings = Facings::default();
        let wall = facings.facing_of(DVec3::X);
        let tilt = |degrees: f64| {
            let (s, c) = degrees.to_radians().sin_cos();
            DVec3::new(c, s, 0.0)
        };
        assert_eq!(facings.facing_of(tilt(0.5)), wall);
        assert_ne!(facings.facing_of(tilt(2.0)), wall);
        assert_ne!(facings.facing_of(DVec3::NEG_X), wall);
        assert_eq!(facings.facing_of(DVec3::new(0.0, 1.0, 1e-3)), Facing::Up);
        assert_ne!(facings.facing_of(DVec3::NEG_Y), Facing::Up);
    }

    // Regression: facings were assigned in id order, so a re-save that
    // renumbered faces moved a probe's frame to another fragment's normal,
    // and a chain of facings under 1° apart grouped by whichever came first.
    #[test]
    fn assigned_facings_follow_content_whatever_the_face_order() {
        let tilt = |degrees: f64| {
            let (s, c) = degrees.to_radians().sin_cos();
            DVec3::new(c, s, 0.0)
        };
        let face = |x: f64, normal: DVec3| FaceGeometry {
            normal,
            area: 1.0,
            centroid: DVec3::new(x, 0.0, 0.0),
        };
        let slope = DVec3::new(-1.0, 0.0, 1.0);
        let faces = [
            // 0° and 1.6° each lie within 1° of 0.8°, not of each other.
            face(0.0, tilt(0.8)),
            face(1.0, tilt(0.0)),
            face(2.0, tilt(1.6)),
            // Two fragments of one wall, a rounding apart.
            face(3.0, slope.normalize()),
            face(4.0, (slope + DVec3::new(1e-12, 0.0, 0.0)).normalize()),
        ];
        assert_ne!(faces[3].normal, faces[4].normal);
        let forward = Facings::assign(&faces);
        // Every order of the faces, by Heap's algorithm over indices.
        let mut order = [0usize, 1, 2, 3, 4];
        let mut counters = [0usize; 5];
        let mut checked = 1;
        let check = |order: &[usize; 5]| {
            let shuffled = order.map(|i| faces[i]);
            let assigned = Facings::assign(&shuffled);
            for (slot, &i) in order.iter().enumerate() {
                assert_eq!(assigned[slot], forward[i], "face {i} in order {order:?}");
            }
        };
        let mut i = 0;
        while i < order.len() {
            if counters[i] < i {
                order.swap(if i % 2 == 0 { 0 } else { counters[i] }, i);
                check(&order);
                checked += 1;
                counters[i] += 1;
                i = 0;
            } else {
                counters[i] = 0;
                i += 1;
            }
        }
        assert_eq!(checked, 120);
        // The content-least face of each facing sets its frame.
        let chain = Facing::Other(PlaneBasis::new(tilt(0.8)));
        assert_eq!(forward[..3], [chain; 3]);
        let wall = Facing::Other(PlaneBasis::new(faces[3].normal));
        assert_eq!(forward[3..], [wall; 2]);
    }

    // The compiler's up-facing test is the runtime's: a face the compiler
    // binds to an up-facing probe clamps its lookups to the horizon, and
    // any other reads about its own normal, either side of 1°.
    #[test]
    fn up_facing_cosine_matches_the_runtime_hemisphere_axis() {
        use postretro_render_cpu::fluid_surface::reflection_hemisphere::{
            FLUID_REFLECTION_UP, REFLECTION_UP_FACING_MIN_COS, reflection_hemisphere_axis,
        };
        assert_eq!(UP_FACING_MIN_COS as f32, REFLECTION_UP_FACING_MIN_COS);
        let mut facings = Facings::default();
        for degrees in [0.0, 0.5, 0.99, 1.01, 2.0, 45.0] {
            let (s, c) = f64::to_radians(degrees).sin_cos();
            let normal = DVec3::new(s, c, 0.0);
            let runtime_up = reflection_hemisphere_axis(normal.as_vec3()) == FLUID_REFLECTION_UP;
            assert_eq!(facings.facing_of(normal).is_up(), runtime_up, "{degrees}°");
        }
    }

    #[test]
    fn up_measures_as_water_always_has_and_others_round_trip() {
        let p = DVec3::new(1.5, -2.25, 0.75);
        assert_eq!(Facing::Up.project(p), DVec2::new(1.5, 0.75));
        assert_eq!(Facing::Up.height(p), -2.25);
        assert_eq!(Facing::Up.lift(DVec2::new(1.5, 0.75), -2.25), p);
        let mut facings = Facings::default();
        for normal in [
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::new(0.0, 1.0, 1.0).normalize(),
        ] {
            let facing = facings.facing_of(normal);
            let back = facing.lift(facing.project(p), facing.height(p));
            assert!((back - p).length() < 1e-12, "{facing}");
            let [u, v] = facing.in_plane_axes();
            assert!(u.dot(normal).abs() < 1e-12 && v.dot(normal).abs() < 1e-12);
        }
    }
}
