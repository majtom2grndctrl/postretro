// Skinned-pose sampling and the time-slicing palette cache.
// See: context/lib/rendering_pipeline.md §9

use std::collections::HashMap;

use postretro_model::BonePaletteEntry;
#[cfg(feature = "test-seams")]
use postretro_model::anim::ActionLayerMask;
use postretro_model::anim::{PosedModel, resolve_drawn_pose, sample_drawn_palette};
use postretro_model::fade_store::{FadeOwner, FadePoseStore};
use postretro_model::sample_params::MeshSampleParams;
use postretro_render_cpu::mesh_instances::MeshPaletteCacheKey;

/// One cached palette run: the last sampled bone-palette matrices for an entity,
/// reused on a time-sliced SKIP frame so the pass re-uploads a valid pose without
/// re-sampling. The `Vec` is reused in place on a resample (cleared + extended),
/// so a steady-state cache hit allocates nothing.
#[derive(Debug, Default)]
struct CachedPalette {
    /// The entity's last sampled palette run (one `BonePaletteEntry` per joint).
    run: Vec<BonePaletteEntry>,
    /// Set true when the entry is touched (resample or skip) this frame; entries
    /// left `false` after a frame are evicted, so the cache never exceeds the
    /// frame's planned-instance count.
    seen_this_frame: bool,
}

/// Renderer-side per-entity palette cache for animation time-slicing,
/// keyed by the collector's stable per-instance identity (GPU-free data logic,
/// unit-testable without a `wgpu::Device`). On a RESAMPLE frame the
/// pass samples the pose and refreshes the cached run; on a SKIPPED frame it
/// re-uploads the cached run with no sampling. A cache MISS forces a resample
/// that frame regardless of the collector's flag (the collector cannot see
/// renderer-side cache state), so a culled instance re-entering view never shows
/// a stale pose.
///
/// Eviction: entries not touched in a frame are dropped at [`end_frame`], so the
/// cache is bounded by the frame's planned-instance count (≤ `MAX_INSTANCES`
/// entries, ≤ `MAX_PALETTE_ENTRIES` total slots). Emptied wholesale at level load
/// by [`PaletteCache::clear`] (instance identities are not stable across levels).
///
/// [`end_frame`]: PaletteCache::end_frame
#[derive(Debug, Default)]
pub(super) struct PaletteCache {
    entries: HashMap<MeshPaletteCacheKey, CachedPalette>,
    /// Frames read the cache and leave it as it is.
    held: bool,
}

impl PaletteCache {
    /// Resolve whether this instance must sample this frame. Returns `true` when
    /// the collector asked to resample OR the cache misses (no entry for this
    /// key) — the miss upgrade is what keeps a re-entering instance from showing
    /// a stale pose. A `false` return means a valid cached run exists and the
    /// collector cleared the instance to skip.
    pub(super) fn must_sample(&self, key: MeshPaletteCacheKey, collector_resample: bool) -> bool {
        collector_resample || !self.entries.contains_key(&key)
    }

    /// While held, a frame samples and re-uploads as always but stores no run
    /// and evicts none.
    pub(super) fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Store a freshly sampled run for `key`, reusing the entry's `Vec` storage
    /// in place (cleared + extended — no realloc on a steady-state hit). Marks the
    /// entry seen this frame so eviction keeps it.
    pub(super) fn store(&mut self, key: MeshPaletteCacheKey, run: &[BonePaletteEntry]) {
        if self.held {
            return;
        }
        let entry = self.entries.entry(key).or_default();
        entry.run.clear();
        entry.run.extend_from_slice(run);
        entry.seen_this_frame = true;
    }

    /// The cached run for `key` on a SKIP frame, or `None` if absent. Also marks
    /// the entry seen so a skipped instance is not evicted. (A skip only reaches
    /// here when `must_sample` already returned `false`, i.e. the entry exists.)
    pub(super) fn touch_cached(&mut self, key: MeshPaletteCacheKey) -> Option<&[BonePaletteEntry]> {
        let entry = self.entries.get_mut(&key)?;
        entry.seen_this_frame = true;
        Some(entry.run.as_slice())
    }

    /// Evict entries not touched this frame and reset the per-entry seen flags for
    /// the next frame. Called once at the end of the per-frame sample/upload pass,
    /// so the cache holds exactly this frame's planned instances.
    pub(super) fn end_frame(&mut self) {
        self.entries.retain(|_, e| e.seen_this_frame || self.held);
        for e in self.entries.values_mut() {
            e.seen_this_frame = false;
        }
    }

    /// Empty the cache (level-load clear).
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Sample one instance's pose into `out`: the pose
/// [`resolve_drawn_pose`] gives `params`, under the model's modifiers. Always
/// writes a full run, so the caller's palette write covers the whole region.
///
/// When the primary clip does not resolve, an active modifier stack samples the
/// skeleton rest pose so a model whose primary clip is unresolved can still
/// consume pose inputs (in production, only meshes with an animation block
/// carry `pose_inputs`, so this covers that block's clip going unresolved, not
/// a model authored with no animation at all). Otherwise `out` is filled with
/// one identity (bind-pose) matrix per joint
/// rather than left untouched. The exact identity fallback prevents an inactive
/// unsampled run from inheriting another instance's densely repacked matrices.
pub(super) fn sample_instance(
    model: PosedModel<'_>,
    params: &MeshSampleParams,
    pose_inputs: Option<&postretro_entities::PoseInputs>,
    owner: FadeOwner,
    fades: &FadePoseStore,
    out: &mut Vec<BonePaletteEntry>,
) {
    let model = model.for_owner(owner);
    let pose = resolve_drawn_pose(params, owner, model.clips, fades);
    let unposed = pose.action.is_none()
        && !params.is_rest_pose()
        && model.clips.get(params.primary.clip_index).is_none()
        && (pose_inputs.is_none() || model.pose_stack.is_empty());
    if unposed {
        out.clear();
        out.resize(
            model.skeleton.joints.len(),
            BonePaletteEntry {
                matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
            },
        );
        return;
    }
    sample_drawn_palette(model, &pose, pose_inputs, out);
}

/// The palette the mesh pass uploads for `owner`'s instance of `model`. The app's
/// tests check what they mount on a body against it.
#[cfg(feature = "test-seams")]
pub fn sample_palette_for_test(
    model: &postretro_model::gltf_loader::LoadedModel,
    params: &MeshSampleParams,
    pose_inputs: Option<&postretro_entities::PoseInputs>,
    owner: FadeOwner,
    fades: &FadePoseStore,
) -> Vec<BonePaletteEntry> {
    let mut palette = Vec::new();
    let posed = PosedModel {
        skeleton: &model.skeleton,
        clips: &model.clips,
        pose_stack: &model.pose_stack,
        action_mask: &ActionLayerMask::from_upper_body(model.pose_masks.upper_body),
    };
    sample_instance(posed, params, pose_inputs, owner, fades, &mut palette);
    palette
}
