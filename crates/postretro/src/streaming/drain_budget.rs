//! The one per-drain install budget and admission order for every resource.
//! See: context/lib/rendering_pipeline.md §"Cluster SH residency"

use std::cmp::Reverse;

use thiserror::Error;

use super::load::LoadRank;
use super::request::{ReadTier, StreamResource};

/// Bytes handed to the renderer per drain, across every resource: SH
/// chunks' and lightmap pairs' decoded bytes, never their stored ones. The
/// first item is always admitted, so one oversized item still installs.
pub(crate) const MAX_INSTALL_DECODED_BYTES_PER_DRAIN: u64 = 8 * 1024 * 1024;

/// The per-drain budget while a level settles before its commit, alone. No
/// world frame is drawn, so a drain costs only loading-tree cadence; a larger budget shortens
/// the hold.
pub(crate) const SETTLING_INSTALL_DECODED_BYTES_PER_DRAIN: u64 = 32 * 1024 * 1024;

/// A ready item's class on the one scale every resource shares. Declaration
/// order is admission order; `Visible` through `Lead` form the mandatory
/// tier, the rest the optional tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum DrainClass {
    Visible,
    Pinned,
    /// A lightmap block or SH cluster mandatory only through the camera
    /// cell's id-51 set within lead L.
    Lead,
    /// Drawn this frame by the planar mirror alone, while the level's pools
    /// are at a seam window's size.
    Mirror,
    SeamWarm,
    /// The id-51 band past L: SH `Band` clusters and lightmap band blocks.
    /// Kept as `Prefetch` on this shared scale; each resource names its own.
    Prefetch,
    Hysteresis,
}

impl DrainClass {
    /// Every class, in declaration order: `ALL[class.index()] == class`.
    pub(crate) const ALL: [Self; 7] = [
        Self::Visible,
        Self::Pinned,
        Self::Lead,
        Self::Mirror,
        Self::SeamWarm,
        Self::Prefetch,
        Self::Hysteresis,
    ];

    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    pub(crate) const fn tier(self) -> ReadTier {
        match self {
            Self::Visible | Self::Pinned | Self::Lead => ReadTier::Mandatory,
            Self::Mirror | Self::SeamWarm | Self::Prefetch | Self::Hysteresis => ReadTier::Optional,
        }
    }
}

/// Position of one ready item in the merged admission order, compared field
/// by field: class; at equal class, the fixed resource order (SH, lightmap
/// blocks, reflection probes: [`StreamResource`]'s declaration order); then
/// higher priority, then lower lead, then lower key. SH items carry lead 0,
/// so SH keeps its class, priority, cluster-id order. Blocks and probes
/// order by priority (nonzero only in the band), then lead, then key.
///
/// The resource order only breaks ties within a class: a mandatory probe
/// still ranks before every optional SH cluster and lightmap block. SH leads
/// because a missing cluster darkens every surface it lights; probes trail
/// because a late reflection fades in rather than pops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct DrainRank {
    class: DrainClass,
    resource: StreamResource,
    priority: Reverse<u32>,
    lead: u32,
    key: u32,
}

impl DrainRank {
    pub(crate) const fn sh(class: DrainClass, effective_priority: u32, cluster_id: u32) -> Self {
        Self {
            class,
            resource: StreamResource::Sh,
            priority: Reverse(effective_priority),
            lead: 0,
            key: cluster_id,
        }
    }

    /// `lead` is the block's baked lead in id-46 fixed-point units; zero for
    /// the camera's own dilated visible set.
    pub(crate) const fn lightmap_block(
        class: DrainClass,
        priority: u32,
        lead: u32,
        block_id: u32,
    ) -> Self {
        Self {
            class,
            resource: StreamResource::LightmapBlock,
            priority: Reverse(priority),
            lead,
            key: block_id,
        }
    }

    /// `lead` is the probe's smallest id-51 lead from the camera cell, in
    /// id-51 fixed-point units (`u32::MAX` outside the camera cell's list);
    /// `key` its [`super::request::probe_read_key`].
    pub(crate) const fn reflection_probe(
        class: DrainClass,
        priority: u32,
        lead: u32,
        key: u32,
    ) -> Self {
        Self {
            class,
            resource: StreamResource::ReflectionProbe,
            priority: Reverse(priority),
            lead,
            key,
        }
    }

    pub(crate) const fn resource(&self) -> StreamResource {
        self.resource
    }

    /// The walk measurement's same-class cut tally reads the class at a cut.
    #[cfg(test)]
    pub(crate) const fn class(&self) -> DrainClass {
        self.class
    }

    pub(crate) const fn key(&self) -> u32 {
        self.key
    }
}

/// One ready unit the renderer installs whole. A lightmap block and its
/// shadowmask block are one item, so the pair is admitted or deferred whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DrainItem {
    pub(crate) rank: DrainRank,
    pub(crate) bytes: u64,
}

