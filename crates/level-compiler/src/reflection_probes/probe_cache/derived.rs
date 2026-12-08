// Reflection-probe derived inputs: what shading can read from a summary's faces, derived against this build's sections and never stored.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};

use glam::Vec3;
use postretro_level_format::emissive::EmissiveTexture;
use postretro_level_format::reflection_probes::REFLECTION_PROBE_LIGHTS_PER_PROBE;

use super::fold::Fold;
use super::summary::HitFaceSummary;
use crate::brush_identity::StableSideId;
use crate::geometry::StableFaceId;
use crate::map_data::TextureProjection;
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::emissive_factor::AreaGlowTerm;
use crate::reflection_probes::reference::REFERENCE_MEAN_SAMPLES;
use crate::reflection_probes::sh_sample::PRODUCTION_PROBE_OCCLUSION;
use crate::reflection_probes::shading::{CaptureScene, PRODUCTION_INDIRECT_WEIGHT};

/// How far past a face's corners a hit on it may lie: the tracer's
/// tolerance (a tolerance hit's point is up to τ off its triangle) and the
/// rounding of an interpolated point, with room to spare. Bounds-derived
/// reads are a superset by design.
const FACE_BOUNDS_PAD_M: f32 = 0.01;

/// `count` memos, each filled the first time it is read.
fn lazy<T>(count: usize) -> Vec<OnceLock<T>> {
    (0..count).map(|_| OnceLock::new()).collect()
}

/// What one probe's shading can read: the digest a cache entry is keyed on
/// beside its identity, and the animated lights it names.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::reflection_probes) struct Derived {
    pub(in crate::reflection_probes) digest: [u8; 32],
    /// Roster indices, ascending. Every share the capture can store names
    /// one; the entry names each by its rank here.
    pub(in crate::reflection_probes) lights: Vec<u32>,
}

/// A structure that names animated lights: its light-free digest, the
/// digest of its light sequence as ranks among its own distinct lights, and
/// those lights ascending. A probe folds its lights by the probe's ranks.
struct Lit {
    digest: [u8; 32],
    sequence: [u8; 32],
    lights: Vec<u32>,
}

impl Lit {
    fn of(bytes: &[u8], sequence: &[u32]) -> Self {
        let mut lights = sequence.to_vec();
        lights.sort_unstable();
        lights.dedup();
        let mut ranks = Fold::new("light sequence");
        ranks.u64(sequence.len() as u64);
        for light in sequence {
            ranks.u32(lights.binary_search(light).expect("collected above") as u32);
        }
        Self {
            digest: *blake3::hash(bytes).as_bytes(),
            sequence: ranks.finish(),
            lights,
        }
    }

    fn fold(&self, fold: &mut Fold, rank: &impl Fn(u32) -> u32) {
        fold.digest(&self.digest);
        fold.digest(&self.sequence);
        fold.u64(self.lights.len() as u64);
        for &light in &self.lights {
            fold.u32(rank(light));
        }
    }
}

/// One lattice probe's SH read: its digest, its stored slots' tiles and
/// their delta writers folded in, and the affinity cells those writers name.
struct ShRead {
    digest: [u8; 32],
    cells: Vec<u32>,
}

/// This build's sections as shading reads them, with each structure's
/// digest taken the first time a probe reads it.
pub(in crate::reflection_probes) struct DerivedScene<'a> {
    scene: &'a CaptureScene<'a>,
    texture_keys: &'a HashMap<String, [u8; 32]>,
    emissive_textures: &'a [EmissiveTexture],
    /// Each animated light's reference value, by roster index.
    references: &'a [[f32; 3]],
    faces: HashMap<StableFaceId, u32>,
    /// Per face, its corners' bounds padded by [`FACE_BOUNDS_PAD_M`].
    bounds: Vec<(Vec3, Vec3)>,
    params: [u8; 32],
    /// By vertex `lightmap_block`.
    lightmap_blocks: Vec<OnceLock<[u8; 32]>>,
    /// By vertex `animated_block`.
    animated_blocks: Vec<OnceLock<Option<Lit>>>,
    sh_probes: Vec<OnceLock<ShRead>>,
    delta_cells: Vec<OnceLock<Lit>>,
    /// By chunk cell, then the whole buffer last.
    sdf_windows: Vec<OnceLock<[u8; 32]>>,
    #[cfg(test)]
    work: AtomicU64,
}

