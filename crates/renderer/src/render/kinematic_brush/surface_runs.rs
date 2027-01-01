// A mover's faces by the class of the texture each wears, and the index runs
// each pass draws from them.
// See: context/lib/rendering_pipeline.md §7.1, §7.2, §7.3

use std::ops::Range;

use postretro_level_format::kinematic_geometry::{KinematicFaceMeta, face_index_ranges};
use postretro_level_format::surface_class::{SurfaceClass, TextureSurface};

use super::level_state::{
    KinematicLevelState, MaterialRange, MoverIndexRange, MoverMaterialSpan, material_index,
};

/// One face of a mover, or the indices past its last face, which draw as an
/// opaque face of no brush.
struct ClassedFace {
    /// Its span in the level's shared index buffer.
    indices: Range<u32>,
    class: SurfaceClass,
    material_index: usize,
    source_brush: Option<u32>,
}

/// One mover's faces in index order. Runs come from here, face by face,
/// because a material range may span brushes and a brush may mix classes.
pub(super) struct ClassedFaces(Vec<ClassedFace>);

impl ClassedFaces {
    /// Class each of a mover's `faces` over its `indices`, which sit at
    /// `index_base` in the shared buffer. `surfaces` is the level's texture
    /// table; a face naming no texture of it is opaque, and one naming none of
    /// the `material_count` materials draws with the first.
    pub(super) fn new(
        indices: &[u32],
        faces: &[KinematicFaceMeta],
        surfaces: &[TextureSurface],
        material_count: usize,
        index_base: u32,
    ) -> Self {
        let shared =
            |range: Range<usize>| index_base + range.start as u32..index_base + range.end as u32;
        let mut faceless = 0;
        let mut classed: Vec<ClassedFace> = face_index_ranges(indices, faces)
            .map(|(face, range)| {
                faceless = range.end;
                let surface = surfaces.get(face.texture_index as usize);
                ClassedFace {
                    indices: shared(range),
                    class: surface.copied().unwrap_or_default().class(),
                    material_index: material_index(face.texture_index, material_count),
                    source_brush: Some(face.source_brush),
                }
            })
            .collect();
        if faceless < indices.len() {
            classed.push(ClassedFace {
                indices: shared(faceless..indices.len()),
                class: SurfaceClass::Opaque,
                material_index: 0,
                source_brush: None,
            });
        }
        Self(classed)
    }

    fn of_class(&self, class: SurfaceClass) -> impl Iterator<Item = &ClassedFace> {
        self.0.iter().filter(move |face| face.class == class)
    }

    /// The draws of `class`'s faces that bind a material each, neighbours of
    /// one material joined.
    pub(super) fn material_ranges(&self, class: SurfaceClass) -> Vec<MaterialRange> {
        let mut ranges: Vec<MaterialRange> = Vec::new();
        for face in self.of_class(class) {
            let Range { start, end } = face.indices;
            match ranges.last_mut() {
                Some(last)
                    if last.material_index == face.material_index
                        && last.index_start + last.index_count == start =>
                {
                    last.index_count += end - start;
                }
                _ => ranges.push(MaterialRange {
                    material_index: face.material_index,
                    index_start: start,
                    index_count: end - start,
                }),
            }
        }
        ranges
    }

    /// The runs of opaque faces: what a pass with no fragment stage draws.
    pub(super) fn opaque_runs(&self) -> Vec<MoverIndexRange> {
        merged_runs(self.of_class(SurfaceClass::Opaque))
    }

    /// The runs of every face that writes depth: all but glass.
    pub(super) fn solid_runs(&self) -> Vec<MoverIndexRange> {
        merged_runs(
            self.0
                .iter()
                .filter(|face| face.class != SurfaceClass::Translucent),
        )
    }

    /// Each translucent face's span and material, in face order.
    pub(super) fn glass(&self) -> impl Iterator<Item = (Range<u32>, usize)> {
        self.of_class(SurfaceClass::Translucent)
            .map(|face| (face.indices.clone(), face.material_index))
    }

