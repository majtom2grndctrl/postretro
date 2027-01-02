//! Valve 220's texture projection, `ParallelUVCoordSystem` in TrenchBroom
//! 2026.2 (`lib/TbMdlLib/src/ParallelUVCoordSystem.cpp`): the axes are the
//! face's own, stated on its line, and a transform carries them with the
//! face, so the texture lies on the moved face exactly as before.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::{Attributes, uv_coords};
use crate::map::vm::{self, Mat4, Quat};

/// The axes `ParallelUVCoordSystem`'s constructor gives a new face:
/// [`initial_axes`] for `normal`, then `applyRotation` by the face's
/// rotation field, always, even at 0. TrenchBroom hands the field, in
/// degrees, to `applyRotation`, which takes radians, so a rotation of 45
/// turns the axes 45 radians while the field records 45. The turn at 0
/// still runs, and leaves a `-0` component of the initial axes `+0`.
pub(crate) fn constructed_axes(normal: DVec3, rotation: f32) -> [DVec3; 2] {
    apply_rotation(initial_axes(normal), normal, f64::from(rotation))
}

/// `computeInitialAxes`: two axes perpendicular to `normal` and to each
/// other, a new face's axes before its rotation.
fn initial_axes(normal: DVec3) -> [DVec3; 2] {
    let u = if abs_max_axis(normal) == 2 {
        vm::normalize(vm::cross(DVec3::Y, normal))
    } else {
        vm::normalize(vm::cross(DVec3::Z, normal))
    };
    [u, vm::normalize(vm::cross(u, normal))]
}

/// `vm::find_abs_max_component`: the index left last by `vm::detail::sort`,
/// a quicksort on absolute value, so ties fall as the editor's do.
fn abs_max_axis(v: DVec3) -> usize {
    fn sort(slice: &mut [(f64, usize)]) {
        if slice.len() <= 1 {
            return;
        }
        let mut mid = 0;
        for i in 1..slice.len() {
            if slice[i].0 < slice[0].0 {
                mid += 1;
                slice.swap(mid, i);
            }
        }
        slice.swap(0, mid);
        let (left, right) = slice.split_at_mut(mid);
        sort(left);
        sort(&mut right[1..]);
    }
    let mut elements = [(v.x.abs(), 0), (v.y.abs(), 1), (v.z.abs(), 2)];
    sort(&mut elements);
    elements[2].1
}

/// `normal()`: the texture's normal, `normalize(cross(u, v))`.
fn texture_normal(axes: [DVec3; 2]) -> DVec3 {
    vm::normalize(vm::cross(axes[0], axes[1]))
}

/// `applyRotation`: both axes turned counter-clockwise by `radians` about
/// `normal`.
fn apply_rotation(axes: [DVec3; 2], normal: DVec3, radians: f64) -> [DVec3; 2] {
    let turn = Quat::new(normal, radians);
    [turn.rotate(axes[0]), turn.rotate(axes[1])]
}

/// `setRotation`: the axes turned from rotation field `old` to `new`, both
/// in degrees counter-clockwise about the texture normal. The difference is
/// taken in `f32`, as TrenchBroom holds the field, and a zero difference
/// leaves the axes untouched.
///
/// A multiple of 90 turns them exactly, where TrenchBroom's arithmetic
/// leaves noise such as 4.37e-8: `merge-brushes` joins only equal surfaces,
/// and the noise parts one from its like.
pub(crate) fn set_rotation(axes: [DVec3; 2], old: f32, new: f32) -> [DVec3; 2] {
    let delta = new - old;
    if delta == 0.0 {
        return axes;
    }
    // Axes of no normal have none to turn about; the caller refuses what
    // TrenchBroom's arithmetic makes of them.
    if let Some(quarters) = quarters(delta).filter(|_| texture_normal(axes).is_finite()) {
        return quarter_turned(axes, quarters);
    }
    apply_rotation(
        axes,
        texture_normal(axes),
        f64::from(vm::to_radians32(delta)),
    )
}

