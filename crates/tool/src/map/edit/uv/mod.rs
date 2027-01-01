//! Texture lock: a face's texture fields after a rigid motion, as
//! TrenchBroom 2026.2 writes them with alignment lock on
//! (`BrushFace::transform`, then the face's UV coordinate system's
//! `transform`). Valve 220 faces carry their axes ([`parallel`]); Standard
//! faces recompute rotation, scale and offsets against a base pair
//! (`paraxial`). Translation, linked copies and rotation all come through
//! [`transform`]. The face verbs read a line's alignment as an
//! [`Alignment`] and write one back through [`realigned`]; `face copy`
//! copies one face's texture onto another through [`copied`].
//!
//! TrenchBroom holds offsets, rotation and scales in `f32`; this module
//! computes them the same way, since the written text depends on it, and
//! rewrites only the fields the editor's transform sets.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod copy;
pub(crate) mod parallel;
mod paraxial;
#[cfg(test)]
mod tests;

pub(crate) use copy::copied;
pub(crate) use parallel::WrapStyle;

use glam::DVec3;

use crate::map::document::{Face, Surface, SurfaceField};
use crate::map::merge_brushes::linked::Motion;
use crate::map::query::diff::textures::Size;
use crate::map::vm::{self, Mat4, Scalar};

/// Field positions on a Valve 220 face line: `[ ux uy uz uo ] [ vx vy vz
/// vo ] rotation sx sy`.
const VALVE_U: usize = 1;
const VALVE_V: usize = 7;
const VALVE_ROTATION: usize = 12;
/// On a Standard line: `uo vo rotation sx sy`.
const STANDARD_ROTATION: usize = 2;

/// Where `surface`'s rotation field sits among its fields.
pub(crate) fn rotation_field(surface: &Surface) -> usize {
    if surface.states_axes() {
        VALVE_ROTATION
    } else {
        STANDARD_ROTATION
    }
}

/// Where `surface`'s u and v offsets sit among its fields: a Valve 220
/// line holds each after its axis, a Standard line starts with them.
pub(crate) fn offset_fields(surface: &Surface) -> [usize; 2] {
    if surface.states_axes() {
        [VALVE_U + 3, VALVE_V + 3]
    } else {
        [0, 1]
    }
}

/// `BrushFaceAttributes`' alignment fields, in `f32` as TrenchBroom holds
/// them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Attributes {
    pub(crate) offset: [f32; 2],
    pub(crate) rotation: f32,
    pub(crate) scale: [f32; 2],
}

impl Attributes {
    /// Texture coordinates without offsets, plus the offsets.
    fn offset_sum(&self, coords: [f32; 2]) -> [f32; 2] {
        [coords[0] + self.offset[0], coords[1] + self.offset[1]]
    }

    /// The offsets that put the texel at `old` (with offsets) at the point
    /// whose coordinates without offsets are `new`: `modOffset` wraps the
    /// difference by `size`, truncating toward zero, then `correct(…, 4)`.
    /// One of no size ([`UNKNOWN`](crate::map::query::diff::textures::UNKNOWN))
    /// stays whole.
    fn lock_offset(&mut self, old: [f32; 2], new: [f32; 2], size: [f32; 2]) {
        for axis in 0..2 {
            let offset = old[axis] - new[axis];
            let wrapped = match size[axis] {
                0.0 => offset,
                size => mod_offset(offset, size),
            };
            self.offset[axis] = vm::correct(wrapped, 4);
        }
    }
}

/// `BrushFaceAttributes::modOffset` on one axis: `offset` less
/// `snapDown(offset, size)`, which is `size * round_down(offset / size)`,
/// and `round_down` is `vm::trunc`.
fn mod_offset(offset: f32, size: f32) -> f32 {
    offset - size * Scalar::trunc(offset / size)
}

/// A scale as TrenchBroom draws it (`safeScale`): one within 0.001 of zero
/// ([`draws_as_one`]) reads as 1.
pub(crate) fn drawn_scale(scale: f32) -> f32 {
    if draws_as_one(scale) { 1.0 } else { scale }
}

