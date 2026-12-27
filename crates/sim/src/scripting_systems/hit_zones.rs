// Game-side skeletal hit zones: stores CPU model pose data and resolves
// weapon-agnostic entity ray hits against authored AABBs or trustworthy capsules.
// See: context/lib/entity_model.md §7 · context/lib/rendering_pipeline.md §9

use std::cell::{RefCell, RefMut};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use glam::{Mat4, Quat, Vec3};

use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::hit_volume::HitVolumeComponent;
use postretro_entities::components::mesh::{BodyFrame, MeshAnimation, MeshComponent};
use postretro_entities::registry::{ComponentKind, EntityId, EntityRegistry, Transform};
use postretro_model::ModelHandle;
use postretro_model::anim::{
    ActionLayerMask, BlendSource, LocalTrs, Loop, capture_blend, sample_blended_world,
    sample_clip_looped_world,
};
use postretro_model::gltf_loader::{self, JointZone, PoseMaskSet, SocketBinding};
use postretro_model::pose_modifier::{LegChain, PoseModifierStack};
/// An enemy's clip clock starts a looping state at the phase this seeds, so its
/// game-time moments line up with the clip the renderer and hit zones draw.
pub use postretro_model::sample_params::instance_phase;
use postretro_model::sample_params::{
    CaptureInstruction, ClipSample, FadeSource, MeshSampleParams,
};
use postretro_model::skeleton::{AnimationClip, RestLocal, Skeleton};
use postretro_render_data::cone_frustum::Aabb;

/// Engine default capsule radius (meters) for a zone-bearing joint whose
/// authored `hitZoneRadius` is absent or invalid at this consumer boundary. The
/// loader preserves only positive finite authored radii; direct `JointZone`
/// construction can still bypass that loader policy.
pub(crate) const DEFAULT_ZONE_RADIUS: f32 = 0.12;

/// Subsystem responsible for reporting model-load failures during level install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelLoadWarningOwner {
    /// The graphical renderer attempted the same load and reports any failure.
    Renderer,
    /// No renderer attempted the load, so the CPU model store reports failures.
    GameSide,
}

/// One model TYPE's retained CPU hit-zone data, keyed by [`ModelHandle`] in the
/// [`HitZoneStore`].
///
/// The skeleton and clips are `Arc`-wrapped so the per-shot raycast path can
/// clone a cheap handle to re-sample the live pose without ever deep-cloning
/// keyframes. `joint_zones` is parallel to `skeleton.joints` (entry `i` describes
/// joint `i`), exactly as the loader produced it.
///
/// The fields are read by the entity-raycast facility ([`nearest_entity_hit`])
/// in this module — the live shipping consumer.
#[derive(Clone)]
pub struct ModelHitZones {
    /// The model's joint hierarchy (parent-before-child). Shared, never mutated.
    pub skeleton: Arc<Skeleton>,
    /// The model's animation clips, in authored order. Shared, never mutated.
    pub clips: Arc<Vec<AnimationClip>>,
    /// Per-joint authored hit zones, parallel to `skeleton.joints`. `None` where
    /// a joint carries no zone. Empty for a model with no zones at all.
    pub joint_zones: Vec<Option<JointZone>>,
    /// Named attachment points authored by the model. Retained alongside the
    /// pose inputs so descriptor resolution can avoid reloading the glTF.
    pub(crate) sockets: HashMap<String, SocketBinding>,
    /// Model-local broad-phase AABB seeded from rest pose, then expanded from
    /// every clip's key poses and conservative hierarchy reach.
    /// `None` for an AABB-only model (no zone tags), OR for a zone-bearing model
    /// whose bound is untrustworthy — non-finite (a directly-constructed NaN/Inf
    /// pose that bypassed loader validation) or degenerate (every zone indexes
    /// past the skeleton, so no capsule folds in). Either way a `None` here routes
    /// the entity to the authored hitbox in the consumer.
    pub derived_bound: Option<Aabb>,
    /// The model's ordered foot-IK leg set, moved in from
    /// [`gltf_loader::LoadedModel::legs`]. Empty for a model with no leg tags.
    /// Retained CPU-side so the fixed-tick ground-probe step can read each leg's
    /// chain and foot joint; leg `i` drives foot probe `i`. Consumed by
    /// [`crate::sim`]'s ground-probe step via [`sample_world_pose_for_probe`].
    pub(crate) legs: Vec<LegChain>,
    /// Loader-built presentation modifiers for this immutable model. The
    /// renderer palette and attachment collector's socket-pose sampler consume
    /// the same stack; hit-zone authority intentionally samples unmodified poses.
    pub pose_stack: Arc<PoseModifierStack>,
    /// The joints a body action covers, for the attachment collector's
    /// socket-pose sampler. Hit-zone authority never reads it: it samples the
    /// base pose alone.
    pub action_mask: ActionLayerMask,
    /// Whether the model has a skin for a clip to move. One without draws rigid.
    pub skinned: bool,
}

impl ModelHitZones {
    /// Whether the model authors a socket named `socket`. The weapon-mount
    /// writer checks the holder's rig before it mounts a prop there.
    pub fn has_socket(&self, socket: &str) -> bool {
        self.sockets.contains_key(socket)
    }

    /// Where `socket` sits in model space on the pose that `joints` holds, one
    /// model-space matrix per joint. `None` without the socket or its joint.
    pub fn posed_socket(&self, socket: &str, joints: &[Mat4]) -> Option<Mat4> {
        match self.sockets.get(socket)? {
            SocketBinding::SkinnedJoint(joint) => joints.get(*joint).copied(),
            SocketBinding::RigidRest(rest) => Some(*rest),
        }
    }

    /// Build retained CPU pose data for cross-crate harnesses. Production
    /// instances originate from the glTF loader. One with no joints stands for a
    /// model with no skin.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        skeleton: Arc<Skeleton>,
        clips: Arc<Vec<AnimationClip>>,
        joint_zones: Vec<Option<JointZone>>,
        sockets: HashMap<String, SocketBinding>,
        derived_bound: Option<Aabb>,
        legs: Vec<LegChain>,
        pose_stack: Arc<PoseModifierStack>,
    ) -> Self {
        let skinned = !skeleton.joints.is_empty();
        Self {
            skeleton,
            clips,
            joint_zones,
            sockets,
            derived_bound,
            legs,
            pose_stack,
            action_mask: ActionLayerMask::default(),
            skinned,
        }
    }

    /// [`for_test`](Self::for_test) on a model that tags its upper body.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_action_mask(mut self, action_mask: ActionLayerMask) -> Self {
        self.action_mask = action_mask;
        self
    }

    /// The clip a mesh animation state plays, for its load-derived stride and
    /// length: the resolved `clip_index` when it has one, else the declared
    /// clip name. A runtime spawn holds no index until its install-time queue
    /// drains, and a remote client resolves from the descriptor, which has
    /// none. Host and client both read clips through here so they cannot pick
    /// different ones.
    pub fn state_clip(&self, clip_index: Option<usize>, clip_name: &str) -> Option<&AnimationClip> {
        clip_index
            .and_then(|clip_index| self.clips.get(clip_index))
            .or_else(|| self.clips.iter().find(|clip| clip.name == clip_name))
    }

    /// True when this model carries at least one authored joint zone. A derived
    /// bound may still be absent when the zone set is untrustworthy, in which
    /// case consumers degrade to the coarse authored fallback.
    fn has_zones(joint_zones: &[Option<JointZone>]) -> bool {
        joint_zones.iter().any(Option::is_some)
    }

    /// Build a model's retained hit-zone data from its parse, consuming it.
    /// Pure, and the costly half of an install: the derived bound is computed
    /// here, from the skeleton's rest pose and every clip.
    pub fn from_loaded(model: gltf_loader::LoadedModel) -> Self {
        let gltf_loader::LoadedModel {
            skeleton,
            clips,
            joint_zones,
            sockets,
            pose_masks,
            pose_stack,
            legs,
            skinned,
            ..
        } = model;
        Self {
            skinned,
            ..Self::from_parts(
                skeleton,
                clips,
                joint_zones,
                sockets,
                legs,
                pose_stack,
                &pose_masks,
            )
        }
    }

    /// [`from_loaded`](Self::from_loaded) on a parse another consumer still
    /// needs: the parts it keeps are cloned.
    pub fn build(model: &gltf_loader::LoadedModel) -> Self {
        Self {
            skinned: model.skinned,
            ..Self::from_parts(
                model.skeleton.clone(),
                model.clips.clone(),
                model.joint_zones.clone(),
                model.sockets.clone(),
                model.legs.clone(),
                model.pose_stack.clone(),
                &model.pose_masks,
            )
        }
    }

    fn from_parts(
        skeleton: Skeleton,
        clips: Vec<AnimationClip>,
        joint_zones: Vec<Option<JointZone>>,
        sockets: HashMap<String, SocketBinding>,
        legs: Vec<LegChain>,
        pose_stack: PoseModifierStack,
        pose_masks: &PoseMaskSet,
    ) -> Self {
        // Only zone-bearing models get a derived bound; an AABB-only model needs
        // none here (it falls back to the authored hitbox in the consumer). A
        // non-finite bound also resolves to `None` (see `derive_bound`), degrading
        // that model to the authored AABB.
        let derived_bound = if Self::has_zones(&joint_zones) {
            derive_bound(&skeleton, &clips, &joint_zones)
        } else {
            None
        };
        Self {
            skeleton: Arc::new(skeleton),
            clips: Arc::new(clips),
            joint_zones,
            sockets,
            derived_bound,
            legs,
            pose_stack: Arc::new(pose_stack),
            action_mask: ActionLayerMask::from_upper_body(pose_masks.upper_body),
            // The model's own answer; both callers fill it in.
            skinned: false,
        }
    }
}

// Compile-time guard: a level load builds hit zones on its load pool and
// hands them to the main thread.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<ModelHitZones>();
};

/// All models' hit-zone data, keyed by handle. One entry per model TYPE (not per
/// instance). Owned by the `App` beside `collision_world`; populated at the
/// level-load model sweep and cleared on level change. Consumed by the
/// entity-raycast facility ([`nearest_entity_hit`]), which the weapon hitscan
/// delegates to.
#[derive(Default)]
pub struct HitZoneStore {
    models: HashMap<String, ModelHitZones>,
    /// Names this content among every store's: 0 for a store never filled or
    /// cleared since, else drawn fresh on each change to `models`.
    revision: u64,
    /// Per-level diagnostics emitted by load-time attachment resolution. Remote
    /// presentation can invoke the shared resolver repeatedly, so unresolved
    /// attachment errors need explicit deduplication rather than log spam.
    attachment_resolution_warnings: RefCell<HashSet<String>>,
    /// Failed CPU model loads already reported for this level. The renderer owns
    /// graphical-path diagnostics; this set deduplicates renderer-free installs.
    model_load_warnings: HashSet<String>,
    /// What strike timing already reported of this level's viewmodel clips.
    strike_timing_warnings: RefCell<HashSet<String>>,
    /// Handles whose loaded model carries a presentation pose
    /// stack. The collector uses this cache-side metadata to opt those models
    /// out of animation time-slicing without carrying the stack per instance.
    /// Shares `models`' sweep lifecycle: populated during the same level-load
    /// model sweep, reset together on `clear` — a model introduced only after
    /// that sweep never enters this set (same limitation as `models`).
    pose_modified_models: HashSet<ModelHandle>,
    /// Reused by the fixed-tick foot-probe pass. Keeping the candidate buffer
    /// with the model store avoids allocating one for every simulation tick or
    /// connected-client presentation frame.
    foot_probe_candidates: RefCell<Vec<EntityId>>,
    /// Reused joint and snapshot storage for foot-probe pose sampling, which
    /// runs per frame for every rider on a mover.
    foot_probe_pose: RefCell<FootProbePose>,
}

fn fresh_revision() -> u64 {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

/// Reused storage for [`sample_world_pose_for_probe_into`].
#[derive(Debug, Default)]
pub(crate) struct FootProbePose {
    pub(crate) joints: Vec<Mat4>,
    snapshot: Vec<LocalTrs>,
}

impl HitZoneStore {
    pub fn new() -> Self {
        Self {
            models: HashMap::new(),
            revision: 0,
            attachment_resolution_warnings: RefCell::new(HashSet::new()),
            model_load_warnings: HashSet::new(),
            strike_timing_warnings: RefCell::new(HashSet::new()),
            pose_modified_models: HashSet::new(),
            foot_probe_candidates: RefCell::new(Vec::new()),
            foot_probe_pose: RefCell::new(FootProbePose::default()),
        }
    }

    /// Drop every entry — called by the level-load clear alongside
    /// `MeshClipTables::clear` so a new level starts from an empty store.
    pub fn clear(&mut self) {
        self.models.clear();
        self.revision = 0;
        self.attachment_resolution_warnings.get_mut().clear();
        self.model_load_warnings.clear();
        self.strike_timing_warnings.get_mut().clear();
        self.pose_modified_models.clear();
        self.foot_probe_candidates.get_mut().clear();
    }

    /// Load a model game-side from its glTF and install its hit-zone entry.
    ///
    /// Parses the file itself, against the resolved open path
    /// (`content_root.join(model_rel)`, the same recipe the renderer's
    /// `resolve_model_open_path_and_handle` uses for its cache key vs. open path),
    /// then installs it through [`insert_loaded`](Self::insert_loaded). The
    /// level-load model sweep parses each glTF once and hands that result to
    /// both the renderer and [`insert_loaded`](Self::insert_loaded); this
    /// parse-it-yourself form remains for callers with no shared parse.
    pub fn insert_from_load(
        &mut self,
        model_rel: &str,
        content_root: &Path,
        warning_owner: ModelLoadWarningOwner,
    ) {
        let open_path = content_root.join(model_rel);
        let loaded = gltf_loader::load_model(&open_path);
        self.insert_loaded(model_rel, &open_path, loaded, warning_owner);
    }

    /// Install a model's hit-zone entry from an already-parsed glTF.
    ///
    /// Independent ownership: the renderer keeps its own copy of the skeleton and
    /// clips in the GPU layer, so this store takes ownership of the parse result
    /// the sweep passes it. `open_path` names the file only for the failure
    /// warning.
    ///
    /// A failed/invalid load is non-fatal and leaves the handle with no hit-zone
    /// entry or `pose_modified_models` membership. `warning_owner` prevents the
    /// CPU store from duplicating graphical renderer diagnostics while keeping
    /// renderer-free installs observable.
    /// Idempotent re-install replaces the entry and refreshes the model's
    /// `pose_modified_models` membership to match the loaded pose stack (the
    /// collector's time-slicing opt-out rides on that store). The derived bound is
    /// computed once, here, from the loaded skeleton rest pose and clips.
    pub fn insert_loaded(
        &mut self,
        model_rel: &str,
        open_path: &Path,
        loaded: Result<gltf_loader::LoadedModel, gltf_loader::ModelLoadError>,
        warning_owner: ModelLoadWarningOwner,
    ) {
        self.insert_built(
            model_rel,
            open_path,
            loaded.map(ModelHitZones::from_loaded),
            warning_owner,
        );
    }

    /// Install a hit-zone entry [`ModelHitZones::from_loaded`] or
    /// [`ModelHitZones::build`] already built, possibly on another thread: the
    /// cheap, main-thread half of [`insert_loaded`](Self::insert_loaded), with
    /// the same failure warning, replacement and pose-modifier membership.
    pub fn insert_built(
        &mut self,
        model_rel: &str,
        open_path: &Path,
        built: Result<ModelHitZones, gltf_loader::ModelLoadError>,
        warning_owner: ModelLoadWarningOwner,
    ) {
        let handle = ModelHandle::from(model_rel.to_string());
        self.models.remove(handle.as_str());
        self.revision = fresh_revision();
        self.pose_modified_models.remove(&handle);

        let zones = match built {
            Ok(zones) => zones,
            Err(err) => {
                if warning_owner == ModelLoadWarningOwner::GameSide
                    && self.model_load_warnings.insert(model_rel.to_owned())
                {
                    log::warn!(
                        "[Model] model load failed for {}: {err} —                          any mesh or attachment using it remains unresolved",
                        open_path.display(),
                    );
                }
                return;
            }
        };

        if zones.pose_stack.is_empty() {
            self.pose_modified_models.remove(&handle);
        } else {
            self.pose_modified_models.insert(handle.clone());
        }
        self.models.insert(handle.as_str().to_owned(), zones);
    }

    /// Reads under one revision, of whichever store, derive the same volumes.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// The retained hit-zone data for a model handle, or `None` if the model was
    /// never loaded (or its load failed). The entity-raycast facility
    /// [`nearest_entity_hit`] looks the per-instance model up here.
    pub fn get(&self, handle: &ModelHandle) -> Option<&ModelHitZones> {
        self.get_by_name(handle.as_str())
    }

    /// Borrowed-name lookup for hot paths that already hold a mesh model
    /// string. This avoids constructing and allocating a temporary handle per
    /// animated entity.
    pub fn get_by_name(&self, model: &str) -> Option<&ModelHitZones> {
        self.models.get(model)
    }

    /// Resolve one authored socket (or a matching joint-zone tag) to its
    /// current world-space position using the same CPU-only pose sampler as
    /// hit-zone probes. This is deliberately on-demand: overlays sample only
    /// their bounded tracked set and never introduce a per-frame pose pass.
    pub fn posed_socket_world(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        socket: &str,
        anim_time: f64,
    ) -> Option<Vec3> {
        let transform = registry.get_component::<Transform>(entity).ok()?;
        let mesh = registry.get_component::<MeshComponent>(entity).ok()?;
        let model = self.get_by_name(&mesh.model)?;
        let binding = model.sockets.get(socket).cloned().or_else(|| {
            model
                .joint_zones
                .iter()
                .enumerate()
                .find_map(|(index, zone)| {
                    zone.as_ref()
                        .filter(|zone| zone.tag == socket)
                        .map(|_| SocketBinding::SkinnedJoint(index))
                })
        })?;
        let model_to_world = model_matrix(transform, mesh.origin_offset, mesh.body_frame)?;
        match binding {
            SocketBinding::SkinnedJoint(index) => {
                let pose = sample_world_pose_for_probe(
                    model,
                    mesh.animation.as_ref(),
                    anim_time,
                    entity.to_raw(),
                )?;
                let joint = pose.get(index)?;
                Some((model_to_world * *joint).transform_point3(Vec3::ZERO))
            }
            SocketBinding::RigidRest(rest) => {
                Some((model_to_world * rest).transform_point3(Vec3::ZERO))
            }
        }
    }

    #[cfg(not(feature = "test-support"))]
    pub(crate) fn mark_attachment_resolution_warning(&self, key: String) -> bool {
        self.attachment_resolution_warnings.borrow_mut().insert(key)
    }

    /// Record a load-time attachment diagnostic if it has not already been
    /// emitted for this level. Returns `true` exactly for the first occurrence
    /// of `key`; callers own the corresponding log message.
    ///
    /// Exposed only to cross-crate test harnesses.
    #[cfg(feature = "test-support")]
    pub fn mark_attachment_resolution_warning(&self, key: String) -> bool {
        self.attachment_resolution_warnings.borrow_mut().insert(key)
    }

    /// Whether `message` is new to this level, noting it.
    pub(crate) fn mark_strike_timing_warning(&self, message: &str) -> bool {
        let mut warned = self.strike_timing_warnings.borrow_mut();
        !warned.contains(message) && warned.insert(message.to_owned())
    }

    /// True when `handle` has precise capsule zones available. Renderer
    /// time-slicing uses this to keep drawn palettes frame-fresh for models whose
    /// hitscan path can produce exact capsule hits.
    pub fn has_precise_zones(&self, handle: &ModelHandle) -> bool {
        self.models
            .get(handle.as_str())
            .is_some_and(|entry| entry.derived_bound.is_some())
    }

    /// True when the model carries any presentation pose modifier. Such models
    /// must sample every visible frame because their same-tick target inputs can
    /// change independently of animation time.
    pub fn has_pose_modifiers(&self, handle: &ModelHandle) -> bool {
        self.pose_modified_models.contains(handle)
            || self
                .models
                .get(handle.as_str())
                .is_some_and(|entry| !entry.pose_stack.is_empty())
    }

    /// Install a pre-built model entry under `handle` for tests in OTHER modules
    /// (the weapon delegation tests) that cannot reach the private `models` map.
    /// Production installs go through [`insert_loaded`](Self::insert_loaded).
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_for_test(&mut self, handle: ModelHandle, model: ModelHitZones) {
        self.models.insert(handle.as_str().to_owned(), model);
        self.revision = fresh_revision();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_pose_modified_for_test(&mut self, handle: ModelHandle) {
        self.pose_modified_models.insert(handle);
    }

    pub(crate) fn foot_probe_candidates(&self) -> RefMut<'_, Vec<EntityId>> {
        self.foot_probe_candidates.borrow_mut()
    }

    pub(crate) fn foot_probe_pose(&self) -> RefMut<'_, FootProbePose> {
        self.foot_probe_pose.borrow_mut()
    }
}