/// The step of an `f32` between 256 and 512.
const ROUNDED: f64 = 4e-5;

/// How many quarter turns `degrees` is, but for what an `f32` under 360
/// rounds away; `None` where it is no multiple of 90.
fn quarters(degrees: f32) -> Option<u8> {
    let quarters = (f64::from(degrees) / 90.0).round();
    let apart = (f64::from(degrees) - 90.0 * quarters).abs();
    (apart < ROUNDED).then_some(quarters.rem_euclid(4.0) as u8)
}

/// `axes` turned by `quarters` counter-clockwise about the texture normal.
/// Square axes of one length trade places, so none of their digits change.
fn quarter_turned(axes: [DVec3; 2], quarters: u8) -> [DVec3; 2] {
    let [u, v] = axes;
    let square = vm::dot(u, v) == 0.0 && vm::dot(u, u) == vm::dot(v, v);
    let normal = texture_normal(axes);
    let once = |[u, v]: [DVec3; 2]| match square {
        true => [v, -u],
        false => [vm::cross(normal, u), vm::cross(normal, v)],
    };
    let turned = match quarters {
        0 => return axes,
        1 => once(axes),
        2 => [-u, -v],
        _ => once([-u, -v]),
    };
    // No `-0`.
    turned.map(|axis| axis + DVec3::ZERO)
}

/// How `UVCoordSystem::setNormal` wraps a texture onto a face whose normal
/// differs from the one its axes were made for (`WrapStyle`): Alt-click's
/// projection, or Alt-Shift-click's rotation about the edge the two planes
/// share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WrapStyle {
    Projection,
    Rotation,
}

/// `UVCoordSystem::setNormal`, with `ParallelUVCoordSystem`'s two updates:
/// `axes`, made for a face whose normal is `old_normal`, for a face whose
/// normal is `new_normal`. Equal normals, compared exactly, keep the axes.
pub(crate) fn set_normal(
    axes: [DVec3; 2],
    old_normal: DVec3,
    new_normal: DVec3,
    style: WrapStyle,
) -> [DVec3; 2] {
    if old_normal == new_normal {
        return axes;
    }
    match style {
        WrapStyle::Rotation => update_normal_with_rotation(axes, old_normal, new_normal),
        WrapStyle::Projection => update_normal_with_projection(axes, new_normal),
    }
}

/// `updateNormalWithProjection`: the face of a cube whose front is the
/// texture's plane, the back its axes swapped and the other four quarter
/// turns about `u` and `v`, whose texture normal lies closest to
/// `new_normal`. The front and the back keep the axes as they are, so only
/// a quarter turn changes them; equal candidates fall to the first, as
/// `std::ranges::max_element` keeps the first of equal maxima.
fn update_normal_with_projection(axes: [DVec3; 2], new_normal: DVec3) -> [DVec3; 2] {
    let [u, v] = axes;
    let mut candidates = vec![[u, v], [v, u]];
    for turn in [
        Quat::new(vm::normalize(u), vm::to_radians64(90.0)),
        Quat::new(vm::normalize(u), vm::to_radians64(-90.0)),
        Quat::new(vm::normalize(v), vm::to_radians64(90.0)),
        Quat::new(vm::normalize(v), vm::to_radians64(-90.0)),
    ] {
        candidates.push([turn.rotate(u), turn.rotate(v)]);
    }
    let mut best = 0;
    let mut best_cos = f64::NAN;
    for (index, candidate) in candidates.iter().enumerate() {
        let normal = vm::normalize(vm::cross(candidate[0], candidate[1]));
        let cos = vm::dot(normal, new_normal);
        if index == 0 || best_cos < cos {
            best = index;
            best_cos = cos;
        }
    }
    if best >= 2 { candidates[best] } else { axes }
}

