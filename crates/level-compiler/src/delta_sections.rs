//! Carries all baked delta sections through the compiler's post-bake seam.
//! See: context/lib/build_pipeline.md §PRL section IDs.

mod compaction;
mod emitted;

use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_format::sh_reconstruct::Level;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use crate::delta_drop_policy::{
    DropStats, ScriptMutableDescriptorSlots, drop_animated_direct_zero_entries,
    drop_direct_zero_entries, drop_indirect_zero_entries,
};
use crate::sh_coarsen::DeltaSectionsRef;

pub(crate) use compaction::compact_direct_valid_probes;
use compaction::{compact_animated_direct_valid_probes, compact_indirect_valid_probes};
pub(crate) use emitted::EmittedDeltaSectionRef;

/// Default aggregate raw payload cap for ids 27, 41, and 45 on desktop maps.
pub(crate) const DEFAULT_MAX_PAYLOAD_BYTES: u64 = 256 * 1024 * 1024;

/// Authoring budget for the aggregate raw payload. Crossing this target warns
/// but never changes emitted detail or substitutes for the production cap.
const DIAGNOSTIC_MAX_PAYLOAD_BYTES: u64 = 64 * 1024 * 1024;

/// Compiler-only configuration for the post-bake delta-section policy.
///
/// The cap is carried with the baked sections so the policy can enforce it
/// before packing without leaking an implementation choice into the PRL wire
/// format or runtime representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeltaSectionConfig {
    pub max_payload_bytes: u64,
}

impl Default for DeltaSectionConfig {
    fn default() -> Self {
        Self {
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
        }
    }
}

/// Delta sections after all three delta bakes have completed, and the mover
/// probe channel, whose cells cap storage as a delta entry's do.
///
/// This is intentionally an owned handoff. The next compiler-only policy can
/// inspect or replace these sections before packing while the pipeline and
/// runtime consume compact variable-stride contracts for ids 27, 41, and 45.
pub(crate) struct PostBakeDeltaSections {
    pub config: DeltaSectionConfig,
    pub indirect: Option<DeltaShVolumesSection>,
    pub entity_shadow_lights: Option<EntityShadowLightsSection>,
    pub direct: Option<DirectShDeltaVolumesSection>,
    pub animated_direct: Option<AnimatedDirectShDeltaVolumesSection>,
    /// MoverProbeChannel (id 57), set by the pipeline once the channel bakes.
    /// Its own-tile flags are settled only once ids 41 and 45 are final;
    /// until then every flag is clear.
    pub mover_channel: Option<MoverProbeChannelSection>,
}

impl PostBakeDeltaSections {
    pub(crate) fn new(
        config: DeltaSectionConfig,
        indirect: Option<DeltaShVolumesSection>,
        entity_shadow_lights: Option<EntityShadowLightsSection>,
        direct: Option<DirectShDeltaVolumesSection>,
        animated_direct: Option<AnimatedDirectShDeltaVolumesSection>,
    ) -> Self {
        Self {
            config,
            indirect,
            entity_shadow_lights,
            direct,
            animated_direct,
            mover_channel: None,
        }
    }