impl<'a> DerivedScene<'a> {
    pub(in crate::reflection_probes) fn new(
        scene: &'a CaptureScene<'a>,
        texture_keys: &'a HashMap<String, [u8; 32]>,
        emissive_textures: &'a [EmissiveTexture],
        references: &'a [[f32; 3]],
    ) -> Self {
        let geometry = scene.tracer.geometry();
        let section = &geometry.geometry;
        let faces = (0..geometry.face_index_ranges.len())
            .map(|face| (geometry.face_id(face), face as u32))
            .collect();
        let bounds = geometry
            .face_index_ranges
            .iter()
            .map(|range| {
                let first = range.index_offset as usize;
                let (lo, hi) = section.indices[first..first + range.index_count as usize]
                    .iter()
                    .map(|&i| Vec3::from(section.vertices[i as usize].position))
                    .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| {
                        (lo.min(p), hi.max(p))
                    });
                (lo - FACE_BOUNDS_PAD_M, hi + FACE_BOUNDS_PAD_M)
            })
            .collect();
        let mut params = Fold::new("derived input parameters");
        // The shading constants: an edit to one re-shades every probe from
        // its records, which no ray key holds.
        for value in [
            u32::from(PRODUCTION_PROBE_OCCLUSION),
            REFERENCE_MEAN_SAMPLES,
            REFLECTION_PROBE_LIGHTS_PER_PROBE as u32,
        ] {
            params.u32(value);
        }
        params.f32(PRODUCTION_INDIRECT_WEIGHT);
        params.bytes(&scene.sh.key_params());
        params.u8(u8::from(scene.animated_direct.is_some()));
        params.u8(u8::from(scene.deltas.is_some()));
        params.bytes(&scene.sdf.key_params());
        Self {
            scene,
            texture_keys,
            emissive_textures,
            references,
            faces,
            bounds,
            params: params.finish(),
            lightmap_blocks: lazy(scene.lightmap.block_count() + 1),
            animated_blocks: lazy(
                scene
                    .animated_direct
                    .as_ref()
                    .map_or(0, |maps| maps.block_count() + 1),
            ),
            sh_probes: lazy(scene.sh.lattice_probe_count()),
            delta_cells: lazy(scene.deltas.as_ref().map_or(0, |d| d.cell_count())),
            sdf_windows: lazy(scene.sdf.window_count() + 1),
            #[cfg(test)]
            work: AtomicU64::new(0),
        }
    }

    /// Derive and digest what `summary`'s faces can read, with the covering
    /// sides `exclusion`'s fills can take their material from. `None` when a
    /// summary face is not in this build's geometry.
    pub(in crate::reflection_probes) fn derive(
        &self,
        summary: &HitFaceSummary,
        exclusion: &ProbeExclusion<'_>,
    ) -> Option<Derived> {
        let geometry = self.scene.tracer.geometry();
        let section = &geometry.geometry;
        let faces: Vec<u32> = summary
            .faces()
            .iter()
            .map(|id| self.faces.get(id).copied())
            .collect::<Option<_>>()?;
        let vertices = |face: u32| {
            let range = geometry.face_index_ranges[face as usize];
            let first = range.index_offset as usize;
            section.indices[first..first + range.index_count as usize]
                .iter()
                .map(|&i| &section.vertices[i as usize])
        };

        // What the faces reach, and every animated light named in it.
        let mut lights = BTreeSet::new();
        let (mut sh_probes, mut sdf_cells) = (BTreeSet::new(), BTreeSet::new());
        for &face in &faces {
            for vertex in vertices(face) {
                if let Some(lit) = self.animated_block(vertex.animated_block) {
                    lights.extend(lit.lights.iter().copied());
                }
            }
            if let Some(AreaGlowTerm::Animated { light, .. }) = self.scene.area_glow.of(face) {
                lights.insert(light);
            }
            let (lo, hi) = self.bounds[face as usize];
            self.scene.sh.probes_near(lo, hi, &mut sh_probes);
            self.scene.sdf.cells_near(lo, hi, &mut sdf_cells);
        }
        let sh_reads: Vec<(u32, &ShRead)> = sh_probes
            .iter()
            .map(|&probe| (probe, self.sh_probe(probe)))
            .collect();
        let delta_cells: BTreeSet<u32> = sh_reads
            .iter()
            .flat_map(|(_, read)| read.cells.iter().copied())
            .collect();
        let deltas: Vec<(u32, &Lit)> = delta_cells
            .iter()
            .map(|&cell| (cell, self.delta_cell(cell)))
            .collect();
        for (_, lit) in &deltas {
            lights.extend(lit.lights.iter().copied());
        }
        let lights: Vec<u32> = lights.into_iter().collect();
        let rank = |light: u32| lights.binary_search(&light).expect("collected above") as u32;

        let mut fold = Fold::new("derived inputs");
        fold.digest(&self.params);
        // Each light's reference, the descriptors' one value the capture
        // reads, in rank order.
        fold.u64(lights.len() as u64);
        for &light in &lights {
            let reference = self.references.get(light as usize).copied().unwrap_or([0.0; 3]);
            for value in reference {
                fold.f32(value);
            }
        }
        fold.u64(faces.len() as u64);
        for (id, &face) in summary.faces().iter().zip(&faces) {
            fold.faces(&[*id]);
            self.fold_face(&mut fold, face, vertices(face), &rank);
        }
        // A fill reads its covering side's projection and material, which
        // may not be any hit face's. The ray key holds each side's identity
        // and plane, never its projection.
        let mut projections: Vec<(StableSideId, &TextureProjection)> = exclusion
            .kept_sides()
            .map(|(_, _, side)| (StableSideId::of(side), &side.tex_projection))
            .collect();
        projections.sort_unstable_by_key(|(id, _)| *id);
        fold.u64(projections.len() as u64);
        for (id, projection) in projections {
            fold.u128(id.polygon);
            fold.u64(id.texture);
            fold_projection(&mut fold, projection);
        }
        let mut covering: Vec<&str> = exclusion
            .kept_contacts()
            .flat_map(|brush| &self.scene.brushes.volumes[brush as usize].sides)
            .map(|side| side.texture.as_str())
            .collect();
        covering.sort_unstable();
        covering.dedup();
        fold.u64(covering.len() as u64);
        for name in covering {
            let index = geometry.texture_names.names.iter().position(|n| n == name);
            fold.str(name);
            self.fold_material(&mut fold, index);
        }
        fold.u64(sh_reads.len() as u64);
        for (_, read) in &sh_reads {
            fold.digest(&read.digest);
        }
        fold.u64(deltas.len() as u64);
        for (cell, lit) in &deltas {
            fold.u32(*cell);
            lit.fold(&mut fold, &rank);
        }
        let sdf_windows = if self.scene.sdf.is_empty() {
            Vec::new()
        } else if !self.scene.sdf.has_grid() {
            vec![self.sdf_window(None)]
        } else {
            sdf_cells
                .iter()
                .map(|&cell| self.sdf_window(Some(cell)))
                .collect()
        };
        fold.u64(sdf_cells.len() as u64);
        for cell in &sdf_cells {
            fold.u32(*cell);
        }
        for window in &sdf_windows {
            fold.digest(window);
        }
        #[cfg(test)]
        self.work.fetch_add(
            (faces.len() + sh_reads.len() + deltas.len() + sdf_windows.len()) as u64,
            Ordering::Relaxed,
        );
        Some(Derived {
            digest: fold.finish(),
            lights,
        })
    }

    /// One summary face: per corner its texture UV, normal, lightmap UV and
    /// what its lightmap and animated blocks hold, then its emissive factor,
    /// area glow and material.
    fn fold_face<'v>(
        &self,
        fold: &mut Fold,
        face: u32,
        vertices: impl Iterator<Item = &'v postretro_level_format::geometry::Vertex>,
        rank: &impl Fn(u32) -> u32,
    ) {
        for vertex in vertices {
            // Texture UV and normal: an edit that moves no triangle id (a
            // texture scale or offset) still reaches the entry key.
            for value in vertex.uv {
                fold.f32(value);
            }
            for value in vertex.normal_oct {
                fold.u16(value);
            }
            for value in vertex.lightmap_uv {
                fold.u16(value);
            }
            fold.digest(self.lightmap_block(vertex.lightmap_block));
            match self.animated_block(vertex.animated_block) {
                None => fold.u8(0),
                Some(lit) => {
                    fold.u8(1);
                    lit.fold(fold, rank);
                }
            }
        }
        for value in self.scene.emissive.of(face).to_array() {
            fold.f32(value);
        }
        match self.scene.area_glow.of(face) {
            None => fold.u8(0),
            Some(AreaGlowTerm::Static(glow)) => {
                fold.u8(1);
                for value in glow.to_array() {
                    fold.f32(value);
                }
            }
            Some(AreaGlowTerm::Animated { light, unit }) => {
                fold.u8(2);
                fold.u32(rank(light));
                fold.f32(unit);
            }
        }
        let geometry = self.scene.tracer.geometry();
        let texture = geometry.geometry.faces[face as usize].texture_index as usize;
        self.fold_material(fold, Some(texture));
    }

    /// The material texture `index` names: its name, `.prm` key and baked
    /// emissive strength; a placeholder without them.
    fn fold_material(&self, fold: &mut Fold, index: Option<usize>) {
        let names = &self.scene.tracer.geometry().texture_names.names;
        let Some(name) = index.and_then(|index| names.get(index)) else {
            fold.u8(0);
            return;
        };
        fold.u8(1);
        fold.str(name);
        match self.texture_keys.get(name) {
            None => fold.u8(0),
            Some(key) => {
                fold.u8(1);
                fold.digest(key);
            }
        }
        match index.and_then(|index| self.emissive_textures.get(index)) {
            None => fold.u8(0),
            Some(texture) => {
                fold.u8(1);
                fold.f32(texture.strength);
            }
        }
    }

    fn lightmap_block(&self, block_plus_one: u16) -> &[u8; 32] {
        let memo = self
            .lightmap_blocks
            .get(usize::from(block_plus_one))
            .unwrap_or(&self.lightmap_blocks[0]);
        memo.get_or_init(|| *blake3::hash(&self.scene.lightmap.block_key_bytes(block_plus_one)).as_bytes())
    }

    fn animated_block(&self, animated_block: u16) -> Option<&Lit> {
        let maps = self.scene.animated_direct.as_ref()?;
        self.animated_blocks
            .get(usize::from(animated_block))?
            .get_or_init(|| {
                maps.block_key(animated_block)
                    .map(|(bytes, lights)| Lit::of(&bytes, &lights))
            })
            .as_ref()
    }

    fn sh_probe(&self, probe: u32) -> &ShRead {
        self.sh_probes[probe as usize].get_or_init(|| {
            let (bytes, slots) = self.scene.sh.probe_key(probe);
            let mut fold = Fold::new("sh probe");
            fold.bytes(&bytes);
            let mut cells = Vec::new();
            fold.u64(slots.len() as u64);
            for slot in slots {
                fold.bytes(&self.scene.sh.slot_key(slot));
                match self.scene.deltas.as_ref().and_then(|d| d.slot_writer(slot)) {
                    None => fold.u8(0),
                    Some((cell, local)) => {
                        fold.u8(1);
                        fold.u32(cell);
                        fold.u8(local);
                        cells.push(cell);
                    }
                }
            }
            ShRead {
                digest: fold.finish(),
                cells,
            }
        })
    }

    fn delta_cell(&self, cell: u32) -> &Lit {
        self.delta_cells[cell as usize].get_or_init(|| {
            let deltas = self.scene.deltas.as_ref().expect("a writer names a cell");
            let (bytes, lights) = deltas.cell_key(cell);
            Lit::of(&bytes, &lights)
        })
    }

    fn sdf_window(&self, cell: Option<u32>) -> [u8; 32] {
        let slot = cell.map_or(self.sdf_windows.len() - 1, |cell| cell as usize);
        *self.sdf_windows[slot]
            .get_or_init(|| *blake3::hash(&self.scene.sdf.window_key(cell)).as_bytes())
    }

    /// The scene shading reads.
    pub(in crate::reflection_probes) fn scene(&self) -> &'a CaptureScene<'a> {
        self.scene
    }

    /// The face a summary names, in this build's geometry.
    pub(in crate::reflection_probes) fn face_of(&self, id: &StableFaceId) -> Option<u32> {
        self.faces.get(id).copied()
    }

    /// `face`'s corners' bounds, padded as every bounds-derived read is.
    pub(in crate::reflection_probes) fn face_bounds(&self, face: u32) -> (Vec3, Vec3) {
        self.bounds[face as usize]
    }

    /// Every sdf light the chunk cells of `[lo, hi]` window, by spec index,
    /// with its position: the lights a selection there may pick, so the
    /// ends of every shadow segment it traces.
    pub(in crate::reflection_probes) fn lights_windowed(
        &self,
        lo: Vec3,
        hi: Vec3,
    ) -> Vec<(u32, Vec3)> {
        let sdf = &self.scene.sdf;
        if sdf.is_empty() {
            return Vec::new();
        }
        if !sdf.has_grid() {
            return sdf.window_lights(None);
        }
        let mut cells = BTreeSet::new();
        sdf.cells_near(lo, hi, &mut cells);
        cells
            .into_iter()
            .flat_map(|cell| sdf.window_lights(Some(cell)))
            .collect()
    }

    /// Derive operations so far: faces, lattice probes, delta cells and sdf
    /// windows folded, summed over probes.
    #[cfg(test)]
    pub(in crate::reflection_probes) fn work(&self) -> u64 {
        self.work.load(Ordering::Relaxed)
    }
}

/// A covering side's texture projection, which a fill's UV reads.
fn fold_projection(fold: &mut Fold, projection: &TextureProjection) {
    match projection {
        TextureProjection::Standard {
            u_offset,
            v_offset,
            angle,
            scale_u,
            scale_v,
        } => {
            fold.u8(0);
            for value in [*u_offset, *v_offset, *angle, *scale_u, *scale_v] {
                fold.f64(value);
            }
        }
        TextureProjection::Valve {
            u_axis,
            u_offset,
            v_axis,
            v_offset,
            scale_u,
            scale_v,
        } => {
            fold.u8(1);
            for value in u_axis
                .to_array()
                .into_iter()
                .chain([*u_offset])
                .chain(v_axis.to_array())
                .chain([*v_offset, *scale_u, *scale_v])
            {
                fold.f64(value);
            }
        }
    }
}
