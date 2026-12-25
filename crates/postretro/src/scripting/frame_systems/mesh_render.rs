// Mesh render collector: walks MeshComponent entities and gathers per-instance
// skinned-draw inputs (model handle + interpolated transform) for the renderer.
// See: context/lib/entity_model.md §5 · context/lib/rendering_pipeline.md §9

use std::collections::HashMap;

use super::action_layer;
use super::attachments::{self, HolderPose, SocketPoseResolver};
use super::hit_zones::HitZoneStore;
use super::mesh_anim::{self, MeshClipTables};
use crate::model_glow::ModelGlow;
use postretro_entities::registry::{ComponentKind, ComponentValue, EntityRegistry};
use postretro_level_loader::LevelWorld;
use postretro_model::ModelHandle;
use postretro_model::fade_store::{FadeOwner, FadePoseStore};
use postretro_model::sample_params::{FadeCaptures, MeshSampleParams};
use postretro_render_cpu::mesh_instances::{
    MeshInstanceInput, MeshPaletteCacheKey, MeshPresentation, MirrorReach,
};
use postretro_render_cpu::mesh_pass::{locate_mesh_cell, mesh_visible_in_cell};
use postretro_render_cpu::model_glow::PresentedGlow;
use postretro_render_data::cone_frustum::Aabb;
use postretro_render_data::influence::LightInfluence;
use postretro_visibility::VisibleCells;

/// Animation time-slicing distance thresholds + per-bucket resample strides.
/// DISTANT skinned instances re-sample their pose every Nth frame and re-upload a
/// cached palette on the skipped frames, trading pose freshness for CPU sampling
/// cost. Off-screen instances already cost nothing (culled before planning); this
/// cuts the steady-state per-instance sample rate for the ones that are visible
/// but far.
///
/// TUNABLE, not a contract: the ~20 m / ~40 m split and the 1 / 2 / 4 strides are
/// picked so a near monster stays frame-fresh while a distant crowd de-syncs its
/// sampling. Adjust against the camera FOV and the representative wave size; the
/// acceptance test pins the *shape* (near every frame, far at stride) and
/// survives a retune of the exact numbers.
const RESAMPLE_NEAR_DISTANCE: f32 = 20.0;
/// Upper distance threshold (meters): beyond this an instance falls in the
/// farthest bucket ([`RESAMPLE_STRIDE_FAR`]). TUNABLE — see
/// [`RESAMPLE_NEAR_DISTANCE`].
const RESAMPLE_FAR_DISTANCE: f32 = 40.0;
/// Near bucket (`distance <= RESAMPLE_NEAR_DISTANCE`): resample every frame —
/// stride 1 means the modulo test is always true.
const RESAMPLE_STRIDE_NEAR: u64 = 1;
/// Mid bucket (`RESAMPLE_NEAR_DISTANCE < distance <= RESAMPLE_FAR_DISTANCE`):
/// resample every 2nd frame. TUNABLE — see [`RESAMPLE_NEAR_DISTANCE`].
const RESAMPLE_STRIDE_MID: u64 = 2;
/// Far bucket (`distance > RESAMPLE_FAR_DISTANCE`): resample every 4th frame.
/// TUNABLE — see [`RESAMPLE_NEAR_DISTANCE`].
const RESAMPLE_STRIDE_FAR: u64 = 4;

/// The resample stride (in frames) for an instance at `distance` meters from the
/// camera. A larger stride means a lower re-sample rate (more cached re-uploads).
/// Pure data logic — the bucketing half of the time-slicing decision, factored
/// out so a collector unit test asserts the near/mid/far rates without a device.
fn resample_stride(distance: f32) -> u64 {
    if distance <= RESAMPLE_NEAR_DISTANCE {
        RESAMPLE_STRIDE_NEAR
    } else if distance <= RESAMPLE_FAR_DISTANCE {
        RESAMPLE_STRIDE_MID
    } else {
        RESAMPLE_STRIDE_FAR
    }
}

/// Whether an instance re-samples its pose this frame (time-slicing).
/// `force` short-circuits the stride test (a just-changed state or an active
/// crossfade must resample so the transition is never frozen on a skipped frame).
/// Otherwise the per-entity phase `(frame_index + seed) % stride == 0` decides:
/// folding `seed` in de-syncs distant instances so a far crowd does not resample
/// in lock-step. Stride 1 (near bucket) makes the modulo always true → every
/// frame. Pure data logic; the renderer-side cache may still upgrade a `false` to
/// a resample on a cache miss.
pub(super) fn should_resample(distance: f32, frame_index: u64, seed: u32, force: bool) -> bool {
    if force {
        return true;
    }
    let stride = resample_stride(distance);
    (frame_index.wrapping_add(seed as u64)).is_multiple_of(stride)
}

/// Per-frame scratch state for the skinned-mesh render path. Owned by the game
/// layer (not the renderer) so the wgpu boundary stays inside `MeshPass` —
/// mirrors `ParticleRenderCollector`'s ownership split.
///
/// Runs in the render-frame collection sub-stage (NOT the game-logic tick): it
/// reads the registry's presentation surface + the world + this frame's visible-cell set, applies the
/// pure `mesh_pass` cell cull, and emits per-instance draw inputs
/// (model handle + interpolated world transform). Forward visibility, dynamic
/// shadow eligibility, and promoted-static relevance remain distinct. Explicit
/// shadow-only instances stay eligible for dynamic depth even outside camera PVS;
/// other off-PVS instances are retained only for selected static lights. It never touches wgpu — the
/// renderer consumes [`instances`] and owns the GPU upload + draw recording.
///
/// [`instances`]: MeshRenderCollector::instances
pub(crate) struct MeshRenderCollector {
    /// Per-frame instance list: surviving `MeshInstanceInput` values — each
    /// carrying a model handle, interpolated world transform, resolved sample
    /// params (`MeshSampleParams`), and a resample flag. Cleared + refilled each
    /// collection so capacity carries across frames.
    instances: Vec<MeshInstanceInput>,
    /// Monotonic frame index, bumped once per collection. Drives the per-bucket
    /// resample stride phase (`(frame_index + seed) % stride`). Owned here so the
    /// time-slicing decision stays entirely game-side and testable without
    /// threading a counter through the render loop. `wrapping`-incremented; the
    /// modulo phase is unaffected by the eventual wrap.
    frame_index: u64,
    /// Per-entity last-seen state fingerprint (the entered-state stamp bits),
    /// keyed by entity seed. A change between frames means the entity (re)entered
    /// a state this frame, which forces a resample so the transition is never
    /// frozen on a skipped frame. Bounded by the live animated-entity count;
    /// entries absent from a frame drop so it never grows past the active set.
    last_state: HashMap<u32, u64>,
    /// Scratch for the rebuilt `last_state` map each frame — swapped with
    /// `last_state` so a steady-state frame reuses both allocations (no per-frame
    /// map churn).
    last_state_scratch: HashMap<u32, u64>,
    /// Count of instances that resampled this frame (the time-slicing metric).
    /// Tallied at the bucketing decision — the game-side counter a collector unit
    /// test asserts the reduced rate against without a GPU device.
    resample_count: u32,
    /// Reused modifier-applied world-pose buffer for skinned socket bindings.
    /// One holder fills it once and all of that holder's skinned attachments read
    /// their matrices from the same sample.
    attachment_world_pose: Vec<glam::Mat4>,
    /// Persistent path-to-handle cache for attachment draw inputs. ModelHandle
    /// paths are interned here so steady-state collection does not allocate.
    attachment_model_handles: HashMap<String, ModelHandle>,
    /// Persistent path-to-handle cache for the first-person weapon presentation.
    /// This stays separate from attachment handles because a viewmodel is never a
    /// holder attachment and must enter the planner's dedicated plan.
    viewmodel_model_handles: HashMap<String, ModelHandle>,
}

/// The cells one collection culls against: the main view's, and the planar
/// mirror's on a frame it draws.
#[derive(Clone, Copy)]
struct CullViews<'a> {
    main: &'a VisibleCells,
    mirror: Option<&'a VisibleCells>,
}

impl CullViews<'_> {
    /// Whether the main view's cells, and the mirror's when `with_mirror`,
    /// hold the model at world transform `model`, located by
    /// `mesh_pass::locate_mesh_cell`. One location serves both views, and none
    /// runs when neither tested view culls by cell.
    fn reach(&self, world: &LevelWorld, model: &glam::Mat4, with_mirror: bool) -> (bool, bool) {
        let mirror = self.mirror.filter(|_| with_mirror);
        let culls = |cells: &VisibleCells| matches!(cells, VisibleCells::Culled(_));
        if !culls(self.main) && !mirror.is_some_and(culls) {
            return (true, mirror.is_some());
        }
        let cell = locate_mesh_cell(world, model);
        (
            mesh_visible_in_cell(self.main, cell),
            mirror.is_some_and(|mirror| mesh_visible_in_cell(mirror, cell)),
        )
    }
}

impl MeshRenderCollector {
    pub(crate) fn new() -> Self {
        Self {
            instances: Vec::new(),
            frame_index: 0,
            last_state: HashMap::new(),
            last_state_scratch: HashMap::new(),
            resample_count: 0,
            attachment_world_pose: Vec::new(),
            attachment_model_handles: HashMap::new(),
            viewmodel_model_handles: HashMap::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.instances.clear();
        self.last_state.clear();
        self.last_state_scratch.clear();
        self.resample_count = 0;
        self.attachment_world_pose.clear();
        self.attachment_model_handles.clear();
        self.viewmodel_model_handles.clear();
    }

    /// Walk `ComponentKind::Mesh` entities, cull each against the frame's
    /// visible set, and emit the survivors' draw inputs (handle, interpolated
    /// transform, resolved sample params).
    ///
    /// Clears the instance list first (reusing capacity), then for each mesh
    /// entity: read-borrows its `MeshComponent` (the model handle + optional
    /// animation state) and its `Transform`. The cull tests the entity's
    /// **current-tick** rendered model origin (`Transform.position +
    /// MeshComponent.origin_offset`), lifted off the floor its feet stand on
    /// (`mesh_pass::locate_mesh_cell`), via the pure `mesh_pass` cell cull;
    /// survivors emit their **interpolated** transform (the registry's
    /// interpolated-transform accessor at the frame `alpha`, the same alpha the
    /// player camera reads from `frame_timing`) plus that same origin offset so
    /// the model renders smoothly between ticks.
    ///
    /// Animation: `anim_time` is the accumulated game-layer animation clock
    /// (`frame_dt × time_scale`); `tables` is the level-load clip table set. For
    /// an animated entity the collector resolves its current/previous states into
    /// per-instance `MeshSampleParams` (clip-local times, crossfade weight,
    /// snapshot fade), and has `fades` capture the pose an interrupted fade goes
    /// on from before anything is placed on the entity. A stateless `prop_mesh`
    /// entity (no animation block) explicitly selects the model's authored rest
    /// pose.
    ///
    /// The per-instance phase seed is the raw `EntityId`, folded into a
    /// deterministic phase offset so a spawned wave does not animate lock-step
    /// (looping states only — one-shot states play from entry, no phase). It also
    /// keys the entity's captured fades.
    ///
    /// Animation time-slicing: `camera_pos` is this frame's camera eye
    /// position. Each survivor's distance to it picks a resample stride bucket
    /// ([`resample_stride`]); the per-entity phase `(frame_index + seed) % stride`
    /// then decides whether the instance re-samples this frame. A state change
    /// (entered-stamp fingerprint moved) or an active crossfade FORCES a resample
    /// so a transition is never frozen on a skipped frame. The per-frame resample
    /// tally is exposed via [`resample_count`] (the game-side acceptance metric).
    ///
    /// [`instances`]: MeshRenderCollector::instances
    /// [`resample_count`]: MeshRenderCollector::resample_count
    ///
    /// Test entry, with no model data to place a mount or capture a fade by.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn collect(
        &mut self,
        registry: &EntityRegistry,
        world: &LevelWorld,
        visible: &VisibleCells,
        alpha: f32,
        anim_time: f64,
        tables: &MeshClipTables,
        camera_pos: glam::Vec3,
    ) {
        let socket_poses = SocketPoseResolver::empty();
        self.collect_inner(
            registry,
            world,
            CullViews {
                main: visible,
                mirror: None,
            },
            alpha,
            anim_time,
            tables,
            &socket_poses,
            &mut FadePoseStore::default(),
            camera_pos,
            &ModelGlow::default(),
            |_| false,
        );
    }

