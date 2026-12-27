//! Target selection, hysteresis, and request priority, kept by change: a
//! target update reclassifies only the clusters whose inputs moved since the
//! last one.
//! See: context/lib/rendering_pipeline.md §4

use std::collections::{BTreeMap, BTreeSet};

use postretro_visibility::VisibleCells;

use crate::streaming::cell_demand::DemandFrame;

use super::hold::FrameClusters;
use super::*;

impl ShResidencyController {
    /// Uses monotonic render seconds, not a frame count, so the two-second
    /// retention window is identical at 30, 60, and 144 Hz. The horizon is
    /// `visible ∪ reach`. The reach is the cell-demand stage's id-51 set for
    /// the camera cell, `None` without a usable id 51: it follows the camera
    /// cell and L alone, so view rotation moves only visible-class targets.
    /// `visible` is what targeting may read; the frame's drawn set, which can
    /// hold more, rides on `reach`. A non-portal frame holds (see `hold.rs`).
    ///
    /// Bounded by change: it reclassifies the clusters whose visibility,
    /// reach, horizon, hold, hysteresis timer, suppression or residency state
    /// moved since the last update, and the seam partners of those whose
    /// visibility moved; every other cluster keeps its class.
    pub(crate) fn update_targets(
        &mut self,
        visible: &VisibleCells,
        reach: Option<DemandFrame<'_>>,
        monotonic_seconds: f64,
    ) -> Result<(), ShResidencyControllerError> {
        self.validate_time(monotonic_seconds)?;
        #[cfg(test)]
        {
            self.latest_update_miss_frames = postretro_renderer::ShMissBuckets::default();
        }
        let was_held = self.is_held();
        let hysteresis_seconds = self.begin_frame_hold(reach.as_ref(), monotonic_seconds);
        let held = self.is_held();
        let FrameClusters {
            visible,
            mirror_moved,
        } = self.frame_visible_clusters(visible, reach.as_ref())?;
        let old_reach = self
            .reach
            .update(reach, &self.topology.hints.cell_to_cluster)?;

        let mut touched: BTreeSet<u32> = self
            .index
            .take_class_dirty(&mut self.states)
            .into_iter()
            .collect();
        let prev_visible = std::mem::take(&mut self.index.prev_visible);
        for &cluster_id in prev_visible.symmetric_difference(&visible) {
            touched.insert(cluster_id);
            touched.extend(&self.index.seam_partners[cluster_id as usize]);
        }
        touched.extend(mirror_moved);
        if was_held != held {
            // The drawn class, the seam-warm rule and the hysteresis gate
            // all follow the hold.
            for &cluster_id in visible.iter().chain(&prev_visible) {
                touched.insert(cluster_id);
                if !held {
                    touched.extend(&self.index.seam_partners[cluster_id as usize]);
                }
            }
            touched.extend(&self.last_seam_warm);
            touched.extend(
                self.index
                    .hysteresis
                    .iter()
                    .map(|&(_, cluster_id)| cluster_id),
            );
        }
        if !self.demand_updated {
            touched.extend(&self.topology.hints.pinned);
        }
        if let Some(old_reach) = old_reach {
            touched.extend(old_reach.keys());
            touched.extend(self.reach.clusters().map(|(cluster_id, _)| cluster_id));
        }

        // The horizon moves only where visibility or the reach did.
        let mut horizon_changed = false;
        let mut departures = Vec::new();
        for &cluster_id in &touched {
            let in_horizon = visible.contains(&cluster_id) || self.reach.contains(cluster_id);
            if in_horizon == self.last_horizon.contains(&cluster_id) {
                continue;
            }
            horizon_changed = true;
            if in_horizon {
                self.last_horizon.insert(cluster_id);
            } else {
                self.last_horizon.remove(&cluster_id);
                departures.push(cluster_id);
            }
        }
        if horizon_changed {
            self.horizon_revision = self.horizon_revision.checked_add(1).ok_or(
                ShResidencyControllerError::AccountingOverflow("horizon revision"),
            )?;
            // A horizon change makes optional work eligible again: the pool
            // may have room for a new view, and only the renderer can say.
            self.mirror_made_room.clear();
            for cluster_id in std::mem::take(&mut self.index.suppressed) {
                self.states[cluster_id as usize].suppressed = false;
                touched.insert(cluster_id);
            }
        }
        for cluster_id in departures {
            self.set_hysteresis_start(cluster_id, Some(hysteresis_seconds));
        }
        for &cluster_id in &touched {
            if self.last_horizon.contains(&cluster_id)
                && self.states[cluster_id as usize]
                    .hysteresis_started_at
                    .is_some()
            {
                self.set_hysteresis_start(cluster_id, None);
            }
        }
        // Timers that ran out since the last update.
        while let Some(&(started_at, cluster_id)) = self.index.hysteresis.first() {
            if hysteresis_seconds - started_at.seconds(None) < HYSTERESIS_SECONDS {
                break;
            }
            self.index.hysteresis.pop_first();
            touched.insert(cluster_id);
        }
        #[cfg(test)]
        let reference =
            self.reference_targets(&visible, hysteresis_seconds, &self.index.suppressed.clone());

        // Each touched cluster's class, before suppression.
        let mut changes: BTreeMap<u32, Option<TargetDirective>> = BTreeMap::new();
        for &cluster_id in &touched {
            #[cfg(test)]
            {
                self.index.work.classified += 1;
            }
            let directive = self.directive(cluster_id, &visible, hysteresis_seconds)?;
            let warm = directive.is_some_and(|directive| directive.class == TargetClass::SeamWarm);
            if warm != self.last_seam_warm.contains(&cluster_id) {
                if warm {
                    // Newly warm: a seam never stays suppressed.
                    self.set_suppressed(cluster_id, false);
                    self.last_seam_warm.insert(cluster_id);
                } else {
                    self.last_seam_warm.remove(&cluster_id);
                }
            }
            let directive = directive.filter(|directive| {
                if directive.class.is_optional() {
                    !self.states[cluster_id as usize].suppressed
                } else {
                    // A prior optional classification cannot leave newly
                    // visible, pinned, or lead work suppressed: these classes
                    // never yield.
                    self.set_suppressed(cluster_id, false);
                    true
                }
            });
            changes.insert(cluster_id, directive);
        }
        self.transition_failed_retries(&changes, monotonic_seconds, horizon_changed)?;
        for (&cluster_id, &directive) in &changes {
            let left = directive.is_none() && self.targets.contains(&cluster_id);
            self.set_target(cluster_id, directive);
            // Whatever its class: a held frame draws Band and Held residents.
            self.set_visible_live(
                cluster_id,
                directive.is_some() && visible.contains(&cluster_id),
            );
            if left && let Some(failure) = &mut self.states[cluster_id as usize].failure {
                failure.left_target = true;
                failure.left_target_horizon_revision = Some(self.horizon_revision);
            }
        }
        self.drop_departed_ready()?;
        #[cfg(test)]
        {
            let incremental: BTreeMap<u32, TargetDirective> = self
                .targets
                .iter()
                .map(|&cluster_id| {
                    let state = &self.states[cluster_id as usize];
                    let class = state.class.expect("a target has a class");
                    (
                        cluster_id,
                        TargetDirective {
                            class,
                            effective_priority: state.effective_priority,
                        },
                    )
                })
                .collect();
            assert_eq!(
                incremental, reference,
                "incremental targets match the batch derivation"
            );
        }
        self.index.prev_visible = visible;
        self.last_time = Some(monotonic_seconds);
        self.demand_updated = true;
        self.refresh_index();
        Ok(())
    }

