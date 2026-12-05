// The SH analysis memo's key: digests of every section the span reads, its settings and the encoder's identity.
// See: context/lib/build_pipeline.md §Build Cache (SH analysis)

use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use crate::cache::CacheKey;
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::digest::{self, DigestSubject, Digested, Digestible};

/// Build-cache stage id of the SH analysis memo.
pub(crate) const SH_ANALYSIS_STAGE_ID: &str = "sh_analysis";
/// Epoch of the entry's payload and of everything the span computes that
/// its key does not fold: the exact-zero drop, the coarsening and envelope
/// classifiers, the base-level classifier, valid-probe compaction, the
/// stored-set packs and the id-34/35 encode. Bump when any of them changes.
pub(crate) const SH_ANALYSIS_STAGE_VERSION: u32 = 1;

/// Everything the span reads besides its sections: its flags, its fidelity
/// and protection inputs, and the delta payload cap.
pub(crate) struct AnalysisSettings {
    /// Worldspawn `_sh_coarsen`: `false` keeps every level L0.
    pub(crate) coarsening_enabled: bool,
    /// `--sh-protect-aabb` boxes, then the map's `sh_protect_volume` boxes.
    pub(crate) protect_aabbs: Vec<[f32; 6]>,
    /// `--sh-density-fidelity`, as given.
    pub(crate) cli_density_fidelity: Option<f32>,
    /// Worldspawn `_sh_density_fidelity`, as given.
    pub(crate) map_density_fidelity: Option<f32>,
    /// The fidelity the classifier scales its thresholds by.
    pub(crate) density_fidelity: f32,
    /// `--sh-density-force-level`, as its wire level.
    pub(crate) force_level: Option<u8>,
    /// `--sh-density-force-scale`.
    pub(crate) force_scale: Option<u8>,
    /// Id 34's encode skips BC6H.
    pub(crate) uncompressed_indirect: bool,
    /// Id 35's encode skips BC6H.
    pub(crate) uncompressed_direct: bool,
    /// `--sh-delta-max-size`, which can fail the span.
    pub(crate) max_payload_bytes: u64,
}

/// What the span reads, by reference: each section as its bake left it, the
/// script-mutable descriptor slots and the settings.
pub(crate) struct AnalysisKeyInputs<'a> {
    /// Id 34 before its stored-set pack.
    pub(crate) sh_volume: &'a OctahedralShVolumeSection,
    /// The dense id-34 source the pack reads: a copy of `sh_volume`.
    pub(crate) base_indirect: Option<&'a OctahedralShVolumeSection>,
    /// Id 35 before its stored-set pack.
    pub(crate) direct_volume: Option<&'a DirectShVolumeSection>,
    /// The dense id-35 source the pack reads: a copy of `direct_volume`.
    pub(crate) base_direct: Option<&'a DirectShVolumeSection>,
    pub(crate) indirect_deltas: Option<&'a DeltaShVolumesSection>,
    pub(crate) entity_shadow_lights: Option<&'a EntityShadowLightsSection>,
    pub(crate) direct_deltas: Option<&'a DirectShDeltaVolumesSection>,
    pub(crate) animated_direct_deltas: Option<&'a AnimatedDirectShDeltaVolumesSection>,
    /// Id 57 with its own-tile flags clear: its cells cap the levels.
    pub(crate) provisional_mover_channel: Option<&'a MoverProbeChannelSection>,
    pub(crate) mutable_descriptors: &'a ScriptMutableDescriptorSlots,
    pub(crate) settings: &'a AnalysisSettings,
}