/// Whether TrenchBroom draws `scale` as 1 (`safeScale`): it lies within
/// 0.001 of zero (`vm::constants::almost_zero`).
pub(crate) fn draws_as_one(scale: f32) -> bool {
    f64::from(scale).abs() <= vm::ALMOST_ZERO
}

/// Why an edit cannot turn a face holding rotation field `rotation`, as
/// [`rotation_fault`] says, the rotation named: `rotation -1e10 lies …`.
pub(crate) fn unturnable(rotation: f32) -> Option<String> {
    let fault = rotation_fault(rotation)?;
    Some(if rotation.is_finite() {
        format!(
            "rotation {} {fault}",
            crate::map::style::number(from_f32(rotation))
        )
    } else {
        format!("rotation {fault}")
    })
}

/// [`unturnable`], as a refusal says it of a face, with what clears it. A
/// held rotation that is not finite faults whatever field an edit reaches:
/// `face set` turns Valve 220 axes by the rotation's change, which from it
/// is not a number, so only `face align reset`, which writes fresh axes,
/// clears it.
pub(crate) fn unturnable_advice(rotation: f32) -> Option<String> {
    let reason = unturnable(rotation)?;
    Some(if rotation.is_finite() {
        format!("its {reason}; set one with face set rotation=<angle> first")
    } else {
        format!("its {reason}; give it one with face align reset first")
    })
}

/// Why TrenchBroom cannot turn rotation field `rotation`, held in `f32`:
/// one so far below 0, `-inf` among them, that its `normalize_degrees`
/// never brings it into `[0, 360)` ([`vm::normalize_degrees`]), so the
/// editor would never return; or `inf` or `nan`, which `normalize_degrees`
/// turns into `nan` without looping. `None` for any other rotation.
pub(crate) fn rotation_fault(rotation: f32) -> Option<&'static str> {
    if rotation.is_nan() || rotation == f32::INFINITY {
        Some(PAST_LARGEST)
    } else if vm::normalize_degrees(rotation).is_nan() {
        Some("lies so far below 0 that TrenchBroom never brings it into [0, 360)")
    } else {
        None
    }
}

/// A field past the largest `f32`, which TrenchBroom holds as `inf`.
pub(crate) const PAST_LARGEST: &str = "lies past the largest number TrenchBroom can hold";

/// The first number on `surface`'s line that is not finite, by the name of
/// its field, with its value; `None` when every number is finite. No map
/// can hold one, and TrenchBroom could not read it back.
pub(crate) fn non_finite(surface: &Surface) -> Option<(&'static str, f64)> {
    let (at, value) = surface
        .fields
        .iter()
        .enumerate()
        .find_map(|(at, field)| match field {
            SurfaceField::Number(value) if !value.is_finite() => Some((at, *value)),
            _ => None,
        })?;
    let rotation = rotation_field(surface);
    let offsets = offset_fields(surface);
    let name = if at == rotation {
        "rotation"
    } else if at == rotation + 1 {
        "u scale"
    } else if at == rotation + 2 {
        "v scale"
    } else if at == offsets[0] {
        "u offset"
    } else if at == offsets[1] {
        "v offset"
    } else if !surface.states_axes() {
        "trailing field"
    } else if (VALVE_U..VALVE_U + 3).contains(&at) {
        "u axis"
    } else if (VALVE_V..VALVE_V + 3).contains(&at) {
        "v axis"
    } else {
        "trailing field"
    };
    Some((name, value))
}

/// `computeUVCoords`: `point` along each axis divided by its scale as drawn
/// ([`drawn_scale`]), in `f32`.
fn uv_coords(axes: [DVec3; 2], point: DVec3, scale: [f32; 2]) -> [f32; 2] {
    let drawn = |scale: f32| f64::from(drawn_scale(scale));
    [
        vm::dot(point, axes[0] / drawn(scale[0])) as f32,
        vm::dot(point, axes[1] / drawn(scale[1])) as f32,
    ]
}

