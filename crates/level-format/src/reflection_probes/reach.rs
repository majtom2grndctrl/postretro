// What the compiler's per-cell fit and the runtime's probe demand both read of section 54's reach: face and cell bounds, the box-to-box reflection-distance test, and the cell→probe relation inverted per cell. One source, so the fit and the demand cannot disagree.
// See: context/lib/resource_management.md §5.3 · rendering_pipeline.md §4 (Lightmap cell-block residency)

use glam::Vec3;

use super::{ReflectionProbeRelation, ReflectionProbesError};
use crate::cells::CellRecord;

/// An axis-aligned box in engine space, metres: a bound face's or a runtime
/// cell's bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProbeBounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl ProbeBounds {
    /// The box holding every point, or `None` for none.
    pub fn of_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        Some(points.fold(
            Self {
                min: first,
                max: first,
            },
            |bounds, p| Self {
                min: bounds.min.min(p),
                max: bounds.max.max(p),
            },
        ))
    }

    /// A runtime cell's stored bounds.
    pub fn of_cell(cell: &CellRecord) -> Self {
        Self {
            min: Vec3::from(cell.bounds_min),
            max: Vec3::from(cell.bounds_max),
        }
    }

    /// Whether the boxes touch, faces and edges included: the test the
    /// runtime fluid collector culls volumes against visible cells with.
    pub fn touches(&self, other: &Self) -> bool {
        self.min.cmple(other.max).all() && self.max.cmpge(other.min).all()
    }

    /// The Euclidean gap between the boxes, 0 when they touch.
    pub fn distance_to(&self, other: &Self) -> f32 {
        let gap = (other.min - self.max)
            .max(self.min - other.max)
            .max(Vec3::ZERO);
        gap.length()
    }
}

/// Whether a world-face probe reflects from `camera_cell`: any of its bound
/// world faces' boxes lies within `reflection_distance` of the camera cell's
/// box. The compiler's world fit set and the runtime's world demand both
/// take this test, so any fragment drawn at non-zero distance weight has its
/// probe in both. It reads cell and face bounds only, never a camera point.
pub fn reflects_within(
    camera_cell: &ProbeBounds,
    world_faces: &[ProbeBounds],
    reflection_distance: f32,
) -> bool {
    world_faces
        .iter()
        .any(|face| camera_cell.distance_to(face) <= reflection_distance)
}

/// The relation inverted: each runtime cell's probes, ascending.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CellProbes {
    offsets: Vec<u32>,
    probes: Vec<u32>,
}

impl CellProbes {
    /// `cell`'s probes, ascending; empty past the cell count.
    pub fn probes_in(&self, cell: u32) -> &[u32] {
        match (
            self.offsets.get(cell as usize),
            self.offsets.get(cell as usize + 1),
        ) {
            (Some(&start), Some(&end)) => &self.probes[start as usize..end as usize],
            _ => &[],
        }
    }

    /// Heap bytes the inverted table holds.
    pub fn heap_bytes(&self) -> usize {
        (self.offsets.capacity() + self.probes.capacity()) * std::mem::size_of::<u32>()
    }
}

/// Inverts a relation stored as a per-probe offset table (`offsets`, probe
/// count + 1 entries) into one cell list (`cells`) over `cell_count` cells.
/// A cell past the count fails, naming the probe. Probes ascend in each
/// cell's list.
pub fn invert_probe_cells(
    offsets: &[u32],
    cells: &[u32],
    cell_count: usize,
) -> Result<CellProbes, ReflectionProbesError> {
    let probe_count = offsets.len().saturating_sub(1);
    let cells_of = |probe: usize| &cells[offsets[probe] as usize..offsets[probe + 1] as usize];
    let mut counts = vec![0u32; cell_count + 1];
    for probe in 0..probe_count {
        for &cell in cells_of(probe) {
            if cell as usize >= cell_count {
                return Err(ReflectionProbesError::RelationCellPastCount {
                    probe,
                    cell,
                    cell_count,
                });
            }
            counts[cell as usize + 1] += 1;
        }
    }
    for i in 1..counts.len() {
        counts[i] += counts[i - 1];
    }
    let mut cursor = counts.clone();
    let mut probes = vec![0u32; cells.len()];
    // Probes ascend in the outer loop, so each cell's list ascends.
    for probe in 0..probe_count {
        for &cell in cells_of(probe) {
            probes[cursor[cell as usize] as usize] = probe as u32;
            cursor[cell as usize] += 1;
        }
    }
    Ok(CellProbes {
        offsets: counts,
        probes,
    })
}