    /// The cluster's class this update, before suppression: the best of what
    /// draws it, pins it, warms it across a seam, reaches it, or keeps it on
    /// hysteresis.
    fn directive(
        &self,
        cluster_id: u32,
        visible: &BTreeSet<u32>,
        hysteresis_seconds: f64,
    ) -> Result<Option<TargetDirective>, ShResidencyControllerError> {
        let mut best: Option<TargetDirective> = None;
        let mut merge = |candidate: TargetDirective| {
            if best.is_none_or(|current| candidate.supersedes(current)) {
                best = Some(candidate);
            }
        };
        if visible.contains(&cluster_id) {
            merge(TargetDirective::new(self.drawn_class(cluster_id), 0));
        }
        if self.topology.hints.pinned.contains(&cluster_id) {
            merge(TargetDirective::new(TargetClass::Pinned, 0));
        }
        let warm = if self.is_held() {
            // No seam warms from what a held frame draws, or a
            // frustum-culled path would read every seam's far side. The warm
            // set stands instead: a resident outside the horizon has no
            // hysteresis to keep it.
            self.last_seam_warm.contains(&cluster_id) && self.may_target_without_reading(cluster_id)
        } else {
            self.index.seam_partners[cluster_id as usize]
                .iter()
                .any(|partner| visible.contains(partner))
        };
        if warm {
            merge(TargetDirective::new(
                TargetClass::SeamWarm,
                self.authored_priority(cluster_id)?,
            ));
        }
        if let Some(lead) = self.reach.lead(cluster_id) {
            merge(if self.reach.is_lead(lead) {
                TargetDirective::new(TargetClass::Lead, 0)
            } else {
                TargetDirective::new(TargetClass::Band, self.authored_priority(cluster_id)?)
            });
        }
        if !self.last_horizon.contains(&cluster_id)
            && self.states[cluster_id as usize]
                .hysteresis_started_at
                .is_some_and(|started_at| hysteresis_seconds - started_at < HYSTERESIS_SECONDS)
            && self.may_target_without_reading(cluster_id)
        {
            merge(TargetDirective::new(TargetClass::Hysteresis, 0));
        }
        Ok(best)
    }