/// An `f32` as the `f64` its shortest text reads back as, so it prints as
/// TrenchBroom prints the float (`0.1`, not `0.10000000149011612`).
pub(crate) fn from_f32(value: f32) -> f64 {
    format!("{value}").parse().unwrap_or(f64::from(value))
}

/// The scales a face line holds, in `f32` as TrenchBroom reads them;
/// `None` when a field TrenchBroom reads is not a number.
pub(crate) fn scale(surface: &Surface) -> Option<[f32; 2]> {
    Alignment::read(surface).map(|alignment| alignment.attributes.scale)
}

/// Whether texture lock wraps this face's offsets by its texture's size:
/// not when it holds a zero scale, since then [`transform`] leaves every
/// texture field as it is. Exactly 0, not [`draws_as_one`]'s range:
/// TrenchBroom's transform returns early only at 0, and wraps a scale
/// within 0.001 of it, drawn as 1, like any other.
pub(crate) fn wraps(surface: &Surface) -> bool {
    scale(surface).is_some_and(|scale| !scale.contains(&0.0))
}

fn number(fields: &[SurfaceField], at: usize) -> Option<f64> {
    match fields.get(at)? {
        SurfaceField::Number(value) => Some(*value),
        SurfaceField::Word(_) => None,
    }
}

/// A face line's alignment: its attributes, and its axes when it states
/// them (Valve 220).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Alignment {
    pub(crate) attributes: Attributes,
    pub(crate) axes: Option<[DVec3; 2]>,
}

impl Alignment {
    /// `None` when a field TrenchBroom reads is not a number.
    pub(crate) fn read(surface: &Surface) -> Option<Self> {
        let fields = &surface.fields;
        let f32_at = |at: usize| number(fields, at).map(|value| value as f32);
        let attributes = |offset: [usize; 2], rotation: usize| -> Option<Attributes> {
            Some(Attributes {
                offset: [f32_at(offset[0])?, f32_at(offset[1])?],
                rotation: f32_at(rotation)?,
                scale: [f32_at(rotation + 1)?, f32_at(rotation + 2)?],
            })
        };
        if surface.states_axes() {
            let axis = |at: usize| -> Option<DVec3> {
                Some(DVec3::new(
                    number(fields, at)?,
                    number(fields, at + 1)?,
                    number(fields, at + 2)?,
                ))
            };
            Some(Self {
                attributes: attributes([VALVE_U + 3, VALVE_V + 3], VALVE_ROTATION)?,
                axes: Some([axis(VALVE_U)?, axis(VALVE_V)?]),
            })
        } else {
            Some(Self {
                attributes: attributes([0, 1], STANDARD_ROTATION)?,
                axes: None,
            })
        }
    }

    /// `surface` with the fields TrenchBroom's transform sets: Valve 220
    /// axes, offsets and rotation (its scales never change); Standard
    /// offsets, rotation and scales.
    fn write(&self, surface: &mut Surface) {
        let fields = &mut surface.fields;
        let attributes = self.attributes;
        let mut put = |at: usize, value: f64| fields[at] = SurfaceField::Number(value);
        match self.axes {
            Some([u, v]) => {
                for (at, axis, offset) in [
                    (VALVE_U, u, attributes.offset[0]),
                    (VALVE_V, v, attributes.offset[1]),
                ] {
                    put(at, axis.x);
                    put(at + 1, axis.y);
                    put(at + 2, axis.z);
                    put(at + 3, from_f32(offset));
                }
                put(VALVE_ROTATION, from_f32(attributes.rotation));
            }
            None => {
                put(0, from_f32(attributes.offset[0]));
                put(1, from_f32(attributes.offset[1]));
                put(STANDARD_ROTATION, from_f32(attributes.rotation));
                put(STANDARD_ROTATION + 1, from_f32(attributes.scale[0]));
                put(STANDARD_ROTATION + 2, from_f32(attributes.scale[1]));
            }
        }
    }
}