    /// Borrowed views of every section the storage classifiers read.
    pub(crate) fn refs(&self) -> DeltaSectionsRef<'_> {
        DeltaSectionsRef {
            indirect: self.indirect.as_ref(),
            direct: self.direct.as_ref(),
            anim_direct: self.animated_direct.as_ref(),
            mover_channel: self.mover_channel.as_ref(),
        }
    }

    /// Apply the compiler-only exact-zero policy while all delta sections are
    /// still owned by the pipeline. The wire spelling of a dropped record is
    /// the existing CSR absence spelling for a zero contribution. This pass
    /// deliberately runs before valid-probe compaction, while every retained
    /// entry still has its dense 64-probe bake payload.
    pub(crate) fn apply_exact_zero_drop_policy(
        &mut self,
        mutable_descriptors: &ScriptMutableDescriptorSlots,
    ) -> anyhow::Result<()> {
        if let Some(section) = self.indirect.take() {
            let input_payload_bytes = payload_bytes(&section.delta_subblocks);
            let (section, stats) = drop_indirect_zero_entries(&section, mutable_descriptors);
            log_drop_summary(
                "DeltaShVolumes",
                stats,
                input_payload_bytes,
                payload_bytes(&section.delta_subblocks),
                csr_bytes(&section.affinity_offsets, &section.affinity_lights),
                false,
            );
            // id 27's existing base-only spelling is an emitted empty section.
            self.indirect = Some(section);
        }

        if let Some(section) = self.direct.take() {
            let input_payload_bytes = payload_bytes(&section.delta_subblocks);
            let (section, stats) = drop_direct_zero_entries(&section);
            log_drop_summary(
                "DirectShDeltaVolumes",
                stats,
                input_payload_bytes,
                payload_bytes(&section.delta_subblocks),
                csr_bytes(&section.affinity_offsets, &section.affinity_lights),
                false,
            );
            self.direct = Some(section);
        }

        if let Some(section) = self.animated_direct.take() {
            let input_payload_bytes = payload_bytes(&section.delta_subblocks);
            let (section, stats) = drop_animated_direct_zero_entries(&section, mutable_descriptors);
            let is_empty = section.affinity_lights.is_empty();
            log_drop_summary(
                "AnimatedDirectShDeltaVolumes",
                stats,
                input_payload_bytes,
                payload_bytes(&section.delta_subblocks),
                csr_bytes(&section.affinity_offsets, &section.affinity_lights),
                is_empty,
            );
            // id 45 has an optional wire contract: an empty post-drop section
            // is absent, rather than a header with no CSR records.
            self.animated_direct = (!is_empty).then_some(section);
        }

        Ok(())
    }

    /// Keep runtime-unbounded indirect and animated-direct contributions on
    /// the dense representation. Only id 41 currently has a runtime-safe
    /// weight envelope, so ids 27 and 45 must remain byte-compatible with the
    /// uniform-L0 path when coarsening is requested.
    pub(crate) fn enforce_id41_only_coarsening_policy(&mut self) {
        if let Some(section) = self.indirect.as_mut() {
            section.cell_levels.fill(Level::L0.to_u8());
        }
        if let Some(section) = self.animated_direct.as_mut() {
            section.cell_levels.fill(Level::L0.to_u8());
        }
    }

    /// Losslessly compact delta payloads to the id-34-valid probes in each
    /// affinity cell. The base volume is the sole validity authority; each
    /// section's own masks are replaced rather than consulted.
    ///
    /// The delta bakes remain dense so exact-zero dropping above observes their
    /// original 64-probe records. This pass then rewrites each post-drop CSR
    /// entry in canonical cell order, retaining valid local tiles only in
    /// x-fastest order.
    pub(crate) fn apply_valid_probe_compaction(
        &mut self,
        base: &OctahedralShVolumeSection,
    ) -> anyhow::Result<()> {
        if let Some(section) = self.indirect.take() {
            let input_payload_bytes = payload_bytes(&section.delta_subblocks);
            let compacted = compact_indirect_valid_probes(&section, base)?;
            let compacted_payload_bytes = payload_bytes(&compacted.delta_subblocks);
            let valid_probe_count: u64 = compacted
                .valid_probe_masks
                .iter()
                .map(|mask| u64::from(mask.count_ones()))
                .sum();
            log::info!(
                "[Compiler] DeltaShVolumes valid-probe compaction: {} CSR entr(y/ies), \
                 {valid_probe_count} valid affinity-local probe(s), {input_payload_bytes} -> \
                 {compacted_payload_bytes} raw payload bytes",
                compacted.affinity_lights.len(),
            );
            self.indirect = Some(compacted);
        }

        if let Some(section) = self.direct.take() {
            let input_payload_bytes = payload_bytes(&section.delta_subblocks);
            let compacted = compact_direct_valid_probes(&section, base)?;
            let compacted_payload_bytes = payload_bytes(&compacted.delta_subblocks);
            let valid_probe_count: u64 = compacted
                .valid_probe_masks
                .iter()
                .map(|mask| u64::from(mask.count_ones()))
                .sum();
            log::info!(
                "[Compiler] DirectShDeltaVolumes valid-probe compaction: {} CSR entr(y/ies), \
                 {valid_probe_count} valid affinity-local probe(s), {input_payload_bytes} -> \
                 {compacted_payload_bytes} raw payload bytes",
                compacted.affinity_lights.len(),
            );
            self.direct = Some(compacted);
        }

        if let Some(section) = self.animated_direct.take() {
            let input_payload_bytes = payload_bytes(&section.delta_subblocks);
            let compacted = compact_animated_direct_valid_probes(&section, base)?;
            let compacted_payload_bytes = payload_bytes(&compacted.delta_subblocks);
            let valid_probe_count: u64 = compacted
                .valid_probe_masks
                .iter()
                .map(|mask| u64::from(mask.count_ones()))
                .sum();
            log::info!(
                "[Compiler] AnimatedDirectShDeltaVolumes valid-probe compaction: {} CSR entr(y/ies), \
                 {valid_probe_count} valid affinity-local probe(s), {input_payload_bytes} -> \
                 {compacted_payload_bytes} raw payload bytes",
                compacted.affinity_lights.len(),
            );
            // Exact-zero drop owns id 45's optional-section normalization.
            // Compaction preserves post-drop CSR entries, including a retained
            // script-mutable zero-length entry in an all-invalid cell.
            self.animated_direct = Some(compacted);
        }
        Ok(())
    }

    /// Enforce the production cap on raw emitted delta blocks only, warning
    /// when the post-compaction payload crosses the lower authoring target.
    /// Ids 27, 41, and 45 have completed valid-probe compaction before this
    /// call. Header, descriptor, and CSR bytes remain intentionally out of
    /// budget.
    pub(crate) fn enforce_payload_cap(&self) -> anyhow::Result<()> {
        let payload = DeltaPayloadBytes {
            indirect: self
                .indirect
                .as_ref()
                .map_or(0, |section| payload_bytes(&section.delta_subblocks)),
            direct: self
                .direct
                .as_ref()
                .map_or(0, |section| payload_bytes(&section.delta_subblocks)),
            animated_direct: self
                .animated_direct
                .as_ref()
                .map_or(0, |section| payload_bytes(&section.delta_subblocks)),
        };
        let total = payload
            .indirect
            .checked_add(payload.direct)
            .and_then(|bytes| bytes.checked_add(payload.animated_direct))
            .ok_or_else(|| anyhow::anyhow!("SH delta payload byte total overflow"))?;
        let overage = total.saturating_sub(self.config.max_payload_bytes);
        log::info!(
            "[Compiler] SH delta payload cap: id 27 {} bytes, id 41 {} bytes, \\
             id 45 {} bytes, total {total} bytes, cap {} bytes, overage {overage} bytes",
            payload.indirect,
            payload.direct,
            payload.animated_direct,
            self.config.max_payload_bytes,
        );
        anyhow::ensure!(
            total <= self.config.max_payload_bytes,
            "SH delta payload cap exceeded before packing: id 27 {} bytes, id 41 {} bytes, \\
             id 45 {} bytes; total {total} bytes exceeds cap {} bytes by {overage} bytes",
            payload.indirect,
            payload.direct,
            payload.animated_direct,
            self.config.max_payload_bytes,
        );
        warn_if_over_authoring_budget(payload, total, self.config.max_payload_bytes);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct DeltaPayloadBytes {
    indirect: u64,
    direct: u64,
    animated_direct: u64,
}

fn warn_if_over_authoring_budget(payload: DeltaPayloadBytes, total: u64, cap: u64) {
    if total > DIAGNOSTIC_MAX_PAYLOAD_BYTES {
        log::warn!(
            "[Compiler] SH delta authoring budget warning: id 27 {} bytes, id 41 {} bytes, \\
             id 45 {} bytes; total {total} bytes exceeds the 64 MiB ({} byte) diagnostic target but remains within the {} byte production cap",
            payload.indirect,
            payload.direct,
            payload.animated_direct,
            DIAGNOSTIC_MAX_PAYLOAD_BYTES,
            cap,
        );
    }
}

fn payload_bytes(payload: &[u16]) -> u64 {
    u64::try_from(payload.len()).expect("payload length fits u64") * size_of::<u16>() as u64
}

fn csr_bytes(offsets: &[u32], lights: &[u32]) -> u64 {
    u64::try_from(offsets.len() + lights.len()).expect("CSR length fits u64")
        * size_of::<u32>() as u64
}

fn log_drop_summary(
    name: &str,
    stats: DropStats,
    input_payload_bytes: u64,
    retained_payload_bytes: u64,
    retained_csr_bytes: u64,
    normalized_absent: bool,
) {
    let emitted = if normalized_absent {
        "absent"
    } else {
        "present"
    };
    log::info!(
        "[Compiler] {name} delta drop: input {} entry/entries ({input_payload_bytes} raw payload bytes); \\
         retained {} and dropped {}; retained {retained_payload_bytes} raw payload bytes, \\
         {retained_csr_bytes} CSR bytes, largest accepted RGB bound [{:.6}, {:.6}, {:.6}], {emitted}",
        stats.input_entries,
        stats.retained_entries,
        stats.dropped_entries,
        stats.largest_accepted_bound[0],
        stats.largest_accepted_bound[1],
        stats.largest_accepted_bound[2],
    );
}

#[cfg(test)]
mod tests;