/// Cross-check an archetype's DECLARED zone-multiplier tags against the zone tags
/// a model actually carries, RETURNING the declared tags that name no zone on the
/// model (sorted, deduplicated). A health descriptor's `zone_multipliers` keys
/// are the declared set; `joint_zones` is the model's authored zone table.
///
/// Pure data logic (no logging) so the unknown set is unit-testable, mirroring
/// [`super::mesh_anim::resolve_state_clips`] returning its `MissingClip` set. The
/// caller (level-load validation in `main.rs`) warns once per archetype per
/// returned tag.
pub fn unknown_zone_multiplier_tags<'a>(
    declared: impl IntoIterator<Item = &'a str>,
    joint_zones: &[Option<JointZone>],
) -> Vec<String> {
    let known: std::collections::HashSet<&str> = joint_zones
        .iter()
        .filter_map(|z| z.as_ref().map(|j| j.tag.as_str()))
        .collect();
    let mut unknown: Vec<String> = declared
        .into_iter()
        .filter(|tag| !known.contains(tag))
        .map(str::to_string)
        .collect();
    unknown.sort();
    unknown.dedup();
    unknown
}

/// Capsule radius for a zone-bearing joint. Validate here too because
/// `JointZone` is public and tests/tools can construct one without the loader.
fn zone_radius(zone: &JointZone) -> f32 {
    zone.radius
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(DEFAULT_ZONE_RADIUS)
}

/// Derive a zone-bearing model's model-local broad-phase AABB from rest + clips,
/// or `None` when no trustworthy bound exists.
///
/// Starts with rest-pose zone capsules, then samples every clip at its actual
/// channel key times plus endpoints. A short authored excursion between widely
/// spaced keys is therefore included. The bound then gets ONE
/// conservative hierarchy reach envelope, unioned over all clips: translations
/// and scales are bounded from key values, while rotations can swing descendants
/// between key poses. The union-max envelope dominates not just each clip but
/// every pairwise CROSSFADE BLEND of them (see [`joint_reach_bounds`]). Static
/// zoned models with no clips still get a usable rest-pose bound.
///
/// The authored hitbox is deliberately not consulted. A limb must never silently
/// sit or swing outside the broad phase.
///
/// Returns `None` when a posed capsule center is non-finite (a directly-
/// constructed NaN/Inf rest translation or keyframe value that bypassed loader
/// validation): the precise broad phase is then untrustworthy, so the consumer
/// degrades to the authored AABB rather than a poisoned box that would reject
/// every ray. A degenerate zone set that folds in no capsule (every zone indexes
/// past the skeleton, or an empty skeleton) likewise returns `None`.
fn derive_bound(
    skeleton: &Skeleton,
    clips: &[AnimationClip],
    joint_zones: &[Option<JointZone>],
) -> Option<Aabb> {
    let mut bound = Aabb::empty();
    // Reused across clips/samples — `sample_clip_looped_world` clears and refills.
    let mut world = Vec::new();

    pose_rest(skeleton, &mut world);
    if !expand_bound_for_zone_capsules(&mut bound, skeleton, &world, joint_zones) {
        return None;
    }

    for clip in clips {
        for t in clip_bound_times(clip) {
            sample_clip_looped_world(clip, skeleton, t, Loop::Clamp, &mut world);
            if !expand_bound_for_zone_capsules(&mut bound, skeleton, &world, joint_zones) {
                return None;
            }
        }
    }

    // One reach envelope over ALL clips (and thus all their blends), applied once
    // as the conservative backstop to the key-time sampling above.
    expand_bound_for_reach(&mut bound, skeleton, clips, joint_zones);

    // An empty box here means NO zone capsule was ever folded in: `has_zones`
    // gated us in, so every `Some` zone indexes past the skeleton (or the
    // skeleton is empty) — a degenerate zone set. Degrade to `None` (coarse
    // fallback), matching the non-finite case, rather than a zero box that would
    // authoritatively reject nearly every ray.
    if bound.min.x > bound.max.x {
        return None;
    }
    // Defensive: the capsule guards above already bail on a non-finite pose and
    // the reach envelope is finite by construction — but never hand back a
    // non-finite box that the slab test would silently reject every ray against.
    if !bound.min.is_finite() || !bound.max.is_finite() {
        return None;
    }
    Some(bound)
}

/// Expand `bound` by each tagged joint's posed capsule (its origin plus its first
/// child's origin), inflated by the zone radius. Returns `false` if any posed
/// capsule center is non-finite (NaN/Inf): such a center is NOT folded in (glam's
/// comparison-based min/max would poison the whole box, and a later finite
/// `expand` would silently un-poison it to a wrong, too-small box), and the
/// `false` propagates up so the caller returns `None` (degrade to authored AABB).
fn expand_bound_for_zone_capsules(
    bound: &mut Aabb,
    skeleton: &Skeleton,
    world_joints: &[Mat4],
    joint_zones: &[Option<JointZone>],
) -> bool {
    let mut finite = true;
    for (joint_index, zone) in joint_zones.iter().enumerate() {
        let Some(zone) = zone else {
            continue;
        };
        let Some(joint_world) = world_joints.get(joint_index) else {
            continue;
        };
        let radius = zone_radius(zone);
        finite &= expand_bound_for_finite_sphere(bound, joint_world.w_axis.truncate(), radius);
        if let Some(child_index) = first_child_index(skeleton, joint_index)
            && let Some(child_world) = world_joints.get(child_index)
        {
            finite &= expand_bound_for_finite_sphere(bound, child_world.w_axis.truncate(), radius);
        }
    }
    finite
}

/// Expand `bound` by a sphere at `center` of `radius`, but only when `center` is
/// finite. Returns whether the center was finite; a non-finite center is skipped
/// (not folded in) so it cannot poison the box.
fn expand_bound_for_finite_sphere(bound: &mut Aabb, center: Vec3, radius: f32) -> bool {
    if !center.is_finite() {
        return false;
    }
    let radius = Vec3::splat(radius);
    bound.expand(center + radius);
    bound.expand(center - radius);
    true
}

fn clip_bound_times(clip: &AnimationClip) -> Vec<f32> {
    let mut times = Vec::new();
    times.push(0.0);
    if clip.duration.is_finite() && clip.duration > 0.0 {
        times.push(clip.duration);
    }
    for tracks in &clip.joints {
        times.extend(
            tracks
                .translation
                .times()
                .iter()
                .chain(tracks.rotation.times())
                .chain(tracks.scale.times())
                .copied()
                .filter(|t| t.is_finite() && *t >= 0.0),
        );
    }
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| *a == *b);
    times
}

/// Expand `bound` by the conservative hierarchy reach envelope: for each tagged
/// joint (and its capsule's child endpoint), an origin-centered sphere of that
/// joint's worst-case reach plus the zone radius. See [`joint_reach_bounds`] for
/// the envelope's construction and why the sphere is origin-centered.
fn expand_bound_for_reach(
    bound: &mut Aabb,
    skeleton: &Skeleton,
    clips: &[AnimationClip],
    joint_zones: &[Option<JointZone>],
) {
    let reach = joint_reach_bounds(skeleton, clips);
    for (joint_index, zone) in joint_zones.iter().enumerate() {
        let Some(zone) = zone else {
            continue;
        };
        let radius = zone_radius(zone);
        if let Some(reach) = reach.get(joint_index) {
            expand_bound_for_origin_sphere(bound, *reach + radius);
        }
        if let Some(child_index) = first_child_index(skeleton, joint_index)
            && let Some(reach) = reach.get(child_index)
        {
            expand_bound_for_origin_sphere(bound, *reach + radius);
        }
    }
}

/// Expand `bound` by an origin-centered sphere of `radius`. Takes only a radius
/// because the reach envelope is a distance from the SKELETON-LOCAL ORIGIN, not a
/// joint-centered box — an origin-centered sphere covers the joint in any
/// direction the (untracked) rotations could swing it. See [`joint_reach_bounds`].
fn expand_bound_for_origin_sphere(bound: &mut Aabb, radius: f32) {
    let extent = Vec3::splat(radius.max(0.0));
    bound.expand(extent);
    bound.expand(-extent);
}

/// Per-joint worst-case reach: the farthest a joint's posed origin can sit from
/// the SKELETON-LOCAL ORIGIN, via triangle-inequality accumulation of ancestor
/// offsets and scale, UNIONED over all clips.
///
/// For each joint, `t_max` is the longest local translation it takes across its
/// rest pose and every clip's keyframes; `s_max` is its largest absolute scale
/// component likewise. A single parent-before-child pass accumulates
/// `scale_chain[i] = scale_chain[parent] * s_max[i]` and
/// `reach[i] = reach[parent] + scale_chain[parent] * t_max[i]`. Rotations do not
/// enter: an operator-norm-1 rotation cannot lengthen `|t|`, and the reach feeds
/// an origin-centered sphere (see [`expand_bound_for_origin_sphere`]) that covers
/// any orientation — so ignoring rotation is conservative, not lossy.
///
/// Unioning `t_max`/`s_max` over ALL clips is what makes the envelope cover
/// CROSSFADE BLENDS, not just each clip alone. A blend factor `lerp(a, b, w)`
/// never exceeds `max(a, b) ≤` the per-joint union max, yet a blend's composed
/// scale chain (concave in `w`, with an interior maximum) CAN exceed either
/// clip's own chain — so a per-clip envelope would under-cover the worst blend
/// pose. The union-max envelope dominates every clip and every pairwise blend.
fn joint_reach_bounds(skeleton: &Skeleton, clips: &[AnimationClip]) -> Vec<f32> {
    let mut reach = Vec::with_capacity(skeleton.joints.len());
    let mut scale_chain = Vec::with_capacity(skeleton.joints.len());

    for (i, joint) in skeleton.joints.iter().enumerate() {
        let local_offset = max_translation_len(joint.rest_local.translation, clips, i);
        let local_scale = max_scale_component(joint.rest_local.scale, clips, i);

        let (joint_reach, joint_scale) = match joint.parent {
            Some(parent) => {
                let parent_reach = reach.get(parent).copied().unwrap_or(0.0);
                let parent_scale = scale_chain.get(parent).copied().unwrap_or(1.0);
                (
                    parent_reach + parent_scale * local_offset,
                    parent_scale * local_scale,
                )
            }
            None => (local_offset, local_scale),
        };
        reach.push(joint_reach);
        scale_chain.push(joint_scale);
    }

    reach
}

/// The longest local translation joint `joint_index` takes: its rest translation
/// or any finite translation keyframe value across EVERY clip. Non-finite values
/// are ignored (`finite_vec3`); a joint with no data contributes 0.
fn max_translation_len(rest: Vec3, clips: &[AnimationClip], joint_index: usize) -> f32 {
    let mut max_len = finite_vec3(rest).map_or(0.0, Vec3::length);
    for clip in clips {
        let Some(tracks) = clip.joints.get(joint_index) else {
            continue;
        };
        for value in tracks
            .translation
            .values()
            .iter()
            .copied()
            .filter_map(finite_vec3)
        {
            max_len = max_len.max(value.length());
        }
    }
    max_len
}

/// The largest absolute scale component joint `joint_index` takes: its rest scale
/// or any finite scale keyframe value across EVERY clip. Non-finite values are
/// ignored; a joint with no data contributes the neutral scale 1.
fn max_scale_component(rest: Vec3, clips: &[AnimationClip], joint_index: usize) -> f32 {
    let mut max_scale = finite_vec3(rest).map_or(1.0, max_abs_component);
    for clip in clips {
        let Some(tracks) = clip.joints.get(joint_index) else {
            continue;
        };
        for value in tracks
            .scale
            .values()
            .iter()
            .copied()
            .filter_map(finite_vec3)
        {
            max_scale = max_scale.max(max_abs_component(value));
        }
    }
    max_scale
}

fn finite_vec3(value: Vec3) -> Option<Vec3> {
    value.is_finite().then_some(value)
}

fn max_abs_component(value: Vec3) -> f32 {
    value.x.abs().max(value.y.abs()).max(value.z.abs())
}

// ---------------------------------------------------------------------------
// Entity-raycast facility
//
// A standalone, weapon-agnostic ray query: given ANY origin / direction / range
// it walks every TARGETABLE entity and returns the nearest hit. "Targetable"
// walks Health-bearing damage targets, HitVolume presentation targets, and
// Mesh-only presentation targets with zone-bearing skinned models. The
// weapon's hitscan delegates here; so can any future system (no weapon/camera
// type in the signature). The
// narrow phase crosses into physics through its glam-only query boundary.
// ---------------------------------------------------------------------------

/// One resolved entity hit along a ray. `toi` is the ray parameter (distance,
/// since `direction` is unit length) used to pick the nearest of several
/// contenders; `point`/`normal` are world-space; `target` is the struck entity;
/// `zone` is the authored zone tag of the struck bone capsule (`None` for an
/// AABB-only entity, or a zone-bearing entity that degraded to its authored AABB
/// or derived reach bound because its precise pose was unavailable or its zone
/// set was untrustworthy).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EntityRayHit {
    /// Ray parameter (distance) of the entry impact, in `[0, range]`.
    pub(crate) toi: f32,
    /// World-space impact point (`origin + direction * toi`).
    pub(crate) point: Vec3,
    /// World-space surface normal at the impact, signed back toward the ray.
    pub(crate) normal: Vec3,
    /// The entity struck.
    pub(crate) target: EntityId,
    /// The authored zone tag of the struck bone capsule, if the hit landed on a
    /// skeletal hit zone. `None` for an authored-AABB hit.
    pub(crate) zone: Option<String>,
}

