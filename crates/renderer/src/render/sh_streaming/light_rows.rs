//! Which affinity rows each baked light's promotion weight reaches, per
//! direct pass, and the last planned frame's weights.
//! See: context/lib/rendering_pipeline.md §4 "Sampled-row compose"
//!
//! The rows come from the level's sparse metadata, which every arriving
//! chunk is checked against, so residency never changes them: a row that is
//! not resident is named here and skipped by the planner. They stay apart
//! from the mover channel's row lists, so no mover trigger reads a light and
//! no weight reaches a bounce row.

use postretro_level_loader::{ShStreamSourceMetadata, ShStreamSparseMetadata};

use super::MAX_ANIMATED_BAKED_LIGHTS;
use crate::render::mover_channel::GatedLightRows;

/// Rows per light, CSR.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LightRows {
    offsets: Vec<u32>,
    rows: Vec<u32>,
}

impl LightRows {
    /// The rows of each of the first `lights` lights: those whose entries in
    /// `family` name it, and those `gated` pairs with it. An id past `lights`
    /// has no weight that could change.
    fn new(family: Option<&ShStreamSparseMetadata>, gated: &[(u32, u32)], lights: usize) -> Self {
        let row_lights = |row: u32| -> &[u32] {
            let row = row as usize;
            family
                .and_then(|family| {
                    let range = family.affinity_offsets.get(row..row + 2)?;
                    family
                        .affinity_lights
                        .get(range[0] as usize..range[1] as usize)
                })
                .unwrap_or(&[])
        };
        let row_count = family.map_or(0, |family| family.affinity_offsets.len().saturating_sub(1));
        let pairs = || {
            let named = (0..row_count as u32)
                .flat_map(|row| row_lights(row).iter().map(move |&light| (light, row)));
            let gated = gated.iter().copied();
            named
                .chain(gated.filter(|&(light, row)| !row_lights(row).contains(&light)))
                .filter(|&(light, _)| (light as usize) < lights)
        };

        let Some(last) = pairs().map(|(light, _)| light as usize).max() else {
            return Self::default();
        };
        // `offsets[light + 1]` counts, then holds each list's running end.
        let mut offsets = vec![0u32; last + 2];
        for (light, _) in pairs() {
            offsets[light as usize + 1] += 1;
        }
        for light in 0..=last {
            offsets[light + 1] += offsets[light];
        }
        let mut next = offsets.clone();
        let mut rows = vec![0; offsets[last + 1] as usize];
        for (light, row) in pairs() {
            let at = &mut next[light as usize];
            rows[*at as usize] = row;
            *at += 1;
        }
        Self { offsets, rows }
    }

    pub(super) fn rows(&self, light: u32) -> &[u32] {
        let light = light as usize;
        match self.offsets.get(light..light + 2) {
            Some(range) => &self.rows[range[0] as usize..range[1] as usize],
            None => &[],
        }
    }
}

/// The rows a weight change recomposes in each direct pass. The indirect
/// pass has none: bounce never recomposes on a light change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::render) struct DirectLightRows {
    /// By selection slot (id 40), the index id 41's entries and the uploaded
    /// weights share. Pass B follows Pass A's planned rows on its own.
    pub(super) static_direct: LightRows,
    /// By animated-baked light, the index id 45's entries and Pass B's
    /// weights share.
    pub(super) animated_direct: LightRows,
}

impl DirectLightRows {
    /// `selected_lights` is id 40's length. `gated` adds the rows where only
    /// the mover channel holds a light's term.
    pub(in crate::render) fn of_level(
        sources: &ShStreamSourceMetadata,
        selected_lights: usize,
        gated: &GatedLightRows,
    ) -> Self {
        Self {
            static_direct: LightRows::new(
                sources.direct_delta.as_ref(),
                &gated.static_direct,
                selected_lights,
            ),
            animated_direct: LightRows::new(
                sources.animated_direct_delta.as_ref(),
                &gated.animated_direct,
                MAX_ANIMATED_BAKED_LIGHTS,
            ),
        }
    }
}

/// A level no light's weight moves, borrowable for any lifetime.
#[cfg(test)]
pub(super) static NO_LIGHT_ROWS: DirectLightRows = DirectLightRows {
    static_direct: LightRows {
        offsets: Vec::new(),
        rows: Vec::new(),
    },
    animated_direct: LightRows {
        offsets: Vec::new(),
        rows: Vec::new(),
    },
};

/// One pass's weights as the last planned frame uploaded them, bit exact.
#[derive(Debug, Default)]
pub(super) struct WeightSnapshot {
    bits: Option<Vec<u32>>,
}