    fn validate_time(&self, time: f64) -> Result<(), ShResidencyControllerError> {
        if !time.is_finite() || time < 0.0 || self.last_time.is_some_and(|last| time < last) {
            return Err(ShResidencyControllerError::InvalidMonotonicTime);
        }
        Ok(())
    }

    pub(super) fn visible_clusters(
        &self,
        visible: &VisibleCells,
    ) -> Result<BTreeSet<u32>, ShResidencyControllerError> {
        match visible {
            VisibleCells::DrawAll => Ok((0..self.topology.cluster_count() as u32).collect()),
            VisibleCells::Culled(cells) => cells
                .iter()
                .map(|&cell_id| {
                    self.topology
                        .hints
                        .cell_to_cluster
                        .get(cell_id as usize)
                        .copied()
                        .ok_or_else(|| {
                            ShResidencyControllerError::InvalidTopology(format!(
                                "visible cell {cell_id} is outside the id-49 cell map"
                            ))
                        })
                })
                .collect(),
        }
    }

    pub(super) fn authored_priority(
        &self,
        cluster_id: u32,
    ) -> Result<u32, ShResidencyControllerError> {
        self.topology
            .hints
            .priority
            .get(cluster_id as usize)
            .map(|&priority| u32::from(priority))
            .ok_or_else(|| {
                ShResidencyControllerError::InvalidTopology(
                    "target cluster exceeds authored priority table".into(),
                )
            })
    }

    /// Ready payloads whose cluster is no target any more release their
    /// permit and charge. Walks the ready set, which the permits bound.
    pub(super) fn drop_departed_ready(&mut self) -> Result<(), ShResidencyControllerError> {
        let departed: Vec<_> = self
            .ready
            .keys()
            .copied()
            .filter(|cluster_id| !self.targets.contains(cluster_id))
            .collect();
        for cluster_id in departed {
            let ready = self
                .ready
                .remove(&cluster_id)
                .expect("id came from ready map");
            self.release_ready_charge(ready.byte_charge)?;
            self.release_permit()?;
            self.states[cluster_id as usize].clear_ready_flags();
            self.set_state(cluster_id, ClusterResidencyState::Absent);
            self.parked.retain(|&parked| parked != cluster_id);
        }
        Ok(())
    }

    /// The next read, or `None` when nothing may read now. Mandatory classes
    /// sort first and hold the larger permit limit, so if the best candidate
    /// cannot take a permit, nothing behind it can. Authored priority outranks
    /// reach lead. Reads the request order; skips only an absent target a
    /// held frame may not read, which the hold leaves none of but a read
    /// cancelled since the update.
    pub(super) fn next_request_cluster(&self) -> Option<u32> {
        debug_assert!(self.index.is_clean(), "request order read before a refresh");
        let cluster_id = self
            .index
            .requests()
            .find(|key| self.may_read(Some(key.0)))
            .map(|key| key.3)?;
        (self.permits_in_use < self.request_permit_limit(cluster_id)).then_some(cluster_id)
    }
}