impl ReflectionProbeRelation {
    /// The relation inverted over `cell_count` cells; empty for an empty
    /// relation. A decoded section's relation has passed the decoder's
    /// structure check.
    pub fn probes_by_cell(&self, cell_count: usize) -> Result<CellProbes, ReflectionProbesError> {
        invert_probe_cells(&self.offsets, &self.cells, cell_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(min: [f32; 3], max: [f32; 3]) -> ProbeBounds {
        ProbeBounds {
            min: Vec3::from(min),
            max: Vec3::from(max),
        }
    }

    #[test]
    fn box_distance_is_the_gap_between_boxes_and_zero_when_touching() {
        let cell = bounds([0.0, 0.0, 0.0], [4.0, 3.0, 4.0]);
        // Shares the cell's +X face.
        let flush = bounds([4.0, 0.0, 0.0], [6.0, 0.0, 2.0]);
        assert_eq!(cell.distance_to(&flush), 0.0);
        assert!(cell.touches(&flush));
        // 6 m along X past the cell, 8 m along Z: a 10 m diagonal gap.
        let diagonal = bounds([10.0, 1.0, 12.0], [11.0, 1.0, 13.0]);
        assert!((cell.distance_to(&diagonal) - 10.0).abs() < 1e-5);
        assert!((diagonal.distance_to(&cell) - 10.0).abs() < 1e-5);
        assert!(!cell.touches(&diagonal));
    }

    // Any one face within the distance is enough; the boundary counts as
    // within, so a face exactly at the distance is demanded.
    #[test]
    fn a_probe_reflects_when_any_bound_face_lies_within_the_distance() {
        let cell = bounds([0.0, 0.0, 0.0], [4.0, 3.0, 4.0]);
        let near = bounds([28.0, 0.0, 0.0], [29.0, 0.0, 1.0]);
        let far = bounds([40.0, 0.0, 0.0], [41.0, 0.0, 1.0]);
        assert!(reflects_within(&cell, &[far, near], 24.0));
        assert!(!reflects_within(&cell, &[far], 24.0));
        assert!(!reflects_within(&cell, &[], 24.0), "no world face");
        assert!(reflects_within(&cell, &[far], 36.0), "at the distance");
    }

    #[test]
    fn inverted_relation_lists_each_cells_probes_ascending() {
        let relation = ReflectionProbeRelation {
            offsets: vec![0, 1, 3, 4],
            cells: vec![2, 0, 2, 1],
        };
        let by_cell = relation.probes_by_cell(3).unwrap();
        assert_eq!(by_cell.probes_in(0), [1]);
        assert_eq!(by_cell.probes_in(1), [2]);
        assert_eq!(by_cell.probes_in(2), [0, 1]);
        assert!(by_cell.probes_in(3).is_empty());
        assert!(
            ReflectionProbeRelation::default()
                .probes_by_cell(3)
                .unwrap()
                .probes_in(0)
                .is_empty()
        );
    }

    #[test]
    fn inverting_a_relation_past_the_cells_names_the_probe() {
        let relation = ReflectionProbeRelation {
            offsets: vec![0, 1, 2],
            cells: vec![0, 5],
        };
        assert!(matches!(
            relation.probes_by_cell(3),
            Err(ReflectionProbesError::RelationCellPastCount {
                probe: 1,
                cell: 5,
                cell_count: 3
            })
        ));
    }
}