/// `face` with every alignment field `alignment` holds written into its
/// line: offsets, rotation and scales, and a Valve 220 face's axes. A field
/// whose value does not change, as TrenchBroom holds it (`f32` for offsets,
/// rotation and scales, `f64` for axes), keeps its text, and a line whose
/// every field keeps its value keeps its text whole. The points, the name
/// and any trailing fields stay.
pub(crate) fn realigned(face: &Face, alignment: &Alignment) -> Face {
    let attributes = alignment.attributes;
    let mut wanted: Vec<(usize, f64)> = Vec::new();
    let (offsets, rotation) = match alignment.axes {
        Some(axes) => {
            for (at, axis) in [(VALVE_U, axes[0]), (VALVE_V, axes[1])] {
                wanted.extend([(at, axis.x), (at + 1, axis.y), (at + 2, axis.z)]);
            }
            ([VALVE_U + 3, VALVE_V + 3], VALVE_ROTATION)
        }
        None => ([0, 1], STANDARD_ROTATION),
    };
    let held_in_f32 = [
        (offsets[0], attributes.offset[0]),
        (offsets[1], attributes.offset[1]),
        (rotation, attributes.rotation),
        (rotation + 1, attributes.scale[0]),
        (rotation + 2, attributes.scale[1]),
    ];
    let mut edited = face.clone();
    let mut changed = false;
    let mut put = |at: usize, value: f64, same: bool| {
        if let Some(slot) = edited.surface.fields.get_mut(at)
            && !same
        {
            *slot = SurfaceField::Number(value);
            changed = true;
        }
    };
    let fields = &face.surface.fields;
    for (at, value) in wanted {
        put(at, value, number(fields, at) == Some(value));
    }
    for (at, value) in held_in_f32 {
        let same = number(fields, at).map(|held| held as f32) == Some(value);
        put(at, from_f32(value), same);
    }
    if changed {
        edited.source.text = None;
    }
    edited
}

/// The axes a face's texture lies along, as TrenchBroom projects them
/// (`UVCoordSystem::computeUVCoords`): a Valve 220 face's own, as stated,
/// so an axis of length 2 draws the texture twice as often; a Standard
/// face's base pair for its normal, turned by its rotation, unit length.
/// `None` for a face with no plane or a field that is not a number.
pub(crate) fn texture_axes(face: &Face) -> Option<[DVec3; 2]> {
    let alignment = Alignment::read(&face.surface)?;
    match alignment.axes {
        Some(axes) => Some(axes),
        None => {
            let plane = vm::Plane::from_points(&face.points)?;
            Some(paraxial::Paraxial::new(plane.normal, alignment.attributes.rotation).axes)
        }
    }
}

/// How far `polygon`, the face's polygon, reaches along each of the face's
/// texture axes ([`texture_axes`]): the greatest projection of a vertex
/// less the least, in map units times the axis's length. Over a scale as
/// drawn it is the texels the face spans on that axis, so `face align fit`
/// sets a scale from it and `show` reads repeats from it. `None` as for
/// [`texture_axes`], and for an empty polygon.
pub(crate) fn extents(face: &Face, polygon: &[DVec3]) -> Option<[f64; 2]> {
    if polygon.is_empty() {
        return None;
    }
    let axes = texture_axes(face)?;
    Some(axes.map(|axis| {
        let along = polygon.iter().map(|&point| vm::dot(point, axis));
        let low = along.clone().fold(f64::INFINITY, f64::min);
        let high = along.fold(f64::NEG_INFINITY, f64::max);
        high - low
    }))
}

/// `motion` as the editor's 4×4 transformation matrix.
fn matrix(motion: &Motion) -> Mat4 {
    let (r, t) = (motion.rotation, motion.translation);
    #[rustfmt::skip]
    let rows = [
        r.x_axis.x, r.y_axis.x, r.z_axis.x, t.x,
        r.x_axis.y, r.y_axis.y, r.z_axis.y, t.y,
        r.x_axis.z, r.y_axis.z, r.z_axis.z, t.z,
        0.0, 0.0, 0.0, 1.0,
    ];
    Mat4::from_rows(rows)
}