/// Walk every TARGETABLE entity and return the nearest hit along the ray within
/// `range`, or `None` when no targetable entity lies on the ray.
///
/// Standalone and weapon-agnostic: callable with any `origin` / `direction`
/// (assumed unit length) / `range`. Targetable = Health-bearing entities OR
/// display copies with an authored HitVolume, OR Mesh-bearing entities with a skinned model whose hit-zone entry has a
/// trustworthy derived bound. Degraded or untrustworthy zone entries use the
/// authored AABB path when Health or HitVolume supplies one. For each:
/// - **AABB-only** (Health + hitbox, no zone-bearing model): broad phase is the
///   authored AABB; narrow phase is the same AABB via [`ray_aabb_slab`]. Health
///   without a hitbox and without a zone-bearing model is not targetable.
/// - **Precise zone path** (Health or Mesh-only + trustworthy model bound): broad
///   phase is the model's derived bound (model-local, transformed to a
///   world-axis-aligned enclosure by the entity's full model transform); narrow
///   phase poses the skeleton at the entity's current animation time and
///   ray-tests one capsule per tagged joint. A no-tag or load-degraded
///   Health-bearing model keeps AABB behavior. When the
///   capsule result is NOT authoritative — the pose is UNAVAILABLE (a chained
///   smooth-interrupt snapshot needing draw-only data) or the zone set is a
///   degenerate static-identity ball whose miss is untrustworthy — a precise-path
///   entity degrades to the coarse fallback (authored AABB if present, else the
///   derived reach bound) so a drawn enemy stays hittable; a trustworthy
///   available-pose capsule miss stays a miss (no fallback).
///
/// Entities already made terminally inert for frame-end removal are skipped.
/// Zero HP alone has no targeting meaning: authored policy may keep a downed
/// entity hittable for a later impact.
/// `anim_time` is the game-layer animation clock;
/// `store` is the per-model hit-zone data ([`HitZoneStore`]). The result's `zone`
/// carries the struck bone's tag for a capsule hit (the zone-multiplier damage
/// routing site reads it).
#[allow(dead_code)] // owner-aware weapon paths use `nearest_entity_hit_ignoring` directly.
pub(crate) fn nearest_entity_hit(
    registry: &EntityRegistry,
    store: &HitZoneStore,
    anim_time: f64,
    origin: Vec3,
    direction: Vec3,
    range: f32,
    projectile_radius: f32,
) -> Option<EntityRayHit> {
    nearest_entity_hit_ignoring(
        registry,
        store,
        anim_time,
        origin,
        direction,
        range,
        projectile_radius,
        |_| false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn nearest_entity_hit_ignoring(
    registry: &EntityRegistry,
    store: &HitZoneStore,
    anim_time: f64,
    origin: Vec3,
    direction: Vec3,
    range: f32,
    projectile_radius: f32,
    ignored: impl Fn(EntityId) -> bool,
) -> Option<EntityRayHit> {
    // The facility assumes a unit-length ray direction (so `toi` is a distance).
    // A zero-length or non-finite direction poisons every slab/capsule test with
    // inf/NaN times, silently rejecting or accepting every entity — refuse it
    // early and report no hit. `debug_assert` catches a caller that forgot to
    // normalize; release stays safe.
    if !direction.is_finite()
        || direction.length_squared() < 1.0e-12
        || !projectile_radius.is_finite()
        || projectile_radius < 0.0
    {
        debug_assert!(
            false,
            "nearest_entity_hit requires a finite, non-zero direction"
        );
        return None;
    }

    let mut nearest: Option<EntityRayHit> = None;

    for_each_hittable_candidate(registry, |id| {
        // Terminal despawn keeps the id live through presentation and reaps it
        // at frame end, but it must stop intercepting later hit queries.
        if ignored(id) || registry.is_leaving_frame(id) || registry.rays_pass(id) {
            return;
        }
        let hit = entity_hit(
            registry,
            store,
            anim_time,
            id,
            origin,
            direction,
            range,
            projectile_radius,
        );
        if let Some(hit) = hit
            && nearest.as_ref().is_none_or(|n| hit.toi < n.toi)
        {
            nearest = Some(hit);
        }
    });

    nearest
}

/// Where the ray enters one entity, whatever its liveness: [`nearest_entity_hit`]'s
/// narrow phase, for a finite, unit `direction`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn entity_hit(
    registry: &EntityRegistry,
    store: &HitZoneStore,
    anim_time: f64,
    id: EntityId,
    origin: Vec3,
    direction: Vec3,
    range: f32,
    projectile_radius: f32,
) -> Option<EntityRayHit> {
    let transform = registry.get_component::<Transform>(id).ok()?;

    let hitbox = entity_hitbox(registry, id);

    // Prefer the zone-bearing path when the entity's model carries tagged
    // joints; otherwise fall back to the authored AABB. A no-tag model (or a
    // model whose derived bound came out non-finite) has no derived bound and
    // falls through to AABB.
    let zoned = zone_bearing_entry(registry, store, id);

    match zoned {
        Some(zoned) => {
            // The entity's animation, if any, drives the posed skeleton; a
            // mesh with no animation block holds the authored rest pose. The
            // animation is cloned LAZILY
            // — only AFTER the broad phase survives — so a broad-phase reject
            // never deep-clones the state map. The closure keeps the registry
            // borrow live so the reject path allocates nothing.
            match nearest_zone_hit(
                zoned.zones,
                transform,
                zoned.origin_offset,
                zoned.body_frame,
                || {
                    registry
                        .get_component::<MeshComponent>(id)
                        .ok()
                        .and_then(|m| m.animation.clone())
                },
                anim_time,
                id,
                origin,
                direction,
                range,
                projectile_radius,
            ) {
                // Pose available AND trustworthy: the capsule result is
                // AUTHORITATIVE. A `Resolved(None)` is a genuine miss
                // (broad-phase reject or no capsule on the ray) — a real posed
                // model uses its capsules, never its coarse AABB — so do NOT
                // fall back.
                ZoneResolve::Resolved(hit) => hit,
                // Pose NON-AUTHORITATIVE — either unreconstructable (a chained
                // smooth interrupt whose snapshot needs draw-only data) or
                // a degenerate static-identity zone set whose origin-ball miss
                // is untrustworthy. Never report a no-hit the coarse phase
                // would have caught: degrade to the authored AABB when present,
                // else the model's derived reach bound, so a drawn zone-bearing
                // enemy is never unshootable.
                ZoneResolve::Unavailable => coarse_fallback_hit(
                    origin,
                    direction,
                    transform,
                    zoned.origin_offset,
                    zoned.body_frame,
                    hitbox,
                    zoned.zones,
                    range,
                    projectile_radius,
                    id,
                ),
            }
        }
        // No zone-bearing model: the authored AABB is both broad and narrow
        // phase. Health without a hitbox is not targetable.
        None => hitbox.and_then(|hitbox| {
            aabb_hit(
                origin,
                direction,
                transform,
                hitbox,
                range,
                projectile_radius,
                id,
            )
        }),
    }
}

/// Ray targeting may use a display copy's authored volume without granting health.
fn entity_hitbox(registry: &EntityRegistry, id: EntityId) -> Option<&Hitbox> {
    registry
        .get_component::<HealthComponent>(id)
        .ok()
        .and_then(|health| health.hitbox.as_ref())
        .or_else(|| {
            registry
                .get_component::<HitVolumeComponent>(id)
                .ok()
                .map(|volume| &volume.hitbox)
        })
}

/// Visit the broad candidate set shared by weapon-agnostic entity queries.
///
/// Mesh and hit-volume walks include health-less presentation entries; each
/// caller applies its own liveness/damageability gate before acting on them.
/// Every inventory slot is excluded before visiting, even with retained Health
/// or a Mesh component restored by another presentation path.
pub(crate) fn for_each_hittable_candidate(
    registry: &EntityRegistry,
    mut visit: impl FnMut(EntityId),
) {
    for (id, _) in registry.iter_with_kind(ComponentKind::Health) {
        if !registry.is_inventory_owned(id) {
            visit(id);
        }
    }
    for (id, _) in registry.iter_with_kind(ComponentKind::Mesh) {
        if !registry.is_inventory_owned(id)
            && registry.get_component::<HealthComponent>(id).is_err()
        {
            visit(id);
        }
    }
    for (id, _) in registry.iter_with_kind(ComponentKind::HitVolume) {
        if !registry.is_inventory_owned(id)
            && registry.get_component::<HealthComponent>(id).is_err()
            && registry.get_component::<MeshComponent>(id).is_err()
        {
            visit(id);
        }
    }
}

/// Return an entity's world-space damageable broad-phase volume.
///
/// Zone-bearing models use their conservative derived bound; other targets use
/// the authored health hitbox. A non-finite model transform degrades to the
/// authored hitbox when available, matching the ray query's coarse fallback.
pub(crate) fn damageable_volume(
    registry: &EntityRegistry,
    store: &HitZoneStore,
    id: EntityId,
) -> Option<Aabb> {
    let transform = registry.get_component::<Transform>(id).ok()?;
    let hitbox = registry
        .get_component::<HealthComponent>(id)
        .ok()
        .and_then(|health| health.hitbox.as_ref());

    if let Some(zoned) = zone_bearing_entry(registry, store, id)
        && let Some(model_to_world) = model_matrix(transform, zoned.origin_offset, zoned.body_frame)
        && let Some(bound) = transformed_zone_bound(zoned.zones, &model_to_world, transform)
    {
        return Some(bound);
    }

    hitbox.map(|hitbox| {
        let center = transform.position + hitbox.offset;
        Aabb {
            min: center - hitbox.half_extents,
            max: center + hitbox.half_extents,
        }
    })
}

struct ZoneBearingEntry<'a> {
    zones: &'a ModelHitZones,
    origin_offset: Vec3,
    body_frame: BodyFrame,
}

/// The model hit-zone entry for an entity IF its mesh model has a trustworthy
/// derived bound. `None` when the entity has no mesh, the model is unloaded, the
/// model carries no zone tags, or its zone set degraded at load — in which case
/// the caller falls back to the authored AABB (today's behavior, byte-identical).
fn zone_bearing_entry<'a>(
    registry: &EntityRegistry,
    store: &'a HitZoneStore,
    id: EntityId,
) -> Option<ZoneBearingEntry<'a>> {
    let mesh = registry.get_component::<MeshComponent>(id).ok()?;
    let entry = store.get(&ModelHandle::from(mesh.model.clone()))?;
    // Only a zone-bearing model (derived bound present) takes the capsule path.
    entry.derived_bound.as_ref().map(|_| ZoneBearingEntry {
        zones: entry,
        origin_offset: mesh.origin_offset,
        body_frame: mesh.body_frame,
    })
}

/// Ray-test an entity's authored AABB hitbox, returning the entry hit or `None`
/// on a miss. The coarse path for a non-zone entity, and the degrade target for a
/// zone-bearing entity whose precise capsule pose is unavailable this query.
fn aabb_hit(
    origin: Vec3,
    direction: Vec3,
    transform: &Transform,
    hitbox: &Hitbox,
    range: f32,
    projectile_radius: f32,
    id: EntityId,
) -> Option<EntityRayHit> {
    let center = transform.position + hitbox.offset;
    let expansion = Vec3::splat(projectile_radius);
    ray_aabb_slab(
        origin,
        direction,
        center - hitbox.half_extents - expansion,
        center + hitbox.half_extents + expansion,
        range,
    )
    .map(|(toi, normal)| EntityRayHit {
        toi,
        point: origin + direction * toi,
        normal,
        target: id,
        zone: None,
    })
}

/// Coarse last-resort fallback for a zone-bearing entity whose precise capsule
/// result is NOT authoritative — the pose was unreconstructable, or the zone set
/// is a degenerate static-identity ball. The invariant: never report a no-hit the
/// coarse phase would have caught, so a drawn zone-bearing enemy is never
/// unshootable. Ray-test the authored AABB when present; else the model's derived
/// reach bound (a conservative superset of every posed capsule) treated as a
/// capsule-less AABB in the same full-transform placement the capsule path uses.
/// Both targets are coarse supersets, so this favors "drawn ⇒ shootable" without
/// inventing hits outside the model's reachable envelope. Either way `zone` is
/// `None` (no bone tag on a coarse hit).
#[allow(clippy::too_many_arguments)] // a flat parameter list keeps the facility weapon/camera-free.
fn coarse_fallback_hit(
    origin: Vec3,
    direction: Vec3,
    transform: &Transform,
    origin_offset: Vec3,
    body_frame: BodyFrame,
    hitbox: Option<&Hitbox>,
    zones: &ModelHitZones,
    range: f32,
    projectile_radius: f32,
    id: EntityId,
) -> Option<EntityRayHit> {
    if let Some(hitbox) = hitbox {
        return aabb_hit(
            origin,
            direction,
            transform,
            hitbox,
            range,
            projectile_radius,
            id,
        );
    }
    // No authored AABB (a valid zone-only enemy): fall back to the derived reach
    // bound, placed model→world exactly as the capsule broad phase places it.
    let model_to_world = model_matrix(transform, origin_offset, body_frame)?;
    let bound = transformed_zone_bound(zones, &model_to_world, transform)?;
    let expansion = Vec3::splat(projectile_radius);
    ray_aabb_slab(
        origin,
        direction,
        bound.min - expansion,
        bound.max + expansion,
        range,
    )
    .map(|(toi, normal)| EntityRayHit {
        toi,
        point: origin + direction * toi,
        normal,
        target: id,
        zone: None,
    })
}

/// The outcome of a zone-bearing entity's capsule query, distinguishing a
/// NON-AUTHORITATIVE result (caller degrades to the coarse fallback) from a
/// trustworthy one (caller trusts it, hit or miss). A real posed model uses its
/// capsules, never its coarse AABB, so its miss stands; a non-authoritative result
/// must never report a no-hit the coarse phase would have caught.
enum ZoneResolve {
    /// The capsule result is NOT authoritative: either the precise pose could not
    /// be produced game-side (a chained smooth interrupt whose snapshot capture
    /// needs draw-only stored data), OR the zone set is a degenerate
    /// static-identity ball whose miss is untrustworthy. The caller degrades to
    /// the coarse fallback (authored AABB, else the derived reach bound).
    Unavailable,
    /// The pose was available and trustworthy: `Some` is the nearest capsule hit,
    /// `None` an authoritative miss (broad-phase reject, or no capsule on the ray).
    Resolved(Option<EntityRayHit>),
}

/// Ray-test one zone-bearing entity: broad phase against the model's derived
/// bound (transformed to a world-axis-aligned enclosure), then per tagged joint
/// a posed-capsule narrow test. Returns [`ZoneResolve`]: `Resolved` (nearest hit
/// or authoritative miss) when the pose is trustworthy, or `Unavailable` when the
/// caller must degrade to the coarse fallback. `Unavailable` fires when the
/// precise pose cannot be produced game-side, AND when the zone set is a
/// degenerate static-identity ball whose miss is untrustworthy (a hit on that
/// ball still resolves as a normal capsule hit, tag and all).
#[allow(clippy::too_many_arguments)] // a flat parameter list keeps the facility weapon/camera-free.
fn nearest_zone_hit(
    zones: &ModelHitZones,
    transform: &Transform,
    origin_offset: Vec3,
    body_frame: BodyFrame,
    resolve_animation: impl FnOnce() -> Option<MeshAnimation>,
    anim_time: f64,
    id: EntityId,
    origin: Vec3,
    direction: Vec3,
    range: f32,
    projectile_radius: f32,
) -> ZoneResolve {
    // Model→world is the authoritative transform plus the body-frame turn
    // (`model_matrix`): scale, rotation, and translation with the mesh origin
    // offset folded into translation, never the presentation heading. The query
    // reads the entity's current registry Transform; on connected clients this
    // may already be the sampled presentation pose written before render.
    let Some(model_to_world) = model_matrix(transform, origin_offset, body_frame) else {
        return ZoneResolve::Unavailable;
    };
    let radius_scale = radius_scale(transform);

    // A degenerate static-identity zone set (single rest-only joint at the model
    // origin, no clips) collapses to a ~radius ball at the origin — not a
    // trustworthy narrow phase. Its MISSES degrade to the coarse fallback so a
    // shot the authored AABB would have caught is never dropped; a HIT on the ball
    // still resolves as a normal capsule hit below.
    let static_identity = is_static_identity_zone(zones);

    // Broad phase: the derived bound is model-local; transform it to a tight
    // world-axis-aligned enclosure and ray-test that AABB. For a real skeleton a
    // reject means no capsule can be hit (the bound encloses every posed capsule
    // by construction) — a genuine miss, NOT a pose failure, so it does not
    // degrade to the AABB (which lies inside this bound). Rejecting before
    // resolving (cloning) the animation means a rejected entity pays no deep clone.
    let Some(mut bound) = transformed_zone_bound(zones, &model_to_world, transform) else {
        debug_assert!(false, "nearest_zone_hit reached with no derived bound");
        return ZoneResolve::Unavailable;
    };
    let expansion = Vec3::splat(projectile_radius);
    bound.expand(bound.min - expansion);
    bound.expand(bound.max + expansion);
    if ray_aabb_slab(origin, direction, bound.min, bound.max, range).is_none() {
        // A degenerate ball's broad-phase reject is untrustworthy — degrade so the
        // coarse AABB (a superset) can still catch the shot.
        return if static_identity {
            ZoneResolve::Unavailable
        } else {
            ZoneResolve::Resolved(None)
        };
    }

    // Broad phase survived: NOW resolve (clone) the entity's animation. A mesh
    // with no animation block holds the authored rest pose.
    let animation = resolve_animation().map(|mut anim| {
        resolve_animation_stamps_for_sampling(&mut anim, anim_time);
        anim
    });

    // Narrow phase: pose the skeleton at the entity's current animation time AND
    // the SAME per-instance phase the renderer draws with (seed = the raw
    // `EntityId`), then test one capsule per tagged joint. A `None` pose is
    // UNAVAILABLE (a chained snapshot fade needing draw-only data) — signal it
    // so the caller degrades to the coarse fallback rather than reporting a miss.
    let Some(world_joints) = pose_world_joints(zones, animation.as_ref(), anim_time, id.to_raw())
    else {
        return ZoneResolve::Unavailable;
    };

    let mut nearest: Option<EntityRayHit> = None;
    for (joint_index, zone) in zones.joint_zones.iter().enumerate() {
        let Some(zone) = zone else {
            continue; // untagged joints are not hittable
        };
        let Some(world_joint) = world_joints.get(joint_index) else {
            continue;
        };

        // Capsule segment: this joint's posed origin to its FIRST CHILD's posed
        // origin. A tagged LEAF joint (no child) is a zero-length sphere.
        let a_model = world_joint.w_axis.truncate();
        let b_model = first_child_origin(zones, &world_joints, joint_index);
        let radius = zone_radius(zone) * radius_scale + projectile_radius;

        // Model→world for the two segment endpoints.
        let a = model_to_world.transform_point3(a_model);
        let b_world = b_model.map(|b| model_to_world.transform_point3(b));

        let Some((toi, normal)) = ray_capsule_or_ball(origin, direction, a, b_world, radius, range)
        else {
            continue;
        };

        if nearest.as_ref().is_none_or(|n| toi < n.toi) {
            nearest = Some(EntityRayHit {
                toi,
                point: origin + direction * toi,
                normal,
                target: id,
                zone: Some(zone.tag.clone()),
            });
        }
    }

    // A degenerate origin-ball MISS is not authoritative — degrade to the coarse
    // fallback rather than reporting a no-hit the authored AABB would have caught.
    // A hit stands (it carries the bone tag).
    if static_identity && nearest.is_none() {
        return ZoneResolve::Unavailable;
    }

    ZoneResolve::Resolved(nearest)
}

