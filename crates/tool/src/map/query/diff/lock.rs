//! Whether a moved face's texture offsets are the ones TrenchBroom's
//! texture lock writes. TrenchBroom shifts each offset by the move's
//! projection onto the texture axis, in texels, then wraps it by the size of
//! the texture it found (one texel when it found none), truncating toward
//! zero. `diff` compares by congruence instead of reproducing the wrap, so a
//! hand-set offset a whole number of texture sizes away also reads as the
//! lock shift, within the error TrenchBroom's `f32` face-centre texture
//! coordinates carry.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::DVec3;

use crate::map::document::{Surface, SurfaceField};
use crate::map::edit::uv;

use super::textures::Size;

/// Slack for values that agree but were printed or computed apart.
const SLACK: f64 = 1e-4;

/// A face's texture projection as written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Alignment {
    /// The axes texels run along, before scale. Valve 220 states them;
    /// Standard derives them from the face normal and rotation.
    pub(crate) axes: [DVec3; 2],
    pub(crate) offset: [f64; 2],
    pub(crate) rotation: f64,
    pub(crate) scale: [f64; 2],
    /// Surface fields after the scales, as text.
    pub(crate) rest: Vec<String>,
    pub(crate) valve: bool,
}

fn numbers(fields: &[SurfaceField]) -> Option<Vec<f64>> {
    fields
        .iter()
        .map(|field| match field {
            SurfaceField::Number(value) => Some(*value),
            SurfaceField::Word(_) => None,
        })
        .collect()
}

fn rest_text(fields: &[SurfaceField]) -> Vec<String> {
    fields
        .iter()
        .map(|field| match field {
            SurfaceField::Number(value) => format!("{:?}", value + 0.0),
            SurfaceField::Word(word) => word.clone(),
        })
        .collect()
}

/// Quake's paraxial base axes: for each of the six axial directions, the
/// normal it matches and the texture's u and v axes (TrenchBroom's
/// `ParaxialUVCoordSystem` `BaseAxes`).
pub(crate) const BASE_AXES: [[DVec3; 3]; 6] = [
    [DVec3::Z, DVec3::X, DVec3::NEG_Y],
    [DVec3::NEG_Z, DVec3::X, DVec3::NEG_Y],
    [DVec3::X, DVec3::Y, DVec3::NEG_Z],
    [DVec3::NEG_X, DVec3::Y, DVec3::NEG_Z],
    [DVec3::Y, DVec3::X, DVec3::NEG_Z],
    [DVec3::NEG_Y, DVec3::X, DVec3::NEG_Z],
];

/// `ParaxialUVCoordSystem::planeNormalIndex`: the axial direction `normal`
/// leans on most, the first on a tie. A normal with no positive dot against
/// any direction keeps index 0, as TrenchBroom's loop does from a best dot of 0.
pub(crate) fn plane_normal_index(normal: DVec3) -> usize {
    let mut best = 0;
    let mut best_dot = 0.0;
    for (index, base) in BASE_AXES.iter().enumerate() {
        let dot = normal.dot(base[0]);
        if dot > best_dot {
            best_dot = dot;
            best = index;
        }
    }
    best
}

/// Standard format's texture axes: the base pair of the axial direction the
/// normal leans on most, turned by `rotation` degrees as Quake turns them.
/// This is `diff`'s `f64` reading; the writers use `edit::uv::paraxial`.
pub(crate) fn paraxial_axes(normal: DVec3, rotation: f64) -> [DVec3; 2] {
    let best = plane_normal_index(normal);
    let mut axes = [BASE_AXES[best][1], BASE_AXES[best][2]];
    let (sin, cos) = rotation.to_radians().sin_cos();
    let component = |axis: DVec3| {
        if axis.x != 0.0 {
            0
        } else if axis.y != 0.0 {
            1
        } else {
            2
        }
    };
    let (s, t) = (component(axes[0]), component(axes[1]));
    for axis in &mut axes {
        let (old_s, old_t) = (axis[s], axis[t]);
        axis[s] = cos * old_s - sin * old_t;
        axis[t] = sin * old_s + cos * old_t;
    }
    axes
}

