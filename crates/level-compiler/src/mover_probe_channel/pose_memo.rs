// The bounce half's per-pose memo: one pose's raw bounce and closed-pose
// depth states, keyed on id 34's field by stable content (the mover memos'
// whole-world key), the pose's kind, the bounce count it bakes and the mover
// as that pose places it.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use postretro_level_format::indirect_display::{DEFAULT_INDIRECT_SCALE, TONEMAP_KNEE_START};

use super::bake::MoverBounceJob;
use super::domain::{BOUNCE_FLOOR_LEVELS, DISPLAY_ALBEDO};
use super::pose_payload;
use super::states::PoseState;
use crate::bc6h::BC6H_CODEC_VERSION;
use crate::cache::{CacheKey, StageCache};
use crate::sh_bake::ProbeGridLayout;
use crate::surface_materials::stats::BounceMaterials;
use crate::surface_radiance::PatchIdentity;

/// The memo's cache stage. Bump the version when the posed bake, the
/// affected-probe rule's code (the round trip's padding, the display
/// measure's sRGB encode or tonemap curve), a mid pose's classification or
/// the payload changes. The rule's constants (the bounce floor, the display
/// albedo, indirect scale and knee, the BC6H codec version) and the tracer
/// epoch (through the whole-world key) fold on their own.
const STAGE_ID: &str = "mover_probe_bounce";
/// 2: posed patch-direct segments meet the posed sides through the static
/// tracer's own segment test ([`super::posed_solid::PosedSolid`]).
/// 3: per-terminus storage. A terminus within the round-trip bar of id 34,
/// or a depth pose no gather ray meets, stores nothing.
/// 4: id 34's kept later bounces add one by one in bounce order; posed
/// gather rays take the pose's inside-brush rule (lifted origin, no band).
/// 5: a terminus that encloses the probe stores no state and reads id 34;
/// its depth still bakes dark.
/// 6: enclosure takes the gather's lift as an inset: a probe on a face or
/// less than the lift inside it keeps the per-ray rule.
/// 7: states at every pose along the path: per-pose marks, mid poses over
/// the near-field domain with the termini's later shares blended in.
/// 8: a mid pose that encloses the probe stores no bounce state and blends
/// across; its depth still bakes dark.
/// 9: a mid pose traces its own posed later bounces over its near-field
/// domain, rays leaving it reading id 34's, in place of the termini's
/// blended later shares.
/// 10: one entry per pose holding its raw states, before its mover's poses
/// reduce; the depth floor and the tile range apply after every read.
/// 11: a mid pose folds its domain's static patches only where it traces a
/// posed later bounce over them.
/// 12: a mid pose that encloses the probe classifies its own gathered
/// state, zero bounce, like any other probe.
/// 13: posed patch seeds key on each posed face's stable id.
/// 14: posed sides fan from their canonical first corner, and a posed
/// closest-hit tie breaks by stable triangle id.
/// 15: keyed on the whole world by stable content, never id 34's volume
/// key: faces by stable id, valid probes and a mid pose's domain probes by
/// world-lattice coordinate, its domain patches by (face id, cell); the
/// payload names probes by lattice coordinate; the posed solid folds
/// order-free ([`super::posed_solid::PosedSolid::fold_key`]) and each posed
/// side's texture by name and resolved albedo, never by index.
/// 16: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
const STAGE_VERSION: u32 = 16;

/// What a pose bakes: a terminus gathers every valid probe, a mid pose its
/// mover's near-field domain. Folded into the key, so the two never share
/// an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PoseKind {
    Terminus,
    Mid,
}

impl PoseKind {
    pub(crate) fn of(pose: usize, pose_count: usize) -> Self {
        if pose == 0 || pose + 1 == pose_count {
            Self::Terminus
        } else {
            Self::Mid
        }
    }
}

/// The per-pose memo over one stage cache, under one whole-world key
/// (`surface_radiance::world_key::mover_world_key`): a pose reads id 34's whole
/// multi-bounce field, so any edit to geometry, a material or a light re-keys
/// every pose of every mover, and an edit that moves none (a plane-point,
/// side or brush reorder, a re-clone) keeps them all.
pub(crate) struct PoseMemo<'c> {
    cache: &'c StageCache,
    layout: &'c ProbeGridLayout,
    /// The build's texture names, which a posed side's texture folds by.
    texture_names: &'c [String],
    prefix: blake3::Hasher,
}

impl<'c> PoseMemo<'c> {
    /// `world` is the whole-world key: the patches, static bounce one,
    /// lights, bounce materials, fill, valid probes, so the gathered id 34
    /// a pose's bars compare against and the mover-absent later bounces a
    /// pose keeps or reads past its domain, the tracer epoch and the tile
    /// range, all by stable identity. `layout` is this build's probe grid,
    /// which the payload's lattice coordinates resolve against, and
    /// `texture_names` its texture names. `uncompressed`
    /// sets the round-trip bar (exact when id 34 stores f16). The prefix also
    /// folds the round-trip bar's codec and the perceptual floor with the
    /// display it measures through, which decide what a pose's raw states
    /// hold. The depth significance floor is not folded: it applies after
    /// every pose resolves.
    pub(crate) fn new(
        cache: &'c StageCache,
        world: &[u8; 32],
        uncompressed: bool,
        layout: &'c ProbeGridLayout,
        texture_names: &'c [String],
    ) -> Self {
        let mut prefix = blake3::Hasher::new();
        prefix.update(b"mover probe pose\0");
        prefix.update(world);
        prefix.update(&[u8::from(uncompressed)]);
        prefix.update(&BC6H_CODEC_VERSION.to_le_bytes());
        for constant in [
            BOUNCE_FLOOR_LEVELS,
            DISPLAY_ALBEDO,
            DEFAULT_INDIRECT_SCALE,
            TONEMAP_KNEE_START,
        ] {
            prefix.update(&constant.to_bits().to_le_bytes());
        }
        Self {
            cache,
            layout,
            texture_names,
            prefix,
        }
    }

