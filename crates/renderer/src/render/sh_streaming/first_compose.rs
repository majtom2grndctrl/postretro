//! Rows sampled ahead of their first compose. No frame composes a set before
//! its publish, so a settle cluster of one turns sampleable as its words
//! land, and the first frame that draws the set composes its rows first. A
//! compose that fails there takes the words back in that frame's own submit.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

#[cfg(any(test, feature = "test-seams"))]
use super::compose_plan::ComposePass;
use super::*;
use crate::render::uploads::UploadQueue;

/// What the next drawing frame owes before it samples.
#[derive(Debug, Default)]
pub(super) struct FirstCompose {
    /// The drain's settle set on an unpublished set, sorted: these clusters
    /// promote without a compose. Empty on the published one.
    settle: Vec<u32>,
    /// Affinity rows under words promoted without a compose. Every one a
    /// cluster still holds is dirty, so the next recorded compose covers them
    /// all, whatever its gates.
    owed: BTreeSet<u32>,
    /// Owed rows an eviction released a word of. The GPU may hold that word
    /// until the request zeroing it lands, and no compose covers it.
    released: BTreeSet<u32>,
    /// The latest request when a frame last saw `released` change: once it
    /// has landed, so has every zero.
    released_until: Option<u64>,
    /// The highest compose epochs a cluster promoted early asked for: one
    /// that shares its storage waits on the same compose.
    required_epochs: (u64, u64),
    /// A compose failed, and every word under `owed` is taken back.
    withdrawn: bool,
    /// No frame draws this set, so none composes it.
    out_of_frame: bool,
    /// The last frame that drew this set left a landed cluster still waiting
    /// for its compose: a pass was refused, and may be again every frame.
    refused: bool,
    /// Compose passes that fail to encode (tests).
    #[cfg(any(test, feature = "test-seams"))]
    failing: Vec<ComposePass>,
}

impl ShResidencyState {
    /// `settle` names the clusters this drain may promote without a compose.
    pub(super) fn settle_before_compose(&mut self, settle: Vec<u32>) {
        self.first_compose.settle = settle;
    }

    fn promotes_before_compose(&self, cluster_id: u32) -> bool {
        self.first_compose.settle.binary_search(&cluster_id).is_ok()
    }

    pub(super) fn early_epochs(&self) -> (u64, u64) {
        self.first_compose.required_epochs
    }

    /// `drawn` says frames draw this set from here on, and so compose it.
    pub(super) fn set_drawn(&mut self, drawn: bool) {
        self.first_compose.out_of_frame = !drawn;
    }

    /// Some landed cluster `of` holds for will be sampleable by a later drain,
    /// or some cluster turned so in this one, which its controller has yet to
    /// hear. A cluster whose compose no frame brings is not one of them: a set
    /// no frame draws, or a compose the last frame refused.
    pub(super) fn a_cluster_will_turn_sampleable(&self, of: impl Fn(&u32) -> bool) -> bool {
        let composed = !self.first_compose.out_of_frame && !self.first_compose.refused;
        self.stream.promotion_landed()
            || self.installed.iter().any(|(cluster_id, installed)| {
                installed.landed
                    && of(cluster_id)
                    && !self.sampleable.contains(cluster_id)
                    && (composed
                        || !self.pending_promotion.contains(cluster_id)
                        || self.may_promote(*cluster_id, installed))
            })
    }

    /// The next promotion takes `cluster_id`, waiting on nothing.
    pub(super) fn may_promote(&self, cluster_id: u32, installed: &InstalledCluster) -> bool {
        self.promotes_before_compose(cluster_id) || self.compose_reached(installed)
    }

    fn compose_reached(&self, installed: &InstalledCluster) -> bool {
        rows::installed_cluster_is_sampleable(
            installed,
            self.indirect_compose_epoch,
            self.direct_compose_epoch,
        )
    }

    /// Words of a cluster that asked for compose epochs `required` were
    /// promoted ahead of them: the next compose owes their rows.
    pub(super) fn owe_first_compose(
        &mut self,
        required: (u64, u64),
        promoted: &[(u32, u16, u16)],
    ) -> Result<(), ShResidencyDrainError> {
        let mut last = None;
        for &(dense, _, _) in promoted {
            let row = self.affinity_row_for_dense(dense)?;
            if last.replace(row) != Some(row) {
                self.first_compose.owed.insert(row);
            }
        }
        let epochs = &mut self.first_compose.required_epochs;
        *epochs = (epochs.0.max(required.0), epochs.1.max(required.1));
        self.first_compose.withdrawn = false;
        Ok(())
    }

    /// An eviction released words of `row`.
    pub(super) fn release_owed_row(&mut self, row: u32) {
        if self.first_compose.owed.contains(&row) {
            self.first_compose.released.insert(row);
            self.first_compose.released_until = None;
        }
    }

    /// A new generation begins over these mirrors: whatever was never
    /// composed stays hidden until its clear is done, the zeros the reset
    /// dropped included.
    pub(super) fn hold_uncomposed_over_clear(&mut self) {
        let mut released = std::mem::take(&mut self.first_compose.released);
        self.first_compose.owed.append(&mut released);
        self.first_compose.withdrawn = false;
    }

    /// The pool holds no word of the old session.
    pub(super) fn forget_first_compose(&mut self) {
        self.first_compose = FirstCompose {
            out_of_frame: self.first_compose.out_of_frame,
            ..FirstCompose::default()
        };
    }