impl Alignment {
    pub(crate) fn of(surface: &Surface, normal: DVec3) -> Option<Self> {
        let fields = &surface.fields;
        if surface.states_axes() {
            let axis = |at: usize| -> Option<(DVec3, f64)> {
                let values = numbers(fields.get(at..at + 4)?)?;
                Some((DVec3::new(values[0], values[1], values[2]), values[3]))
            };
            let (u, offset_u) = axis(1)?;
            let (v, offset_v) = axis(7)?;
            let tail = numbers(fields.get(12..15)?)?;
            Some(Self {
                axes: [u, v],
                offset: [offset_u, offset_v],
                rotation: tail[0],
                scale: [tail[1], tail[2]],
                rest: rest_text(fields.get(15..).unwrap_or_default()),
                valve: true,
            })
        } else {
            let head = numbers(fields.get(0..5)?)?;
            Some(Self {
                axes: paraxial_axes(normal, head[2]),
                offset: [head[0], head[1]],
                rotation: head[2],
                scale: [head[3], head[4]],
                rest: rest_text(fields.get(5..).unwrap_or_default()),
                valve: false,
            })
        }
    }

    /// This alignment as TrenchBroom's texture lock leaves it on a Valve 220
    /// face after a translation: the rotation turned by the angle from `u`
    /// to `v` about `normal` (`edit::transform::lock_rotation`). A Standard
    /// face is unchanged.
    fn turned_by_lock(&self, normal: DVec3) -> Self {
        let mut turned = self.clone();
        if self.valve {
            turned.rotation =
                crate::map::edit::transform::lock_rotation(self.rotation, self.axes, normal);
        }
        turned
    }

    /// This alignment with each scale as TrenchBroom draws it: one within
    /// 0.001 of 0 reads as 1 (`uv::drawn_scale`), as `show` reads it.
    fn unit_scaled(&self) -> Self {
        let mut scaled = self.clone();
        for scale in &mut scaled.scale {
            if uv::draws_as_one(*scale as f32) {
                *scale = 1.0;
            }
        }
        scaled
    }

    /// Everything but the offsets agrees.
    fn same_projection(&self, other: &Self) -> bool {
        let close = |a: f64, b: f64| (a - b).abs() <= SLACK;
        self.valve == other.valve
            && self.rest == other.rest
            && close(self.rotation, other.rotation)
            && (0..2).all(|axis| {
                close(self.scale[axis], other.scale[axis])
                    && self.axes[axis].abs_diff_eq(other.axes[axis], SLACK)
            })
    }

    /// The texture coordinate at `point`, in texels.
    fn coordinate(&self, axis: usize, point: DVec3) -> f64 {
        point.dot(self.axes[axis]) / self.scale[axis] + self.offset[axis]
    }
}

/// Whether a face that ends where it started holds the same alignment, a
/// scale within 0.001 of 0 read as 1, as TrenchBroom draws it. Locked
/// moves that come back round (`move` there and back) leave the offsets
/// where they were but turn a Valve 220 rotation once per move, so the
/// rotation may be turned none to three times; everything else is exact,
/// as the written text compares. `normal` is the face's normal.
pub(crate) fn same_in_place(before: &Alignment, after: &Alignment, normal: DVec3) -> bool {
    let mut turned = before.clone();
    for _ in 0..LOCK_TURNS {
        if exactly_same(&turned, after) {
            return true;
        }
        if !turned.valve {
            return false;
        }
        turned = turned.turned_by_lock(normal);
    }
    false
}