    /// Spike: the holed faces of each brush with no glass face, by material.
    /// Its opaque trim is left out.
    pub(super) fn holed_shadow_ranges(&self) -> Vec<MaterialRange> {
        self.0
            .chunk_by(|a, b| a.source_brush == b.source_brush)
            .filter(|brush| {
                brush
                    .iter()
                    .all(|face| face.class != SurfaceClass::Translucent)
            })
            .flatten()
            .filter(|face| face.class == SurfaceClass::Cutout)
            .map(|face| MaterialRange {
                material_index: face.material_index,
                index_start: face.indices.start,
                index_count: face.indices.end - face.indices.start,
            })
            .collect()
    }

    /// The runs that cast a dynamic shadow: every face of each brush with no
    /// see-through face. A see-through brush casts none, its opaque trim
    /// included. An opaque mover keeps one run.
    pub(super) fn shadow_runs(&self) -> Vec<MoverIndexRange> {
        merged_runs(
            self.0
                .chunk_by(|a, b| a.source_brush == b.source_brush)
                .filter(|brush| brush.iter().all(|face| face.class == SurfaceClass::Opaque))
                .flatten(),
        )
    }
}

/// `faces`, in index order, as the fewest index runs that draw them.
fn merged_runs<'a>(faces: impl Iterator<Item = &'a ClassedFace>) -> Vec<MoverIndexRange> {
    let mut runs: Vec<MoverIndexRange> = Vec::new();
    for Range { start, end } in faces.map(|face| face.indices.clone()) {
        match runs.last_mut() {
            Some(last) if last.index_start + last.index_count == start => {
                last.index_count += end - start;
            }
            _ => runs.push(MoverIndexRange {
                index_start: start,
                index_count: end - start,
            }),
        }
    }
    runs
}

impl KinematicLevelState {
    /// The runs one uploaded mover draws into every light's shadow, keyed by
    /// `mover_draw_index`; empty for a mover whose every brush is
    /// see-through.
    pub(crate) fn shadow_runs(&self, mover_draw_index: usize) -> &[MoverIndexRange] {
        self.movers
            .get(mover_draw_index)
            .map_or(&[], |mover| &mover.shadow_runs)
    }

