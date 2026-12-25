// Glossy placement's gate: unless `--no-glossy-reflections` opts out, each material's opt-in read once, the census line, and the world faces placement binds.
// See: context/lib/resource_management.md §5.4

use crate::governor::Governor;

use super::ReflectionProbeInputs;
use super::glossy_census::report_census;
use super::glossy_materials::GlossyMaterials;
use super::placement::ReflectorFace;
use super::world_reflectors::{bound_reflector_faces, world_reflector_faces};

/// The glossy world faces placement binds, in id-17 order: none when
/// `inputs.glossy_reflections` is off (`--no-glossy-reflections`). Opted out,
/// no sidecar is read, so the build pays nothing for glossy support and an
/// unreadable sidecar warns nothing; the census line, which needs those
/// reads, logs only when glossy reflections are on.
pub(crate) fn glossy_world_faces(
    inputs: &ReflectionProbeInputs<'_>,
    governor: &Governor,
) -> Vec<ReflectorFace> {
    if !inputs.glossy_reflections {
        return Vec::new();
    }
    let materials = GlossyMaterials::read(
        inputs.geometry,
        inputs.surface_classes,
        inputs.texture_keys,
        inputs.prm_root,
        governor,
    );
    report_census(inputs.geometry, &materials);
    let reflectors = world_reflector_faces(inputs.geometry, &materials);
    let faces = bound_reflector_faces(&reflectors);
    let up = faces.iter().filter(|face| face.facing.is_up()).count();
    log::info!(
        "[ReflectionProbes] glossy reflections on: {} glossy world face(s) take probes, {up} \
         facing up and {} walls, ceilings or slopes",
        faces.len(),
        faces.len() - up,
    );
    faces
}
