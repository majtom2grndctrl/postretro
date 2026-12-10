// Fluid reflection probe bindings: each face's per-vertex probe index and the draw predicate's bound face.
// See: context/lib/rendering_pipeline.md §7.3a · context/lib/resource_management.md §5

use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
use postretro_level_format::reflection_probes::ReflectionProbesSection;

use super::FluidFaceDriftMap;
use super::reflection::FLUID_REFLECTION_NO_PROBE;
use super::reflection_probe_gate::usable_probe_section;

/// Per-vertex probe indices for the mesh `face_maps` describe (one map per
/// surface face of every volume, in record order, as
/// [`super::FluidSurfaceMesh::face_drift_maps`]). Every vertex a bound face
/// owns, grid crossings included, takes its binding's probe; every other
/// vertex takes [`FLUID_REFLECTION_NO_PROBE`]. A binding naming a face or
/// probe that does not exist binds nothing.
pub fn fill_probe_indices(
    volumes: &[EnvironmentVolumeRecord],
    face_maps: &[Option<FluidFaceDriftMap>],
    section: Option<&ReflectionProbesSection>,
    indices: &mut [u32],
) {
    indices.fill(FLUID_REFLECTION_NO_PROBE);
    let Some(section) = usable_probe_section(section) else {
        return;
    };
    let mut face_start = Vec::with_capacity(volumes.len());
    let mut faces = 0usize;
    for volume in volumes {
        face_start.push(faces);
        faces += volume.surface_faces.len();
    }
    for binding in &section.fluid_bindings {
        let volume = binding.volume as usize;
        let face = binding.face as usize;
        let (Some(&start), Some(record)) = (face_start.get(volume), volumes.get(volume)) else {
            continue;
        };
        if face >= record.surface_faces.len() || binding.probe as usize >= section.probes.len() {
            continue;
        }
        let Some(Some(map)) = face_maps.get(start + face) else {
            continue;
        };
        let first = map.vertex_start as usize;
        if let Some(vertices) = indices.get_mut(first..first + map.vertex_count as usize) {
            vertices.fill(binding.probe);
        }
    }
}

/// Whether any surface face of installed volume `volume` binds a probe.
/// Bindings ascend by (volume, face), so this is one binary search.
pub fn volume_has_bound_face(section: Option<&ReflectionProbesSection>, volume: usize) -> bool {
    let Some(section) = usable_probe_section(section) else {
        return false;
    };
    let first = section
        .fluid_bindings
        .partition_point(|binding| (binding.volume as usize) < volume);
    section
        .fluid_bindings
        .get(first)
        .is_some_and(|binding| binding.volume as usize == volume)
}