impl WeightSnapshot {
    #[cfg(test)]
    pub(super) fn last_saw(&self, weights: &[f32]) -> bool {
        let seen = weights.iter().map(|weight| weight.to_bits());
        self.bits
            .as_ref()
            .is_some_and(|bits| bits.iter().copied().eq(seen))
    }

    /// Take `weights`, calling `moved` with each light whose weight differs
    /// from the last call's. The first call has nothing to differ from, and a
    /// list of another length differs whole.
    pub(super) fn observe(&mut self, weights: &[f32], mut moved: impl FnMut(u32)) {
        let Some(bits) = &mut self.bits else {
            self.bits = Some(weights.iter().map(|weight| weight.to_bits()).collect());
            return;
        };
        if bits.len() == weights.len() {
            for (light, (bits, weight)) in (0u32..).zip(bits.iter_mut().zip(weights)) {
                if std::mem::replace(bits, weight.to_bits()) != weight.to_bits() {
                    moved(light);
                }
            }
            return;
        }
        (0..bits.len().max(weights.len()) as u32).for_each(moved);
        bits.clear();
        bits.extend(weights.iter().map(|weight| weight.to_bits()));
    }
}

/// A family whose row `n` holds an entry for each of `rows[n]`.
#[cfg(test)]
fn family(rows: &[Vec<u32>]) -> ShStreamSparseMetadata {
    let mut offsets = vec![0];
    offsets.extend(rows.iter().scan(0, |end, lights| {
        *end += lights.len() as u32;
        Some(*end)
    }));
    ShStreamSparseMetadata {
        section_id: 0,
        internal_version: 1,
        affinity_dims: [rows.len() as u32, 1, 1],
        tile_dimension: 4,
        tile_border: 1,
        valid_probe_masks: vec![u64::MAX; rows.len()],
        cell_levels: vec![0; rows.len()],
        affinity_offsets: offsets,
        affinity_lights: rows.concat(),
        animation_descriptor_indices: Vec::new(),
    }
}

#[cfg(test)]
impl DirectLightRows {
    /// The index of a level whose row `n` holds an entry for each of
    /// `static_direct[n]` in id 41 and `animated_direct[n]` in id 45.
    pub(super) fn of_row_lights(static_direct: &[Vec<u32>], animated_direct: &[Vec<u32>]) -> Self {
        Self::of_gated_row_lights(static_direct, animated_direct, &GatedLightRows::default())
    }

    /// [`Self::of_row_lights`], the mover channel gating `gated` as well.
    pub(super) fn of_gated_row_lights(
        static_direct: &[Vec<u32>],
        animated_direct: &[Vec<u32>],
        gated: &GatedLightRows,
    ) -> Self {
        let sources = ShStreamSourceMetadata {
            indirect_delta: None,
            direct: None,
            direct_delta: Some(family(static_direct)),
            animated_direct_delta: Some(family(animated_direct)),
        };
        Self::of_level(&sources, MAX_ANIMATED_BAKED_LIGHTS, gated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lights_rows_are_its_entries_and_its_gated_rows_once_each() {
        let family = family(&[vec![0, 2], vec![], vec![2], vec![0, 9]]);
        // Row 0 borrows light 2's term from its entry; row 1 has none.
        let rows = LightRows::new(Some(&family), &[(2, 0), (2, 1), (1, 3)], 4);
        assert_eq!(rows.rows(0), [0, 3]);
        assert_eq!(rows.rows(1), [3]);
        assert_eq!(rows.rows(2), [0, 2, 1]);
        for unnamed in [3, 9, u32::MAX] {
            assert!(rows.rows(unnamed).is_empty(), "light {unnamed}");
        }
        assert_eq!(LightRows::new(None, &[(1, 5)], 2).rows(1), [5]);
        assert_eq!(LightRows::new(None, &[], 2), LightRows::default());
    }

    #[test]
    fn a_weight_list_of_another_length_moves_every_light_of_either() {
        let mut snapshot = WeightSnapshot::default();
        let mut moved = |weights: &[f32]| {
            let mut lights = Vec::new();
            snapshot.observe(weights, |light| lights.push(light));
            lights
        };
        assert!(moved(&[0.0, 1.0]).is_empty(), "nothing to differ from");
        assert_eq!(moved(&[0.0, 0.5]), [1]);
        assert!(moved(&[0.0, 0.5]).is_empty());
        assert_eq!(moved(&[0.0, 0.5, 0.0]), [0, 1, 2]);
        assert_eq!(moved(&[0.0]), [0, 1, 2]);
        assert!(moved(&[0.0]).is_empty());
    }
}
