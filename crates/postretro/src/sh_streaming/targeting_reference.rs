//! Tests: the batch target derivation the incremental update replaced,
//! walking every cluster. Each target update in a test build checks its
//! targets and classes against this.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use std::collections::{BTreeMap, BTreeSet};

use super::*;

impl ShResidencyController {
    /// Every cluster's target after this update: the batch derivation over
    /// the update's visible set and horizon, its seam-warm suppression rule
    /// read against the warm set and suppression the update began with.
    pub(super) fn reference_targets(
        &self,
        visible: &BTreeSet<u32>,
        hysteresis_seconds: f64,
        suppressed: &BTreeSet<u32>,
    ) -> BTreeMap<u32, TargetDirective> {
        let mut classes = self
            .unsuppressed_target_classes(visible, &self.last_horizon, hysteresis_seconds)
            .expect("reference classes");
        classes.retain(|cluster_id, directive| {
            let newly_warm = directive.class == TargetClass::SeamWarm
                && !self.last_seam_warm.contains(cluster_id);
            !directive.class.is_optional() || newly_warm || !suppressed.contains(cluster_id)
        });
        classes
    }

    fn unsuppressed_target_classes(
        &self,
        visible: &BTreeSet<u32>,
        horizon: &BTreeSet<u32>,
        hysteresis_seconds: f64,
    ) -> Result<BTreeMap<u32, TargetDirective>, ShResidencyControllerError> {
        let mut classes = BTreeMap::new();
        for &cluster_id in visible {
            Self::merge_directive(
                &mut classes,
                cluster_id,
                TargetDirective::new(self.drawn_class(cluster_id), 0),
            );
        }
        for &cluster_id in &self.topology.hints.pinned {
            Self::merge_directive(
                &mut classes,
                cluster_id,
                TargetDirective::new(TargetClass::Pinned, 0),
            );
        }
        if self.is_held() {
            // No seam warms from what a held frame draws, or a frustum-culled
            // path would read every seam's far side. The warm set stands
            // instead: a resident outside the horizon has no hysteresis to
            // keep it.
            for &cluster_id in &self.last_seam_warm {
                if self.may_target_without_reading(cluster_id) {
                    self.merge_seam_warm(&mut classes, cluster_id)?;
                }
            }
        } else {
            for seam in &self.topology.seam_portals {
                let far = if visible.contains(&seam.front_cluster_id) {
                    Some(seam.back_cluster_id)
                } else if visible.contains(&seam.back_cluster_id) {
                    Some(seam.front_cluster_id)
                } else {
                    None
                };
                if let Some(cluster_id) = far {
                    self.merge_seam_warm(&mut classes, cluster_id)?;
                }
            }
        }
        for (cluster_id, lead) in self.reach.clusters() {
            let directive = if self.reach.is_lead(lead) {
                TargetDirective::new(TargetClass::Lead, 0)
            } else {
                TargetDirective::new(TargetClass::Band, self.authored_priority(cluster_id)?)
            };
            Self::merge_directive(&mut classes, cluster_id, directive);
        }
        for (cluster_id, state) in self.states.iter().enumerate() {
            let cluster_id = cluster_id as u32;
            if horizon.contains(&cluster_id) {
                continue;
            }
            if state
                .hysteresis_started_at
                .is_some_and(|started_at| hysteresis_seconds - started_at < HYSTERESIS_SECONDS)
                && self.may_target_without_reading(cluster_id)
            {
                Self::merge_directive(
                    &mut classes,
                    cluster_id,
                    TargetDirective::new(TargetClass::Hysteresis, 0),
                );
            }
        }
        Ok(classes)
    }

    fn merge_seam_warm(
        &self,
        classes: &mut BTreeMap<u32, TargetDirective>,
        cluster_id: u32,
    ) -> Result<(), ShResidencyControllerError> {
        let priority = self.authored_priority(cluster_id)?;
        Self::merge_directive(
            classes,
            cluster_id,
            TargetDirective::new(TargetClass::SeamWarm, priority),
        );
        Ok(())
    }

    fn merge_directive(
        classes: &mut BTreeMap<u32, TargetDirective>,
        cluster_id: u32,
        candidate: TargetDirective,
    ) {
        match classes.get_mut(&cluster_id) {
            Some(current) if candidate.supersedes(*current) => *current = candidate,
            Some(_) => {}
            None => {
                classes.insert(cluster_id, candidate);
            }
        }
    }
}