impl DrainItem {
    /// A lightmap block pair: both halves' upload bytes, charged together.
    pub(crate) fn pair(
        rank: DrainRank,
        lightmap_bytes: u64,
        shadowmask_bytes: u64,
    ) -> Result<Self, DrainBytesOverflow> {
        Ok(Self {
            rank,
            bytes: lightmap_bytes
                .checked_add(shadowmask_bytes)
                .ok_or(DrainBytesOverflow)?,
        })
    }
}

/// One load's ready item in the frame's merged list. A rank's key is unique
/// only within one load's resource, so the load is part of the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LoadItem {
    pub(crate) load: LoadRank,
    pub(crate) item: DrainItem,
}

impl LoadItem {
    /// The running load's mandatory tier, the beside load's (its settle set),
    /// then the optional tier, the running load's first. Within one load this
    /// is [`DrainRank`]'s order: a class never crosses its tier.
    fn order(&self) -> (ReadTier, LoadRank, DrainRank) {
        (self.item.rank.class.tier(), self.load, self.item.rank)
    }
}

/// The leading `admitted` items of the ordered list install this drain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DrainAdmission {
    pub(crate) admitted: usize,
    pub(crate) bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("drain install bytes overflow u64")]
pub(crate) struct DrainBytesOverflow;

/// Orders a merged ready list for admission, then admits the leading items
/// that fit `budget` (normally [`MAX_INSTALL_DECODED_BYTES_PER_DRAIN`]). The
/// first always fits whatever its size, so an oversized item cannot stall
/// residency. Admission stops at the first item over budget rather than
/// skipping ahead to smaller, lower-ranked work, so frame cost tracks bytes,
/// not item count.
///
/// Every item is unique (load, resource and key), so the unstable sort orders
/// exactly as a stable one would, without the stable sort's buffer.
pub(crate) fn admit_drain(
    items: &mut [LoadItem],
    budget: u64,
) -> Result<DrainAdmission, DrainBytesOverflow> {
    items.sort_unstable_by_key(LoadItem::order);
    let mut total = 0u64;
    for (admitted, item) in items.iter().enumerate() {
        let next = total
            .checked_add(item.item.bytes)
            .ok_or(DrainBytesOverflow)?;
        if admitted > 0 && next > budget {
            return Ok(DrainAdmission {
                admitted,
                bytes: total,
            });
        }
        total = next;
    }
    Ok(DrainAdmission {
        admitted: items.len(),
        bytes: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn running(rank: DrainRank, bytes: u64) -> LoadItem {
        LoadItem {
            load: LoadRank::Running,
            item: DrainItem { rank, bytes },
        }
    }

    fn sh(class: DrainClass, cluster_id: u32, bytes: u64) -> LoadItem {
        running(DrainRank::sh(class, 0, cluster_id), bytes)
    }

    fn pair(class: DrainClass, lead: u32, block_id: u32, half: u64) -> LoadItem {
        let rank = DrainRank::lightmap_block(class, 0, lead, block_id);
        LoadItem {
            load: LoadRank::Running,
            item: DrainItem::pair(rank, half, half).unwrap(),
        }
    }

    fn keys(items: &[LoadItem]) -> Vec<(StreamResource, u32)> {
        items
            .iter()
            .map(|item| (item.item.rank.resource(), item.item.rank.key()))
            .collect()
    }

    #[test]
    fn merged_drain_orders_mandatory_across_resources_before_optional() {
        let mut items = [
            pair(DrainClass::Prefetch, 0, 70, 1),
            sh(DrainClass::Prefetch, 9, 1),
            pair(DrainClass::Lead, 2048, 50, 1),
            pair(DrainClass::Lead, 1024, 51, 1),
            sh(DrainClass::Pinned, 4, 1),
            pair(DrainClass::Visible, 0, 60, 1),
            sh(DrainClass::Visible, 3, 1),
            sh(DrainClass::Hysteresis, 1, 1),
        ];
        admit_drain(&mut items, MAX_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();

        use StreamResource::{LightmapBlock as Lm, Sh};
        assert_eq!(
            keys(&items),
            vec![
                (Sh, 3),
                (Lm, 60),
                (Sh, 4),
                (Lm, 51),
                (Lm, 50),
                (Sh, 9),
                (Lm, 70),
                (Sh, 1),
            ],
            "SH leads blocks at equal class; blocks order by lead"
        );
        assert!(
            items
                .iter()
                .map(|item| item.item.rank.class.tier())
                .is_sorted(),
            "every mandatory item precedes every optional item"
        );
    }

    fn probe(class: DrainClass, lead: u32, key: u32, bytes: u64) -> LoadItem {
        running(DrainRank::reflection_probe(class, 0, lead, key), bytes)
    }

    // AC 30: probe items rank with SH and lightmap items by class; at equal
    // class the fixed resource order holds (SH, lightmap, probe), so a
    // mandatory probe precedes every optional item of any resource.
    #[test]
    fn probe_items_rank_with_sh_and_lightmap_items_by_class() {
        let mut items = [
            sh(DrainClass::Prefetch, 9, 1),
            probe(DrainClass::Prefetch, 2048, 5, 1),
            pair(DrainClass::Lead, 1024, 51, 1),
            probe(DrainClass::Lead, 0, 4, 1),
            probe(DrainClass::Visible, 0, 3, 1),
            sh(DrainClass::Visible, 3, 1),
            pair(DrainClass::Visible, 0, 60, 1),
            pair(DrainClass::Prefetch, 0, 70, 1),
        ];
        admit_drain(&mut items, MAX_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();
        use StreamResource::{LightmapBlock as Lm, ReflectionProbe as Pr, Sh};
        assert_eq!(
            keys(&items),
            vec![
                (Sh, 3),
                (Lm, 60),
                (Pr, 3),
                (Lm, 51),
                (Pr, 4),
                (Sh, 9),
                (Lm, 70),
                (Pr, 5),
            ]
        );
    }

    #[test]
    fn an_optional_mirrors_items_go_behind_mandatory_work_and_ahead_of_what_serves_no_pixel() {
        let mut items = vec![
            sh(DrainClass::Hysteresis, 0, 1),
            pair(DrainClass::Prefetch, 1, 1, 1),
            sh(DrainClass::SeamWarm, 2, 1),
            pair(DrainClass::Mirror, 0, 3, 1),
            sh(DrainClass::Mirror, 4, 1),
            pair(DrainClass::Lead, 9, 5, 1),
        ];
        admit_drain(&mut items, MAX_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();
        let order: Vec<u32> = keys(&items).into_iter().map(|(_, key)| key).collect();
        assert_eq!(order, [5, 4, 3, 2, 1, 0]);
    }

    // AC 30: the per-drain budget is shared: in play a drain admits probe
    // records up to the play budget, while settling up to the settling
    // budget, always at least one.
    #[test]
    fn probe_records_share_the_play_and_settling_budgets() {
        let records = || {
            (0..6)
                .map(|key| probe(DrainClass::Visible, 0, key, 6 * MIB))
                .collect::<Vec<_>>()
        };
        let mut play = records();
        let admitted = admit_drain(&mut play, MAX_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();
        assert_eq!(admitted.admitted, 1);
        let mut settling = records();
        let admitted =
            admit_drain(&mut settling, SETTLING_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();
        assert_eq!(admitted.admitted, 5);
        assert_eq!(admitted.bytes, 30 * MIB);
    }

    #[test]
    fn prefetch_priority_outranks_lead_within_the_band() {
        let near = running(
            DrainRank::lightmap_block(DrainClass::Prefetch, 0, 1024, 1),
            1,
        );
        let ranked = running(
            DrainRank::lightmap_block(DrainClass::Prefetch, 3, 4096, 2),
            1,
        );
        let mut items = [near, ranked];
        admit_drain(&mut items, MAX_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();
        assert_eq!(items[0], ranked);
    }

    // P12 (CPU half): each drain admits at least one item, and a pair that
    // straddles the budget boundary is deferred whole.
    #[test]
    fn drain_budget_defers_a_straddling_block_pair_whole() {
        let mut items = [
            sh(DrainClass::Visible, 0, 4 * MIB),
            // Each half fits the 4 MiB left; the pair (6 MiB) does not.
            pair(DrainClass::Visible, 0, 7, 3 * MIB),
            sh(DrainClass::Pinned, 1, MIB),
        ];
        let admission = admit_drain(&mut items, MAX_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();
        assert_eq!(
            admission,
            DrainAdmission {
                admitted: 1,
                bytes: 4 * MIB
            }
        );
        assert_eq!(
            items[1].item.rank.resource(),
            StreamResource::LightmapBlock,
            "the pair is next in line, not skipped past"
        );
    }

    #[test]
    fn drain_budget_admits_an_oversized_first_item_alone() {
        let mut items = [
            sh(DrainClass::Pinned, 0, 1),
            pair(
                DrainClass::Visible,
                0,
                7,
                MAX_INSTALL_DECODED_BYTES_PER_DRAIN,
            ),
        ];
        let admission = admit_drain(&mut items, MAX_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();
        assert_eq!(
            admission,
            DrainAdmission {
                admitted: 1,
                bytes: 2 * MAX_INSTALL_DECODED_BYTES_PER_DRAIN
            },
            "the whole oversized pair installs; nothing joins it"
        );
        assert_eq!(items[0].item.rank.resource(), StreamResource::LightmapBlock);
    }

    #[test]
    fn drain_budget_fills_to_the_limit_across_resources() {
        let mut items = [
            sh(DrainClass::Visible, 0, 4 * MIB),
            pair(DrainClass::Visible, 0, 7, 2 * MIB),
            sh(DrainClass::Prefetch, 1, 1),
        ];
        let admission = admit_drain(&mut items, MAX_INSTALL_DECODED_BYTES_PER_DRAIN).unwrap();
        assert_eq!(
            admission,
            DrainAdmission {
                admitted: 2,
                bytes: MAX_INSTALL_DECODED_BYTES_PER_DRAIN
            }
        );
    }
}