    /// Test entry, with no mirror and no fade held from an earlier frame:
    /// [`Self::collect_with_mirror`] with `None` and an empty store.
    /// The frame loop and capture collect through that method directly.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn collect_with_hit_zones(
        &mut self,
        registry: &EntityRegistry,
        world: &LevelWorld,
        visible: &VisibleCells,
        alpha: f32,
        anim_time: f64,
        tables: &MeshClipTables,
        camera_pos: glam::Vec3,
        hit_zones: &HitZoneStore,
    ) {
        self.collect_with_mirror(
            registry,
            world,
            visible,
            None,
            alpha,
            anim_time,
            tables,
            camera_pos,
            hit_zones,
            &mut FadePoseStore::default(),
            &ModelGlow::default(),
        );
    }

    /// Production collect path, with the planar mirror's visible cells
    /// (`rendering_pipeline.md` §7.3a), `None` on a frame with no mirror.
    /// `visible` stays the main view's: it alone decides forward draws and
    /// shadow casting. The mirror's cells add [`MirrorReach`]: an instance in
    /// them is drawn by the mirror, and one no main-view rule reaches is
    /// collected for the mirror alone, ranked after every main-view admission.
    ///
    /// Precise skeletal hit zones force a palette resample every visible
    /// frame to align presentation animation timing with authoritative
    /// capsule samples. A non-empty pose stack also forces a resample because
    /// its presentation inputs may change independently of animation timing.
    /// Pose modifiers intentionally leave authoritative capsules unmodified.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn collect_with_mirror(
        &mut self,
        registry: &EntityRegistry,
        world: &LevelWorld,
        visible: &VisibleCells,
        mirror: Option<&VisibleCells>,
        alpha: f32,
        anim_time: f64,
        tables: &MeshClipTables,
        camera_pos: glam::Vec3,
        hit_zones: &HitZoneStore,
        fades: &mut FadePoseStore,
        glows: &ModelGlow,
    ) {
        let socket_poses = SocketPoseResolver::new(hit_zones);
        self.collect_inner(
            registry,
            world,
            CullViews {
                main: visible,
                mirror,
            },
            alpha,
            anim_time,
            tables,
            &socket_poses,
            fades,
            camera_pos,
            glows,
            |handle| hit_zones.has_precise_zones(handle) || hit_zones.has_pose_modifiers(handle),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_inner(
        &mut self,
        registry: &EntityRegistry,
        world: &LevelWorld,
        views: CullViews<'_>,
        alpha: f32,
        anim_time: f64,
        tables: &MeshClipTables,
        socket_poses: &SocketPoseResolver<'_>,
        fades: &mut FadePoseStore,
        camera_pos: glam::Vec3,
        glows: &ModelGlow,
        force_resample_model: impl Fn(&ModelHandle) -> bool,
    ) {
        self.instances.clear();
        // Rebuild the last-state map into the scratch so entries absent this
        // frame (despawned / culled-out entities) drop — bounding it by the live
        // animated-entity count. Swapped back at the end; both allocations carry.
        self.last_state_scratch.clear();
        self.resample_count = 0;
        let frame_index = self.frame_index;
        // Every read goes through the presentation surface, so an undrawn
        // entity draws no body, shadow or mirror copy, and its attachments
        // (emitted after their holder) are skipped with it.
        let surface = registry.presentation();

        for (id, value) in surface.iter_with_kind(ComponentKind::Mesh) {
            let ComponentValue::Mesh(mesh) = value else {
                continue;
            };
            // Cull on the CURRENT-TICK rendered model transform (stable per-tick
            // visibility), not the sub-tick interpolated one, located just above
            // its origin (`mesh_pass::locate_mesh_cell`). The transform must
            // include the same MeshComponent origin offset applied to the emitted
            // instance transform so visibility classifies the model downstream
            // forward/shadow consumers draw.
            let Ok(current) = surface.transform(id) else {
                continue;
            };
            let current_model_position = current.position + mesh.origin_offset;
            let current_presentation_rotation = mesh.presentation_rotation(current.rotation);
            let current_model_transform = glam::Mat4::from_scale_rotation_translation(
                current.scale,
                current_presentation_rotation,
                current_model_position,
            );
            // A shadow-only body never draws in the main view's colour, but the
            // planar mirror reflects it like any world mesh.
            let (portal_visible, mirror_visible) =
                views.reach(world, &current_model_transform, true);
            let forward_visible = portal_visible && !mesh.shadow_only;
            let dynamic_shadow_visible = portal_visible || mesh.shadow_only;
            let handle = ModelHandle::from(mesh.model.clone());
            let current_model_bounds = tables
                .model_bounds(&handle)
                .transformed(&current_model_transform);
            let selected_static_shadow_relevant =
                selected_static_shadow_light_reaches_bounds(world, &current_model_bounds);
            // Any main-view reach, shadow casting included, makes the mirror's
            // draw a shared one; only an instance no main-view rule keeps is
            // mirror-only.
            let main_reach = dynamic_shadow_visible || selected_static_shadow_relevant;
            if !main_reach && !mirror_visible {
                continue;
            }
            let mirror = MirrorReach::from_reaches(main_reach, mirror_visible);
            // Draw at the interpolated transform (smooth between ticks). Fall
            // back to the current transform if the interpolated read fails (a
            // stale id is not expected mid-iteration, but never fail the frame).
            let transform = surface.interpolated_transform(id, alpha).unwrap_or(current);

            let seed = id.to_raw();
            let (sample, captures) =
                resolve_sample(mesh.animation.as_ref(), &handle, tables, anim_time, seed);
            let fade_owner = FadeOwner::Entity(seed);
            fades.collect(fade_owner, &sample, &captures, socket_poses.posed(&handle));

            // Time-slicing decision. Distance from the CURRENT-TICK rendered
            // model origin (stable per tick, like the cull). For an
            // ANIMATED entity a state change this frame (entered-stamp
            // fingerprint moved vs. last frame) OR an active crossfade forces a
            // resample so the transition is never frozen. A STATELESS entity has
            // no state to change — it follows pure stride bucketing and is never
            // tracked, keeping `last_state` bounded by the animated-entity count.
            let state_changed = match state_fingerprint(mesh.animation.as_ref()) {
                Some(fingerprint) => {
                    let changed = self.last_state.get(&seed) != Some(&fingerprint);
                    self.last_state_scratch.insert(seed, fingerprint);
                    changed
                }
                None => false,
            };
            let holder_transform = glam::Mat4::from_scale_rotation_translation(
                transform.scale,
                mesh.presentation_rotation(transform.rotation),
                transform.position + mesh.origin_offset,
            );
            let holder_index = self.instances.len();
            self.instances.push(MeshInstanceInput {
                model: handle.clone(),
                transform: holder_transform,
                shadow_bias_scale: mesh.shadow_bias_scale,
                fade_owner,
                palette_cache_key: MeshPaletteCacheKey::Entity(seed),
                sample,
                pose_inputs: mesh.pose_inputs,
                // Attachments are emitted next and report whether this holder
                // has a skinned socket. Fill the final decision afterward so
                // the holder remains immediately before its attachments.
                resample: false,
                forward_visible,
                dynamic_shadow_visible,
                mirror,
                glow: glows.body(id),
                presentation: MeshPresentation::World,
            });
            let has_skinned_attachment = attachments::emit_for_holder(
                &mut self.instances,
                &mut self.attachment_world_pose,
                &mut self.attachment_model_handles,
                socket_poses,
                HolderPose {
                    model: &handle,
                    sample,
                    pose_inputs: mesh.pose_inputs,
                    owner: fade_owner,
                    fades,
                },
                holder_transform,
                mesh.shadow_bias_scale,
                seed,
                forward_visible,
                dynamic_shadow_visible,
                mirror,
                &mesh.attachments,
                |index| glows.mount(id, index),
            );
            let force = state_changed
                || sample.fade.is_some()
                || captures != FadeCaptures::default()
                || has_skinned_attachment
                || force_resample_model(&handle);
            let distance = current_model_position.distance(camera_pos);
            let resample = should_resample(distance, frame_index, seed, force);
            if resample {
                self.resample_count += 1;
            }
            self.instances[holder_index].resample = resample;
        }

        // Swap the rebuilt map in (the old one becomes next frame's scratch) and
        // advance the frame phase. `wrapping_add` so the modulo phase keeps going
        // past `u64::MAX` without a panic.
        std::mem::swap(&mut self.last_state, &mut self.last_state_scratch);
        self.frame_index = self.frame_index.wrapping_add(1);
    }

    /// The per-instance draw inputs to plan this frame (cull already applied).
    pub(crate) fn instances(&self) -> &[MeshInstanceInput] {
        &self.instances
    }

    /// Append the local weapon's world-space presentation after world collection.
    /// The caller owns camera/view-feel composition, camera-to-world conversion,
    /// and descriptor lookup; this collector only carries the finished transform
    /// across the renderer boundary.
    /// A viewmodel deliberately has no attachments, no world cull, and no shadow
    /// relevance: planner partitioning keeps it out of every depth plan.
    pub(crate) fn collect_viewmodel(
        &mut self,
        model: &str,
        transform: glam::Mat4,
        weapon_seed: u32,
        glow: Option<PresentedGlow>,
    ) {
        let handle = if let Some(handle) = self.viewmodel_model_handles.get(model) {
            handle.clone()
        } else {
            let handle = ModelHandle::from(model);
            self.viewmodel_model_handles
                .insert(model.to_owned(), handle.clone());
            handle
        };
        self.instances.push(MeshInstanceInput {
            model: handle,
            transform,
            shadow_bias_scale: 1.0,
            fade_owner: FadeOwner::Viewmodel(weapon_seed),
            // A connected client seeds with its pawn id until its inventory
            // holds a weapon entity. Keep the viewmodel in a distinct cache-key
            // namespace so it cannot alias the body palette.
            palette_cache_key: MeshPaletteCacheKey::Attachment {
                holder: weapon_seed,
                attachment_index: usize::MAX,
            },
            sample: MeshSampleParams::rigid(),
            pose_inputs: None,
            resample: false,
            forward_visible: true,
            dynamic_shadow_visible: false,
            // The viewmodel never draws in the mirror (`rendering_pipeline.md`
            // §7.3a Content).
            mirror: MirrorReach::Hidden,
            glow,
            presentation: MeshPresentation::Viewmodel,
        });
    }

    /// Count of instances that resampled their pose this frame. The
    /// game-side acceptance metric: near instances tally every frame, far ones at
    /// the bucket stride, and a state-changing / crossfading distant instance is
    /// counted on the frame it transitions. Reset at the top of each collection.
    ///
    /// The metric's only in-engine consumer today is the time-slicing acceptance
    /// test; `allow(dead_code)` off the test build until a diagnostics overlay
    /// surfaces it (the `state_elapsed` precedent).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn resample_count(&self) -> u32 {
        self.resample_count
    }
}

fn selected_static_shadow_light_reaches_bounds(world: &LevelWorld, bounds: &Aabb) -> bool {
    world.entity_shadow_lights().iter().any(|&light_index| {
        let influence = world
            .light_influences
            .get(light_index as usize)
            .cloned()
            .or_else(|| influence_from_light(world.lights.get(light_index as usize)));
        let Some(influence) = influence else {
            return false;
        };
        let closest = influence.center.clamp(bounds.min, bounds.max);
        closest.distance_squared(influence.center) <= influence.radius.max(0.0).powi(2)
    })
}

fn influence_from_light(
    light: Option<&postretro_level_loader::MapLight>,
) -> Option<LightInfluence> {
    let light = light?;
    Some(LightInfluence {
        center: glam::Vec3::new(
            light.origin[0] as f32,
            light.origin[1] as f32,
            light.origin[2] as f32,
        ),
        radius: light.falloff_range,
    })
}

/// The state fingerprint for an animated entity: its current entered-state stamp
/// bits (a pending stamp reads `0`), or `None` for a STATELESS entity (no
/// animation block — nothing to change, so it is never tracked and never forces a
/// resample). A change between frames means the entity (re)entered a state — the
/// signal that forces a resample. The current state name does not need hashing
/// in: a switch always moves the entered stamp (the resolve pass restamps on
/// entry), so the stamp bits alone capture a (re)entry. A playing action mixes in
/// its own blend, so the body resamples as it advances and when it ends.
pub(super) fn state_fingerprint(
    animation: Option<&postretro_entities::components::mesh::MeshAnimation>,
) -> Option<u64> {
    animation.map(|anim| {
        let entered = anim.entered_at.map(|t| t.to_bits()).unwrap_or(0);
        action_layer::fingerprint(entered, anim.action)
    })
}

