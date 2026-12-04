//! Emissive membership at its pipeline seam: fragment centroids before the
//! atlas cut, then volume members and area glow over the final faces.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::time::Instant;

use glam::DVec3;
use postretro_level_format::area_glow::AreaGlowSection;
use postretro_level_format::emissive::{EmissiveSection, EmissiveTexture};

use crate::geometry::GeometryResult;
use crate::map_data::MapData;
use crate::reporter::{Timings, WallSpan};

/// Each pre-cut face's centroid when the map has an emissive volume, and the
/// span they took.
pub(super) fn fragment_centroids(
    map_data: &MapData,
    geo_result: &GeometryResult,
) -> (Vec<Option<DVec3>>, WallSpan) {
    // Emissive membership is per BSP fragment: each pre-cut face tests its
    // own centroid, so it is taken here, before the cut, and every atlas
    // sub-face inherits its fragment's, so the cut never splits a membership.
    // Membership itself waits for `_e` facts after the texture stage.
    let centroids_start = Instant::now();
    let fragment_centroids = if map_data.emissive_volumes.is_empty() {
        Vec::new()
    } else {
        crate::emissive_membership::fragment_centroids(geo_result)
    };
    (fragment_centroids, WallSpan::since(centroids_start))
}

/// What emissive membership reads: the final faces and the texture stage's
/// `_e` facts.
pub(super) struct MembershipInputs<'a> {
    pub(super) map_data: &'a MapData,
    pub(super) geo_result: &'a GeometryResult,
    pub(super) face_brushes: &'a [Option<u32>],
    pub(super) fragment_centroids: &'a [Option<DVec3>],
    pub(super) centroids_span: WallSpan,
    pub(super) emissive_textures: Vec<EmissiveTexture>,
    pub(super) has_emissive_map: &'a [bool],
    pub(super) raw_slot_for_map_light: &'a [u32],
    pub(super) timings: &'a mut Timings,
}

/// The Emissive section and area glow (id 62) over the final faces.
pub(super) fn resolve_membership(
    inputs: MembershipInputs<'_>,
) -> anyhow::Result<(EmissiveSection, Option<AreaGlowSection>)> {
    let MembershipInputs {
        map_data,
        geo_result,
        face_brushes,
        fragment_centroids,
        centroids_span,
        emissive_textures,
        has_emissive_map,
        raw_slot_for_map_light,
        timings,
    } = inputs;
    // Emissive membership lists final faces: the atlas cut is done and no
    // later stage reorders faces, so its indices are the ones Geometry
    // (id 17) packs, each tested at its pre-cut fragment's centroid (above).
    // It precedes reflection capture, which shades each member face at its
    // volume's reference state.
    let membership_start = Instant::now();
    // `light_area` faces glow with their light alone: membership skips them.
    let area_faces = crate::area_light::area_light_faces(&map_data.area_lights, face_brushes);
    let emissive_section = postretro_level_format::emissive::EmissiveSection {
        textures: emissive_textures,
        volumes: crate::emissive_membership::resolve_emissive_volume_records(
            &map_data.emissive_volumes,
            geo_result,
            fragment_centroids,
            has_emissive_map,
            &area_faces,
        ),
    };
    crate::emissive_membership::refuse_members_beside_a_triangle_less_face(
        &map_data.emissive_volumes,
        &emissive_section.volumes,
        geo_result,
        face_brushes,
    )?;
    // Area glow (id 62) stamps final faces after the light namespaces are
    // fixed, so each light names its own compose slot (research.md O4); it
    // precedes reflection capture, which shades area faces at their light's
    // reference state. `None` for a map with no area light.
    let area_glow_section = crate::area_light::build_area_glow_section(
        &map_data.area_lights,
        &map_data.lights,
        raw_slot_for_map_light,
        geo_result,
        face_brushes,
        has_emissive_map,
    )?;
    // Listed alone, not a stage: it runs uncached on every build. Its two
    // stretches sit either side of the atlas cut.
    timings.row_over(
        "Emissive Membership",
        vec![centroids_span, WallSpan::since(membership_start)],
    );
    Ok((emissive_section, area_glow_section))
}