/// The memo's key. Each section folds its digest, taken once here (the
/// span's inputs are digested by no other key); a dense copy equal to its
/// section folds a tag instead of a second digest. `Err` when a section
/// refuses its wire contract: the span then runs uncached.
pub(crate) fn analysis_key(inputs: &AnalysisKeyInputs<'_>) -> anyhow::Result<CacheKey> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh analysis\0");
    fold_section(
        &mut hasher,
        "id 34",
        Some(inputs.sh_volume),
        DigestSubject::PreAnalysisShVolume,
    )?;
    fold_copy(
        &mut hasher,
        "id 34 dense",
        inputs.base_indirect,
        Some(inputs.sh_volume),
        DigestSubject::PreAnalysisShVolume,
    )?;
    fold_section(
        &mut hasher,
        "id 35",
        inputs.direct_volume,
        DigestSubject::PreAnalysisDirectShVolume,
    )?;
    fold_copy(
        &mut hasher,
        "id 35 dense",
        inputs.base_direct,
        inputs.direct_volume,
        DigestSubject::PreAnalysisDirectShVolume,
    )?;
    fold_section(
        &mut hasher,
        "id 27",
        inputs.indirect_deltas,
        DigestSubject::PreAnalysisDeltaShVolumes,
    )?;
    fold_section(
        &mut hasher,
        "id 40",
        inputs.entity_shadow_lights,
        DigestSubject::PreAnalysisEntityShadowLights,
    )?;
    fold_section(
        &mut hasher,
        "id 41",
        inputs.direct_deltas,
        DigestSubject::PreAnalysisDirectShDeltaVolumes,
    )?;
    fold_section(
        &mut hasher,
        "id 45",
        inputs.animated_direct_deltas,
        DigestSubject::PreAnalysisAnimatedDirectShDeltaVolumes,
    )?;
    fold_section(
        &mut hasher,
        "id 57 provisional",
        inputs.provisional_mover_channel,
        DigestSubject::ProvisionalMoverProbeChannel,
    )?;
    fold_mutable_descriptors(&mut hasher, inputs.mutable_descriptors);
    fold_settings(&mut hasher, inputs.settings);
    hasher.update(&crate::bc6h::BC6H_CODEC_VERSION.to_le_bytes());
    Ok(CacheKey::new(
        SH_ANALYSIS_STAGE_ID,
        SH_ANALYSIS_STAGE_VERSION,
        hasher.finalize().as_bytes(),
    ))
}

/// A section by its digest, or its absence.
fn fold_section<T: Digestible>(
    hasher: &mut blake3::Hasher,
    label: &str,
    section: Option<&T>,
    subject: DigestSubject,
) -> anyhow::Result<()> {
    match section {
        Some(section) => {
            hasher.update(&[1]);
            digest::fold(
                hasher,
                label,
                Digested::counted_as(section, subject).digest()?,
            );
        }
        None => {
            hasher.update(label.as_bytes());
            hasher.update(&[0]);
        }
    }
    Ok(())
}

/// A dense copy the span reads beside `of`: a tag when it equals `of`, so
/// the build digests the bytes once, else its own digest.
fn fold_copy<T: Digestible + PartialEq>(
    hasher: &mut blake3::Hasher,
    label: &str,
    copy: Option<&T>,
    of: Option<&T>,
    subject: DigestSubject,
) -> anyhow::Result<()> {
    if copy.is_some() && copy == of {
        hasher.update(label.as_bytes());
        hasher.update(&[2]);
        return Ok(());
    }
    fold_section(hasher, label, copy, subject)
}

fn fold_mutable_descriptors(hasher: &mut blake3::Hasher, slots: &ScriptMutableDescriptorSlots) {
    for (label, flags) in [
        ("mutable indirect", &slots.indirect),
        ("mutable animated direct", &slots.animated_direct),
    ] {
        hasher.update(label.as_bytes());
        hasher.update(&(flags.len() as u64).to_le_bytes());
        let bytes: Vec<u8> = flags.iter().map(|&flag| u8::from(flag)).collect();
        hasher.update(&bytes);
    }
}

fn fold_settings(hasher: &mut blake3::Hasher, settings: &AnalysisSettings) {
    let AnalysisSettings {
        coarsening_enabled,
        protect_aabbs,
        cli_density_fidelity,
        map_density_fidelity,
        density_fidelity,
        force_level,
        force_scale,
        uncompressed_indirect,
        uncompressed_direct,
        max_payload_bytes,
    } = settings;
    let optional_f32 = |value: &Option<f32>| match value {
        Some(value) => [1u8]
            .into_iter()
            .chain(value.to_bits().to_le_bytes())
            .collect(),
        None => vec![0u8],
    };
    let optional_u8 = |value: &Option<u8>| match value {
        Some(value) => vec![1u8, *value],
        None => vec![0u8],
    };
    hasher.update(b"settings\0");
    hasher.update(&[u8::from(*coarsening_enabled)]);
    hasher.update(&(protect_aabbs.len() as u64).to_le_bytes());
    for aabb in protect_aabbs {
        for value in aabb {
            hasher.update(&value.to_bits().to_le_bytes());
        }
    }
    hasher.update(&optional_f32(cli_density_fidelity));
    hasher.update(&optional_f32(map_density_fidelity));
    hasher.update(&density_fidelity.to_bits().to_le_bytes());
    hasher.update(&optional_u8(force_level));
    hasher.update(&optional_u8(force_scale));
    hasher.update(&[
        u8::from(*uncompressed_indirect),
        u8::from(*uncompressed_direct),
    ]);
    hasher.update(&max_payload_bytes.to_le_bytes());
}