/// Resolve one entity's sample params, and what its interrupted fades capture.
///
/// Stateless (`animation == None`) entities explicitly select the authored rest
/// pose. They never sample clip zero implicitly.
///
/// Animated, with a clip table: delegate to [`mesh_anim::animate_entity`], which
/// computes clip-local times, the crossfade weight, the snapshot fade, and the
/// `"smooth"`-interrupt capture instruction. If the current state is unresolved
/// (no usable clip) the entity falls back to the legacy clip-zero sample so it
/// still renders rather than vanishing. Either way the entity's action layer rides
/// along, over whichever base sample was chosen.
pub(super) fn resolve_sample(
    animation: Option<&postretro_entities::components::mesh::MeshAnimation>,
    handle: &ModelHandle,
    tables: &MeshClipTables,
    anim_time: f64,
    seed: u32,
) -> (MeshSampleParams, FadeCaptures) {
    let Some(anim) = animation else {
        return (MeshSampleParams::rest(), FadeCaptures::default());
    };
    let action_capture = action_layer::capture(anim.action);

    let table = tables.get(handle);

    // Animated entity with a resolved clip table → state-driven sampling.
    if let Some(table) = table {
        // Per-instance phase from the CURRENT state's clip duration so a looping
        // wave de-syncs; one-shot states ignore it inside `animate_entity`.
        let phase = current_state_phase(anim, table, seed);
        if let Some(result) = mesh_anim::animate_entity(anim, anim_time, phase) {
            let sample = MeshSampleParams {
                action: action_layer::sample(anim.action),
                ..result.sample
            };
            let captures = FadeCaptures {
                base: result.capture,
                action: action_capture,
            };
            return (sample, captures);
        }
    }

    // Animated but unresolved / un-uploaded: legacy fallback. The primary clip
    // is index 0; phase folds in against its duration (0 if uncached).
    let duration = table.and_then(|t| t.duration(0)).unwrap_or(0.0);
    let phase = postretro_model::sample_params::instance_phase(seed, duration);
    let sample = MeshSampleParams {
        action: action_layer::sample(anim.action),
        ..MeshSampleParams::stateless(anim_time as f32 + phase)
    };
    let captures = FadeCaptures {
        base: None,
        action: action_capture,
    };
    (sample, captures)
}

/// The per-instance phase offset for an entity's current animation state,
/// derived from its clip duration (looping de-sync). A state with no resolved
/// clip yields phase 0.
fn current_state_phase(
    anim: &postretro_entities::components::mesh::MeshAnimation,
    table: &super::mesh_anim::ModelClipTable,
    seed: u32,
) -> f32 {
    let duration = anim
        .states
        .get(&anim.current_state)
        .and_then(|s| s.clip_index)
        .and_then(|i| table.duration(i))
        .unwrap_or(0.0);
    anim.loop_phase(
        &anim.current_state,
        postretro_model::sample_params::instance_phase(seed, duration),
    )
}