    /// The prefix, then pose `pose` of `job` as it bakes at `bounces`
    /// posed bounces (the effective count: `light_bounces` clamped to id
    /// 34's, and whatever cap a build fidelity puts on it): its kind, the
    /// bounce count, its solid (bounds, brush planes and side triangles,
    /// order-free), each side's texture name and resolved albedo, by
    /// stable side id; and, at a mid pose only, what it reads of
    /// the near-field domain: the probes it gathers (`job.domain_probes`, by
    /// world-lattice coordinate) and, where it re-bakes a later bounce posed
    /// (`bounces` past 1, which a fill of 0 never allows), the static
    /// patches those bounces trace (`domain_patches`, each by its face's
    /// stable id and cell, sorted). The domain is read as nothing else, so a
    /// domain edit that moves neither list keeps the pose. A terminus
    /// gathers every valid probe and traces every static patch, so it never
    /// folds the domain, and a middle-waypoint move keeps it. Neither kind
    /// folds its knot, its index, the mover's pose count, the author ramp or
    /// the mover id: none changes what the pose bakes, so a `light_poses`
    /// edit keeps the termini and every mid pose it leaves in place.
    pub(crate) fn key(
        &self,
        job: &MoverBounceJob,
        pose: usize,
        bounces: u32,
        materials: Option<&BounceMaterials>,
        domain_patches: &[PatchIdentity],
    ) -> CacheKey {
        let kind = PoseKind::of(pose, job.scenes.len());
        let scene = &job.scenes[pose];
        let mut hasher = self.prefix.clone();
        hasher.update(&[match kind {
            PoseKind::Terminus => 0,
            PoseKind::Mid => 1,
        }]);
        hasher.update(&bounces.to_le_bytes());
        if kind == PoseKind::Mid {
            hasher.update(&(job.domain_probes.len() as u64).to_le_bytes());
            for &probe in &job.domain_probes {
                for c in self.layout.lattice_coord(probe as usize).0 {
                    hasher.update(&c.to_le_bytes());
                }
            }
            let patches = if bounces > 1 { domain_patches } else { &[] };
            hasher.update(&(patches.len() as u64).to_le_bytes());
            for (face, cell) in patches {
                hasher.update(&face.geometry.to_le_bytes());
                hasher.update(&face.variant.to_le_bytes());
                for c in cell {
                    hasher.update(&c.to_le_bytes());
                }
            }
        }
        scene.fold_key(&mut hasher, self.texture_names, materials);
        CacheKey::new(STAGE_ID, STAGE_VERSION, hasher.finalize().as_bytes())
    }

    /// The pose's states stored under `key`, or `None` on a miss. A payload
    /// of the other kind, or one that names a probe that is not a valid
    /// probe of this build's grid, lists probes out of order, marks a probe
    /// badly, lists a mid pose's probes other than its domain's (`domain`,
    /// ascending) or has a torn tile, is corrupt: a miss that re-bakes. Runs
    /// outside any governor permit.
    pub(crate) fn get(&self, key: &CacheKey, kind: PoseKind, domain: &[u32]) -> Option<PoseState> {
        let bytes = self.cache.get(key)?;
        #[cfg(test)]
        let _payload = crate::live_bytes::hold_vec("mover pose memo", &bytes);
        let decoded = pose_payload::decode(&bytes, kind, self.layout, domain);
        if decoded.is_none() {
            log::warn!("[cache] corrupt {STAGE_ID} entry, re-baking");
        }
        decoded
    }

    /// Store one pose's states, empty included, so an unchanged pose hits
    /// next build. Runs outside any governor permit.
    pub(crate) fn put(&self, key: &CacheKey, state: &PoseState) {
        let bytes = pose_payload::encode(state, self.layout);
        #[cfg(test)]
        let _payload = crate::live_bytes::hold_vec("mover pose memo", &bytes);
        self.cache.put(key, &bytes);
    }

    /// One line per build: `hit` when every pose of every mover hit, else
    /// `miss` with the poses and movers that re-bake.
    pub(crate) fn log_outcome(poses: usize, missed_poses: usize, movers: usize, missed: usize) {
        if poses == 0 {
            return;
        }
        if missed_poses == 0 {
            log::info!("[cache] {STAGE_ID} hit ({poses} pose(s) of {movers} mover(s))");
        } else {
            log::info!(
                "[cache] {STAGE_ID} miss ({missed_poses} of {poses} pose(s) re-bake, over \
                 {missed} of {movers} mover(s))"
            );
        }
    }
}

#[cfg(test)]
#[path = "pose_memo_tests.rs"]
mod tests;