    /// Before a frame that samples this set submits: `composed` says every
    /// compose pass it needed was encoded into that submit. If so, the owed
    /// rows are covered. If not, every word under them is invalid from this
    /// frame on, and its clusters promote as in play once a compose covers
    /// them. Words written here go ahead of the frame's passes. Returns the
    /// clusters that stopped being sampleable.
    pub(in crate::render) fn finish_first_compose(
        &mut self,
        queue: &UploadQueue,
        references: &ProbeDepthTileReferences,
        composed: bool,
    ) -> Result<Vec<u32>, ShResidencyDrainError> {
        let withdrawn = self.settle_owed_rows(queue, references, composed)?;
        self.first_compose.refused = self
            .pending_promotion
            .iter()
            .filter_map(|cluster_id| self.installed.get(cluster_id))
            .any(|installed| !self.compose_reached(installed));
        Ok(withdrawn)
    }

    fn settle_owed_rows(
        &mut self,
        queue: &UploadQueue,
        references: &ProbeDepthTileReferences,
        composed: bool,
    ) -> Result<Vec<u32>, ShResidencyDrainError> {
        if self.first_compose.owed.is_empty() && self.first_compose.released.is_empty() {
            return Ok(Vec::new());
        }
        let clearing = self.clearing();
        if !clearing {
            // A row stays owed only while some resident cluster needs it. A
            // clear's fresh mirrors hold no cluster, and hide every row.
            let resident = &self.indirect_resident_rows;
            self.first_compose.owed.retain(|row| resident.contains(row));
        }
        if !self.first_compose.released.is_empty() {
            let until = *self
                .first_compose
                .released_until
                .get_or_insert(self.stream.requested());
            if self.stream.settled_through(until) {
                self.first_compose.released.clear();
            }
        }
        let mut withdrawn = Vec::new();
        if composed && !clearing {
            debug_assert!(
                self.first_compose
                    .owed
                    .iter()
                    .all(|row| !self.indirect_dirty_rows.contains(row)),
                "a recorded compose covers every owed row"
            );
            self.first_compose.owed.clear();
        } else if !self.first_compose.withdrawn && !self.first_compose.owed.is_empty() {
            withdrawn = self.withdraw_uncomposed(clearing);
        }
        self.hide_unsampled_words(queue, references)?;
        Ok(withdrawn)
    }

    /// Every word under an owed row goes invalid, and every cluster promoted
    /// so far awaits promotion again: one that needs no compose has it back
    /// next drain. Its new serial makes a promotion still out name nothing.
    fn withdraw_uncomposed(&mut self, clearing: bool) -> Vec<u32> {
        self.first_compose.withdrawn = true;
        for &row in &self.first_compose.owed {
            for dense in row_probes(self.grid_dimensions, row) {
                self.sampled_words[dense as usize] = 0;
            }
        }
        #[cfg(feature = "dev-tools")]
        self.probe_readback.sample_words_changed();
        // A clear already ended these installs.
        if clearing {
            return Vec::new();
        }
        self.promotion_cursor = None;
        for (&cluster_id, installed) in &mut self.installed {
            if installed.landed && self.pending_promotion.insert(cluster_id) {
                self.install_serial += 1;
                installed.serial = self.install_serial;
            }
        }
        std::mem::take(&mut self.sampleable).into_iter().collect()
    }

    /// Write the invalid word over every probe of the owed and released rows
    /// whose mirror holds none: the GPU may hold one a request out has yet to
    /// zero, or one that landed after its cluster was withdrawn.
    fn hide_unsampled_words(
        &self,
        queue: &UploadQueue,
        references: &ProbeDepthTileReferences,
    ) -> Result<(), ShResidencyDrainError> {
        let rows = self
            .first_compose
            .owed
            .union(&self.first_compose.released)
            .copied();
        let mut texels = Vec::new();
        for dense in rows.flat_map(|row| row_probes(self.grid_dimensions, row)) {
            if self.sampled_words[dense as usize] == 0 {
                let probe = self
                    .base_metadata
                    .probes
                    .get(dense as usize)
                    .ok_or(ShResidencyDrainError::SlotOverflow)?;
                let second = references.second_channel(dense, probe.mean_sq_distance);
                texels.push((dense, [probe.mean_distance, second, 0, 0]));
            }
        }
        match self.gpu.as_ref() {
            Some(gpu) if !texels.is_empty() => {
                gpu.write_frame_texels(queue, &texels, self.grid_dimensions)
            }
            _ => Ok(()),
        }
    }

    /// Fail `passes`, and no other, from here on.
    #[cfg(any(test, feature = "test-seams"))]
    pub(super) fn fail_compose_passes(&mut self, passes: &[ComposePass]) {
        self.first_compose.failing = passes.to_vec();
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub(super) fn injected_compose_failure(
        &self,
        pass: ComposePass,
    ) -> Result<(), ShResidencyDrainError> {
        if self.first_compose.failing.contains(&pass) {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "injected compose failure",
            });
        }
        Ok(())
    }

    /// Rows the next compose owes (tests).
    #[cfg(test)]
    pub(in crate::render) fn owed_rows(&self) -> Vec<u32> {
        self.first_compose.owed.iter().copied().collect()
    }
}

/// The dense probes of affinity `row`, cut at the grid's far faces.
fn row_probes([width, height, depth]: [u32; 3], row: u32) -> impl Iterator<Item = u32> {
    let [across, up] = [width.div_ceil(4), height.div_ceil(4)];
    let corner = [row % across, row / across % up, row / (across * up)].map(|at| at * 4);
    let end = |at: u32, size: u32| (at + 4).min(size);
    (corner[2]..end(corner[2], depth)).flat_map(move |z| {
        (corner[1]..end(corner[1], height)).flat_map(move |y| {
            (corner[0]..end(corner[0], width)).map(move |x| x + width * (y + height * z))
        })
    })
}