impl Default for MeshRenderCollector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use postretro_entities::components::mesh::MeshComponent;
    use postretro_entities::registry::EntityRegistry;
    use postretro_entities::registry::Transform;
    use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
    use postretro_level_loader::{CellData, CellLocatorChild, CellLocatorNodeData, LevelWorld};
    use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
    use postretro_render_data::influence::LightInfluence;

    fn spawn_mesh(registry: &mut EntityRegistry, model: &str, position: Vec3) {
        let id = registry.spawn(Transform {
            position,
            ..Transform::default()
        });
        registry
            .set_component(id, MeshComponent::stateless(model.into()))
            .unwrap();
    }

    // The collector reuses the SAME pure cull the renderer pass documents
    // (`mesh_pass::mesh_visible_in_cell`, per view through `CullViews::reach`);
    // membership behavior is covered by `mesh_pass`'s own cull tests against a
    // synthetic visible-set. Here we verify the collector's emit + transform
    // composition against a minimal single-cell world (cell 0 spans all space,
    // so any position lands in cell 0).

    fn single_cell_world() -> LevelWorld {
        LevelWorld {
            vertices: vec![],
            indices: vec![],
            face_meta: vec![],
            cells: vec![CellData {
                bounds_min: Vec3::splat(-1.0e6),
                bounds_max: Vec3::splat(1.0e6),
                face_start: 0,
                face_count: 0,
                portal_ref_start: 0,
                portal_ref_count: 0,
                is_solid: false,
                is_exterior: false,
                is_drawable: false,
            }],
            cell_portal_refs: vec![],
            cell_locator_root: postretro_level_loader::CellLocatorChild::Cell(0),
            cell_locator_nodes: vec![],
            portals: vec![],
            has_portals: false,
            portal_planes: Default::default(),
            cell_visibility: None,
            texture_names: vec![],
            texture_cache_keys: TextureCacheKeysSection { keys: vec![] },
            emissive: Default::default(),
            area_glow: Default::default(),
            bvh: postretro_render_data::geometry::BvhTree {
                nodes: vec![],
                leaves: vec![],
                root_node_index: 0,
            },
            lights: vec![],
            light_influences: vec![],
            sh_volume: None,
            sh_storage: postretro_level_loader::ShStorage::Legacy,
            probe_depth_tiles: None,
            mover_probe_channel: None,
            lightmap: None,
            lightmap_mode: postretro_level_loader::LightmapMode::Shadowed,
            sdf_atlas: None,
            chunk_light_list: None,
            animated_light_chunks: None,
            animated_light_weight_maps: None,
            delta_sh_volumes: None,
            direct_sh_volume: None,
            direct_sh_delta_volumes: None,
            animated_direct_sh_delta_volumes: None,
            billboard_direct_scatter_volume: None,
            animated_billboard_direct_scatter_delta_volumes: None,
            entity_shadow_lights: vec![],
            shadowmask_atlas: None,
            vertex_spec_owners: Vec::new(),
            vertex_emissive_volumes: Vec::new(),
            gpu_lighting_payloads: Default::default(),
            lightmap_storage: Default::default(),
            data_script: None,
            map_entities: Vec::new(),
            kinematic_geometry: postretro_level_loader::KinematicGeometry::default(),
            trigger_volumes: Vec::new(),
            fog_volumes: Vec::new(),
            fog_pixel_scale: 4,
            environment_volumes: Default::default(),
            teleporters: Default::default(),
            ghost_links: Default::default(),
            seams: Default::default(),
            environment_push_forces: Vec::new(),
            reflection_probes: None,
            reflection_probe_streaming: Default::default(),
            reflection_probe_stream: None,
            fog_cell_masks: None,
            navmesh: None,
            cell_draw_index: None,
            cluster_directory: None,
            cell_residency_set: None,
            prl_read_counters: None,
        }
    }

    fn two_cell_world_split_at_x_zero() -> LevelWorld {
        let mut world = single_cell_world();
        world.cells = vec![
            CellData {
                bounds_min: Vec3::new(0.0, -100.0, -100.0),
                bounds_max: Vec3::new(100.0, 100.0, 100.0),
                face_start: 0,
                face_count: 0,
                portal_ref_start: 0,
                portal_ref_count: 0,
                is_solid: false,
                is_exterior: false,
                is_drawable: false,
            },
            CellData {
                bounds_min: Vec3::new(-100.0, -100.0, -100.0),
                bounds_max: Vec3::new(0.0, 100.0, 100.0),
                face_start: 0,
                face_count: 0,
                portal_ref_start: 0,
                portal_ref_count: 0,
                is_solid: false,
                is_exterior: false,
                is_drawable: false,
            },
        ];
        world.cell_locator_root = CellLocatorChild::Node(0);
        world.cell_locator_nodes = vec![CellLocatorNodeData {
            plane_normal: Vec3::X,
            plane_distance: 0.0,
            front: CellLocatorChild::Cell(0),
            back: CellLocatorChild::Cell(1),
        }];
        world
    }

    // AC 17d (coop--remote-presentation-timeline, research O55, O56): a mesh
    // body draws its blended pose plus its blended emergence offset, and culls
    // on its current pose plus the current offset: behind the split the offset
    // carries it to, a body whose raw pose is culled draws.
    #[test]
    fn mesh_body_and_its_cull_pose_carry_the_emergence_offset() {
        let world = two_cell_world_split_at_x_zero();
        let behind_the_split = VisibleCells::Culled(vec![1]);
        let collect = |offset: bool| {
            let mut registry = EntityRegistry::new();
            let id = registry.spawn(Transform {
                position: Vec3::new(4.0, 0.0, 0.0),
                ..Transform::default()
            });
            registry
                .set_component(id, MeshComponent::stateless("bolt".into()))
                .unwrap();
            registry.snapshot_transforms();
            registry
                .set_component(
                    id,
                    Transform {
                        position: Vec3::new(6.0, 0.0, 0.0),
                        ..Transform::default()
                    },
                )
                .unwrap();
            if offset {
                registry
                    .set_emergence_offset(
                        id,
                        Some(Vec3::new(-10.0, 1.0, 0.0)),
                        Vec3::new(-12.0, 0.0, 0.0),
                    )
                    .unwrap();
            }
            let mut collector = MeshRenderCollector::new();
            collector.collect(
                &registry,
                &world,
                &behind_the_split,
                0.5,
                0.0,
                &MeshClipTables::new(),
                Vec3::ZERO,
            );
            collector
                .instances()
                .iter()
                .find(|instance| instance.forward_visible)
                .map(|instance| instance.transform.w_axis.truncate())
        };
        assert_eq!(collect(false), None, "the raw pose culls");
        let body = collect(true).expect("the offset pose draws");
        assert!(
            body.distance(Vec3::new(-6.0, 0.5, 0.0)) < 1.0e-4,
            "the blended pose plus the blended offset at alpha 0.5: {body:?}"
        );
    }

    fn single_cell_world_with_covering_shadow_light() -> LevelWorld {
        let mut world = single_cell_world();
        world.lights = vec![MapLight {
            origin: [0.0, 0.0, 0.0],
            light_type: LightType::Spot,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 20.0,
            cone_angle_inner: 0.3,
            cone_angle_outer: 0.6,
            cone_direction: [0.0, 0.0, -1.0],
            is_dynamic: true,
            casts_entity_shadows: true,
            animated_slot: None,
            tags: vec![],
            cell_index: 0,
            shadow_type: ShadowType::StaticLightMap,
        }];
        world.light_influences = vec![LightInfluence {
            center: Vec3::ZERO,
            radius: 20.0,
        }];
        world
    }

    fn single_cell_world_with_selected_static_shadow_light() -> LevelWorld {
        let mut world = single_cell_world_with_covering_shadow_light();
        world.lights[0].is_dynamic = false;
        world.entity_shadow_lights = vec![0];
        world
    }

    #[test]
    fn collect_emits_one_visible_mesh_instance() {
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        spawn_mesh(&mut registry, "decraniated", Vec3::new(1.0, 2.0, 3.0));

        // Cell 0 is the only visible cell; the mesh lands in it → draws.
        collector.collect(
            &registry,
            &world,
            &VisibleCells::Culled(vec![0]),
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert_eq!(collector.instances().len(), 1);
        // Translation column carries the entity position; handle preserved.
        let inst = &collector.instances()[0];
        assert_eq!(inst.model.as_str(), "decraniated");
        assert!(
            inst.forward_visible,
            "the default mesh component remains visible to the forward pass",
        );
        let t = inst.transform.w_axis;
        assert_eq!([t.x, t.y, t.z], [1.0, 2.0, 3.0]);
    }

    #[test]
    fn collect_viewmodel_appends_only_a_world_space_viewmodel_instance() {
        let mut collector = MeshRenderCollector::new();
        let transform = glam::Mat4::from_translation(Vec3::new(0.3, -0.2, -0.6));

        collector.collect_viewmodel("models/pistol/view.gltf", transform, 42, None);

        let instances = collector.instances();
        assert_eq!(instances.len(), 1);
        assert!(instances[0].presentation.is_viewmodel());
        assert!(instances[0].forward_visible);
        assert!(!instances[0].dynamic_shadow_visible);
        assert_eq!(instances[0].model.as_str(), "models/pistol/view.gltf");
        assert_eq!(instances[0].transform, transform);
        assert_eq!(instances[0].fade_owner, FadeOwner::Viewmodel(42));
        assert_eq!(
            instances[0].palette_cache_key,
            MeshPaletteCacheKey::Attachment {
                holder: 42,
                attachment_index: usize::MAX,
            }
        );
        assert!(instances[0].pose_inputs.is_none());
    }

    // Regression: default-only fixtures let dropped collector/planner copies preserve 1.0.
    #[test]
    fn collector_and_planner_carry_mesh_shadow_bias_scale_verbatim() {
        struct OneJointModel;

        impl postretro_render_cpu::mesh_instances::JointCounts for OneJointModel {
            fn joint_count(&self, _model: &postretro_model::ModelHandle) -> Option<u32> {
                Some(1)
            }

            fn model_bounds(
                &self,
                _model: &postretro_model::ModelHandle,
            ) -> postretro_render_data::cone_frustum::Aabb {
                Default::default()
            }
        }

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                MeshComponent::stateless("decraniated".into()).with_shadow_bias_scale(2.5),
            )
            .unwrap();

        let mut collector = MeshRenderCollector::new();
        collector.collect(
            &registry,
            &single_cell_world(),
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );
        let plan = postretro_render_cpu::mesh_instances::plan_mesh_frame(
            collector.instances(),
            &OneJointModel,
        );
        let planned = &plan.groups[0].instances[0];

        assert!(
            (planned.shadow_bias_scale - 2.5).abs() < f32::EPSILON,
            "authored mesh shadow bias must survive collector and planner copies"
        );
    }

    #[test]
    fn collect_stateless_mesh_renders_at_transform_without_feet_offset() {
        // A non-agent mesh (e.g. a static prop) is authored feet-at-origin and
        // must render with its origin exactly at `Transform.position` — no
        // capsule-center correction is applied to entities with no agent.
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        spawn_mesh(&mut registry, "prop", Vec3::new(2.0, 4.0, 6.0));

        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert_eq!(collector.instances().len(), 1);
        let t = collector.instances()[0].transform.w_axis;
        assert_eq!(
            [t.x, t.y, t.z],
            [2.0, 4.0, 6.0],
            "a non-agent mesh renders at its raw transform (feet at origin)"
        );
    }

    #[test]
    fn collect_mesh_origin_offset_drops_capsule_center_to_feet() {
        // Agent-driven and remote enemy meshes have `Transform.position` at the
        // capsule CENTER but are authored feet-at-origin. The render-facing mesh
        // offset, not local Agent state, drops the rendered origin by the
        // capsule's center-to-sole distance so host and client presentation match.
        use postretro_entities::components::mesh::capsule_center_to_feet_origin_offset;

        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();

        // Spawn a mesh and attach an agent capsule (radius 0.35, height 1.8 →
        // half_height = 1.8/2 - 0.35 = 0.55; center-to-sole = 0.55 + 0.35 = 0.9).
        let center_y = 0.9_f32;
        let id = registry.spawn(Transform {
            position: Vec3::new(1.0, center_y, 2.0),
            ..Transform::default()
        });
        registry
            .set_component(
                id,
                MeshComponent::stateless("knight".into())
                    .with_origin_offset(capsule_center_to_feet_origin_offset(0.35, 1.8)),
            )
            .unwrap();

        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert_eq!(collector.instances().len(), 1);
        let t = collector.instances()[0].transform.w_axis;
        // XZ unchanged; Y dropped by half_height + radius = 0.9 → feet at y≈0.
        assert!((t.x - 1.0).abs() < 1.0e-6);
        assert!((t.z - 2.0).abs() < 1.0e-6);
        assert!(
            (t.y - (center_y - 0.9)).abs() < 1.0e-5,
            "agent mesh feet should sit at capsule center minus (half_height + radius); got y={}",
            t.y
        );
    }

    #[test]
    fn collect_visibility_uses_current_model_position_with_origin_offset() {
        // Regression: visibility classified the un-offset gameplay transform, so
        // a mesh whose rendered model origin crossed into another cell could be
        // culled before the forward/shadow plan saw it.
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = two_cell_world_split_at_x_zero();
        let id = registry.spawn(Transform {
            position: Vec3::new(-1.0, 0.0, 0.0),
            ..Transform::default()
        });
        registry
            .set_component(
                id,
                MeshComponent::stateless("offset-prop".into())
                    .with_origin_offset(Vec3::new(2.0, 0.0, 0.0)),
            )
            .unwrap();

        collector.collect(
            &registry,
            &world,
            &VisibleCells::Culled(vec![0]),
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert_eq!(
            collector.instances().len(),
            1,
            "transform position is in hidden cell 1, but rendered model origin is in visible cell 0",
        );
        let t = collector.instances()[0].transform.w_axis;
        assert_eq!([t.x, t.y, t.z], [1.0, 0.0, 0.0]);
    }

    #[test]
    fn crouched_player_mesh_stays_in_the_visible_cell_above_its_floor() {
        // Regression: crouch shrinks a player's capsule with the feet planted,
        // lowering the centre its transform tracks. With the standing
        // centre-to-feet offset the model origin, which the cull point rides
        // just above, sank below the floor into the cell beneath, so the pawn
        // vanished. The live-capsule offset keeps it on the floor of its
        // visible room.
        use postretro_entities::components::mesh::player_capsule_feet_origin_offset;
        let (radius, standing, crouched) = (0.2, 0.8, 0.4);
        let mut world = two_cell_world_split_at_x_zero();
        // Cell 0 is the room above the floor at y = 0; cell 1 lies beneath it.
        world.cell_locator_nodes[0].plane_normal = Vec3::Y;
        let crouched_center = Vec3::new(0.0, crouched + radius, 0.0);
        let collect = |offset: Vec3| {
            let mut registry = EntityRegistry::new();
            let mut collector = MeshRenderCollector::new();
            let id = registry.spawn(Transform {
                position: crouched_center,
                ..Transform::default()
            });
            registry
                .set_component(
                    id,
                    MeshComponent::stateless("avatar".into()).with_origin_offset(offset),
                )
                .unwrap();
            collector.collect(
                &registry,
                &world,
                &VisibleCells::Culled(vec![0]),
                1.0,
                0.0,
                &MeshClipTables::new(),
                glam::Vec3::ZERO,
            );
            collector
                .instances()
                .iter()
                .find(|instance| instance.forward_visible)
                .map(|instance| instance.transform.w_axis.y)
        };

        assert_eq!(
            collect(player_capsule_feet_origin_offset(radius, standing)),
            None,
            "the standing offset buries a crouched pawn's cull point under the floor",
        );
        let feet = collect(player_capsule_feet_origin_offset(radius, crouched))
            .expect("a crouched pawn on the live-capsule offset is drawn");
        assert!(
            feet.abs() < 1e-5,
            "crouched model origin sits on the floor, got {feet}"
        );
    }

    #[test]
    fn prop_with_origin_on_a_downward_facing_floor_plane_draws_in_the_room_above() {
        // Regression: a model authored feet-at-origin and placed on a floor has
        // its origin exactly on the floor plane. prl-build often splits there on
        // a wall brush's bottom face, whose normal points down, and the locator
        // sends an on-plane point to the front child: the solid beneath. Culled
        // at its bare origin, every prop standing on such a floor vanished.
        use postretro_render_cpu::mesh_pass::MESH_CULL_LIFT;
        let mut world = two_cell_world_split_at_x_zero();
        // Cell 1 is the room above the floor at y = 0; cell 0, the front of the
        // downward-facing splitter, is the solid beneath it.
        world.cell_locator_nodes[0].plane_normal = Vec3::NEG_Y;
        world.cells[0].is_solid = true;
        let room = VisibleCells::Culled(vec![1]);
        assert_eq!(
            world.locate_cell(Vec3::ZERO),
            0,
            "the tie lands in the solid"
        );
        let drawn = |origin: Vec3| {
            let mut registry = EntityRegistry::new();
            let mut collector = MeshRenderCollector::new();
            spawn_mesh(&mut registry, "prop", origin);
            collector.collect(
                &registry,
                &world,
                &room,
                1.0,
                0.0,
                &MeshClipTables::new(),
                Vec3::ZERO,
            );
            collector
                .instances()
                .iter()
                .any(|instance| instance.forward_visible)
        };

        assert!(drawn(Vec3::ZERO), "a prop standing on the floor draws");
        assert!(
            !drawn(Vec3::new(0.0, -2.0 * MESH_CULL_LIFT, 0.0)),
            "a prop sunk past the lift stays culled in the solid beneath",
        );
    }

    #[test]
    fn prop_hung_from_a_ceiling_draws_by_its_turned_lift_or_its_pivot() {
        use glam::Quat;
        // A prop hung at y = 3, its origin on a ceiling-height splitter. Two
        // splitters: a wall brush's upward-facing top face, whose front (cell 0)
        // is the solid above, and the ceiling brush's downward-facing bottom
        // face, whose front (cell 0) is the room below. Beyond the ceiling lies
        // solid, or the exterior void past a roof thinner than the lift.
        const UP_FACING: (Vec3, f32, usize) = (Vec3::Y, 3.0, 1);
        const DOWN_FACING: (Vec3, f32, usize) = (Vec3::NEG_Y, -3.0, 0);
        let drawn_past =
            |void: bool,
             rotation: Quat,
             (plane_normal, plane_distance, room): (Vec3, f32, usize)| {
                let mut world = two_cell_world_split_at_x_zero();
                world.cell_locator_nodes[0].plane_normal = plane_normal;
                world.cell_locator_nodes[0].plane_distance = plane_distance;
                let beyond = &mut world.cells[1 - room];
                if void {
                    beyond.is_exterior = true;
                } else {
                    beyond.is_solid = true;
                }
                let mut registry = EntityRegistry::new();
                let mut collector = MeshRenderCollector::new();
                let id = registry.spawn(Transform {
                    position: Vec3::new(0.0, 3.0, 0.0),
                    rotation,
                    ..Transform::default()
                });
                registry
                    .set_component(id, MeshComponent::stateless("lamp".into()))
                    .unwrap();
                collector.collect(
                    &registry,
                    &world,
                    &VisibleCells::Culled(vec![room as u32]),
                    1.0,
                    0.0,
                    &MeshClipTables::new(),
                    Vec3::ZERO,
                );
                collector
                    .instances()
                    .iter()
                    .any(|instance| instance.forward_visible)
            };
        let drawn = |rotation, splitter| drawn_past(false, rotation, splitter);
        let upside_down = Quat::from_rotation_z(std::f32::consts::PI);

        assert!(
            drawn(upside_down, UP_FACING),
            "a prop turned feet-up to the ceiling lifts down, along its own up, into the room",
        );
        assert!(
            !drawn(Quat::IDENTITY, UP_FACING),
            "an upright prop whose lift and pivot both land in the solid stays culled",
        );
        assert!(
            drawn(Quat::IDENTITY, DOWN_FACING),
            "a prop pivoted at its top and hung upright falls back to its pivot when its lift enters the ceiling",
        );
        assert!(
            drawn_past(true, Quat::IDENTITY, DOWN_FACING),
            "a lift through a thin roof into the void falls back to the pivot too",
        );
    }

    #[test]
    fn collect_emits_two_instances_of_same_model_at_distinct_transforms() {
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        spawn_mesh(&mut registry, "decraniated", Vec3::new(1.0, 0.0, 0.0));
        spawn_mesh(&mut registry, "decraniated", Vec3::new(5.0, 0.0, 0.0));

        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert_eq!(collector.instances().len(), 2);
        let xs: Vec<f32> = collector
            .instances()
            .iter()
            .map(|i| i.transform.w_axis.x)
            .collect();
        assert!(
            xs.contains(&1.0) && xs.contains(&5.0),
            "distinct transforms: {xs:?}"
        );
        // Same model handle on both.
        assert!(
            collector
                .instances()
                .iter()
                .all(|i| i.model.as_str() == "decraniated")
        );
    }

    #[test]
    fn collect_emits_distinct_models_with_their_handles() {
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        spawn_mesh(&mut registry, "grunt", Vec3::new(1.0, 0.0, 0.0));
        spawn_mesh(&mut registry, "drone", Vec3::new(2.0, 0.0, 0.0));

        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert_eq!(collector.instances().len(), 2);
        let handles: Vec<&str> = collector
            .instances()
            .iter()
            .map(|i| i.model.as_str())
            .collect();
        assert!(handles.contains(&"grunt") && handles.contains(&"drone"));
    }

    #[test]
    fn collect_excludes_mesh_in_nonvisible_cell() {
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        spawn_mesh(&mut registry, "decraniated", Vec3::new(1.0, 2.0, 3.0));

        // The mesh lands in cell 0, but only cell 1 is visible → culled out.
        collector.collect(
            &registry,
            &world,
            &VisibleCells::Culled(vec![1]),
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert!(collector.instances().is_empty());
    }

    #[test]
    fn collect_uses_interpolated_transform_at_alpha() {
        // The mesh's current position is (10,0,0); previous-tick is (0,0,0) (the
        // spawn seed). At alpha 0.5 the collector must emit the midpoint (5,0,0)
        // — proving it reads the interpolated transform, not current or spawn.
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(id, MeshComponent::stateless("m".into()))
            .unwrap();
        // Snapshot freezes the spawn (origin) as previous-tick, then move
        // current to (10,0,0).
        registry.snapshot_transforms();
        registry
            .set_component(
                id,
                Transform {
                    position: Vec3::new(10.0, 0.0, 0.0),
                    ..Transform::default()
                },
            )
            .unwrap();

        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            0.5,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert_eq!(collector.instances().len(), 1);
        let t = collector.instances()[0].transform.w_axis;
        assert!(
            (t.x - 5.0).abs() < 1.0e-4,
            "interpolated x at alpha 0.5 is 5.0, got {}",
            t.x
        );
    }

    #[test]
    fn collect_clears_between_frames_without_dropping_capacity() {
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        spawn_mesh(&mut registry, "decraniated", Vec3::ZERO);
        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        let cap_after_first = collector.instances.capacity();
        assert!(cap_after_first >= 1);

        let ids: Vec<_> = registry
            .iter_with_kind(ComponentKind::Mesh)
            .map(|(id, _)| id)
            .collect();
        for id in ids {
            registry.despawn(id).unwrap();
        }
        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert!(collector.instances().is_empty());
        assert_eq!(collector.instances.capacity(), cap_after_first);
    }

    // --- Animated-state sample-param resolution through `collect` ---------------

    use postretro_entities::components::mesh::{
        AnimationState, AttachmentBinding, BodyFrame, InterruptPolicy, MODEL_FRONT_TO_VIEW_FORWARD,
        MeshAnimation, MeshAttachment,
    };
    use postretro_entities::components::mesh::{
        resolve_pending_animation_stamps, switch_animation_state,
    };
    use postretro_model::ModelHandle;
    use postretro_model::gltf_loader::JointZone;
    use postretro_model::sample_params::FadeSource;
    use postretro_model::skeleton::{Joint, RestLocal, Skeleton};
    use postretro_render_cpu::mesh_pass::ClipMetadata;
    use postretro_render_data::cone_frustum::Aabb;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn clip_meta(pairs: &[(&str, f32)]) -> Vec<ClipMetadata> {
        pairs
            .iter()
            .map(|(name, duration)| ClipMetadata {
                name: (*name).to_string(),
                duration: *duration,
            })
            .collect()
    }

    fn state(clip: &str, looping: bool, crossfade_ms: f32, idx: Option<usize>) -> AnimationState {
        AnimationState {
            clip: clip.into(),
            looping,
            crossfade_ms,
            interrupt: InterruptPolicy::Smooth,
            travel_speed: None,
            max_playback_rate: None,
            scale_with_speed: true,
            playback_rate: None,
            clip_index: idx,
            glow: None,
        }
    }

    /// Tables for a model "grunt" with idle (idx 0, 2s) + walk (idx 1, 2s).
    fn grunt_tables() -> MeshClipTables {
        let mut t = MeshClipTables::new();
        t.insert_with_bounds(
            ModelHandle::from("grunt"),
            &clip_meta(&[("idle", 2.0), ("walk", 2.0)]),
            Aabb::default(),
        );
        t
    }

    fn spawn_animated(
        reg: &mut EntityRegistry,
        pos: Vec3,
    ) -> postretro_entities::registry::EntityId {
        // Both states carry a nonzero crossfade so a switch starts a fade — needed
        // to exercise the smooth-interrupt capture path.
        let mut states = HashMap::new();
        states.insert("idle".into(), state("idle", true, 100.0, Some(0)));
        states.insert("walk".into(), state("walk", true, 200.0, Some(1)));
        let id = reg.spawn(Transform {
            position: pos,
            ..Transform::default()
        });
        reg.set_component(
            id,
            MeshComponent {
                model: "grunt".into(),
                animation: Some(MeshAnimation::new(states, "idle".into())),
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
        id
    }

    #[test]
    fn collect_stateless_selects_rest_pose_even_when_clip_zero_exists() {
        // Regression: stateless bodies sampled clip zero while their sockets
        // sampled rest pose, visibly detaching mounted props.
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let mut tables = MeshClipTables::new();
        tables.insert_with_bounds(
            ModelHandle::from("prop"),
            &clip_meta(&[("spin", 4.0)]),
            Aabb::default(),
        );
        spawn_mesh(&mut reg, "prop", Vec3::new(1.0, 0.0, 0.0));

        collector.collect(
            &reg,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            3.0,
            &tables,
            glam::Vec3::ZERO,
        );
        let insts = collector.instances();
        assert_eq!(insts.len(), 1);
        assert_eq!(insts[0].sample, MeshSampleParams::rest());
    }

    #[test]
    fn collect_animated_plays_default_state_then_switched_state() {
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let tables = grunt_tables();
        let id = spawn_animated(&mut reg, Vec3::ZERO);
        resolve_pending_animation_stamps(&mut reg, 0.0);

        // Default state idle (clip 0) at spawn.
        collector.collect(
            &reg,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.5,
            &tables,
            glam::Vec3::ZERO,
        );
        assert_eq!(
            collector.instances()[0].sample.primary.clip_index,
            0,
            "plays default idle"
        );

        // Switch to walk; the new state's clip (1) drives the primary leg.
        switch_animation_state(&mut reg, id, "walk");
        resolve_pending_animation_stamps(&mut reg, 1.0);
        collector.collect(
            &reg,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            5.0,
            &tables,
            glam::Vec3::ZERO,
        );
        assert_eq!(
            collector.instances()[0].sample.primary.clip_index,
            1,
            "setAnimationState switch plays the new state's clip",
        );
    }

    #[test]
    fn collector_carries_only_entity_pose_inputs() {
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let id = spawn_animated(&mut reg, Vec3::ZERO);
        let expected = postretro_entities::PoseInputs {
            aim_pitch: 0.2,
            aim_yaw: 0.7,
            heading_yaw: 0.4,
            ..Default::default()
        };
        let mut mesh = reg.get_component::<MeshComponent>(id).unwrap().clone();
        mesh.pose_inputs = Some(expected);
        reg.set_component(id, mesh).unwrap();

        collector.collect(
            &reg,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &grunt_tables(),
            Vec3::ZERO,
        );

        assert_eq!(collector.instances()[0].pose_inputs, Some(expected));
        // An animated enemy is a placed model: its heading is its transform yaw,
        // half turn included, so its root draws at exactly that heading. Only a
        // player body adds the body-seam turn.
        assert_rotation_approx(
            collector.instances()[0].transform,
            glam::Quat::from_rotation_y(expected.heading_yaw),
            "the mesh root follows lower-body travel heading, unturned",
        );
    }

    /// The rotation part of an emitted model matrix matches `expected` (as a
    /// rotation, either quaternion sign).
    fn assert_rotation_approx(transform: glam::Mat4, expected: glam::Quat, context: &str) {
        let (_, rotation, _) = transform.to_scale_rotation_translation();
        assert!(
            rotation.dot(expected).abs() >= 1.0 - 1.0e-5,
            "{context}: drew at {rotation:?}, expected {expected:?}"
        );
    }

    /// Where an emitted instance points its model's `+Z` front.
    fn drawn_model_front(transform: glam::Mat4) -> Vec3 {
        transform.transform_vector3(Vec3::Z).normalize()
    }

    /// The view forward (`-Z`) turned to `yaw`.
    fn view_forward(yaw: f32) -> Vec3 {
        glam::Quat::from_rotation_y(yaw) * Vec3::NEG_Z
    }

    /// A player body: its transform is the view frame (forward `-Z`) at
    /// `aim_yaw`, and its mesh is marked as every player materialization marks
    /// it.
    fn spawn_player_body(
        reg: &mut EntityRegistry,
        model: &str,
        position: Vec3,
        aim_yaw: f32,
        animated: bool,
    ) -> postretro_entities::registry::EntityId {
        let id = reg.spawn(Transform {
            position,
            rotation: glam::Quat::from_rotation_y(aim_yaw),
            ..Transform::default()
        });
        let mesh = if animated {
            let mut states = HashMap::new();
            states.insert("idle".into(), state("idle", true, 100.0, Some(0)));
            MeshComponent::animated(model.into(), MeshAnimation::new(states, "idle".into()))
        } else {
            MeshComponent::stateless(model.into())
        };
        reg.set_component(id, mesh.with_body_frame(BodyFrame::View))
            .unwrap();
        id
    }

    // A player body fronts model +Z along its view: along the aim yaw until
    // the pose pass writes a lower-body heading, then along that heading. The
    // forward draw and the local shadow-only body take the same turn, once.
    // The transform and pose-input yaws stay view-frame and reach the instance
    // unshifted, so heading = aim leaves the upper body no twist.
    #[test]
    fn player_body_fronts_model_plus_z_along_aim_then_lower_body_heading() {
        let aim = 0.9_f32;
        let heading = -0.6_f32;
        for shadow_only in [false, true] {
            let mut reg = EntityRegistry::new();
            let world = single_cell_world();
            let mut collector = MeshRenderCollector::new();
            let id = spawn_player_body(&mut reg, "grunt", Vec3::new(2.0, 0.0, -1.0), aim, true);
            let mut mesh = reg.get_component::<MeshComponent>(id).unwrap().clone();
            mesh.shadow_only = shadow_only;
            reg.set_component(id, mesh).unwrap();
            let collect = |collector: &mut MeshRenderCollector, reg: &EntityRegistry| {
                collector.collect(
                    reg,
                    &world,
                    &VisibleCells::DrawAll,
                    1.0,
                    0.0,
                    &grunt_tables(),
                    Vec3::ZERO,
                );
                let instance = &collector.instances()[0];
                assert_eq!(instance.forward_visible, !shadow_only);
                assert!(instance.dynamic_shadow_visible);
                (instance.transform, instance.pose_inputs)
            };

            // First drawn frame: no pose inputs yet, so the aim yaw places it.
            let (transform, _) = collect(&mut collector, &reg);
            assert!(
                drawn_model_front(transform).abs_diff_eq(view_forward(aim), 1.0e-5),
                "shadow_only {shadow_only}: model +Z along Ry(aim)*(-Z)"
            );
            assert_rotation_approx(
                transform,
                glam::Quat::from_rotation_y(aim) * MODEL_FRONT_TO_VIEW_FORWARD,
                "the turn applies exactly once",
            );

            for (lower_body, label) in [(aim, "heading = aim"), (heading, "heading != aim")] {
                let inputs = postretro_entities::PoseInputs {
                    aim_yaw: aim,
                    heading_yaw: lower_body,
                    ..Default::default()
                };
                let mut mesh = reg.get_component::<MeshComponent>(id).unwrap().clone();
                mesh.pose_inputs = Some(inputs);
                reg.set_component(id, mesh).unwrap();

                let (transform, carried) = collect(&mut collector, &reg);
                assert!(
                    drawn_model_front(transform).abs_diff_eq(view_forward(lower_body), 1.0e-5),
                    "shadow_only {shadow_only}, {label}: model +Z along Ry(heading)*(-Z)"
                );
                assert_eq!(
                    carried,
                    Some(inputs),
                    "{label}: aim and heading yaws reach the pose modifiers unshifted"
                );
                if lower_body == aim {
                    let carried = carried.unwrap();
                    assert_eq!(carried.aim_yaw - carried.heading_yaw, 0.0, "no twist");
                }
            }
            assert_eq!(
                reg.get_component::<Transform>(id).unwrap().rotation,
                glam::Quat::from_rotation_y(aim),
                "the player's transform keeps its view-frame aim yaw"
            );
        }
    }

    // Pin R1. A player body with no animation state on a legged model gains
    // default pose inputs (heading 0) from the presentation pose pass's foot
    // probes. Its draw keeps the transform's aim yaw: that default heading
    // never replaces it, on the first frame or any later one.
    #[test]
    fn stateless_legged_player_body_draws_along_aim_after_the_pose_pass() {
        use crate::collision::CollisionWorld;
        use crate::kinematic_mover::MoverTickStateTable;
        use crate::scripting_systems::hit_zones::ModelHitZones;
        use postretro_model::pose_modifier::{JointMask, LegChain, PoseModifierStack};

        const LEGGED: &str = "legwalker";
        let floor = CollisionWorld::from_triangles_for_test(
            [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)]
                .map(|(x, z)| Vec3::new(x, 0.0, z))
                .to_vec(),
            vec![[0, 2, 1], [0, 3, 2]],
        );
        // One leg: a root with its foot joint resting 0.7 below it.
        let joint = |parent, translation| Joint {
            parent,
            inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
            rest_local: RestLocal {
                translation,
                ..RestLocal::default()
            },
        };
        let mut chain_mask = JointMask::new();
        assert!(chain_mask.insert(0) && chain_mask.insert(1));
        let mut store = HitZoneStore::new();
        store.insert_for_test(
            ModelHandle::from(LEGGED),
            ModelHitZones::for_test(
                Arc::new(Skeleton {
                    joints: vec![
                        joint(None, Vec3::ZERO),
                        joint(Some(0), Vec3::new(0.0, -0.7, 0.0)),
                    ],
                }),
                Arc::new(Vec::new()),
                vec![None, None],
                HashMap::new(),
                None,
                vec![LegChain {
                    chain_mask,
                    foot_joint: 1,
                }],
                Arc::new(PoseModifierStack::default()),
            ),
        );

        let aim = 2.2_f32;
        let mut reg = EntityRegistry::new();
        let id = spawn_player_body(&mut reg, LEGGED, Vec3::new(0.0, 0.8, 0.0), aim, false);
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let draw = |collector: &mut MeshRenderCollector, reg: &EntityRegistry| {
            collector.collect_with_hit_zones(
                reg,
                &world,
                &VisibleCells::DrawAll,
                1.0,
                0.0,
                &MeshClipTables::new(),
                Vec3::ZERO,
                &store,
            );
            drawn_model_front(collector.instances()[0].transform)
        };
        assert!(
            draw(&mut collector, &reg).abs_diff_eq(view_forward(aim), 1.0e-5),
            "first drawn frame after spawn, before any pose pass"
        );

        crate::sim::update_presentation_pose_inputs(
            &mut reg,
            &floor,
            &[],
            &MoverTickStateTable::default(),
            &store,
            0.0,
            crate::sim::PresentationPoseInputs {
                camera_aim: (0.0, aim),
                remote_player_aims: &HashMap::new(),
                remote_aim_pitches: &HashMap::new(),
                remote_heading_yaws: &HashMap::new(),
                remote_network_ids: &HashMap::new(),
                local_pawn_owns_direction: false,
                riders: crate::sim::RiderFeet::Skip,
            },
        );
        let mesh = reg.get_component::<MeshComponent>(id).unwrap();
        assert!(mesh.animation.is_none());
        let inputs = mesh
            .pose_inputs
            .expect("the foot probes write pose inputs onto a legged body");
        assert_eq!(
            inputs.heading_yaw, 0.0,
            "fixture: the probes leave the default heading the trap would draw at"
        );

        assert!(
            draw(&mut collector, &reg).abs_diff_eq(view_forward(aim), 1.0e-5),
            "after the pose pass: model +Z along Ry(aim)*(-Z), not Ry(0)*(-Z)"
        );
    }

    // Regression guard beside the player body seam: a placed prop draws at its
    // transform rotation exactly, the model front its placement already turned
    // along the arrow. Only a View body takes the body-seam turn.
    #[test]
    fn placed_model_bodies_draw_at_their_transform_rotation_unturned() {
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let placed = glam::Quat::from_rotation_y(0.7) * MODEL_FRONT_TO_VIEW_FORWARD;
        let id = reg.spawn(Transform {
            position: Vec3::new(1.0, 0.0, 1.0),
            rotation: placed,
            ..Transform::default()
        });
        reg.set_component(id, MeshComponent::stateless("prop".into()))
            .unwrap();
        // Default pose inputs on a stateless mesh (a legged prop's foot probes)
        // never move it either.
        let mut mesh = reg.get_component::<MeshComponent>(id).unwrap().clone();
        mesh.pose_inputs = Some(postretro_entities::PoseInputs::default());
        reg.set_component(id, mesh).unwrap();

        collector.collect(
            &reg,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );
        assert_rotation_approx(
            collector.instances()[0].transform,
            placed,
            "a placed prop draws as placed",
        );
        assert!(
            drawn_model_front(collector.instances()[0].transform)
                .abs_diff_eq(view_forward(0.7), 1.0e-5),
            "its front points along the arrow its placement turned it to"
        );
    }

    #[test]
    fn a_smooth_interrupt_captures_under_the_tag_its_fade_reads() {
        // idle→walk starts a fade (walk fades in over 200ms). Interrupting that
        // fade with walk→idle (default = smooth) records a snapshot fade source;
        // the entity then asks for a capture and blends out of its snapshot,
        // INSIDE the new idle fade window.
        let mut reg = EntityRegistry::new();
        let tables = grunt_tables();
        let id = spawn_animated(&mut reg, Vec3::ZERO);
        resolve_pending_animation_stamps(&mut reg, 0.0);

        // idle→walk: walk begins fading in from idle.
        switch_animation_state(&mut reg, id, "walk");
        resolve_pending_animation_stamps(&mut reg, 1.0);
        // Interrupt the walk fade with walk→idle (smooth). The entered idle has a
        // 100ms crossfade, so a fade window is open and the source is a snapshot.
        switch_animation_state(&mut reg, id, "idle");
        resolve_pending_animation_stamps(&mut reg, 1.02);

        // 0.02s into idle's 100ms fade, and still as it goes on.
        let mesh = reg.get_component::<MeshComponent>(id).unwrap();
        let handle = ModelHandle::from(mesh.model.as_str());
        for now in [1.04, 1.1] {
            let (sample, captures) =
                resolve_sample(mesh.animation.as_ref(), &handle, &tables, now, id.to_raw());
            let capture = captures.base.expect("smooth interrupt asks for a capture");
            assert!(
                matches!(
                    sample.fade.map(|f| f.from),
                    Some(FadeSource::Snapshot { tag, .. }) if tag == capture.tag
                ),
                "the interrupted fade blends from the captured pose",
            );
            assert_eq!(sample.primary.clip_index, 0, "primary is the entered idle");
        }
    }

    // --- Animation time-slicing -------------------------------------------------

    /// A camera position far enough that an instance at the origin lands past
    /// `RESAMPLE_FAR_DISTANCE` (the stride-4 far bucket). Placed along +X.
    fn far_camera() -> Vec3 {
        Vec3::new(RESAMPLE_FAR_DISTANCE + 10.0, 0.0, 0.0)
    }

    fn hit_zone_store_for_model(model: &str) -> HitZoneStore {
        let mut store = HitZoneStore::new();
        store.insert_for_test(
            ModelHandle::from(model),
            crate::scripting_systems::hit_zones::ModelHitZones::for_test(
                Arc::new(Skeleton {
                    joints: vec![Joint {
                        parent: None,
                        inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
                        rest_local: RestLocal::default(),
                    }],
                }),
                Arc::new(Vec::new()),
                vec![Some(JointZone {
                    tag: "core".to_string(),
                    radius: Some(0.25),
                })],
                std::collections::HashMap::new(),
                Some(Aabb::default()),
                Vec::new(),
                Arc::new(postretro_model::pose_modifier::PoseModifierStack::default()),
            ),
        );
        store
    }

    fn attachment(binding: AttachmentBinding, model: &str) -> MeshAttachment {
        MeshAttachment {
            socket: "socket".to_string(),
            model: model.to_string(),
            binding,
            weapon: None,
        }
    }

    fn socket_pose_store(
        model: &str,
        pose_stack: postretro_model::pose_modifier::PoseModifierStack,
    ) -> HitZoneStore {
        use postretro_model::skeleton::{AnimationClip, Interp, JointTracks, Track};

        let skeleton = Skeleton {
            joints: vec![
                Joint {
                    parent: None,
                    inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
                    rest_local: RestLocal::default(),
                },
                Joint {
                    parent: Some(0),
                    inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
                    rest_local: RestLocal {
                        translation: Vec3::new(0.0, 2.0, 0.0),
                        ..RestLocal::default()
                    },
                },
            ],
        };
        let clip = AnimationClip {
            name: "idle".to_string(),
            duration: 0.0,
            joints: vec![
                JointTracks {
                    translation: Track::new(
                        vec![0.0],
                        vec![Vec3::new(3.0, 0.0, 0.0)],
                        Interp::Linear,
                    )
                    .expect("one finite key builds"),
                    ..JointTracks::default()
                },
                JointTracks::default(),
            ],
            travel_speed: None,
            events: Vec::new(),
        };
        let mut store = HitZoneStore::new();
        store.insert_for_test(
            ModelHandle::from(model),
            crate::scripting_systems::hit_zones::ModelHitZones::for_test(
                Arc::new(skeleton),
                Arc::new(vec![clip]),
                vec![None, None],
                std::collections::HashMap::new(),
                None,
                Vec::new(),
                Arc::new(pose_stack),
            ),
        );
        store
    }

    fn assert_mat4_approx(actual: glam::Mat4, expected: glam::Mat4, context: &str) {
        for (index, (actual, expected)) in actual
            .to_cols_array()
            .into_iter()
            .zip(expected.to_cols_array())
            .enumerate()
        {
            assert!(
                (actual - expected).abs() < 1.0e-5,
                "{context}: matrix element {index}: expected {expected}, got {actual}",
            );
        }
    }

    #[test]
    fn resample_stride_buckets_by_distance() {
        // The pure bucketing function: near → stride 1, mid → 2, far → 4.
        assert_eq!(resample_stride(0.0), RESAMPLE_STRIDE_NEAR);
        assert_eq!(
            resample_stride(RESAMPLE_NEAR_DISTANCE),
            RESAMPLE_STRIDE_NEAR
        );
        assert_eq!(
            resample_stride(RESAMPLE_NEAR_DISTANCE + 0.1),
            RESAMPLE_STRIDE_MID
        );
        assert_eq!(resample_stride(RESAMPLE_FAR_DISTANCE), RESAMPLE_STRIDE_MID);
        assert_eq!(
            resample_stride(RESAMPLE_FAR_DISTANCE + 0.1),
            RESAMPLE_STRIDE_FAR
        );
    }

    #[test]
    fn near_instance_resamples_every_frame() {
        // A stateless instance at the origin with the camera on top of it (near
        // bucket, stride 1) must resample on every single collect — the resample
        // count equals the instance count each frame.
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        spawn_mesh(&mut reg, "decraniated", Vec3::ZERO);

        for _ in 0..8 {
            collector.collect(
                &reg,
                &world,
                &VisibleCells::DrawAll,
                1.0,
                0.0,
                &MeshClipTables::new(),
                Vec3::ZERO,
            );
            assert_eq!(
                collector.resample_count(),
                1,
                "a near instance resamples every frame",
            );
            assert!(
                collector.instances()[0].resample,
                "near instance carries resample = true",
            );
        }
    }

    #[test]
    fn far_instance_resamples_at_reduced_rate() {
        // A stateless instance at the origin with the camera in the far bucket
        // (stride 4) must resample only every 4th frame, NOT every frame — the
        // acceptance metric: the per-frame resample count drops accordingly. Over
        // a window of 4N frames the far instance resamples exactly N times, while
        // a near instance would have resampled 4N times.
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        spawn_mesh(&mut reg, "decraniated", Vec3::ZERO);

        let frames = (RESAMPLE_STRIDE_FAR * 5) as usize;
        let mut resampled = 0u32;
        for _ in 0..frames {
            collector.collect(
                &reg,
                &world,
                &VisibleCells::DrawAll,
                1.0,
                0.0,
                &MeshClipTables::new(),
                far_camera(),
            );
            resampled += collector.resample_count();
        }
        // Exactly frames / stride resamples (the modulo fires once per stride).
        assert_eq!(
            resampled,
            frames as u32 / RESAMPLE_STRIDE_FAR as u32,
            "far instance resamples at 1/stride the near rate",
        );
        // And strictly fewer than the every-frame rate (the reduction is real).
        assert!(
            resampled < frames as u32,
            "far instance resamples strictly less often than every frame",
        );
    }

    #[test]
    fn precise_hit_zone_model_forces_resample_despite_far_stride() {
        // Hit zones sample current-clock capsules. A visible model with precise
        // zones must therefore not draw a stale cached palette on skipped
        // time-slice frames.
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let hit_zones = hit_zone_store_for_model("decraniated");
        spawn_mesh(&mut reg, "decraniated", Vec3::ZERO);

        for _ in 0..(RESAMPLE_STRIDE_FAR * 2) {
            collector.collect_with_hit_zones(
                &reg,
                &world,
                &VisibleCells::DrawAll,
                1.0,
                0.0,
                &MeshClipTables::new(),
                far_camera(),
                &hit_zones,
            );
            assert_eq!(
                collector.resample_count(),
                1,
                "precise hit-zone models resample every visible frame",
            );
            assert!(
                collector.instances()[0].resample,
                "resample flag is forced for hit-zone-capable model",
            );
        }
    }

    #[test]
    fn pose_modified_model_forces_resample_despite_far_stride() {
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let mut metadata = HitZoneStore::new();
        metadata.mark_pose_modified_for_test(ModelHandle::from("decraniated"));
        spawn_mesh(&mut reg, "decraniated", Vec3::ZERO);

        for _ in 0..(RESAMPLE_STRIDE_FAR * 2) {
            collector.collect_with_hit_zones(
                &reg,
                &world,
                &VisibleCells::DrawAll,
                1.0,
                0.0,
                &MeshClipTables::new(),
                far_camera(),
                &metadata,
            );
            assert_eq!(collector.resample_count(), 1);
            assert!(collector.instances()[0].resample);
        }
    }

    #[test]
    fn far_crowd_desyncs_rather_than_resampling_in_lockstep() {
        // Two distant stateless instances with distinct seeds must not resample on
        // the SAME frames — folding the entity seed into the stride phase de-syncs
        // them, so on most frames at most one of the two resamples (the per-frame
        // count is rarely both at once). Verify the two never both skip forever and
        // that there exists a frame where their resample decisions differ.
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        spawn_mesh(&mut reg, "decraniated", Vec3::ZERO);
        spawn_mesh(&mut reg, "decraniated", Vec3::ZERO);

        let mut saw_difference = false;
        for _ in 0..(RESAMPLE_STRIDE_FAR * 4) {
            collector.collect(
                &reg,
                &world,
                &VisibleCells::DrawAll,
                1.0,
                0.0,
                &MeshClipTables::new(),
                far_camera(),
            );
            let flags: Vec<bool> = collector.instances().iter().map(|i| i.resample).collect();
            assert_eq!(flags.len(), 2);
            if flags[0] != flags[1] {
                saw_difference = true;
            }
        }
        assert!(
            saw_difference,
            "distinct seeds de-sync: there is a frame where the two far instances disagree",
        );
    }

    #[test]
    fn distant_state_change_forces_resample() {
        // A DISTANT animated instance (far bucket, stride 4) still resamples on the
        // frame it changes state — the transition must never be frozen by the
        // time-slice. Drive it to a frame the stride would otherwise SKIP, then
        // switch state on that frame and confirm it resamples anyway.
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let tables = grunt_tables();
        let id = spawn_animated(&mut reg, Vec3::ZERO);
        resolve_pending_animation_stamps(&mut reg, 0.0);
        let cam = far_camera();

        // Advance frames until we reach one the far stride would skip (resample
        // false). The spawn frame forces a resample (new state fingerprint), so we
        // need to roll past the forced frames into a steady skip.
        let mut skip_frame = None;
        for f in 0..(RESAMPLE_STRIDE_FAR * 3) {
            collector.collect(&reg, &world, &VisibleCells::DrawAll, 1.0, 0.5, &tables, cam);
            if !collector.instances()[0].resample {
                skip_frame = Some(f);
                break;
            }
        }
        assert!(
            skip_frame.is_some(),
            "a far animated instance must eventually hit a skipped frame",
        );

        // Now switch state — this collect must resample despite the stride.
        switch_animation_state(&mut reg, id, "walk");
        resolve_pending_animation_stamps(&mut reg, 1.0);
        collector.collect(&reg, &world, &VisibleCells::DrawAll, 1.0, 1.0, &tables, cam);
        assert!(
            collector.instances()[0].resample,
            "a distant instance resamples on the frame its state changes",
        );
    }

    #[test]
    fn distant_active_crossfade_forces_resample() {
        // A DISTANT instance mid-crossfade resamples every frame the fade is in
        // flight (the blend weight advances each frame — a frozen pose would
        // visibly hitch). After the switch+resolve, several consecutive collects
        // inside the fade window must all resample even at the far stride.
        let mut reg = EntityRegistry::new();
        let world = single_cell_world();
        let mut collector = MeshRenderCollector::new();
        let tables = grunt_tables();
        let id = spawn_animated(&mut reg, Vec3::ZERO);
        resolve_pending_animation_stamps(&mut reg, 0.0);
        let cam = far_camera();

        // Start a fade: idle→walk (walk fades in over 200ms).
        switch_animation_state(&mut reg, id, "walk");
        resolve_pending_animation_stamps(&mut reg, 1.0);

        // Collect at several points INSIDE the 200ms fade window. Each must
        // resample because a fade is active (forced regardless of the stride).
        for anim_time in [1.0, 1.05, 1.1, 1.15] {
            collector.collect(
                &reg,
                &world,
                &VisibleCells::DrawAll,
                1.0,
                anim_time,
                &tables,
                cam,
            );
            let inst = &collector.instances()[0];
            assert!(
                inst.sample.fade.is_some(),
                "fade is active at anim_time {anim_time}",
            );
            assert!(
                inst.resample,
                "a distant instance resamples while a crossfade is in flight (t={anim_time})",
            );
        }
    }

    #[test]
    fn collect_drops_nonvisible_mesh_even_when_dynamic_shadow_light_reaches_it() {
        // Regression: light influence alone retained a mesh from a nonvisible
        // cell, so the shadow pass could draw phantom entity shadows through
        // portal-occluded space. Mesh collection is strictly cell-membership gated.
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world_with_covering_shadow_light();
        spawn_mesh(&mut registry, "decraniated", Vec3::new(1.0, 0.0, 0.0));

        collector.collect(
            &registry,
            &world,
            &VisibleCells::Culled(vec![1]),
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert!(
            collector.instances().is_empty(),
            "a mesh in cell 0 must not be retained when only cell 1 is visible",
        );
    }

    #[test]
    fn collect_keeps_nonvisible_mesh_when_selected_static_light_reaches_it() {
        // Static-light entity shadows need a shadow-caster set wider than the
        // forward-visible set. Non-forward instances still skip the color pass via
        // `forward_visible = false`, but can cast into promoted static shadow maps.
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world_with_selected_static_shadow_light();
        spawn_mesh(&mut registry, "decraniated", Vec3::new(1.0, 0.0, 0.0));

        collector.collect(
            &registry,
            &world,
            &VisibleCells::Culled(vec![1]),
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );

        assert_eq!(collector.instances().len(), 1);
        assert!(
            !collector.instances()[0].forward_visible,
            "selected static-light shadow casters outside the forward set must not draw forward",
        );
        assert!(
            !collector.instances()[0].dynamic_shadow_visible,
            "static relevance alone must not admit an off-PVS mesh to dynamic depth",
        );
    }

    #[test]
    fn collect_retains_selected_static_shadow_caster_by_bounds_not_origin() {
        // Regression: off-PVS selected-static casters were retained only when
        // their model origin was inside the light. The renderer culls shadow
        // casters by transformed model bounds, so collection must use the same
        // conservative sphere-vs-AABB relevance.
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let mut world = single_cell_world_with_selected_static_shadow_light();
        world.lights[0].falloff_range = 5.0;
        world.light_influences[0].radius = 5.0;
        spawn_mesh(&mut registry, "wide-prop", Vec3::new(6.0, 0.0, 0.0));

        let mut tables = MeshClipTables::new();
        tables.insert_with_bounds(
            ModelHandle::from("wide-prop"),
            &[],
            Aabb {
                min: Vec3::new(-2.0, -0.5, -0.5),
                max: Vec3::new(0.0, 0.5, 0.5),
            },
        );

        collector.collect(
            &registry,
            &world,
            &VisibleCells::Culled(vec![1]),
            1.0,
            0.0,
            &tables,
            glam::Vec3::ZERO,
        );

        assert_eq!(collector.instances().len(), 1);
        assert!(
            !collector.instances()[0].forward_visible,
            "origin is outside radius, but transformed bounds intersect the selected static light",
        );
    }

    #[test]
    fn collect_keeps_visible_mesh_for_forward_and_shadow_plan() {
        // Visible meshes still enter the shared frame plan consumed by both the
        // forward pass and entity shadow depth pass.
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world_with_covering_shadow_light();
        spawn_mesh(&mut registry, "decraniated", Vec3::new(1.0, 0.0, 0.0));

        collector.collect(
            &registry,
            &world,
            &VisibleCells::Culled(vec![0]),
            1.0,
            0.0,
            &MeshClipTables::new(),
            glam::Vec3::ZERO,
        );
        assert_eq!(collector.instances().len(), 1);
        assert!(
            collector.instances()[0].forward_visible,
            "a visible mesh remains in the shared forward/shadow plan",
        );
    }

    #[test]
    fn collect_keeps_shadow_only_mesh_planned_but_out_of_forward_draws() {
        struct OneJointModel;

        impl postretro_render_cpu::mesh_instances::JointCounts for OneJointModel {
            fn joint_count(&self, _model: &postretro_model::ModelHandle) -> Option<u32> {
                Some(1)
            }

            fn model_bounds(
                &self,
                _model: &postretro_model::ModelHandle,
            ) -> postretro_render_data::cone_frustum::Aabb {
                Default::default()
            }
        }

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                MeshComponent::stateless("local-body".into()).with_shadow_only(true),
            )
            .unwrap();

        let mut collector = MeshRenderCollector::new();
        collector.collect(
            &registry,
            &single_cell_world(),
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );

        assert_eq!(collector.instances().len(), 1);
        assert!(
            !collector.instances()[0].forward_visible,
            "shadowOnly must suppress the forward draw while retaining the body",
        );
        assert!(collector.instances()[0].dynamic_shadow_visible);

        let plan = postretro_render_cpu::mesh_instances::plan_mesh_frame(
            collector.instances(),
            &OneJointModel,
        );
        assert_eq!(
            plan.instance_count, 1,
            "shadow-only body reaches the SSBO plan"
        );
        assert!(
            !plan.groups[0].instances[0].forward_visible,
            "the planned body remains excluded from the forward draw",
        );
        assert!(plan.groups[0].instances[0].dynamic_shadow_visible);
    }

    #[test]
    fn collect_keeps_off_pvs_shadow_only_mesh_for_dynamic_depth() {
        // Regression: collection dropped the local descriptor shadow-only body
        // before dynamic-light cone culling whenever its cell was outside PVS.
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                MeshComponent::stateless("local-body".into()).with_shadow_only(true),
            )
            .unwrap();
        let mut collector = MeshRenderCollector::new();

        collector.collect(
            &registry,
            &single_cell_world(),
            &VisibleCells::Culled(vec![1]),
            1.0,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );

        assert_eq!(collector.instances().len(), 1);
        assert!(!collector.instances()[0].forward_visible);
        assert!(
            collector.instances()[0].dynamic_shadow_visible,
            "explicit shadow-only intent survives absent PVS for per-light cone culling",
        );
    }

    #[test]
    fn collect_emits_skinned_attachment_at_modified_world_socket_pose() {
        use glam::{Quat, Vec3};
        use postretro_model::pose_modifier::{
            JointMask, ModifierEntry, PoseModifier, PoseModifierStack,
        };

        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        let mut child_mask = JointMask::new();
        assert!(child_mask.insert(1));
        let store = socket_pose_store(
            "holder",
            PoseModifierStack::new(vec![ModifierEntry {
                mask: child_mask,
                modifier: PoseModifier::AimPitchBend {
                    bend_weights: vec![1.0],
                },
            }]),
        );
        let mut states = HashMap::new();
        states.insert("idle".to_string(), state("idle", true, 0.0, Some(0)));
        let id = registry.spawn(Transform {
            position: Vec3::new(4.0, -1.0, 2.0),
            rotation: Quat::from_rotation_y(0.4),
            scale: Vec3::new(2.0, 3.0, 4.0),
        });
        let mut mesh = MeshComponent::animated(
            "holder".to_string(),
            MeshAnimation::new(states, "idle".to_string()),
        );
        let inputs = postretro_entities::PoseInputs {
            aim_pitch: 0.5,
            ..Default::default()
        };
        mesh.pose_inputs = Some(inputs);
        mesh.attachments
            .push(attachment(AttachmentBinding::Skinned(1), "hand-prop"));
        registry.set_component(id, mesh).unwrap();
        resolve_pending_animation_stamps(&mut registry, 0.0);

        let mut tables = MeshClipTables::new();
        tables.insert_with_bounds(
            ModelHandle::from("holder"),
            &clip_meta(&[("idle", 0.0)]),
            Aabb::default(),
        );
        collector.collect_with_hit_zones(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &tables,
            Vec3::ZERO,
            &store,
        );

        let instances = collector.instances();
        assert_eq!(instances.len(), 2, "holder plus one resolved attachment");
        let socket_matrix = glam::Mat4::from_translation(Vec3::new(3.0, 0.0, 0.0))
            * glam::Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0))
            * glam::Mat4::from_rotation_x(-inputs.aim_pitch);
        assert_mat4_approx(
            instances[1].transform,
            instances[0].transform * socket_matrix,
            "attachment composes the modified child world pose after the holder transform",
        );
        assert_eq!(instances[1].model, ModelHandle::from("hand-prop"));
        assert_eq!(
            instances[1].pose_inputs, None,
            "props carry no holder inputs"
        );
        assert_eq!(instances[1].sample, MeshSampleParams::rigid());
    }

    #[test]
    fn stateless_holder_and_attachment_share_rest_pose_policy() {
        // Regression: the body sampled clip zero while the socket sampled rest,
        // so a moving clip-zero joint detached an animation-free holder's prop.
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        let store = socket_pose_store(
            "holder",
            postretro_model::pose_modifier::PoseModifierStack::default(),
        );
        let id = registry.spawn(Transform::default());
        let mut mesh = MeshComponent::stateless("holder".to_string());
        mesh.attachments
            .push(attachment(AttachmentBinding::Skinned(1), "prop"));
        registry.set_component(id, mesh).unwrap();

        let mut tables = MeshClipTables::new();
        tables.insert_with_bounds(
            ModelHandle::from("holder"),
            &clip_meta(&[("clip-zero", 1.0)]),
            Aabb::default(),
        );
        collector.collect_with_hit_zones(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            0.5,
            &tables,
            Vec3::ZERO,
            &store,
        );

        let instances = collector.instances();
        assert_eq!(instances.len(), 2);
        assert_eq!(
            instances[0].sample,
            MeshSampleParams::rest(),
            "the holder body explicitly selects rest pose",
        );
        assert_mat4_approx(
            instances[1].transform,
            glam::Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0)),
            "the attachment resolves from the same rest pose, not moving clip zero",
        );
    }

    #[test]
    fn rigid_attachment_uses_rest_matrix_and_identity_palette_without_pose_sampling() {
        use glam::{Quat, Vec3};

        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        let id = registry.spawn(Transform {
            position: Vec3::new(2.0, 3.0, 4.0),
            rotation: Quat::from_rotation_z(0.3),
            scale: Vec3::new(1.5, 2.0, 0.5),
        });
        let rigid_socket = glam::Mat4::from_translation(Vec3::new(0.0, 1.0, -2.0));
        let mut mesh = MeshComponent::stateless("rigid-holder".to_string());
        mesh.attachments.push(attachment(
            AttachmentBinding::Rigid(rigid_socket),
            "rigid-prop",
        ));
        registry.set_component(id, mesh).unwrap();

        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            1.0,
            17.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );

        let instances = collector.instances();
        assert_eq!(instances.len(), 2, "rigid holder and prop both emit");
        let holder_transform = glam::Mat4::from_scale_rotation_translation(
            Vec3::new(1.5, 2.0, 0.5),
            Quat::from_rotation_z(0.3),
            Vec3::new(2.0, 3.0, 4.0),
        );
        assert_mat4_approx(
            instances[1].transform,
            holder_transform * rigid_socket,
            "rigid attachment reads its pre-resolved rest matrix directly",
        );
        assert_eq!(instances[1].pose_inputs, None);
        assert_eq!(instances[1].sample, MeshSampleParams::rigid());
        assert!(!instances[1].resample, "rigid prop has no pose to resample");
        assert_ne!(
            instances[0].palette_cache_key, instances[1].palette_cache_key,
            "rigid attachment must not alias its holder's palette-cache entry",
        );
    }

    // AC 16 (coop--remote-presentation-timeline): an undrawn holder emits no
    // body and no attachment in any view; a drawn one still draws at its
    // blended pose.
    #[test]
    fn mesh_collect_skips_undrawn_holder_and_its_attachments() {
        use glam::Vec3;

        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        let spawn_holder = |registry: &mut EntityRegistry, model: &str| {
            let id = registry.spawn(Transform::default());
            let mut mesh = MeshComponent::stateless(model.to_string());
            mesh.attachments.push(attachment(
                AttachmentBinding::Rigid(glam::Mat4::from_translation(Vec3::X)),
                "prop",
            ));
            registry.set_component(id, mesh).unwrap();
            id
        };
        let hidden = spawn_holder(&mut registry, "hidden-holder");
        let shown = spawn_holder(&mut registry, "shown-holder");
        registry.snapshot_transforms();
        for id in [hidden, shown] {
            registry
                .set_component(
                    id,
                    Transform {
                        position: Vec3::new(10.0, 0.0, 0.0),
                        ..Transform::default()
                    },
                )
                .unwrap();
        }
        registry.set_drawn(hidden, false).unwrap();

        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            0.5,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );

        let models: Vec<&str> = collector
            .instances()
            .iter()
            .map(|instance| instance.model.as_str())
            .collect();
        assert_eq!(
            models,
            ["shown-holder", "prop"],
            "the undrawn holder emits neither its body nor its attachment"
        );
        assert!(
            (collector.instances()[0].transform.w_axis.x - 5.0).abs() < 1.0e-4,
            "the drawn holder keeps its interpolated pose at alpha 0.5"
        );

        registry.set_drawn(hidden, true).unwrap();
        collector.collect(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            0.5,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );
        assert_eq!(
            collector.instances().len(),
            4,
            "shown again, the holder and its attachment draw"
        );
    }

    #[test]
    fn attachments_inherit_shadow_only_holder_visibility() {
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world_with_selected_static_shadow_light();
        let id = registry.spawn(Transform {
            position: Vec3::new(1.0, 0.0, 0.0),
            ..Transform::default()
        });
        let mut mesh = MeshComponent::stateless("holder".to_string());
        mesh.attachments.push(attachment(
            AttachmentBinding::Rigid(glam::Mat4::from_translation(Vec3::X)),
            "prop",
        ));
        registry.set_component(id, mesh).unwrap();

        collector.collect(
            &registry,
            &world,
            &VisibleCells::Culled(vec![1]),
            1.0,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );

        let instances = collector.instances();
        assert_eq!(
            instances.len(),
            2,
            "shadow-retained holder retains its prop"
        );
        assert!(
            instances.iter().all(|instance| !instance.forward_visible),
            "holder and prop share the same shadow-only visibility class",
        );
        assert!(
            instances
                .iter()
                .all(|instance| !instance.dynamic_shadow_visible),
            "promoted-static relevance must not leak into dynamic depth",
        );
    }

    #[test]
    fn skinned_attachment_forces_far_holder_resample_without_hit_zones_or_modifiers() {
        let mut registry = EntityRegistry::new();
        let mut collector = MeshRenderCollector::new();
        let world = single_cell_world();
        let store = socket_pose_store(
            "holder",
            postretro_model::pose_modifier::PoseModifierStack::default(),
        );
        let id = registry.spawn(Transform::default());
        let mut mesh = MeshComponent::stateless("holder".to_string());
        mesh.attachments
            .push(attachment(AttachmentBinding::Skinned(1), "prop"));
        registry.set_component(id, mesh).unwrap();

        for _ in 0..(RESAMPLE_STRIDE_FAR * 2) {
            collector.collect_with_hit_zones(
                &registry,
                &world,
                &VisibleCells::DrawAll,
                1.0,
                3.0,
                &MeshClipTables::new(),
                far_camera(),
                &store,
            );
            assert_eq!(collector.instances().len(), 2);
            assert_eq!(
                collector.resample_count(),
                1,
                "the holder palette must stay at the socket sample's anim-time",
            );
            assert!(collector.instances()[0].resample);
        }
    }

    #[test]
    fn remote_descriptor_attachment_emits_through_the_presentation_collector() {
        use postretro_entities::{EntityTypeDescriptor, MeshDescriptor};

        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        let descriptor = EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("remote-holder".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: Some(MeshDescriptor {
                model: "remote-holder-model".to_string(),
                shadow_only: false,
                attachments: [("socket".to_string(), "remote-prop".to_string())]
                    .into_iter()
                    .collect(),
                shadow_bias_scale: 1.0,
                animations: HashMap::new(),
                default_state: None,
                locomotion: None,
                mounts: None,
                glow: None,
            }),
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        };
        assert!(
            crate::scripting::builtins::net_descriptor::materialize_net_mesh_presentation(
                "remote-holder",
                &[descriptor],
                &mut registry,
                id,
                None,
            ),
            "remote descriptor materializes its presentation mesh",
        );
        let mut mesh = registry.get_component::<MeshComponent>(id).unwrap().clone();
        mesh.attachments[0].binding = AttachmentBinding::Rigid(glam::Mat4::IDENTITY);
        registry.set_component(id, mesh).unwrap();

        let mut collector = MeshRenderCollector::new();
        collector.collect(
            &registry,
            &single_cell_world(),
            &VisibleCells::DrawAll,
            1.0,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
        );
        assert_eq!(collector.instances().len(), 2);
        assert_eq!(
            collector.instances()[1].model,
            ModelHandle::from("remote-prop")
        );
    }

    /// One collection over `world` with the main view's `main` cells and the
    /// planar mirror's `mirror` cells.
    fn collect_mirrored(
        collector: &mut MeshRenderCollector,
        registry: &EntityRegistry,
        world: &LevelWorld,
        main: &VisibleCells,
        mirror: Option<&VisibleCells>,
    ) {
        collector.collect_with_mirror(
            registry,
            world,
            main,
            mirror,
            1.0,
            0.0,
            &MeshClipTables::new(),
            Vec3::ZERO,
            &HitZoneStore::new(),
            &mut FadePoseStore::default(),
            &ModelGlow::default(),
        );
    }

    // The mirror's cells add a mirror reach and nothing else: a mesh the main
    // view draws stays a forward caster (the mirror shares it where its cells
    // hold it), a mesh only the mirror's cells hold is collected for the
    // mirror alone, out of forward draws and shadow depth, and its attachment
    // inherits that reach.
    #[test]
    fn collect_with_mirror_tags_mirror_only_shared_and_hidden_meshes() {
        let mut registry = EntityRegistry::new();
        let world = two_cell_world_split_at_x_zero();
        spawn_mesh(&mut registry, "main", Vec3::new(1.0, 0.0, 0.0));
        let id = registry.spawn(Transform {
            position: Vec3::new(-1.0, 0.0, 0.0),
            ..Transform::default()
        });
        let mut mesh = MeshComponent::stateless("reflected".to_string());
        mesh.attachments.push(attachment(
            AttachmentBinding::Rigid(glam::Mat4::from_translation(Vec3::X)),
            "prop",
        ));
        registry.set_component(id, mesh).unwrap();
        let mut collector = MeshRenderCollector::new();
        let main = VisibleCells::Culled(vec![0]);

        collect_mirrored(&mut collector, &registry, &world, &main, None);
        let models: Vec<_> = collector
            .instances()
            .iter()
            .map(|i| i.model.as_str())
            .collect();
        assert_eq!(models, ["main"], "no mirror: the main view's cull alone");
        assert_eq!(collector.instances()[0].mirror, MirrorReach::Hidden);

        collect_mirrored(
            &mut collector,
            &registry,
            &world,
            &main,
            Some(&VisibleCells::Culled(vec![1])),
        );
        let by_model = |collector: &MeshRenderCollector, model: &str| {
            collector
                .instances()
                .iter()
                .filter(|instance| instance.model.as_str() == model)
                .cloned()
                .collect::<Vec<_>>()
        };
        let main_mesh = &by_model(&collector, "main")[0];
        assert!(main_mesh.forward_visible && main_mesh.dynamic_shadow_visible);
        assert_eq!(main_mesh.mirror, MirrorReach::Hidden);
        let reflected = by_model(&collector, "reflected");
        let prop = by_model(&collector, "prop");
        assert_eq!((reflected.len(), prop.len()), (1, 1));
        for instance in reflected.iter().chain(&prop) {
            assert!(!instance.forward_visible, "the main view never draws it");
            assert!(!instance.dynamic_shadow_visible, "nor casts it");
            assert_eq!(instance.mirror, MirrorReach::Only);
        }

        collect_mirrored(
            &mut collector,
            &registry,
            &world,
            &main,
            Some(&VisibleCells::Culled(vec![0, 1])),
        );
        assert_eq!(
            by_model(&collector, "main")[0].mirror,
            MirrorReach::AlsoMain
        );
        assert_eq!(
            by_model(&collector, "reflected")[0].mirror,
            MirrorReach::Only
        );
    }

    // Shadow casting is a main-view reach: a mesh only promoted-static
    // relevance keeps for the main view is shared with the mirror, never
    // mirror-only, and a shadow-only body the mirror reaches reflects there
    // while the main view still draws it only as a shadow.
    #[test]
    fn collect_with_mirror_keeps_shadow_casters_main_ranked() {
        let mut registry = EntityRegistry::new();
        let world = single_cell_world_with_selected_static_shadow_light();
        spawn_mesh(&mut registry, "caster", Vec3::new(1.0, 0.0, 0.0));
        let shadow_only = registry.spawn(Transform {
            position: Vec3::new(2.0, 0.0, 0.0),
            ..Transform::default()
        });
        registry
            .set_component(
                shadow_only,
                MeshComponent::stateless("body".into()).with_shadow_only(true),
            )
            .unwrap();
        let mut collector = MeshRenderCollector::new();

        collect_mirrored(
            &mut collector,
            &registry,
            &world,
            &VisibleCells::Culled(vec![1]),
            Some(&VisibleCells::Culled(vec![0])),
        );

        let caster = collector
            .instances()
            .iter()
            .find(|instance| instance.model.as_str() == "caster")
            .expect("static relevance keeps the caster");
        assert!(!caster.forward_visible && !caster.dynamic_shadow_visible);
        assert_eq!(caster.mirror, MirrorReach::AlsoMain);
        let body = collector
            .instances()
            .iter()
            .find(|instance| instance.model.as_str() == "body")
            .expect("a shadow-only body still casts");
        assert!(body.dynamic_shadow_visible && !body.forward_visible);
        assert_eq!(body.mirror, MirrorReach::AlsoMain);
    }
}