/// Exactly the same alignment. Standard axes follow the unchanged plane and
/// the rotation, so only Valve 220's stated axes are compared.
fn exactly_same(before: &Alignment, after: &Alignment) -> bool {
    let (before, after) = (before.unit_scaled(), after.unit_scaled());
    before.valve == after.valve
        && before.offset == after.offset
        && before.rotation == after.rotation
        && before.scale == after.scale
        && before.rest == after.rest
        && (!before.valve || before.axes == after.axes)
}

/// One step of an `f32` at `value`'s magnitude.
fn f32_step(value: f64) -> f64 {
    let magnitude = value.abs().max(1.0);
    2f64.powi(magnitude.log2().floor() as i32 - 23)
}

/// Texture-locked moves a diff absorbs between two files: each turns a
/// Valve 220 rotation once more, and for orthogonal axes four turns come
/// back round.
const LOCK_TURNS: usize = 4;

/// Whether `after`, on a face moved by `moved` from `before` in one or more
/// texture-locked moves, holds the alignment those moves give it: the lock
/// shift on the offsets, and on a Valve 220 face the rotation turned once
/// per move (none to three turns). `normal` is the face's normal before the
/// move.
pub(crate) fn locked_by_moves(
    before: &Alignment,
    after: &Alignment,
    moved: DVec3,
    centre: DVec3,
    size: Size,
    normal: DVec3,
) -> bool {
    let mut turned = before.clone();
    for _ in 0..LOCK_TURNS {
        if locked(&turned, after, moved, centre, size) {
            return true;
        }
        if !turned.valve {
            return false;
        }
        turned = turned.turned_by_lock(normal);
    }
    false
}