/// True for a degenerate static-identity zone set: a single rest-only joint at
/// the model origin with no usable animation channels. Such a model has no real
/// rig — its zones collapse to one ~radius ball at the mesh origin, so a capsule
/// miss is not a trustworthy verdict and the caller degrades to the coarse
/// fallback. Loader-preserved zero-duration no-op clips count as static identity;
/// any clip with a usable joint channel makes the model authoritative.
fn is_static_identity_zone(zones: &ModelHitZones) -> bool {
    zones
        .clips
        .iter()
        .all(|clip| clip_has_no_usable_joint_channel(clip, zones.skeleton.joints.len()))
        && zones.skeleton.joints.len() == 1
        && zones.skeleton.joints[0].rest_local == RestLocal::default()
}

fn clip_has_no_usable_joint_channel(clip: &AnimationClip, joint_count: usize) -> bool {
    clip.joints.iter().take(joint_count).all(|tracks| {
        tracks.translation.times().is_empty()
            && tracks.rotation.times().is_empty()
            && tracks.scale.times().is_empty()
    })
}

/// The model-local posed-origin of `joint_index`'s FIRST CHILD (lowest joint
/// index whose parent is `joint_index`), or `None` for a leaf — which the caller
/// renders as a zero-length sphere at the joint origin.
fn first_child_origin(
    zones: &ModelHitZones,
    world_joints: &[Mat4],
    joint_index: usize,
) -> Option<Vec3> {
    first_child_index(&zones.skeleton, joint_index)
        .and_then(|child_index| world_joints.get(child_index))
        .map(|child| child.w_axis.truncate())
}

fn first_child_index(skeleton: &Skeleton, joint_index: usize) -> Option<usize> {
    skeleton
        .joints
        .iter()
        .enumerate()
        .find(|(_, joint)| joint.parent == Some(joint_index))
        .map(|(child_index, _)| child_index)
}

/// Compose the entity's gameplay model→world matrix from its AUTHORITATIVE
/// transform: full scale, the transform rotation plus the body-frame turn
/// (`body_frame.model_rotation`, a half turn for a view-frame player body,
/// nothing for a model-frame entity), translated to `position + origin_offset`.
/// Hit zones, socket anchors and overlay anchors place the model here, so a
/// player's zones and anchors sit on its aim yaw plus the turn; gameplay never
/// reads the presentation heading. The draw differs only for an animated body:
/// it turns by the lower-body heading instead of the transform rotation
/// (`MeshComponent::presentation_rotation`), and foot ground probes follow the
/// draw. Non-finite transforms are not authoritative for precise capsules, so
/// callers degrade to a coarse fallback.
/// See: context/lib/entity_model.md §4 (Facing convention)
pub fn model_matrix(
    transform: &Transform,
    origin_offset: Vec3,
    body_frame: BodyFrame,
) -> Option<Mat4> {
    model_matrix_at(
        transform,
        body_frame.model_rotation(transform.rotation),
        origin_offset,
    )
}

/// [`model_matrix`] with the model→world rotation already composed: the
/// transform's scale and `position + origin_offset` around `model_rotation`.
/// The foot ground probes pass the drawn body rotation here.
pub fn model_matrix_at(
    transform: &Transform,
    model_rotation: Quat,
    origin_offset: Vec3,
) -> Option<Mat4> {
    if !transform.position.is_finite()
        || !model_rotation.is_finite()
        || !transform.scale.is_finite()
        || !origin_offset.is_finite()
    {
        return None;
    }
    Some(Mat4::from_scale_rotation_translation(
        transform.scale,
        model_rotation,
        transform.position + origin_offset,
    ))
}

/// Scale a spherical capsule radius by the transform's largest absolute axis.
/// Uniform scale stays exact; non-uniform scale is conservative, matching the
/// broad-phase "drawn stays shootable" rule without introducing ellipsoid tests.
fn radius_scale(transform: &Transform) -> f32 {
    max_abs_component(transform.scale).max(0.0)
}

/// Transform a model-local derived bound to world space and pad it for the
/// conservative non-uniform-scale capsule radius used by the narrow phase.
pub(crate) fn transformed_zone_bound(
    zones: &ModelHitZones,
    model_to_world: &Mat4,
    transform: &Transform,
) -> Option<Aabb> {
    let mut bound = zones.derived_bound?.transformed(model_to_world);
    let padding = non_uniform_radius_padding(zones, transform);
    if padding > 0.0 {
        let padding = Vec3::splat(padding);
        bound.expand(bound.min - padding);
        bound.expand(bound.max + padding);
    }
    Some(bound)
}

fn non_uniform_radius_padding(zones: &ModelHitZones, transform: &Transform) -> f32 {
    let min_scale = transform
        .scale
        .x
        .abs()
        .min(transform.scale.y.abs())
        .min(transform.scale.z.abs());
    let extra_scale = (radius_scale(transform) - min_scale).max(0.0);
    max_zone_radius(zones) * extra_scale
}

fn max_zone_radius(zones: &ModelHitZones) -> f32 {
    zones
        .joint_zones
        .iter()
        .filter_map(|zone| zone.as_ref())
        .map(zone_radius)
        .fold(0.0, f32::max)
}

/// Fill pending stamps in a cloned animation exactly as the render-stage resolve
/// pass would before sampling. This lets same-tick hits evaluate the start of the
/// visible crossfade instead of consuming a pending stamp as "new primary only".
fn resolve_animation_stamps_for_sampling(anim: &mut MeshAnimation, now: f64) {
    if anim.entered_at.is_none() {
        anim.entered_at = Some(now);
    }
    if anim.previous_state.is_some() && anim.previous_entered_at.is_none() {
        anim.previous_entered_at = Some(now);
    }
}

/// Sample a leg-tagged model's UNMODIFIED world-joint pose for the fixed-tick
/// foot ground-probe step ([`crate::sim`]). Returns per-joint MODEL-space world
/// matrices (pre-inverse-bind), so a leg's `foot_joint` origin is the animated
/// foot position the probe casts from — the same unmodified pose the hit-zone
/// raycast path samples, distinct from the renderer's modified palette.
///
/// Resolves same-tick animation stamps on a private clone exactly as
/// [`nearest_zone_hit`] does before sampling, so a state entered this tick
/// evaluates the visible crossfade start. `None` propagates the fail-available
/// contract of [`pose_world_joints`]: the precise pose is unavailable (a chained
/// smooth-interrupt snapshot needing draw-only data), and the caller treats
/// every foot as a miss for this tick.
pub(crate) fn sample_world_pose_for_probe(
    zones: &ModelHitZones,
    animation: Option<&MeshAnimation>,
    anim_time: f64,
    seed: u32,
) -> Option<Vec<Mat4>> {
    let mut pose = FootProbePose::default();
    sample_world_pose_for_probe_into(zones, animation, anim_time, seed, &mut pose)
        .then_some(pose.joints)
}

/// [`sample_world_pose_for_probe`] into reused storage: `pose.joints` holds the
/// sample when this returns true. Clones the animation only on the tick a state
/// is entered, when its stamps still need resolving, so a steady rider's probe
/// allocates nothing once `pose` is warm.
pub(crate) fn sample_world_pose_for_probe_into(
    zones: &ModelHitZones,
    animation: Option<&MeshAnimation>,
    anim_time: f64,
    seed: u32,
    pose: &mut FootProbePose,
) -> bool {
    // An animated mesh with an unresolved current state has no trustworthy
    // sample. In particular, do not silently pose clip 0: that would plant feet
    // from a different animation while the renderer shows its fallback pose.
    if let Some(animation) = animation {
        let Some(state) = animation.states.get(&animation.current_state) else {
            return false;
        };
        let Some(clip_index) = state.clip_index else {
            return false;
        };
        if zones.clips.get(clip_index).is_none() {
            return false;
        }
    }
    let unresolved = animation.is_some_and(|anim| {
        anim.entered_at.is_none()
            || (anim.previous_state.is_some() && anim.previous_entered_at.is_none())
    });
    if unresolved {
        let resolved = animation.cloned().map(|mut anim| {
            resolve_animation_stamps_for_sampling(&mut anim, anim_time);
            anim
        });
        return pose_world_joints_into(zones, resolved.as_ref(), anim_time, seed, pose);
    }
    pose_world_joints_into(zones, animation, anim_time, seed, pose)
}

/// Pose the model's skeleton at `anim_time` into per-joint MODEL-space world
/// matrices (pre-inverse-bind), or `None` when the precise pose is UNAVAILABLE.
///
/// Fail-available contract: `None` means the game side cannot reconstruct the
/// unmodified animation pose shared with rendering — specifically a chained
/// smooth-interrupt snapshot fade whose capture references draw-only stored
/// data (mirrors the same case on [`pose_from_params`]). The caller degrades to
/// the coarse fallback rather than posing a wrong fallback-clip capsule; it
/// never means "the ray missed". A stateless model always poses at rest,
/// regardless of whether its model data also carries clips.
///
/// When the entity carries an animation block, its current state resolves —
/// through the SAME render-free [`mesh_anim::animate_entity`] the renderer's
/// collector uses — to a [`MeshSampleParams`] (primary clip leg + optional
/// crossfade), which [`pose_from_params`] then samples (single or blended). A
/// stateless / no-animation mesh poses each joint to rest. The foot-probe entry
/// point rejects unresolved animated states before this helper.
///
/// Phase de-sync uses the SAME per-instance phase as rendering, so authoritative
/// capsules share its animation clock and sample parameters. Capsules use the
/// unmodified world-joint pose. Presentation-only pose modifiers affect only the
/// rendered palette. For animated entities, the phase is [`instance_phase`] of
/// the entity's `EntityId` seed against the CURRENT state's clip duration — the
/// exact seed + duration the renderer's collector uses, so the values match.
/// `instance_phase`/`state_time` apply it ONLY to looping legs; one-shot states
/// ignore it, matching the renderer.
fn pose_world_joints(
    zones: &ModelHitZones,
    animation: Option<&MeshAnimation>,
    anim_time: f64,
    seed: u32,
) -> Option<Vec<Mat4>> {
    let mut pose = FootProbePose::default();
    pose_world_joints_into(zones, animation, anim_time, seed, &mut pose).then_some(pose.joints)
}

/// [`pose_world_joints`] into reused storage; false where it returns `None`.
fn pose_world_joints_into(
    zones: &ModelHitZones,
    animation: Option<&MeshAnimation>,
    anim_time: f64,
    seed: u32,
    pose: &mut FootProbePose,
) -> bool {
    pose.joints.clear();
    pose.snapshot.clear();
    let skeleton = zones.skeleton.as_ref();
    let clips = zones.clips.as_ref();

    // Resolve the entity's current animation to render-free sample params via the
    // shared resolver, feeding the SAME per-instance phase as rendering. Capsules
    // sample unmodified world-joint poses; presentation-only pose modifiers stay
    // in the rendered palette. `animate_entity` applies the phase only to looping
    // legs; it returns `None` for an unresolved current state, so we fall through
    // to rest pose.
    if let Some(anim) = animation {
        let phase = current_state_phase(anim, clips, seed);
        if let Some(result) = super::mesh_anim::animate_entity(anim, anim_time, phase) {
            return pose_from_params(
                skeleton,
                clips,
                &result.sample,
                result.capture.as_ref(),
                &mut pose.snapshot,
                &mut pose.joints,
            );
        }
    }

    // Stateless consumers share the renderer and attachment policy: authored
    // rest pose, even when the model also carries animation clips.
    pose_rest(skeleton, &mut pose.joints);
    true
}

/// The per-instance phase offset for an entity's CURRENT animation state, derived
/// from that state's clip duration — the game-side mirror of the renderer
/// collector's `current_state_phase`. The seed is the raw `EntityId`; the
/// duration comes from the resolved current state's `clip_index` into the store's
/// `clips`, so the phase matches the renderer's value exactly. A state with no
/// resolved clip (or an out-of-range index) yields phase 0, matching the
/// renderer's `unwrap_or(0.0)`. `instance_phase` then zeroes a zero-length clip.
fn current_state_phase(anim: &MeshAnimation, clips: &[AnimationClip], seed: u32) -> f32 {
    let duration = anim
        .states
        .get(&anim.current_state)
        .and_then(|s| s.clip_index)
        .and_then(|i| clips.get(i))
        .map(|clip| clip.duration)
        .unwrap_or(0.0);
    anim.loop_phase(&anim.current_state, instance_phase(seed, duration))
}

/// Pose the model's skeleton at `anim_time` per a resolved [`MeshSampleParams`]:
/// sample the primary clip alone, or blend the primary against the active fade's
/// FROM-leg. A [`FadeSource::Snapshot`] from-leg must have a matching exact
/// capture instruction; otherwise the pose is unavailable game-side and the
/// caller skips capsule hits for this query.
fn pose_from_params(
    skeleton: &Skeleton,
    clips: &[AnimationClip],
    params: &MeshSampleParams,
    capture: Option<&CaptureInstruction>,
    snapshot: &mut Vec<LocalTrs>,
    out: &mut Vec<Mat4>,
) -> bool {
    let primary_src = clip_blend_source(clips, &params.primary);
    let Some(primary) = primary_src else {
        pose_rest(skeleton, out);
        return true;
    };

    match params.fade {
        Some(fade) => {
            match fade.from {
                FadeSource::Clip(leg) => match clip_blend_source(clips, &leg) {
                    Some(from) => sample_blended_world(&from, &primary, fade.weight, skeleton, out),
                    // Missing from-clip: sample the primary alone.
                    None => sample_clip_looped_world(
                        clip_of(clips, params.primary.clip_index).unwrap(),
                        skeleton,
                        params.primary.time,
                        params.primary.loop_policy,
                        out,
                    ),
                },
                FadeSource::Snapshot { tag, .. } => {
                    let Some(capture) = capture.filter(|capture| capture.tag == tag) else {
                        return false;
                    };
                    if !capture_snapshot_pose(skeleton, clips, capture, snapshot) {
                        return false;
                    }
                    sample_blended_world(
                        &BlendSource::Snapshot(snapshot.as_slice()),
                        &primary,
                        fade.weight,
                        skeleton,
                        out,
                    );
                }
            }
        }
        None => sample_clip_looped_world(
            clip_of(clips, params.primary.clip_index).unwrap(),
            skeleton,
            params.primary.time,
            params.primary.loop_policy,
            out,
        ),
    }
    true
}

fn capture_snapshot_pose(
    skeleton: &Skeleton,
    clips: &[AnimationClip],
    capture: &CaptureInstruction,
    out: &mut Vec<LocalTrs>,
) -> bool {
    let Some(outgoing) = exact_capture_source(clips, &capture.outgoing) else {
        return false;
    };
    let Some(incoming) = clip_blend_source(clips, &capture.incoming) else {
        return false;
    };
    capture_blend(&outgoing, &incoming, capture.weight, skeleton, out);
    true
}

fn exact_capture_source<'a>(
    clips: &'a [AnimationClip],
    source: &FadeSource,
) -> Option<BlendSource<'a>> {
    match *source {
        FadeSource::Clip(leg) => clip_blend_source(clips, &leg),
        // A chained smooth interrupt needs the entity's previous fade store entry.
        // Hit zones do not read the draw's fade store, so do not pose a
        // fallback clip capsule that the renderer is not drawing.
        FadeSource::Snapshot { .. } => None,
    }
}

/// Build a [`BlendSource::Clip`] for a [`ClipSample`] leg against `clips`, or
/// `None` if its index is out of range.
fn clip_blend_source<'a>(clips: &'a [AnimationClip], leg: &ClipSample) -> Option<BlendSource<'a>> {
    clip_of(clips, leg.clip_index).map(|clip| BlendSource::Clip {
        clip,
        time: leg.time,
        loop_policy: leg.loop_policy,
    })
}

/// The clip at `index`, or `None` if out of range.
fn clip_of(clips: &[AnimationClip], index: usize) -> Option<&AnimationClip> {
    clips.get(index)
}

/// Pose the skeleton to its REST hierarchy (no clip): sample an empty static
/// clip so every joint holds its rest-local, composed parent-before-child.
fn pose_rest(skeleton: &Skeleton, out: &mut Vec<Mat4>) {
    let rest_clip = AnimationClip {
        name: String::new(),
        duration: 0.0,
        joints: Vec::new(),
        travel_speed: None,
        events: Vec::new(),
    };
    sample_clip_looped_world(&rest_clip, skeleton, 0.0, Loop::Clamp, out);
}