/// `face`'s texture fields after `motion` carries it, with texture lock:
/// the texel at `invariant` (the face's centre before the motion, the
/// average of its polygon's vertices, as `BrushFace::transform` takes it)
/// lands where `invariant` lands, offsets wrapped by `size` (the texture's
/// size as TrenchBroom finds it). The face's points are the caller's.
pub(crate) fn transform(face: &Face, invariant: DVec3, motion: &Motion, size: Size) -> Surface {
    transform_by(face, invariant, &matrix(motion), None, size)
}

/// [`transform`] for a line whose points stay as they are: `landing`, those
/// of the face `motion` carries `face` onto. A Standard face projects along
/// the base plane nearest its normal, and TrenchBroom takes that normal from
/// the points on the line. A wall at 45° lies as near two base planes, so
/// points computed anew could pick the other one and mirror the texture.
pub(crate) fn transform_onto(
    face: &Face,
    invariant: DVec3,
    motion: &Motion,
    landing: &[DVec3; 3],
    size: Size,
) -> Surface {
    let normal = vm::Plane::from_points(landing).map(|plane| plane.normal);
    transform_by(face, invariant, &matrix(motion), normal, size)
}

/// [`transform`] under any affine `transformation`, as the editor's
/// `transform` takes one; TrenchBroom's own tests scale and shear faces.
/// `landing` is the new boundary's normal when the caller holds it.
fn transform_by(
    face: &Face,
    invariant: DVec3,
    transformation: &Mat4,
    landing: Option<DVec3>,
    size: Size,
) -> Surface {
    let mut surface = face.surface.clone();
    let (Some(old), Some(mut alignment)) = (
        vm::Plane::from_points(&face.points),
        Alignment::read(&face.surface),
    ) else {
        return surface;
    };
    // Both coordinate systems return before touching a field when either
    // scale is 0; only the points move.
    if alignment.attributes.scale.contains(&0.0) {
        return surface;
    }
    let size = size.map(|texels| texels as f32);
    let attributes = &mut alignment.attributes;
    let moved = match &mut alignment.axes {
        Some(axes) => parallel::transform(
            axes,
            attributes,
            old.normal,
            transformation,
            size,
            invariant,
        ),
        None => paraxial::transform(
            attributes,
            &old,
            landing.unwrap_or_else(|| new_normal(&face.points, &old, transformation)),
            transformation,
            size,
            invariant,
        ),
    };
    if moved.is_some() {
        alignment.write(&mut surface);
    }
    surface
}

/// The normal of the face's new boundary, the one input of the editor's
/// transform that reads the moved points (Standard only). Points a motion
/// takes so far that they collapse onto a line leave TrenchBroom no face
/// (`setPoints` fails); the transformed normal keeps the computation going,
/// its texture coordinates then overflow `f32`, and `move` refuses a field
/// that is not finite.
fn new_normal(points: &[DVec3; 3], old: &vm::Plane, transformation: &Mat4) -> DVec3 {
    vm::Plane::from_points(&moved_points(points, old, transformation)).map_or_else(
        || vm::normalize(transformation.without_translation().point(old.normal)),
        |plane| plane.normal,
    )
}

/// The face's points after `transformation`, as `BrushFace::transform`
/// sets them before the UV transform runs: each transformed, the last two
/// swapped when they no longer wind about the transformed normal (a
/// mirror), each corrected to a whole number within 0.001
/// (`correctPoints`). The new boundary is the plane through them.
fn moved_points(points: &[DVec3; 3], old: &vm::Plane, transformation: &Mat4) -> [DVec3; 3] {
    let normal = vm::normalize(transformation.without_translation().point(old.normal));
    let mut moved = points.map(|point| transformation.point(point));
    if vm::dot(vm::cross(moved[2] - moved[0], moved[1] - moved[0]), normal) < 0.0 {
        moved.swap(1, 2);
    }
    moved.map(|point| {
        DVec3::new(
            vm::correct(point.x, 0),
            vm::correct(point.y, 0),
            vm::correct(point.z, 0),
        )
    })
}