    /// Spike: the spans one uploaded mover's holed faces cast.
    pub(in crate::render) fn holed_shadow_spans(
        &self,
        mover_draw_index: usize,
    ) -> impl Iterator<Item = MoverMaterialSpan> + '_ {
        self.movers
            .get(mover_draw_index)
            .map_or(&[][..], |mover| &mover.holed_shadow_ranges)
            .iter()
            .map(|range| MoverMaterialSpan {
                material_index: range.material_index,
                indices: range.indices(),
                cutout: true,
            })
    }

    /// Spike: whether mover `mover_id` has a holed face to cast.
    pub(crate) fn casts_holed_shadow(&self, mover_id: u32) -> bool {
        self.mover_draw_index_for_mover_id(mover_id)
            .is_some_and(|index| self.holed_shadow_spans(index).next().is_some())
    }

    /// Whether mover `mover_id` draws into any light's shadow.
    pub(crate) fn casts_shadow(&self, mover_id: u32) -> bool {
        self.mover_draw_index_for_mover_id(mover_id)
            .is_some_and(|index| !self.shadow_runs(index).is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::geometry::NO_TEXTURE;

    /// The texture table: one of each class.
    const SURFACES: [SurfaceClass; 3] = [
        SurfaceClass::Opaque,
        SurfaceClass::Cutout,
        SurfaceClass::Translucent,
    ];
    const OPAQUE: u32 = 0;
    const CUTOUT: u32 = 1;
    const GLASS: u32 = 2;
    const BASE: u32 = 300;

    /// A mover of one two-triangle face per `(brush, texture)`, then `tail`
    /// indices no face owns.
    fn classed(faces: &[(u32, u32)], tail: u32) -> ClassedFaces {
        let mut indices: Vec<u32> = (0..faces.len() as u32)
            .flat_map(|face| [0, 1, 2, 0, 2, 3].map(|corner| face * 4 + corner))
            .collect();
        let next = faces.len() as u32 * 4;
        indices.extend(next..next + tail);
        let faces: Vec<KinematicFaceMeta> = faces
            .iter()
            .map(|&(source_brush, texture_index)| KinematicFaceMeta {
                leaf_index: 0,
                texture_index,
                source_brush,
            })
            .collect();
        let surfaces = SURFACES.map(TextureSurface::with_default_rules);
        ClassedFaces::new(&indices, &faces, &surfaces, SURFACES.len(), BASE)
    }

    /// Runs as `(first, count)` from the mover's own first index.
    fn local(runs: &[MoverIndexRange]) -> Vec<(u32, u32)> {
        runs.iter()
            .map(|run| (run.index_start - BASE, run.index_count))
            .collect()
    }

    /// `class`'s draws as `(material, first, count)`.
    fn by_material(faces: &ClassedFaces, class: SurfaceClass) -> Vec<(usize, u32, u32)> {
        faces
            .material_ranges(class)
            .iter()
            .map(|range| {
                (
                    range.material_index,
                    range.index_start - BASE,
                    range.index_count,
                )
            })
            .collect()
    }

    #[test]
    fn only_the_opaque_frame_of_a_mixed_mover_casts() {
        let door = classed(
            &[
                (0, OPAQUE),
                (0, OPAQUE),
                // A cutout panel with opaque trim either side of its cut.
                (1, OPAQUE),
                (1, CUTOUT),
                (1, OPAQUE),
                (2, GLASS),
                (3, OPAQUE),
            ],
            0,
        );
        assert_eq!(local(&door.shadow_runs()), [(0, 12), (36, 6)]);
        // The trim draws with the opaque faces though it casts nothing.
        assert_eq!(local(&door.opaque_runs()), [(0, 18), (24, 6), (36, 6)]);
        assert_eq!(local(&door.solid_runs()), [(0, 30), (36, 6)]);
        assert_eq!(
            by_material(&door, SurfaceClass::Opaque),
            [(0, 0, 18), (0, 24, 6), (0, 36, 6)]
        );
        assert_eq!(by_material(&door, SurfaceClass::Cutout), [(1, 18, 6)]);
        assert_eq!(
            door.glass().collect::<Vec<_>>(),
            [(BASE + 30..BASE + 36, GLASS as usize)]
        );
    }

    // A door of two panels keeps them apart: the sorted stage orders faces.
    #[test]
    fn glass_faces_of_one_material_stay_one_by_one() {
        let door = classed(&[(0, GLASS), (0, GLASS)], 0);
        assert_eq!(
            door.glass().map(|(indices, _)| indices).collect::<Vec<_>>(),
            [BASE..BASE + 6, BASE + 6..BASE + 12]
        );
        assert!(door.opaque_runs().is_empty() && door.solid_runs().is_empty());
    }

    #[test]
    fn a_mover_of_see_through_brushes_has_no_shadow_run() {
        let door = classed(&[(0, GLASS), (0, OPAQUE), (1, OPAQUE), (1, CUTOUT)], 0);
        assert!(door.shadow_runs().is_empty());
    }

    #[test]
    fn an_opaque_mover_casts_as_one_run_over_all_its_indices() {
        // Several brushes and textures, one past the table and one of none.
        let faces = [(0, OPAQUE), (1, 9), (1, NO_TEXTURE), (2, OPAQUE)];
        assert_eq!(local(&classed(&faces, 0).shadow_runs()), [(0, 24)]);
        // Depth and coverage take the same one draw a mover.
        assert_eq!(local(&classed(&faces, 3).opaque_runs()), [(0, 27)]);
        assert_eq!(local(&classed(&faces, 3).solid_runs()), [(0, 27)]);
        assert!(
            classed(&faces, 3)
                .material_ranges(SurfaceClass::Cutout)
                .is_empty()
        );
        assert_eq!(classed(&faces, 3).glass().count(), 0);
        assert_eq!(
            local(&classed(&faces, 3).shadow_runs()),
            [(0, 27)],
            "indices past the last face cast too"
        );
        assert_eq!(local(&classed(&[], 3).shadow_runs()), [(0, 3)]);
        assert_eq!(
            local(&classed(&[(0, GLASS)], 3).shadow_runs()),
            [(6, 3)],
            "no brush, so no see-through one"
        );
    }
}