/// Ray-test a segment-defined capsule (or a ball, for a zero-length leaf joint).
/// `a`/`b_world` are the world-space segment endpoints; `None` `b_world` means a
/// leaf joint → a sphere of `radius` at `a`. Returns `(toi, world normal)`
/// clamped to `range`, or `None`.
fn ray_capsule_or_ball(
    origin: Vec3,
    direction: Vec3,
    a: Vec3,
    b_world: Option<Vec3>,
    radius: f32,
    range: f32,
) -> Option<(f32, Vec3)> {
    let hit =
        crate::collision::cast_ray_against_segment(origin, direction, a, b_world, radius, range)?;
    Some((hit.time_of_impact, hit.normal))
}

/// Ray-vs-AABB slab test. Returns the entry time-of-impact (clamped to
/// `[0, range]`) and the face normal of the entered slab — the axis whose
/// near plane the ray crossed last, signed toward the ray origin so the impact
/// burst ejects back along the shot. Returns `None` on a miss, when the box is
/// entirely behind the origin, or when entry lies beyond `range`.
///
/// Relocated here verbatim from the weapon module (behavior-preserving) so the
/// facility owns both the AABB and capsule narrow phases. A degenerate
/// (zero-thickness) slab on an axis the ray runs parallel to is handled by the
/// IEEE-754 infinity arithmetic of `1.0 / 0.0`: an origin outside the slab on
/// that axis yields `±inf` bounds that fail the overlap test (miss), and inside
/// the slab yields a `-inf..inf` span that never constrains entry.
pub(crate) fn ray_aabb_slab(
    origin: Vec3,
    direction: Vec3,
    aabb_min: Vec3,
    aabb_max: Vec3,
    range: f32,
) -> Option<(f32, Vec3)> {
    let inv = Vec3::ONE / direction;

    // Per-axis slab entry/exit times. `t1`/`t2` are the unordered crossings;
    // `near`/`far` reorder them so `near <= far` regardless of ray direction.
    let t1 = (aabb_min - origin) * inv;
    let t2 = (aabb_max - origin) * inv;
    let near = t1.min(t2);
    let far = t1.max(t2);

    // Latest entry across all three slabs, earliest exit across all three.
    let t_entry = near.x.max(near.y).max(near.z);
    let t_exit = far.x.min(far.y).min(far.z);

    // Miss: the slabs do not overlap, or the box is entirely behind the origin,
    // or entry is beyond range.
    if t_entry > t_exit || t_exit < 0.0 || t_entry > range {
        return None;
    }

    // An origin inside the box has a negative entry; clamp the reported hit to
    // the origin (toi 0). The struck face is the axis of the latest entry slab.
    let toi = t_entry.max(0.0);

    let axis = if near.x >= near.y && near.x >= near.z {
        Vec3::X
    } else if near.y >= near.z {
        Vec3::Y
    } else {
        Vec3::Z
    };
    // Sign the normal toward the ray origin (against the ray on that axis).
    let normal = axis * -direction.dot(axis).signum();

    Some((toi, normal))
}

#[cfg(test)]
#[path = "hit_zones_load_equivalence_tests.rs"]
mod load_equivalence_tests;

#[cfg(test)]
#[path = "hit_zones_body_frame_tests.rs"]
mod body_frame_tests;

#[cfg(test)]
#[path = "hit_zones_action_layer_tests.rs"]
mod action_layer_tests;

#[cfg(test)]
mod tests {
    // `Mat4`, `Quat`, `Vec3`, and sample-param imports come through `super::*`
    // (the module's own imports).
    use super::*;

    use postretro_model::skeleton::{Interp, Joint, JointTracks, RestLocal, Track};

    fn joint(parent: Option<usize>, rest: RestLocal) -> Joint {
        Joint {
            parent,
            inverse_bind: Mat4::IDENTITY.to_cols_array_2d(),
            rest_local: rest,
        }
    }

    fn zone(tag: &str, radius: Option<f32>) -> Option<JointZone> {
        Some(JointZone {
            tag: tag.to_string(),
            radius,
        })
    }

    // --- derived bound: encloses the SWEPT limb + radius, hitbox-independent --

    /// A two-joint skeleton whose child translates along +X over the clip. The
    /// derived bound must enclose the child's FULL swept range (0 → 10 on X) plus
    /// the joint capsule radius, and must do so independent of any authored
    /// hitbox (no hitbox is consulted — the bound is computed from the clip).
    #[test]
    fn derived_bound_encloses_full_swept_limb_plus_radius() {
        let skeleton = Skeleton {
            joints: vec![
                joint(None, RestLocal::default()),
                joint(Some(0), RestLocal::default()),
            ],
        };
        // Child joint (index 1) sweeps 0 → 10 on +X across the clip; root holds.
        let child_tracks = JointTracks {
            translation: Track::new(
                vec![0.0, 1.0],
                vec![Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)],
                Interp::Linear,
            )
            .expect("valid swept-limb translation track"),
            ..Default::default()
        };
        let clip = AnimationClip {
            name: "swing".into(),
            duration: 1.0,
            joints: vec![JointTracks::default(), child_tracks],
            travel_speed: None,
            events: Vec::new(),
        };
        // Zone on the child with an explicit radius; root has none (default).
        let child_radius = 0.5;
        let joint_zones = vec![None, zone("arm", Some(child_radius))];

        let bound = derive_bound(&skeleton, std::slice::from_ref(&clip), &joint_zones)
            .expect("finite bound");

        // The child reaches x=10 at the clip end; the bound must include x=10 plus
        // its capsule radius — proving the SWEPT extreme (not just t=0) is captured
        // and that the per-joint radius inflated it.
        assert!(
            bound.max.x >= 10.0 + child_radius - 1.0e-4,
            "bound max.x {} must enclose swept limb tip (10) + radius ({child_radius})",
            bound.max.x
        );
        // The tagged child passes through x=0 at t=0, so its own radius must be
        // represented on the near side too.
        assert!(
            bound.min.x <= 0.0 - child_radius + 1.0e-4,
            "bound min.x {} must enclose the near pose minus radius",
            bound.min.x
        );