/// `updateNormalWithRotation`: both axes turned about `cross(old, new)` by
/// the angle from the old normal to the new. Normals the same or opposite,
/// whose cross product is exactly zero, keep the axes.
fn update_normal_with_rotation(
    axes: [DVec3; 2],
    old_normal: DVec3,
    new_normal: DVec3,
) -> [DVec3; 2] {
    let cross = vm::cross(old_normal, new_normal);
    if cross == DVec3::ZERO {
        return axes;
    }
    let axis = vm::normalize(cross);
    let angle = vm::measure_angle(new_normal, old_normal, axis);
    let turn = Quat::new(axis, angle);
    [turn.rotate(axes[0]), turn.rotate(axes[1])]
}

/// `computeRotationAngle`, in degrees: how far `transform` turns the
/// texture about the face's new normal. It measures from the transformed
/// `u` to `v` carried by the shortest turn between the old and new
/// normals; for a pure translation that is the angle from `u` to `v`.
fn rotation_angle(axes: [DVec3; 2], old_normal: DVec3, transform: &Mat4) -> f32 {
    let linear = transform.without_translation();
    let new_normal = vm::normalize(linear.point(old_normal));
    let between = Quat::between(old_normal, new_normal);
    let new_u = vm::normalize(linear.point(axes[0]));
    let carried_v = vm::normalize(between.rotate(axes[1]));
    vm::to_degrees64(vm::measure_angle(carried_v, new_u, new_normal)) as f32
}

/// The rotation field after `transform`: `rotation` turned by
/// [`rotation_angle`], into `[0, 360)` and corrected, in `f32`.
pub(crate) fn turned_rotation(
    rotation: f32,
    axes: [DVec3; 2],
    old_normal: DVec3,
    transform: &Mat4,
) -> f32 {
    let delta = rotation_angle(axes, old_normal, transform);
    vm::correct(vm::normalize_degrees(rotation + delta), 4)
}

/// `transform` with alignment lock on: the face whose old boundary normal
/// is `old_normal` moved by `transform`. The rotation field turns by
/// [`rotation_angle`]; the axes become the rows of `worldToTex *
/// inverse(transform)`; the offsets keep the texel at `invariant` (the
/// face's centre before the move) where it was, wrapped by `size`. `None`
/// leaves the face as it was: a transform with no inverse, which no rigid
/// motion is. The caller has already left a face held at scale 0 alone.
pub(super) fn transform(
    axes: &mut [DVec3; 2],
    attributes: &mut Attributes,
    old_normal: DVec3,
    transform: &Mat4,
    size: [f32; 2],
    invariant: DVec3,
) -> Option<()> {
    let inverse = transform.inverse()?;
    attributes.rotation = turned_rotation(attributes.rotation, *axes, old_normal, transform);

    let old_coords = attributes.offset_sum(uv_coords(*axes, invariant, attributes.scale));

    let [u, v] = *axes;
    let n = texture_normal(*axes);
    #[rustfmt::skip]
    let world_to_texture = Mat4::from_rows([
        u.x, u.y, u.z, 0.0,
        v.x, v.y, v.z, 0.0,
        n.x, n.y, n.z, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]);
    let carried = world_to_texture * inverse;
    *axes = [
        DVec3::new(carried.0[0][0], carried.0[1][0], carried.0[2][0]),
        DVec3::new(carried.0[0][1], carried.0[1][1], carried.0[2][1]),
    ];

    let new_coords = uv_coords(*axes, transform.point(invariant), attributes.scale);
    attributes.lock_offset(old_coords, new_coords, size);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abs_max_axis_breaks_ties_as_the_editors_quicksort_does() {
        assert_eq!(abs_max_axis(DVec3::new(0.0, 0.0, -1.0)), 2);
        assert_eq!(abs_max_axis(DVec3::new(1.0, 1.0, 0.0)), 1);
        assert_eq!(abs_max_axis(DVec3::new(1.0, 1.0, 1.0)), 2);
        assert_eq!(abs_max_axis(DVec3::new(1.0, 0.0, 1.0)), 2);
    }
}
