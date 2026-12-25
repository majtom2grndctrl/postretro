// A mover's faces by the class of the texture each wears, and the index runs
// that cast its dynamic shadow.
// See: context/lib/rendering_pipeline.md §7.1, §7.3

use std::ops::Range;

use postretro_level_format::kinematic_geometry::{KinematicFaceMeta, face_index_ranges};
use postretro_level_format::surface_class::{SurfaceClass, TextureSurface};

use super::{KinematicLevelState, MoverIndexRange};

/// One face of a mover, or the indices past its last face, which draw as an
/// opaque face of no brush.
struct ClassedFace {
    /// Its span in the level's shared index buffer.
    indices: Range<u32>,
    class: SurfaceClass,
    source_brush: Option<u32>,
}

/// One mover's faces in index order. Runs come from here, face by face,
/// because a material range may span brushes and a brush may mix classes.
pub(super) struct ClassedFaces(Vec<ClassedFace>);

impl ClassedFaces {
    /// Class each of a mover's `faces` over its `indices`, which sit at
    /// `index_base` in the shared buffer. `surfaces` is the level's texture
    /// table; a face naming no texture of it is opaque.
    pub(super) fn new(
        indices: &[u32],
        faces: &[KinematicFaceMeta],
        surfaces: &[TextureSurface],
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
                    source_brush: Some(face.source_brush),
                }
            })
            .collect();
        if faceless < indices.len() {
            classed.push(ClassedFace {
                indices: shared(faceless..indices.len()),
                class: SurfaceClass::Opaque,
                source_brush: None,
            });
        }
        Self(classed)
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
        ClassedFaces::new(&indices, &faces, &surfaces, BASE)
    }

    /// Runs as `(first, count)` from the mover's own first index.
    fn local(runs: &[MoverIndexRange]) -> Vec<(u32, u32)> {
        runs.iter()
            .map(|run| (run.index_start - BASE, run.index_count))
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
        let of_class = |class| {
            let faces = door.0.iter().filter(|face| face.class == class);
            local(&merged_runs(faces))
        };
        // The trim draws with the opaque faces though it casts nothing.
        assert_eq!(of_class(SurfaceClass::Opaque), [(0, 18), (24, 6), (36, 6)]);
        assert_eq!(of_class(SurfaceClass::Cutout), [(18, 6)]);
        assert_eq!(of_class(SurfaceClass::Translucent), [(30, 6)]);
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