        // Hitbox independence: an authored hitbox of, say, 1m would NOT contain
        // x=10; the derived bound does. We assert the bound is far larger than any
        // plausible small authored box — i.e. the clip, not a hitbox, drove it.
        assert!(
            bound.max.x > 5.0,
            "derived bound is driven by the clip sweep, not a small authored hitbox"
        );
    }

    /// Regression: a short authored keyframe excursion between widely spaced key
    /// times must still be inside the derived broad-phase bound.
    #[test]
    fn derived_bound_includes_short_keyframe_excursion() {
        let skeleton = Skeleton {
            joints: vec![joint(None, RestLocal::default())],
        };
        // The peak lives near the start of a long clip, then returns to origin
        // between the next widely spaced key times. Key-time expansion must
        // catch it where a coarse uniform sampling could step right over it.
        let tracks = JointTracks {
            translation: Track::new(
                vec![0.0, 0.01, 0.02, 1.0],
                vec![Vec3::ZERO, Vec3::new(0.0, 8.0, 0.0), Vec3::ZERO, Vec3::ZERO],
                Interp::Linear,
            )
            .expect("valid short-excursion translation track"),
            ..Default::default()
        };
        let clip = AnimationClip {
            name: "snap".into(),
            duration: 1.0,
            joints: vec![tracks],
            travel_speed: None,
            events: Vec::new(),
        };
        let joint_zones = vec![zone("head", Some(0.1))];

        let bound = derive_bound(&skeleton, std::slice::from_ref(&clip), &joint_zones)
            .expect("finite bound");

        assert!(
            bound.max.y >= 8.0 + 0.1 - 1.0e-4,
            "short keyed peak y=8 plus radius must be enclosed; max.y {} too small",
            bound.max.y
        );
    }

    /// A joint zone with NO authored radius inflates by the engine default
    /// (0.12 m), per the locked decision that the default is applied here, not at
    /// load (`JointZone::radius` stays `None` from the loader).
    #[test]
    fn omitted_radius_inflates_by_engine_default() {
        let skeleton = Skeleton {
            joints: vec![joint(None, RestLocal::default())],
        };
        // Single joint pinned at the origin for the whole (static) clip.
        let clip = AnimationClip {
            name: "rest".into(),
            duration: 1.0,
            joints: vec![JointTracks::default()],
            travel_speed: None,
            events: Vec::new(),
        };
        // Zone present, radius omitted → default applies.
        let joint_zones = vec![zone("torso", None)];

        let bound = derive_bound(&skeleton, std::slice::from_ref(&clip), &joint_zones)
            .expect("finite bound");

        // Joint at origin, inflated by ±DEFAULT_ZONE_RADIUS on every axis.
        let expected = DEFAULT_ZONE_RADIUS;
        assert!(
            (bound.max - Vec3::splat(expected)).length() < 1.0e-4,
            "max should be +default on each axis, got {:?}",
            bound.max
        );
        assert!(
            (bound.min + Vec3::splat(expected)).length() < 1.0e-4,
            "min should be -default on each axis, got {:?}",
            bound.min
        );
    }

    /// Regression: `JointZone` is public, so non-loader construction can carry
    /// an invalid radius. Runtime consumers fall back to the engine default.
    #[test]
    fn invalid_public_radius_inflates_by_engine_default() {
        let skeleton = Skeleton {
            joints: vec![joint(None, RestLocal::default())],
        };
        let clip = AnimationClip {
            name: "rest".into(),
            duration: 0.0,
            joints: vec![JointTracks::default()],
            travel_speed: None,
            events: Vec::new(),
        };
        let joint_zones = vec![zone("torso", Some(f32::NAN))];

        let bound = derive_bound(&skeleton, std::slice::from_ref(&clip), &joint_zones)
            .expect("finite bound");

        assert!(
            (bound.max - Vec3::splat(DEFAULT_ZONE_RADIUS)).length() < 1.0e-4,
            "invalid radius should use default max, got {:?}",
            bound.max
        );
        assert!(
            (bound.min + Vec3::splat(DEFAULT_ZONE_RADIUS)).length() < 1.0e-4,
            "invalid radius should use default min, got {:?}",
            bound.min
        );
    }

    /// Regression: broad phase must inflate both endpoints of a parent-tagged
    /// capsule by the parent zone radius. The child endpoint is part of that
    /// same narrow-phase capsule even when the child has no zone tag.
    #[test]
    fn parent_zone_radius_inflates_child_endpoint() {
        let child_rest = Vec3::new(10.0, 0.0, 0.0);
        let parent_radius = 2.0;
        let skeleton = Skeleton {
            joints: vec![
                joint(None, RestLocal::default()),
                joint(
                    Some(0),
                    RestLocal {
                        translation: child_rest,
                        ..RestLocal::default()
                    },
                ),
            ],
        };
        let joint_zones = vec![zone("torso", Some(parent_radius)), None];

        let bound = derive_bound(&skeleton, &[], &joint_zones).expect("finite bound");

        assert!(
            bound.max.x >= child_rest.x + parent_radius - 1.0e-4,
            "child endpoint must inherit parent capsule radius; max.x={}",
            bound.max.x
        );
    }

    /// A zone-bearing skeleton with no animation clips must still derive a bound
    /// over its rest pose. Otherwise the broad phase collapses to the origin and
    /// rejects static zoned targets before narrow phase can pose rest joints.
    #[test]
    fn derived_bound_without_clips_uses_rest_pose() {
        let rest_pos = Vec3::new(4.0, 0.0, 0.0);
        let skeleton = Skeleton {
            joints: vec![
                joint(None, RestLocal::default()),
                joint(
                    Some(0),
                    RestLocal {
                        translation: rest_pos,
                        ..RestLocal::default()
                    },
                ),
            ],
        };
        let radius = 0.25;
        let joint_zones = vec![None, zone("hand", Some(radius))];

        let bound = derive_bound(&skeleton, &[], &joint_zones).expect("finite bound");

        assert!(
            bound.max.x >= rest_pos.x + radius - 1.0e-4,
            "rest joint at x={} plus radius {} must be inside bound; max.x={}",
            rest_pos.x,
            radius,
            bound.max.x
        );
        assert!(
            bound.min.x <= rest_pos.x - radius + 1.0e-4,
            "rest joint at x={} minus radius {} must be inside bound; min.x={}",
            rest_pos.x,
            radius,
            bound.min.x
        );
    }

    /// Regression: the derived bound must enclose the worst-case CROSSFADE BLEND
    /// of two clips, not just each clip's own key poses. A composed scale chain is
    /// concave in the blend weight, so a mid-blend pose can reach FARTHER than
    /// either clip alone — the reach envelope is unioned over all clips so it
    /// dominates every pairwise blend.
    ///
    /// Chain 0->1->2 with joint 2 tagged at rest translation (L,0,0). Clip A
    /// scales joint 1 by 3; clip B scales joint 0 by 3 (anti-correlated). Each
    /// clip alone composes joint 2 to x=3L, but the w=0.5 blend composes to x=4L
    /// (scales lerp to 2 and 2, 2*2*L) — outside the per-clip key poses. The
    /// union-max envelope (here ~9L) must enclose that worst blend.
    #[test]
    fn derived_bound_encloses_worst_anticorrelated_blend_reach() {
        const L: f32 = 2.0;
        let skeleton = Skeleton {
            joints: vec![
                joint(None, RestLocal::default()),
                joint(Some(0), RestLocal::default()),
                joint(
                    Some(1),
                    RestLocal {
                        translation: Vec3::new(L, 0.0, 0.0),
                        ..RestLocal::default()
                    },
                ),
            ],
        };

        fn scale_track(s: f32) -> JointTracks {
            JointTracks {
                scale: Track::new(
                    vec![0.0, 1.0],
                    vec![Vec3::splat(s), Vec3::splat(s)],
                    Interp::Linear,
                )
                .expect("valid scale track"),
                ..Default::default()
            }
        }

        // Clip A scales joint 1 by 3; clip B scales joint 0 by 3 (anti-correlated).
        let clip_a = AnimationClip {
            name: "a".into(),
            duration: 1.0,
            joints: vec![
                JointTracks::default(),
                scale_track(3.0),
                JointTracks::default(),
            ],
            travel_speed: None,
            events: Vec::new(),
        };
        let clip_b = AnimationClip {
            name: "b".into(),
            duration: 1.0,
            joints: vec![
                scale_track(3.0),
                JointTracks::default(),
                JointTracks::default(),
            ],
            travel_speed: None,
            events: Vec::new(),
        };
        let joint_zones = vec![None, None, zone("tip", Some(0.1))];

        let bound = derive_bound(&skeleton, &[clip_a, clip_b], &joint_zones).expect("finite bound");

        // Pin the INVARIANT (bound encloses the worst blend pose x=4L), not the
        // exact envelope value — union-max is conservatively larger (~9L).
        assert!(
            bound.max.x >= 4.0 * L - 1.0e-4,
            "bound.max.x {} must enclose the worst-case blend reach 4L={}",
            bound.max.x,
            4.0 * L,
        );
    }

    /// Regression: a non-finite posed capsule center (a directly-constructed NaN
    /// rest translation that bypassed loader validation) must NOT yield a poisoned
    /// NaN bound that rejects every ray. `derive_bound` returns `None` so the model
    /// degrades to the authored AABB and stays hittable.
    #[test]
    fn derived_bound_none_when_pose_non_finite() {
        let skeleton = Skeleton {
            joints: vec![joint(
                None,
                RestLocal {
                    translation: Vec3::new(f32::NAN, 0.0, 0.0),
                    ..RestLocal::default()
                },
            )],
        };
        let joint_zones = vec![zone("core", Some(0.2))];

        assert!(
            derive_bound(&skeleton, &[], &joint_zones).is_none(),
            "a non-finite pose must degrade (None), not return a poisoned NaN bound"
        );
    }

    /// An AABB-only model (no joint zones) gets no derived bound; a zone-bearing
    /// model does. Also pins the `has_zones` gate the store uses.
    #[test]
    fn store_computes_bound_only_for_zone_bearing_models() {
        assert!(
            !ModelHitZones::has_zones(&[None, None]),
            "no zones → AABB-only model"
        );
        assert!(
            ModelHitZones::has_zones(&[None, zone("head", None)]),
            "any zone → zone-bearing model"
        );
    }

    /// The store retains skeleton + clips + zone table per handle (Arc-shared),
    /// looks them up by handle, and clears on level change. Built directly (no
    /// glTF file) so the test is hermetic.
    #[test]
    fn store_retains_clears_and_shares_arc() {
        let skeleton = Skeleton {
            joints: vec![joint(None, RestLocal::default())],
        };
        let clips = vec![AnimationClip {
            name: "idle".into(),
            duration: 1.0,
            joints: vec![JointTracks::default()],
            travel_speed: None,
            events: Vec::new(),
        }];
        let joint_zones = vec![zone("head", Some(0.2))];

        let mut store = HitZoneStore::new();
        let handle = ModelHandle::from("models/mob/scene.gltf");
        store.models.insert(
            handle.as_str().to_owned(),
            ModelHitZones {
                skeleton: Arc::new(skeleton),
                clips: Arc::new(clips),
                joint_zones: joint_zones.clone(),
                sockets: HashMap::new(),
                derived_bound: Some(Aabb::default()),
                legs: Vec::new(),
                pose_stack: Arc::new(PoseModifierStack::default()),
                action_mask: Default::default(),
                skinned: true,
            },
        );

        let entry = store.get(&handle).expect("entry retained by handle");
        assert_eq!(entry.skeleton.joints.len(), 1, "skeleton retained");
        assert_eq!(entry.clips.len(), 1, "clips retained");
        assert_eq!(entry.joint_zones, joint_zones, "zone table retained");
        assert!(entry.derived_bound.is_some(), "bound stored beside zones");

        // Arc share, not deep clone: a cheap handle clone points at the same data.
        let shared = Arc::clone(&entry.clips);
        assert!(
            Arc::ptr_eq(&shared, &store.get(&handle).unwrap().clips),
            "clips are Arc-shared (no keyframe deep-clone on the per-shot path)"
        );

        store.clear();
        assert!(store.get(&handle).is_none(), "cleared on level change");
    }

    #[test]
    fn insert_from_load_retains_loader_sockets_and_pose_stack() {
        let fixture_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../model/tests/fixtures/joint_zones/joint_zones.gltf");
        let mut json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(fixture_path).expect("model fixture reads"),
        )
        .expect("model fixture parses");
        // This is the child-first skin-joint entry, so its raw skin index is 0
        // while its topo index is 2. The store must retain the loader's resolved
        // binding, not raw glTF metadata.
        json["nodes"][2]["extras"]["socket"] = serde_json::json!("hand");

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after Unix epoch")
            .as_nanos();
        let model_rel = format!(
            "postretro_hit_zone_socket_retention_{}_{}.gltf",
            std::process::id(),
            unique
        );
        let content_root = std::env::temp_dir();
        let model_path = content_root.join(&model_rel);
        std::fs::write(
            &model_path,
            serde_json::to_string(&json).expect("fixture serializes"),
        )
        .expect("temporary model fixture writes");

        let mut store = HitZoneStore::new();
        store.insert_from_load(&model_rel, &content_root, ModelLoadWarningOwner::GameSide);
        let _ = std::fs::remove_file(model_path);

        let handle = ModelHandle::from(model_rel);
        let entry = store.get(&handle).expect("loaded model is retained");
        assert_eq!(
            entry.sockets.get("hand"),
            Some(&SocketBinding::SkinnedJoint(2)),
            "store retains the loader's topo-resolved socket table",
        );
        assert!(
            !entry.pose_stack.is_empty(),
            "store retains the loader-built pose-modifier stack",
        );
        assert!(
            store.has_pose_modifiers(&handle),
            "existing pose-modifier time-slicing behavior remains intact",
        );
    }

    // Regression: a failed idempotent reload retained the previous model and
    // pose-stack marker.
    #[test]
    fn insert_from_load_failure_clears_stale_model_and_pose_membership() {
        let fixture_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../model/tests/fixtures/joint_zones/joint_zones.gltf");
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after Unix epoch")
            .as_nanos();
        let model_rel = format!(
            "postretro_hit_zone_failed_reload_{}_{}.gltf",
            std::process::id(),
            unique
        );
        let content_root = std::env::temp_dir();
        let model_path = content_root.join(&model_rel);
        std::fs::copy(&fixture_path, &model_path).expect("temporary model fixture copies");

        let mut store = HitZoneStore::new();
        store.insert_from_load(&model_rel, &content_root, ModelLoadWarningOwner::GameSide);
        let handle = ModelHandle::from(model_rel.clone());
        assert!(store.get(&handle).is_some(), "initial model load succeeds");
        assert!(
            store.has_pose_modifiers(&handle),
            "fixture initially records its pose stack",
        );

        std::fs::remove_file(&model_path).expect("temporary model fixture removes");
        store.insert_from_load(&model_rel, &content_root, ModelLoadWarningOwner::GameSide);

        assert!(
            store.get(&handle).is_none(),
            "failed replacement load clears the stale model entry",
        );
        assert!(
            !store.has_pose_modifiers(&handle),
            "failed replacement load clears stale pose-modifier membership",
        );
    }

    #[test]
    fn attachment_resolution_warnings_are_deduplicated_until_level_clear() {
        let mut store = HitZoneStore::new();
        assert!(store.mark_attachment_resolution_warning("missing-hand".to_string()));
        assert!(
            !store.mark_attachment_resolution_warning("missing-hand".to_string()),
            "the same unresolved attachment must warn only once per level"
        );
        store.clear();
        assert!(
            store.mark_attachment_resolution_warning("missing-hand".to_string()),
            "a new level may surface its own attachment diagnostic"
        );
    }

    /// A miss (unloaded handle) returns `None` rather than panicking.
    #[test]
    fn store_lookup_miss_is_none() {
        let store = HitZoneStore::new();
        assert!(
            store.get(&ModelHandle::from("never/loaded.gltf")).is_none(),
            "an unloaded handle has no entry"
        );
    }

    // --- Entity-raycast facility --------------------------------------------

    use postretro_entities::components::health::{HealthComponent, Hitbox};
    use postretro_entities::components::mesh::{
        AnimationState, InterruptPolicy, MeshAnimation, MeshComponent,
    };
    use postretro_entities::registry::{EntityRegistry, Transform};

    const FACILITY_EPS: f32 = 1.0e-4;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < FACILITY_EPS
    }

    /// A two-joint skeleton: root (joint 0) at the origin, child (joint 1) a
    /// TAGGED LEAF. The child translates along +X over a 1s looping clip from
    /// `0` to `5`, so the live pose moves the child sphere far from its rest
    /// (origin) position. Only the leaf is tagged, so exactly one sphere is
    /// hittable — at the CHILD's posed origin.
    fn swinging_limb_model() -> ModelHitZones {
        let skeleton = Skeleton {
            joints: vec![
                joint(None, RestLocal::default()),
                joint(Some(0), RestLocal::default()),
            ],
        };
        // Duration 2.0 with the tip at x=10 at t=2, so sampling at t=1 gives x=5
        // WITHOUT wrapping (Loop::Wrap maps t==duration back to 0; t=1 < 2 is a
        // genuine interior sample).
        let child_tracks = JointTracks {
            translation: Track::new(
                vec![0.0, 2.0],
                vec![Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)],
                Interp::Linear,
            )
            .expect("valid swinging-limb translation track"),
            ..Default::default()
        };
        let clip = AnimationClip {
            name: "swing".into(),
            duration: 2.0,
            joints: vec![JointTracks::default(), child_tracks],
            travel_speed: None,
            events: Vec::new(),
        };
        // Root untagged; child tagged leaf with an explicit radius.
        let joint_zones = vec![None, zone("hand", Some(0.3))];
        let derived_bound = derive_bound(&skeleton, std::slice::from_ref(&clip), &joint_zones);
        ModelHitZones {
            skeleton: Arc::new(skeleton),
            clips: Arc::new(vec![clip]),
            joint_zones,
            sockets: HashMap::new(),
            derived_bound,
            legs: Vec::new(),
            pose_stack: Arc::new(PoseModifierStack::default()),
            action_mask: Default::default(),
            skinned: true,
        }
    }

    fn const_x_clip(name: &str, x: f32) -> AnimationClip {
        AnimationClip {
            name: name.to_string(),
            duration: 1.0,
            joints: vec![JointTracks {
                translation: Track::new(
                    vec![0.0, 1.0],
                    vec![Vec3::new(x, 0.0, 0.0), Vec3::new(x, 0.0, 0.0)],
                    Interp::Linear,
                )
                .expect("valid const translation track"),
                ..Default::default()
            }],
            travel_speed: None,
            events: Vec::new(),
        }
    }

    fn smooth_interrupt_model() -> ModelHitZones {
        let skeleton = Skeleton {
            joints: vec![joint(None, RestLocal::default())],
        };
        let clips = vec![
            const_x_clip("idle", 0.0),
            const_x_clip("walk", 10.0),
            const_x_clip("run", 100.0),
        ];
        let joint_zones = vec![zone("core", Some(0.25))];
        let derived_bound = derive_bound(&skeleton, &clips, &joint_zones);
        ModelHitZones {
            skeleton: Arc::new(skeleton),
            clips: Arc::new(clips),
            joint_zones,
            sockets: HashMap::new(),
            derived_bound,
            legs: Vec::new(),
            pose_stack: Arc::new(PoseModifierStack::default()),
            action_mask: Default::default(),
            skinned: true,
        }
    }

    /// A static zone-bearing model: no animation clips, one tagged leaf joint in
    /// rest pose away from the origin.
    fn static_rest_zone_model() -> ModelHitZones {
        let skeleton = Skeleton {
            joints: vec![
                joint(None, RestLocal::default()),
                joint(
                    Some(0),
                    RestLocal {
                        translation: Vec3::new(4.0, 0.0, 0.0),
                        ..RestLocal::default()
                    },
                ),
            ],
        };
        let joint_zones = vec![None, zone("hand", Some(0.25))];
        let derived_bound = derive_bound(&skeleton, &[], &joint_zones);

        ModelHitZones {
            skeleton: Arc::new(skeleton),
            clips: Arc::new(vec![]),
            joint_zones,
            sockets: HashMap::new(),
            derived_bound,
            legs: Vec::new(),
            pose_stack: Arc::new(PoseModifierStack::default()),
            action_mask: Default::default(),
            skinned: true,
        }
    }

    #[test]
    fn zone_hit_uses_full_transform_scale_and_pitch_roll() {
        let mut reg = EntityRegistry::new();
        let store = store_with("static", static_rest_zone_model());
        let id = reg.spawn(Transform {
            rotation: glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            scale: Vec3::new(2.0, 1.0, 1.0),
            ..Transform::default()
        });
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(id, MeshComponent::stateless("static".into()))
            .unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            0.0,
            Vec3::new(0.0, 8.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("full model transform places the rest joint at y=8");

        assert_eq!(hit.target, id);
        assert_eq!(hit.zone.as_deref(), Some("hand"));
    }

    /// Install a model in the store under `handle`.
    fn store_with(handle: &str, model: ModelHitZones) -> HitZoneStore {
        let mut store = HitZoneStore::new();
        store.models.insert(handle.to_string(), model);
        store
    }

    fn clip_zero_animated_mesh(model: &str) -> MeshComponent {
        let mut states = HashMap::new();
        states.insert(
            "clip-zero".to_string(),
            AnimationState {
                clip: "clip-zero".to_string(),
                looping: false,
                crossfade_ms: 0.0,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(0),
                glow: None,
            },
        );
        let mut animation = MeshAnimation::new(states, "clip-zero".to_string());
        animation.entered_at = Some(0.0);
        MeshComponent::animated(model.to_string(), animation)
    }

    /// Spawn a health + explicitly animated mesh entity whose state selects
    /// clip zero. Tests that need stateless behavior attach it explicitly.
    fn spawn_zone_entity(reg: &mut EntityRegistry, model: &str, position: Vec3) -> EntityId {
        let id = reg.spawn(Transform {
            position,
            ..Transform::default()
        });
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(id, clip_zero_animated_mesh(model))
            .unwrap();
        id
    }

    /// Spawn a health + authored-AABB entity (no mesh).
    fn spawn_aabb_entity(reg: &mut EntityRegistry, position: Vec3, half_extents: Vec3) -> EntityId {
        let id = reg.spawn(Transform {
            position,
            ..Transform::default()
        });
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents,
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        id
    }

    fn spawn_mesh_only_entity(reg: &mut EntityRegistry, model: &str, position: Vec3) -> EntityId {
        let id = reg.spawn(Transform {
            position,
            ..Transform::default()
        });
        reg.set_component(id, clip_zero_animated_mesh(model))
            .unwrap();
        id
    }

    #[test]
    fn hittable_candidates_union_health_mesh_and_hit_volume_without_duplicates() {
        let mut reg = EntityRegistry::new();
        let health_only = spawn_aabb_entity(&mut reg, Vec3::ZERO, Vec3::splat(0.5));
        let mesh_only = spawn_mesh_only_entity(&mut reg, "mob", Vec3::ZERO);
        let both = spawn_zone_entity(&mut reg, "mob", Vec3::ZERO);

        let volume_only = reg.spawn(Transform::default());
        for id in [volume_only, health_only, mesh_only, both] {
            reg.set_component(
                id,
                HitVolumeComponent {
                    hitbox: Hitbox {
                        half_extents: Vec3::ONE,
                        offset: Vec3::ZERO,
                    },
                    on_pawn: false,
                },
            )
            .unwrap();
        }
        let mut candidates = Vec::new();
        for_each_hittable_candidate(&reg, |id| candidates.push(id));

        assert_eq!(
            candidates.len(),
            4,
            "Health+Mesh entity should be visited once, not once per component kind"
        );
        assert!(candidates.contains(&volume_only));
        assert!(
            candidates.contains(&health_only),
            "Health-bearing entity is a candidate"
        );
        assert!(
            candidates.contains(&mesh_only),
            "Mesh-bearing entity is a candidate"
        );
        assert!(
            candidates.contains(&both),
            "Health+Mesh entity is still a candidate"
        );
    }

    #[test]
    fn ray_hitbox_prefers_health_then_uses_display_volume_without_damageable_volume() {
        let mut registry = EntityRegistry::new();
        let id = spawn_aabb_entity(&mut registry, Vec3::ZERO, Vec3::splat(0.5));
        registry
            .set_component(
                id,
                HitVolumeComponent {
                    hitbox: Hitbox {
                        half_extents: Vec3::ONE,
                        offset: Vec3::Y,
                    },
                    on_pawn: false,
                },
            )
            .unwrap();
        assert!(
            entity_hitbox(&registry, id)
                .unwrap()
                .half_extents
                .distance(Vec3::splat(0.5))
                < 1e-5
        );
        let mut health = registry
            .get_component::<HealthComponent>(id)
            .unwrap()
            .clone();
        health.hitbox = None;
        registry.set_component(id, health).unwrap();
        assert!(
            entity_hitbox(&registry, id)
                .unwrap()
                .offset
                .distance(Vec3::Y)
                < 1e-5
        );
        assert!(damageable_volume(&registry, &HitZoneStore::new(), id).is_none());
        registry.remove_component::<HealthComponent>(id).unwrap();
        assert!(entity_hitbox(&registry, id).is_some());
        assert!(damageable_volume(&registry, &HitZoneStore::new(), id).is_none());
    }

    #[test]
    fn held_world_participation_candidates_exclude_retained_health_and_mesh() {
        use postretro_entities::components::inventory::Inventory;
        let mut registry = EntityRegistry::new();
        let holder = registry.spawn(Transform::default());
        let health_only = spawn_aabb_entity(&mut registry, Vec3::ZERO, Vec3::splat(0.5));
        let mesh_only = spawn_mesh_only_entity(&mut registry, "mob", Vec3::ZERO);
        let both = spawn_zone_entity(&mut registry, "mob", Vec3::ZERO);
        let unheld = spawn_aabb_entity(&mut registry, Vec3::ZERO, Vec3::splat(0.5));
        let volume_only = registry.spawn(Transform::default());
        registry
            .set_component(
                volume_only,
                HitVolumeComponent {
                    hitbox: Hitbox {
                        half_extents: Vec3::ONE,
                        offset: Vec3::ZERO,
                    },
                    on_pawn: false,
                },
            )
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(health_only);
        inventory.wieldables[3] = Some(mesh_only);
        inventory.wieldables[8] = Some(both);
        inventory.wieldables[9] = Some(volume_only);
        registry.set_component(holder, inventory).unwrap();
        let mut candidates = Vec::new();
        for_each_hittable_candidate(&registry, |id| candidates.push(id));
        assert_eq!(candidates, [unheld]);
        registry.remove_component::<Inventory>(holder).unwrap();
        candidates.clear();
        for_each_hittable_candidate(&registry, |id| candidates.push(id));
        assert_eq!(candidates.len(), 5);
        for item in [health_only, mesh_only, both, unheld, volume_only] {
            assert!(candidates.contains(&item));
        }
    }

    #[test]
    fn mesh_only_zone_entity_is_locally_hittable_without_health() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        let id = spawn_mesh_only_entity(&mut reg, "mob", Vec3::ZERO);

        let hit = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(5.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("Mesh-only remote enemy should hit through its zone-bearing model");

        assert_eq!(hit.target, id);
        assert_eq!(hit.zone.as_deref(), Some("hand"));
    }

    #[test]
    fn ignored_zone_bearing_mesh_does_not_hide_independent_mesh_target() {
        // Regression: projectile model bodies and observer visuals are Mesh-only
        // zone candidates; callers must be able to exclude them without removing
        // intentional non-Health presentation targets from the shared query.
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        let ignored = spawn_mesh_only_entity(&mut reg, "mob", Vec3::ZERO);
        let target = spawn_mesh_only_entity(&mut reg, "mob", Vec3::NEG_Z * 2.0);

        let hit = nearest_entity_hit_ignoring(
            &reg,
            &store,
            1.0,
            Vec3::new(5.0, 0.0, 10.0),
            Vec3::NEG_Z,
            100.0,
            0.0,
            |id| id == ignored,
        )
        .expect("the independent zone-bearing target remains hittable");

        assert_eq!(hit.target, target);
        assert_eq!(hit.zone.as_deref(), Some("hand"));
    }

    #[test]
    fn terminally_inert_health_mesh_entity_is_not_revisited_as_mesh_candidate() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        let id = spawn_zone_entity(&mut reg, "mob", Vec3::ZERO);
        reg.deferred_effect_mut(id).unwrap().inert = true;

        let hit = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(5.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        );

        assert!(
            hit.is_none(),
            "terminally inert Health+Mesh entities are not hit again via Mesh"
        );
    }

    #[test]
    fn mesh_only_unavailable_pose_falls_back_to_derived_bound() {
        use postretro_entities::components::mesh::{
            AnimationState, FadeSourceKind, InterruptPolicy, InterruptedOutgoing, MeshAnimation,
        };

        fn state(clip: &str, crossfade_ms: f32, clip_index: usize) -> AnimationState {
            AnimationState {
                clip: clip.into(),
                looping: true,
                crossfade_ms,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(clip_index),
                glow: None,
            }
        }

        let mut reg = EntityRegistry::new();
        let store = store_with("smooth", smooth_interrupt_model());

        let mut states = HashMap::new();
        states.insert("A".to_string(), state("idle", 0.0, 0));
        states.insert("B".to_string(), state("walk", 200.0, 1));
        states.insert("C".to_string(), state("run", 100.0, 2));
        let mut anim = MeshAnimation::new(states, "A".into());

        let t2 = 1.1_f64;
        anim.current_state = "C".into();
        anim.previous_state = Some("B".into());
        anim.previous_entered_at = Some(1.0);
        anim.entered_at = Some(t2);
        anim.fade_source = FadeSourceKind::Snapshot;
        anim.interrupted_outgoing = Some(InterruptedOutgoing::Snapshot {
            tag: 1.0_f64.to_bits(),
        });

        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            MeshComponent {
                model: "smooth".into(),
                animation: Some(anim),
                origin_offset: Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            t2,
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("Mesh-only unavailable pose should degrade to the model derived bound");

        assert_eq!(hit.target, id);
        assert_eq!(
            hit.zone, None,
            "the reach-bound degrade carries no zone tag"
        );
    }

    /// AC: shooting a zone-bearing entity registers a hit only where the POSED
    /// capsules are. A ray through the limb's REST position misses; with the clip
    /// advanced so the limb moved, a ray through its POSED position hits. Sample
    /// time is driven directly via `anim_time`.
    #[test]
    fn posed_limb_hits_where_it_moved_not_at_rest() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        // Entity at the origin; the child leaf starts at the origin (rest) and
        // swings to world (5,0,0) at anim_time = 1.0.
        let id = spawn_zone_entity(&mut reg, "mob", Vec3::ZERO);

        // A ray straight down -Z through the POSED position x=5: a vertical line
        // at (5, 0, z) shooting toward -Z. At rest (t=0) the child is at the
        // origin → miss. Posed (t=1) the child is at (5,0,0) → hit.
        let origin = Vec3::new(5.0, 0.0, 10.0);
        let dir = Vec3::new(0.0, 0.0, -1.0);

        let at_rest = nearest_entity_hit(&reg, &store, 0.0, origin, dir, 100.0, 0.0);
        assert!(
            at_rest.is_none(),
            "a ray through the limb's POSED position misses while it is at REST"
        );

        let posed = nearest_entity_hit(&reg, &store, 1.0, origin, dir, 100.0, 0.0)
            .expect("the posed limb lies on the ray");
        assert_eq!(posed.target, id, "the zone entity is hit");
        assert_eq!(posed.zone.as_deref(), Some("hand"), "zone tag surfaced");
    }

    #[test]
    fn stateless_zone_entity_holds_rest_pose_when_clip_zero_moves() {
        // Regression: animation-free hit zones advanced clip zero while the
        // visible mesh and its socket attachments held the authored rest pose.
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        let id = spawn_zone_entity(&mut reg, "mob", Vec3::ZERO);
        reg.set_component(id, MeshComponent::stateless("mob".to_string()))
            .unwrap();

        let moving_clip_position = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(5.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        );
        assert!(
            moving_clip_position.is_none(),
            "stateless capsules must not advance clip zero",
        );

        let rest_position = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("stateless capsule remains at the authored rest position");
        assert_eq!(rest_position.zone.as_deref(), Some("hand"));
    }

    /// Regression: zoned skeletons with no clips are still hittable at their
    /// rest-pose joint positions. The ray is far from the origin, so a zero
    /// broad-phase box would reject before `pose_world_joints` falls back to rest.
    #[test]
    fn no_clip_zone_entity_hits_rest_pose_away_from_origin() {
        let mut reg = EntityRegistry::new();
        let store = store_with("static", static_rest_zone_model());
        let id = spawn_zone_entity(&mut reg, "static", Vec3::ZERO);

        let hit = nearest_entity_hit(
            &reg,
            &store,
            0.0,
            Vec3::new(4.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("rest-pose zone away from origin should pass broad phase and hit");

        assert_eq!(hit.target, id);
        assert_eq!(hit.zone.as_deref(), Some("hand"));
    }

    /// An ANIMATED zone entity poses through the shared `animate_entity`
    /// resolver: its current state's clip-local time (`anim_time - entered_at`)
    /// drives the limb. Entered at t=3, sampled at t=4 → clip-local 1.0 → child at
    /// x=5; a ray through x=5 hits while a ray through x=0 (the rest) misses.
    /// Exercises the `pose_from_params` single-clip path (no fade).
    #[test]
    fn animated_entity_poses_via_state_clip_local_time() {
        use postretro_entities::components::mesh::{
            AnimationState, InterruptPolicy, MeshAnimation,
        };

        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());

        // One looping state on clip index 0 (the swing clip), no crossfade.
        let mut states = HashMap::new();
        states.insert(
            "move".to_string(),
            AnimationState {
                clip: "swing".into(),
                looping: true,
                crossfade_ms: 0.0,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(0),
                glow: None,
            },
        );
        let mut anim = MeshAnimation::new(states, "move".into());
        anim.entered_at = Some(3.0); // resolved entry stamp

        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(
            id,
            MeshComponent {
                model: "mob".into(),
                animation: Some(anim),
                origin_offset: Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();

        let origin = Vec3::new(5.0, 0.0, 10.0);
        let dir = Vec3::new(0.0, 0.0, -1.0);

        // anim_time 3.0 → clip-local 0.0 → child at rest (origin) → miss at x=5.
        assert!(
            nearest_entity_hit(&reg, &store, 3.0, origin, dir, 100.0, 0.0).is_none(),
            "at the entry instant the limb is at rest; a ray through x=5 misses"
        );
        // anim_time 4.0 → clip-local 1.0 → child at x=5 → hit.
        let hit = nearest_entity_hit(&reg, &store, 4.0, origin, dir, 100.0, 0.0)
            .expect("the state-posed limb lies on the ray");
        assert_eq!(hit.target, id);
        assert_eq!(hit.zone.as_deref(), Some("hand"));
    }

    /// Regression: smooth-interrupt snapshot fades must pose capsules from the
    /// captured in-flight blend the renderer draws, not from the fallback clip.
    #[test]
    fn smooth_snapshot_fade_hits_captured_pose_not_fallback_clip() {
        use postretro_entities::components::mesh::{
            AnimationState, FadeSourceKind, InterruptPolicy, InterruptedOutgoing, MeshAnimation,
        };

        fn state(clip: &str, crossfade_ms: f32, clip_index: usize) -> AnimationState {
            AnimationState {
                clip: clip.into(),
                looping: true,
                crossfade_ms,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(clip_index),
                glow: None,
            }
        }

        let mut reg = EntityRegistry::new();
        let store = store_with("smooth", smooth_interrupt_model());

        let mut states = HashMap::new();
        states.insert("A".to_string(), state("idle", 0.0, 0));
        states.insert("B".to_string(), state("walk", 200.0, 1));
        states.insert("C".to_string(), state("run", 100.0, 2));
        let mut anim = MeshAnimation::new(states, "A".into());

        // A->B was halfway through when C smoothly interrupted at t=1.1.
        // The fade store holds S = blend(A@1.1, B@1.1, 0.5) = x=5, then C fades
        // from S. The snapshot fallback clip is B at x=10.
        let t2 = 1.1_f64;
        anim.current_state = "C".into();
        anim.previous_state = Some("B".into());
        anim.previous_entered_at = Some(1.0);
        anim.entered_at = Some(t2);
        anim.fade_source = FadeSourceKind::Snapshot;
        anim.interrupted_outgoing = Some(InterruptedOutgoing::Clip {
            state: "A".into(),
            entered_at: 0.0,
            rate: 1.0,
            rebase_time: Some(0.0),
            rebase_elapsed: 0.0,
        });

        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(
            id,
            MeshComponent {
                model: "smooth".into(),
                animation: Some(anim),
                origin_offset: Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();

        let dir = Vec3::new(0.0, 0.0, -1.0);
        let captured =
            nearest_entity_hit(&reg, &store, t2, Vec3::new(5.0, 0.0, 10.0), dir, 100.0, 0.0)
                .expect("snapshot-captured pose at x=5 should be hittable");
        assert_eq!(captured.target, id);
        assert_eq!(captured.zone.as_deref(), Some("core"));

        let fallback = nearest_entity_hit(
            &reg,
            &store,
            t2,
            Vec3::new(10.0, 0.0, 10.0),
            dir,
            100.0,
            0.0,
        );
        assert!(
            fallback.is_none(),
            "fallback clip pose at x=10 must not be used for smooth snapshot hits"
        );
    }

    /// Regression: a same-tick state switch leaves `entered_at` pending until the
    /// render-stage resolve pass. Hit zones must evaluate that pending stamp like
    /// render does: the start of the crossfade (`weight = 0`), not the new
    /// primary pose alone.
    #[test]
    fn pending_entry_stamp_samples_start_of_visible_crossfade() {
        use postretro_entities::components::mesh::{
            AnimationState, InterruptPolicy, MeshAnimation,
        };

        fn state(clip: &str, crossfade_ms: f32, clip_index: usize) -> AnimationState {
            AnimationState {
                clip: clip.into(),
                looping: true,
                crossfade_ms,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(clip_index),
                glow: None,
            }
        }

        let mut reg = EntityRegistry::new();
        let store = store_with("smooth", smooth_interrupt_model());

        let mut states = HashMap::new();
        states.insert("A".to_string(), state("idle", 0.0, 0));
        states.insert("B".to_string(), state("walk", 200.0, 1));
        let mut anim = MeshAnimation::new(states, "A".into());
        anim.current_state = "B".into();
        anim.previous_state = Some("A".into());
        anim.previous_entered_at = Some(0.0);
        anim.entered_at = None;

        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(
            id,
            MeshComponent {
                model: "smooth".into(),
                animation: Some(anim),
                origin_offset: Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();

        let dir = Vec3::new(0.0, 0.0, -1.0);
        let outgoing_pose = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(0.0, 0.0, 10.0),
            dir,
            100.0,
            0.0,
        )
        .expect("weight-0 crossfade still shows and hits the outgoing pose");
        assert_eq!(outgoing_pose.target, id);
        assert_eq!(outgoing_pose.zone.as_deref(), Some("core"));

        let new_primary_pose = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(10.0, 0.0, 10.0),
            dir,
            100.0,
            0.0,
        );
        assert!(
            new_primary_pose.is_none(),
            "pending stamp must not consume as the new primary-only pose"
        );
    }

    /// Regression: a CHAINED smooth interrupt (the interrupted fade's OUTGOING leg
    /// is itself a prior snapshot) cannot be reconstructed game-side — the capture
    /// references draw-only stored data — so the precise capsule pose is
    /// UNAVAILABLE. A zone-bearing entity that has an authored hitbox must then
    /// degrade to that AABB and stay hittable, not become fully unhittable for the
    /// crossfade window.
    #[test]
    fn chained_snapshot_interrupt_degrades_to_authored_aabb() {
        use postretro_entities::components::mesh::{
            AnimationState, FadeSourceKind, InterruptPolicy, InterruptedOutgoing, MeshAnimation,
        };

        fn state(clip: &str, crossfade_ms: f32, clip_index: usize) -> AnimationState {
            AnimationState {
                clip: clip.into(),
                looping: true,
                crossfade_ms,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(clip_index),
                glow: None,
            }
        }

        let mut reg = EntityRegistry::new();
        let store = store_with("smooth", smooth_interrupt_model());

        let mut states = HashMap::new();
        states.insert("A".to_string(), state("idle", 0.0, 0));
        states.insert("B".to_string(), state("walk", 200.0, 1));
        states.insert("C".to_string(), state("run", 100.0, 2));
        let mut anim = MeshAnimation::new(states, "A".into());

        // C smoothly interrupted an in-flight A->B fade at t2=1.1; the interrupted
        // fade's OUTGOING leg was ITSELF a prior snapshot, so the capture's
        // `outgoing` is a `FadeSource::Snapshot` the game side cannot resolve.
        let t2 = 1.1_f64;
        anim.current_state = "C".into();
        anim.previous_state = Some("B".into());
        anim.previous_entered_at = Some(1.0);
        anim.entered_at = Some(t2);
        anim.fade_source = FadeSourceKind::Snapshot;
        anim.interrupted_outgoing = Some(InterruptedOutgoing::Snapshot {
            tag: 1.0_f64.to_bits(),
        });

        // Entity at the origin with an authored hitbox on the ray. Absent the
        // degrade it takes the capsule path and, with the pose unavailable, would
        // return `None` (unhittable) — the game-feel regression this fix closes.
        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::splat(0.5),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(
            id,
            MeshComponent {
                model: "smooth".into(),
                animation: Some(anim),
                origin_offset: Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            t2,
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("chained snapshot interrupt degrades to the authored AABB and stays hittable");
        assert_eq!(hit.target, id);
        assert_eq!(hit.zone, None, "the AABB degrade carries no zone tag");
    }

    /// A degenerate static-identity zone model: one rest-only joint at the model
    /// origin, no usable animation channels, one tagged zone (default radius).
    /// `is_static_identity_zone` flags it, so a capsule MISS degrades to the
    /// coarse fallback.
    fn static_identity_zone_model() -> ModelHitZones {
        static_identity_zone_model_with_clips(vec![])
    }

    fn static_identity_zone_model_with_clips(clips: Vec<AnimationClip>) -> ModelHitZones {
        let skeleton = Skeleton {
            joints: vec![joint(None, RestLocal::default())],
        };
        let joint_zones = vec![zone("core", None)];
        let derived_bound = derive_bound(&skeleton, &clips, &joint_zones);
        ModelHitZones {
            skeleton: Arc::new(skeleton),
            clips: Arc::new(clips),
            joint_zones,
            sockets: HashMap::new(),
            derived_bound,
            legs: Vec::new(),
            pose_stack: Arc::new(PoseModifierStack::default()),
            action_mask: Default::default(),
            skinned: true,
        }
    }

    fn no_op_clip() -> AnimationClip {
        AnimationClip {
            name: "noop".into(),
            duration: 0.0,
            joints: vec![JointTracks::default()],
            travel_speed: None,
            events: Vec::new(),
        }
    }

    /// A zone-only enemy (NO authored hitbox) whose precise pose is UNAVAILABLE
    /// this query must still be shootable: absent an AABB, the facility degrades to
    /// the model's derived reach bound so a drawn zone-bearing enemy is never
    /// unhittable for the whole crossfade window. Reuses the chained-snapshot
    /// (Unavailable) setup, but with `hitbox: None`.
    #[test]
    fn zone_only_no_hitbox_unavailable_falls_back_to_derived_bound() {
        use postretro_entities::components::mesh::{
            AnimationState, FadeSourceKind, InterruptPolicy, InterruptedOutgoing, MeshAnimation,
        };

        fn state(clip: &str, crossfade_ms: f32, clip_index: usize) -> AnimationState {
            AnimationState {
                clip: clip.into(),
                looping: true,
                crossfade_ms,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(clip_index),
                glow: None,
            }
        }

        let mut reg = EntityRegistry::new();
        let store = store_with("smooth", smooth_interrupt_model());

        let mut states = HashMap::new();
        states.insert("A".to_string(), state("idle", 0.0, 0));
        states.insert("B".to_string(), state("walk", 200.0, 1));
        states.insert("C".to_string(), state("run", 100.0, 2));
        let mut anim = MeshAnimation::new(states, "A".into());

        // Same chained smooth interrupt as above → the game side cannot reconstruct
        // the capture → pose Unavailable.
        let t2 = 1.1_f64;
        anim.current_state = "C".into();
        anim.previous_state = Some("B".into());
        anim.previous_entered_at = Some(1.0);
        anim.entered_at = Some(t2);
        anim.fade_source = FadeSourceKind::Snapshot;
        anim.interrupted_outgoing = Some(InterruptedOutgoing::Snapshot {
            tag: 1.0_f64.to_bits(),
        });

        // NO authored hitbox: the only coarse fallback target is the derived bound.
        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(
            id,
            MeshComponent {
                model: "smooth".into(),
                animation: Some(anim),
                origin_offset: Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            t2,
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("a zone-only enemy with an unavailable pose degrades to its derived bound");
        assert_eq!(hit.target, id);
        assert_eq!(
            hit.zone, None,
            "the reach-bound degrade carries no zone tag"
        );
    }

    /// A static prop with a hitZone but no real rig (single identity joint, no
    /// clips) collapses its zones to a ~0.12 m ball at the origin. A shot that
    /// MISSES that ball must not be an authoritative miss: it degrades to the
    /// authored AABB (a superset) and still connects, carrying no zone tag.
    #[test]
    fn static_identity_prop_falls_back_to_authored_aabb_when_ball_missed() {
        let mut reg = EntityRegistry::new();
        let store = store_with("prop", static_identity_zone_model());

        // Entity at the origin with a 1 m authored hitbox; the origin ball is only
        // ~0.12 m. A -Z ray at x=0.5 misses the ball but strikes the AABB.
        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::splat(1.0),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(id, MeshComponent::stateless("prop".into()))
            .unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            0.0,
            Vec3::new(0.5, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("a static-identity origin-ball miss degrades to the authored AABB");
        assert_eq!(hit.target, id);
        assert_eq!(hit.zone, None, "the AABB degrade carries no zone tag");
        assert!(
            approx(hit.toi, 9.0),
            "near AABB face at z=1 → toi 9, got {}",
            hit.toi
        );
    }

    /// Regression: loader-preserved static/no-skin models can carry a
    /// zero-duration clip with no usable joint channels. That clip must not make
    /// the identity origin ball authoritative; a miss still degrades to the
    /// authored AABB.
    #[test]
    fn static_identity_prop_with_noop_clip_falls_back_to_authored_aabb_when_ball_missed() {
        let mut reg = EntityRegistry::new();
        let store = store_with(
            "prop",
            static_identity_zone_model_with_clips(vec![no_op_clip()]),
        );

        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::splat(1.0),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(id, MeshComponent::stateless("prop".into()))
            .unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            0.0,
            Vec3::new(0.5, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("a static-identity no-op-clip miss degrades to the authored AABB");
        assert_eq!(hit.target, id);
        assert_eq!(hit.zone, None, "the AABB degrade carries no zone tag");
        assert!(
            approx(hit.toi, 9.0),
            "near AABB face at z=1 -> toi 9, got {}",
            hit.toi
        );
    }

    /// The static-identity degrade is bounded to MISSES: a shot that actually
    /// strikes the origin ball still resolves as a normal capsule hit with its
    /// authored zone tag — the fallback never over-degrades a real hit.
    #[test]
    fn static_identity_prop_ball_hit_still_reports_zone() {
        let mut reg = EntityRegistry::new();
        let store = store_with("prop", static_identity_zone_model());

        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::splat(1.0),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(id, MeshComponent::stateless("prop".into()))
            .unwrap();

        // A -Z ray dead through the origin strikes the ~0.12 m ball.
        let hit = nearest_entity_hit(
            &reg,
            &store,
            0.0,
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("a ray through the origin strikes the zone ball");
        assert_eq!(hit.target, id);
        assert_eq!(
            hit.zone.as_deref(),
            Some("core"),
            "a real ball hit keeps its bone tag, not the coarse degrade"
        );
    }

    /// AC (pose-available authority): when the capsule pose is AVAILABLE and the
    /// ray misses every capsule, the result is a genuine miss — a zone-bearing
    /// posed model uses its capsules, never its coarse authored AABB. Even with a
    /// hitbox the ray WOULD strike, an available-pose miss must NOT fall back to
    /// the AABB (unlike the pose-unavailable degrade).
    #[test]
    fn posed_zone_miss_does_not_fall_back_to_authored_aabb() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());

        // A zone entity WITH a large authored hitbox the ray would strike if it
        // were ever consulted on the available-pose path.
        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::splat(4.0),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(id, clip_zero_animated_mesh("mob"))
            .unwrap();

        // Posed at t=1 the only capsule (child sphere) sits at (5,0,0), r=0.3. A -Z
        // ray at (2.5, 3.0) lies inside the broad bound AND inside the 4m hitbox,
        // but nowhere near the capsule → the pose is available, so the miss stands.
        let hit = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(2.5, 3.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        );
        assert!(
            hit.is_none(),
            "an available-pose capsule miss must NOT fall back to the authored AABB"
        );
    }

    /// AC (zones never desync from visuals): a LOOPING entity with a NON-ZERO
    /// per-instance phase poses its capsules at the PHASED clip-local time the
    /// renderer draws — NOT the un-phased (zero-phase) time. The facility folds in
    /// the SAME `instance_phase(seed, clip_duration)` the renderer's collector
    /// uses, so a ray through the phased limb position hits while a ray through the
    /// un-phased rest/zero-phase position misses.
    ///
    /// Setup: a looping state on the swing clip entered at t=0, sampled at
    /// anim_time=0 → elapsed 0, so `state_time == phase` and the child sits at
    /// `x = 5 * phase` (the clip ramps x from 0 at t=0 to 10 at t=2). Seed 0
    /// hashes to phase 0, so a single dummy spawn advances the real entity to a
    /// seed with a meaningful non-zero phase.
    #[test]
    fn looping_entity_poses_capsules_at_phased_time() {
        use postretro_entities::components::mesh::{
            AnimationState, InterruptPolicy, MeshAnimation,
        };

        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());

        // Burn entity id 0 (phase 0) so the real entity gets a seed whose
        // `instance_phase` is non-zero — the whole point of the test.
        let _dummy = reg.spawn(Transform::default());

        let mut states = HashMap::new();
        states.insert(
            "move".to_string(),
            AnimationState {
                clip: "swing".into(),
                looping: true,
                crossfade_ms: 0.0,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(0),
                glow: None,
            },
        );
        let mut anim = MeshAnimation::new(states, "move".into());
        anim.entered_at = Some(0.0); // entered at the clock origin → elapsed == 0

        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(
            id,
            MeshComponent {
                model: "mob".into(),
                animation: Some(anim),
                origin_offset: Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();

        // The SAME phase the renderer computes: seed = the raw EntityId, duration
        // = the current state's clip (the swing clip, duration 2.0). The child's
        // posed x at anim_time 0 is `5 * phase` (x = 10 * (state_time / 2)).
        let phase = instance_phase(id.to_raw(), 2.0);
        assert!(
            phase > 0.1,
            "the chosen seed must produce a meaningful non-zero phase, got {phase}"
        );
        let phased_x = 5.0 * phase;

        let dir = Vec3::new(0.0, 0.0, -1.0);

        // A ray through the PHASED limb position hits (the capsule tracks the
        // drawn pose, not the un-phased pose).
        let hit = nearest_entity_hit(
            &reg,
            &store,
            0.0,
            Vec3::new(phased_x, 0.0, 10.0),
            dir,
            100.0,
            0.0,
        )
        .expect("a ray through the PHASED limb position hits");
        assert_eq!(hit.target, id);
        assert_eq!(hit.zone.as_deref(), Some("hand"));
        // The reported impact sits at the phased x (within the sphere radius).
        assert!(
            approx(hit.point.x, phased_x) || (hit.point.x - phased_x).abs() < 0.3,
            "impact x {} tracks the phased limb x {phased_x}",
            hit.point.x
        );

        // A ray through the UN-PHASED (zero-phase) rest position x=0 MISSES: with
        // phase folded in, the limb is at `phased_x`, far (≥ ~0.5) from x=0, so a
        // facility that ignored phase (posing at clip-local 0) would wrongly hit
        // here. The miss proves the phase is actually applied.
        let unphased = nearest_entity_hit(
            &reg,
            &store,
            0.0,
            Vec3::new(0.0, 0.0, 10.0),
            dir,
            100.0,
            0.0,
        );
        assert!(
            unphased.is_none(),
            "a ray through the UN-PHASED rest position (x=0) must miss once phase \
             moves the limb to x={phased_x}"
        );
    }

    /// AC: a ray through a posed limb OUTSIDE an authored-hitbox-sized box still
    /// hits — the derived bound admits it, so an undersized reference box must
    /// not cause a silent miss. The posed limb at x=5 is far outside any small
    /// AABB centered on the entity, yet the derived bound (swept to x=5+radius)
    /// admits the broad phase and the capsule narrow-phase hits.
    #[test]
    fn posed_limb_outside_small_box_still_hits_via_derived_bound() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        spawn_zone_entity(&mut reg, "mob", Vec3::ZERO);

        // The derived bound must reach past x=5 (limb tip + radius); a 0.5m box
        // would not. Confirm the bound is wide.
        let bound = store
            .get(&ModelHandle::from("mob"))
            .unwrap()
            .derived_bound
            .unwrap();
        assert!(
            bound.max.x >= 5.0,
            "derived bound encloses the swept limb tip (x>=5), not a tiny box"
        );

        let hit = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(5.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("posed limb outside a small box is still hit");
        assert_eq!(hit.zone.as_deref(), Some("hand"));
    }

    #[test]
    fn zone_hit_uses_mesh_origin_offset_for_model_world_transform() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        let id = reg.spawn(Transform {
            position: Vec3::new(0.0, 0.8, 0.0),
            ..Transform::default()
        });
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        let mut mesh = clip_zero_animated_mesh("mob");
        mesh.origin_offset = Vec3::new(0.0, -0.8, 0.0);
        reg.set_component(id, mesh).unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(5.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("offset mesh hit zones should follow the rendered model origin");
        assert_eq!(hit.zone.as_deref(), Some("hand"));
    }

    /// AC (key two-phase correctness): a zone-bearing entity is never hit by a
    /// ray that passes INSIDE its broad-phase bound but OUTSIDE every capsule.
    /// The bound spans x∈[~-0.3, ~5.3]; a ray through x=2.5 (inside the bound)
    /// but on the +Y side, far from the thin capsule line, must miss.
    #[test]
    fn ray_inside_bound_outside_capsule_misses() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        spawn_zone_entity(&mut reg, "mob", Vec3::ZERO);

        // Posed at t=1: the only capsule is the child sphere at (5,0,0), r=0.3.
        // Aim a -Z ray at (2.5, 3.0, z): x=2.5 is inside the bound's X span, but
        // (2.5, 3.0) is nowhere near the sphere at (5,0,0) → narrow-phase miss.
        let inside_bound_x = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(2.5, 3.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        );
        assert!(
            inside_bound_x.is_none(),
            "inside the broad bound but outside every capsule must NOT hit"
        );
    }

    /// AC: nearest-of ordering across an AABB-only entity and a zone-bearing
    /// entity in one scene. A nearer zone capsule beats a farther AABB and vice
    /// versa; the chosen target/zone reflects the nearer contender.
    #[test]
    fn nearest_of_aabb_and_zone_entities() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());

        // Zone entity at the origin: posed (t=1) its hand sphere sits at (5,0,0).
        // Place the zone entity so the hand sphere is NEAR along a -Z ray at x=5.
        let zone_id = spawn_zone_entity(&mut reg, "mob", Vec3::ZERO);
        // AABB entity also on the x=5 line but FARTHER down -Z.
        let _aabb_far = spawn_aabb_entity(&mut reg, Vec3::new(5.0, 0.0, -20.0), Vec3::splat(1.0));

        let origin = Vec3::new(5.0, 0.0, 10.0);
        let dir = Vec3::new(0.0, 0.0, -1.0);

        // Hand sphere at z=0 (toi 10) is nearer than the AABB at z=-20 (toi 30).
        let hit = nearest_entity_hit(&reg, &store, 1.0, origin, dir, 100.0, 0.0)
            .expect("a contender lies on the ray");
        assert_eq!(
            hit.target, zone_id,
            "nearer zone capsule wins over the AABB"
        );
        assert_eq!(hit.zone.as_deref(), Some("hand"));

        // Now make the AABB nearer (z=5, toi 5) than the hand sphere (toi 10).
        let mut reg2 = EntityRegistry::new();
        let _zone = spawn_zone_entity(&mut reg2, "mob", Vec3::ZERO);
        let aabb_near = spawn_aabb_entity(&mut reg2, Vec3::new(5.0, 0.0, 5.0), Vec3::splat(0.5));
        let hit2 = nearest_entity_hit(&reg2, &store, 1.0, origin, dir, 100.0, 0.0)
            .expect("a contender lies on the ray");
        assert_eq!(hit2.target, aabb_near, "nearer AABB beats the farther zone");
        assert_eq!(hit2.zone, None, "an AABB hit reports no zone tag");
    }

    /// Regression: zero HP was treated as an engine-owned corpse state, which
    /// prevented authored downed/gib policies from receiving a later impact.
    #[test]
    fn zero_hp_zone_entity_remains_hittable_for_authored_lifecycle_policy() {
        let mut reg = EntityRegistry::new();
        let store = store_with("mob", swinging_limb_model());
        let id = spawn_zone_entity(&mut reg, "mob", Vec3::ZERO);
        let mut health = reg.get_component::<HealthComponent>(id).unwrap().clone();
        health.current = 0.0;
        reg.set_component(id, health).unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            1.0,
            Vec3::new(5.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -1.0),
            100.0,
            0.0,
        )
        .expect("a downed zero-HP entity remains targetable");
        assert_eq!(hit.target, id);
        assert_eq!(hit.zone.as_deref(), Some("hand"));
    }

    /// AC: an entity whose model has NO zone tags falls back to AABB behavior
    /// byte-identically — the facility routes it through the authored hitbox and
    /// never the capsule path. A model with no derived bound (no tags) plus a
    /// hitbox is hit exactly like today.
    #[test]
    fn no_zone_model_falls_back_to_authored_aabb() {
        let mut reg = EntityRegistry::new();
        // A model installed WITHOUT zone tags → no derived bound → AABB path.
        let skeleton = Skeleton {
            joints: vec![joint(None, RestLocal::default())],
        };
        let no_zone = ModelHitZones {
            skeleton: Arc::new(skeleton),
            clips: Arc::new(vec![]),
            joint_zones: vec![None],
            sockets: HashMap::new(),
            derived_bound: None,
            legs: Vec::new(),
            pose_stack: Arc::new(PoseModifierStack::default()),
            action_mask: Default::default(),
            skinned: true,
        };
        let store = store_with("plain", no_zone);

        // Entity carries BOTH the no-zone mesh and an authored hitbox.
        let id = reg.spawn(Transform {
            position: Vec3::new(0.0, 0.0, -4.0),
            ..Transform::default()
        });
        reg.set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::splat(0.5),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: std::collections::HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
        reg.set_component(id, MeshComponent::stateless("plain".into()))
            .unwrap();

        let hit = nearest_entity_hit(
            &reg,
            &store,
            0.0,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -1.0),
            10.0,
            0.0,
        )
        .expect("the authored AABB is hit on the ray");
        assert_eq!(hit.target, id);
        assert_eq!(hit.zone, None, "AABB fallback carries no zone tag");
        assert!(approx(hit.toi, 3.5), "near face at z = -3.5");
    }

    // --- Relocated AABB slab unit tests (moved from the weapon module) -------

    #[test]
    fn ray_aabb_slab_hits_box_dead_ahead() {
        let (toi, normal) = ray_aabb_slab(
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(-0.5, -0.5, -3.5),
            Vec3::new(0.5, 0.5, -2.5),
            10.0,
        )
        .expect("ray should hit the box");
        assert!(approx(toi, 2.5), "entry toi is the near face distance");
        assert!((normal - Vec3::new(0.0, 0.0, 1.0)).length() < FACILITY_EPS);
    }

    #[test]
    fn ray_aabb_slab_misses_off_axis_box() {
        assert!(
            ray_aabb_slab(
                Vec3::ZERO,
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(2.5, -0.5, -3.5),
                Vec3::new(3.5, 0.5, -2.5),
                10.0,
            )
            .is_none()
        );
    }

    #[test]
    fn ray_aabb_slab_rejects_box_behind_origin() {
        assert!(
            ray_aabb_slab(
                Vec3::ZERO,
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(-0.5, -0.5, 2.5),
                Vec3::new(0.5, 0.5, 3.5),
                10.0,
            )
            .is_none()
        );
    }

    #[test]
    fn ray_aabb_slab_rejects_box_beyond_range() {
        let min = Vec3::new(-0.5, -0.5, -8.5);
        let max = Vec3::new(0.5, 0.5, -7.5);
        assert!(ray_aabb_slab(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), min, max, 5.0).is_none());
        assert!(ray_aabb_slab(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), min, max, 10.0).is_some());
    }

    #[test]
    fn ray_aabb_slab_face_normal_tracks_struck_side() {
        let (toi, normal) = ray_aabb_slab(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.5, -0.5, -0.5),
            Vec3::new(3.5, 0.5, 0.5),
            10.0,
        )
        .expect("ray should hit the box");
        assert!(approx(toi, 2.5));
        assert!((normal - Vec3::new(-1.0, 0.0, 0.0)).length() < FACILITY_EPS);
    }

    // --- unknown_zone_multiplier_tags: the level-load cross-check ------------

    #[test]
    fn unknown_zone_tags_reports_declared_tags_absent_from_model() {
        let zones = vec![zone("head", None), None, zone("torso", None)];
        let unknown = unknown_zone_multiplier_tags(["head", "leg", "torso", "tail"], &zones);
        assert_eq!(
            unknown,
            vec!["leg".to_string(), "tail".to_string()],
            "only tags absent from the model are returned, sorted"
        );
    }

    #[test]
    fn unknown_zone_tags_empty_when_all_declared_tags_exist() {
        let zones = vec![zone("head", None), zone("torso", None)];
        let unknown = unknown_zone_multiplier_tags(["head", "torso"], &zones);
        assert!(unknown.is_empty());
    }

    #[test]
    fn unknown_zone_tags_all_unknown_for_model_without_zones() {
        // An AABB-only model (or a failed load) carries no zones: every declared
        // tag is unknown.
        let unknown = unknown_zone_multiplier_tags(["head", "leg"], &[]);
        assert_eq!(unknown, vec!["head".to_string(), "leg".to_string()]);
    }

    // Hit zones read the same loop phase as the renderer and the clip
    // clock: 0 for a repeating release's state, the drawn phase otherwise.
    #[test]
    fn a_repeating_release_state_poses_at_phase_zero_and_other_loops_keep_theirs() {
        use postretro_entities::components::mesh::{
            AnimationState, InterruptPolicy, MeshAnimation, ZeroPhaseStates,
        };
        let state = AnimationState {
            clip: "swing".into(),
            looping: true,
            crossfade_ms: 0.0,
            interrupt: InterruptPolicy::Smooth,
            travel_speed: None,
            max_playback_rate: None,
            scale_with_speed: true,
            playback_rate: None,
            clip_index: Some(0),
            glow: None,
        };
        let states = HashMap::from([
            ("jab_quick".to_string(), state.clone()),
            ("walk".to_string(), state),
        ]);
        let clips = vec![AnimationClip {
            name: "swing".into(),
            duration: 2.0,
            joints: Vec::new(),
            travel_speed: None,
            events: Vec::new(),
        }];
        let seed = (1..64)
            .find(|&seed| instance_phase(seed, 2.0) > 0.1)
            .expect("some seed draws a non-zero phase");
        let mut anim = MeshAnimation::new(states, "jab_quick".into())
            .with_zero_phase_states(ZeroPhaseStates::of(["jab_quick"]));
        assert_eq!(current_state_phase(&anim, &clips, seed), 0.0);
        anim.current_state = "walk".into();
        assert_eq!(
            current_state_phase(&anim, &clips, seed),
            instance_phase(seed, 2.0)
        );
    }
}