/// Whether `after`, on a face moved by `moved` from `before`, holds
/// `before`'s projection with the offsets texture lock gives it. `centre` is
/// the face's centre before the move; `size` the texture's size as
/// TrenchBroom found it.
fn locked(before: &Alignment, after: &Alignment, moved: DVec3, centre: DVec3, size: Size) -> bool {
    // A scale within 0.001 of 0 reads as 1, as TrenchBroom draws it.
    let (before, after) = (&before.unit_scaled(), &after.unit_scaled());
    if !before.same_projection(after) {
        return false;
    }
    (0..2).all(|axis| {
        let shift = moved.dot(before.axes[axis]) / before.scale[axis];
        let expected = before.offset[axis] - shift;
        let wrap = f64::from(size[axis]);
        let difference = after.offset[axis] - expected;
        let error = difference - (difference / wrap).round() * wrap;
        let slack = 2.0
            * f32_step(before.coordinate(axis, centre))
                .max(f32_step(after.coordinate(axis, centre + moved)))
            + SLACK;
        error.abs() <= slack
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valve(offset_u: f64, scale_u: f64) -> Alignment {
        Alignment {
            axes: [DVec3::X, DVec3::NEG_Y],
            offset: [offset_u, 0.0],
            rotation: 0.0,
            scale: [scale_u, 1.0],
            rest: Vec::new(),
            valve: true,
        }
    }

    #[test]
    fn whole_texture_sizes_count_as_the_lock_shift() {
        let moved = DVec3::new(100.0, 0.0, 0.0);
        let centre = DVec3::new(32.0, 32.0, 64.0);
        let before = valve(0.0, 1.0);
        // TrenchBroom writes -36 for a 64-texel texture; 28 is one size away.
        assert!(locked(&before, &valve(-36.0, 1.0), moved, centre, [64, 64]));
        assert!(locked(&before, &valve(28.0, 1.0), moved, centre, [64, 64]));
        assert!(!locked(&before, &valve(29.0, 1.0), moved, centre, [64, 64]));
        // Not found: any whole texel counts.
        assert!(locked(&before, &valve(29.0, 1.0), moved, centre, [1, 1]));
        assert!(!locked(&before, &valve(28.5, 1.0), moved, centre, [1, 1]));
        // Offsets left alone after a move are not the lock shift.
        assert!(!locked(&before, &valve(0.0, 1.0), moved, centre, [64, 64]));
    }

    #[test]
    fn repeated_moves_turn_the_valve_rotation_once_each() {
        let moved = DVec3::new(100.0, 0.0, 0.0);
        let centre = DVec3::new(32.0, 32.0, 64.0);
        let before = valve(0.0, 1.0);
        let turned = |rotation: f64| Alignment {
            rotation,
            ..valve(-36.0, 1.0)
        };
        let absorbed =
            |after: &Alignment| locked_by_moves(&before, after, moved, centre, [64, 64], DVec3::Z);
        // u = +x, v = -y on a floor: each locked move turns by 270.
        for rotation in [0.0, 270.0, 180.0, 90.0] {
            assert!(absorbed(&turned(rotation)), "{rotation}");
        }
        assert!(!absorbed(&turned(45.0)));
    }

    #[test]
    fn a_face_back_in_place_may_carry_the_turns_of_its_moves() {
        let before = valve(0.0, 1.0);
        let turned = |rotation: f64, offset_u: f64| Alignment {
            rotation,
            ..valve(offset_u, 1.0)
        };
        // u = +x, v = -y on a floor: there and back turns 0 to 270 to 180.
        for rotation in [0.0, 270.0, 180.0, 90.0] {
            assert!(
                same_in_place(&before, &turned(rotation, 0.0), DVec3::Z),
                "{rotation}"
            );
        }
        assert!(!same_in_place(&before, &turned(45.0, 0.0), DVec3::Z));
        // The offsets stay exact.
        assert!(!same_in_place(&before, &turned(180.0, 1.0), DVec3::Z));
        // A Standard face has no lock turn.
        let standard = |rotation: f64| Alignment {
            valve: false,
            ..turned(rotation, 0.0)
        };
        assert!(same_in_place(&standard(0.0), &standard(0.0), DVec3::Z));
        assert!(!same_in_place(&standard(0.0), &standard(180.0), DVec3::Z));
    }

    #[test]
    fn zero_scale_reads_as_one_scale() {
        let moved = DVec3::new(100.0, 0.0, 0.0);
        let centre = DVec3::new(32.0, 32.0, 64.0);
        let before = valve(0.0, 0.0);
        assert!(locked(&before, &valve(-36.0, 0.0), moved, centre, [64, 64]));
        assert!(locked(&before, &valve(-36.0, 1.0), moved, centre, [64, 64]));
        assert!(!locked(&before, &valve(0.0, 0.0), moved, centre, [64, 64]));
    }

    #[test]
    fn float_error_grows_with_distance_from_the_origin() {
        let moved = DVec3::new(100.0, 0.0, 0.0);
        let before = valve(0.0, 0.75);
        let near = DVec3::new(32.0, 32.0, 64.0);
        let far = DVec3::new(30032.0, 32.0, 64.0);
        assert!(locked(
            &before,
            &valve(-5.333_333_5, 0.75),
            moved,
            near,
            [64, 64]
        ));
        assert!(!locked(
            &before,
            &valve(-5.833_3, 0.75),
            moved,
            near,
            [64, 64]
        ));
        assert!(locked(
            &before,
            &valve(-5.332_031_2, 0.75),
            moved,
            far,
            [64, 64]
        ));
        assert!(!locked(&before, &valve(-5.4, 0.75), moved, far, [64, 64]));
    }

    #[test]
    fn standard_axes_follow_the_normal() {
        assert_eq!(paraxial_axes(DVec3::Z, 0.0), [DVec3::X, DVec3::NEG_Y]);
        assert_eq!(paraxial_axes(DVec3::NEG_X, 0.0), [DVec3::Y, DVec3::NEG_Z]);
        let turned = paraxial_axes(DVec3::Z, 90.0);
        assert!(turned[0].abs_diff_eq(DVec3::Y, 1e-9), "{turned:?}");
    }
}
