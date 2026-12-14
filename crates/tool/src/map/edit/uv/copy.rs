//! Copying one face's texture onto another, as TrenchBroom 2026.2's
//! Alt-click transfer writes it (`SetBrushFaceAttributesTool.cpp`
//! `transferFaceAttributes`): every attribute but the content flags first
//! (`setBrushFaceAttributes(copyAllExceptContentFlags(…))`, so the face
//! attributes update's `evaluate` runs), then, for a source with a UV
//! snapshot, `copyUV` (`BrushFace::copyUVCoordSystemFromFace`), which wraps
//! the source's axes onto the target across the edge their planes share and
//! moves the offsets so the texture runs on across that edge.
//!
//! Only a Valve 220 face has a snapshot
//! (`ParallelUVCoordSystem::takeSnapshot`); a Standard face's
//! (`ParaxialUVCoordSystem::takeSnapshot`) is null, so a Standard target
//! takes the source's fields and nothing more, and the paraxial
//! `updateNormalWith*` never run here.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::parallel::{self, WrapStyle};
use super::{Alignment, Attributes, mod_offset, realigned, uv_coords};
use crate::map::document::Face;
use crate::map::query::diff::textures::Size;
use crate::map::vm;

/// `target` after TrenchBroom copies `source` onto it: the source's texture
/// name, offsets, scales and rotation (into `[0, 360)`, as `evaluate` puts
/// every rotation it sets), and on a Valve 220 face the source's axes
/// wrapped onto `target`'s plane by `style` with its offsets adjusted
/// ([`copy_uv_coord_system`]). `centre` is the target's centre, the average
/// of its polygon's vertices (`BrushFace::center`); `size` is the size of
/// the copied texture as TrenchBroom finds it, which the target holds by
/// the time `copyUV` runs. A field whose value does not change keeps its
/// text ([`realigned`]); trailing fields stay the target's.
///
/// `Err` names why the copy cannot be read or written: a field that is not
/// a number, a source rotation TrenchBroom never brings into `[0, 360)`, a
/// face with no plane, or faces of different formats.
pub(crate) fn copied(
    source: &Face,
    target: &Face,
    centre: DVec3,
    size: Size,
    style: WrapStyle,
) -> Result<Copied, String> {
    let unreadable = "its alignment fields, or the source's, are not all numbers";
    let from = Alignment::read(&source.surface).ok_or(unreadable)?;
    let onto = Alignment::read(&target.surface).ok_or(unreadable)?;
    // `evaluate`: each field set to the source's, the rotation through
    // `normalize_degrees`. `setAttributes` then turns a Valve 220 target's
    // own axes by the rotation's change, but the snapshot below replaces
    // them.
    let mut attributes = from.attributes;
    if let Some(reason) = super::unturnable(attributes.rotation) {
        return Err(format!("the source face's {reason}"));
    }
    attributes.rotation = vm::normalize_degrees(attributes.rotation);
    let mut wrapped = false;
    let axes = match (from.axes, onto.axes) {
        (Some(snapshot), Some(_)) => {
            let source_plane =
                vm::Plane::from_points(&source.points).ok_or("the source face has no plane")?;
            let target_plane = vm::Plane::from_points(&target.points).ok_or("it has no plane")?;
            let (axes, seam) = copy_uv_coord_system(
                snapshot,
                &from.attributes,
                &source_plane,
                &target_plane,
                centre,
                &mut attributes,
                size.map(|texels| texels as f32),
                style,
            );
            wrapped = seam;
            Some(axes)
        }
        (None, None) => None,
        _ => {
            return Err(
                "it and the source face are in different map formats, Valve 220 and Standard"
                    .to_string(),
            );
        }
    };
    let mut renamed = target.clone();
    if renamed.surface.texture != source.surface.texture {
        renamed.set_texture(&source.surface.texture);
    }
    Ok(Copied {
        face: realigned(&renamed, &Alignment { attributes, axes }),
        wrapped,
    })
}

/// A face after [`copied`], and whether its offsets were wrapped by the
/// texture's size: a Valve 220 face whose plane meets the source's.
pub(crate) struct Copied {
    pub(crate) face: Face,
    pub(crate) wrapped: bool,
}

/// `BrushFace::copyUVCoordSystemFromFace`: the axes of `snapshot`, the
/// source face's (on `source_plane`, with `source_attributes`), wrapped onto
/// `target_plane` by `style` (`UVCoordSystem::setNormal`). When the planes
/// meet in a line, the seam, `attributes`' offsets (the target's, already
/// the source's copied) move so the texture coordinate at the target's
/// `centre` projected onto the seam is the one the source gives there:
/// `correct(modOffset(offset + desired − current), 4)`, wrapped by `size`.
/// Parallel planes have no seam and keep the offsets. Returns the axes, and
/// whether the offsets moved.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors copyUVCoordSystemFromFace's inputs"
)]
pub(super) fn copy_uv_coord_system(
    snapshot: [DVec3; 2],
    source_attributes: &Attributes,
    source_plane: &vm::Plane,
    target_plane: &vm::Plane,
    centre: DVec3,
    attributes: &mut Attributes,
    size: [f32; 2],
    style: WrapStyle,
) -> ([DVec3; 2], bool) {
    // A point on both planes: `intersect_plane_plane(…).value_or(line3d{})`,
    // so parallel planes give the zero line and the origin.
    let seam = vm::intersect_plane_plane(source_plane, target_plane).unwrap_or_default();
    let reference = seam.project(centre);

    // The source's texture coordinate there, with the restored snapshot.
    let desired =
        source_attributes.offset_sum(uv_coords(snapshot, reference, source_attributes.scale));
    let axes = parallel::set_normal(snapshot, source_plane.normal, target_plane.normal, style);

    let on_seam = !vm::is_zero(seam.direction, vm::ALMOST_ZERO);
    if on_seam {
        let current = attributes.offset_sum(uv_coords(axes, reference, attributes.scale));
        for axis in 0..2 {
            let change = desired[axis] - current[axis];
            let offset = attributes.offset[axis] + change;
            attributes.offset[axis] = vm::correct(mod_offset(offset, size[axis]), 4);
        }
    }
    (axes, on_seam)
}
