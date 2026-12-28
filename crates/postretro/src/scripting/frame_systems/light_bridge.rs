// Scripting ↔ renderer bridge for map lights: entity registry → GPU light buffer.
// See: context/lib/scripting.md

use std::collections::{HashMap, HashSet};

use postretro_foundation::Vec3Lit;
use postretro_level_format::sh_volume::AnimationDescriptor;
use postretro_level_loader::{FalloffModel, LightType, MapLight, ShadowType};
use postretro_lighting::{GPU_LIGHT_SIZE, pack_light};
use postretro_render_cpu::sh_volume::{
    ANIMATION_DESCRIPTOR_SIZE, SCRIPTED_BRIGHTNESS_SLOT, SCRIPTED_COLOR_SLOT_F32,
    SCRIPTED_FLOATS_PER_LIGHT,
};
use postretro_render_data::influence::LightInfluence;
use postretro_renderer::{PROMOTE_SECONDS, RUNTIME_DYNAMIC_LIGHT_RESERVE};

use postretro_entities::components::light::LightAnimation;
use postretro_entities::components::light::{FalloffKind, LightComponent, LightKind};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::sprite_visual::SpriteVisual;
use postretro_entities::registry::{ComponentKind, EntityId, EntityRegistry, PresentationSurface};

/// Snapshot of a map light's component state as last observed by the bridge.
/// Dirty detection compares the live registry component against this value.
///
/// `animation_start_time` is `Some(t)` while a `play_count`-bounded animation
/// is running, where `t` is the engine time when the animation was last written.
/// `animation_cycle_index` identifies the finite period currently packed for
/// endpoint-clamped GPU sampling.
/// When `current_time − t` reaches `play_count × period_ms / 1000.0`, the bridge
/// samples the final keyframe, writes a static `LightComponent` back to the registry
/// (a `light 0` area light keeps a one-key hold: `check_play_count_completion`),
/// and clears the timing state. A component change observed between frames resets
/// `animation_start_time` to the current sample time. Identical rewrites and
/// same-frame restoration keep the running clock.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LightSnapshot {
    pub(crate) component: LightComponent,
    pub(crate) animation_start_time: Option<f32>,
    pub(crate) animation_cycle_index: u32,
    /// Final emitted radiance of a completed finite animation. The animation
    /// itself has been cleared, so this preserves the terminal brightness gate
    /// instead of making a settled black light look like an unanimated 1.0.
    pub(crate) settled_eligibility_radiance: Option<f32>,
}

/// Borrowed payload handed back to the renderer after `update`. The slices
/// remain valid until the next mutable bridge call; this lets the bridge retain
/// and reuse every staging allocation across render frames.
///
/// GPU buffer fields (`lights_bytes`, `descriptor_bytes`, `samples_bytes`) are
/// populated when `has_dirty_data` is true. A section-45 roster keeps that
/// flag true every frame: its forward tail must be restored to authored base
/// bytes before the renderer applies the current promotion weight.
/// `effective_brightness` is always populated — it is time-varying and must be
/// re-evaluated every frame for correct shadow-slot ranking.
///
/// - `lights_bytes` — packed `GpuLight` records for dynamic lights followed by
///   one section-45 animated-baked tail record per raw `AnimatedBakedLights`
///   roster row. The renderer multiplies every tail color by that row's current
///   promotion weight, so this bridge-owned copy deliberately remains authored
///   and unweighted.
/// - `descriptor_bytes` — one `AnimationDescriptor` per record in
///   `lights_bytes`. Animated-baked tail descriptors carry brightness/color
///   curves but deliberately omit direction curves so the runtime cone remains
///   at its authored rest direction.
/// - `samples_bytes` — packed f32 samples for the scripted-animation region
///   of `anim_samples`. The map-authored prefix uses full authored order, one
///   `SCRIPTED_FLOATS_PER_LIGHT`-wide slot per light; written at
///   `scripted_sample_byte_offset` by `Renderer::upload_bridge_samples`.
/// - `influence_bytes` — one packed influence sphere per record in
///   `lights_bytes`, in the same compact-plus-raw-roster order.
#[derive(Debug)]
pub(crate) struct LightBridgeUpdate<'a> {
    pub(crate) has_dirty_data: bool,
    pub(crate) lights_bytes: &'a [u8],
    pub(crate) descriptor_bytes: &'a [u8],
    pub(crate) influence_bytes: &'a [u8],
    pub(crate) samples_bytes: &'a [u8],
    /// One f32 per dynamic light (stable filtered-authored order). Always
    /// evaluated at the current frame time regardless of dirty state —
    /// shadow-slot suppression must track the live animation curve every frame.
    /// Color-only animations report `1.0`; `start_active: Some(false)` reports `0.0`.
    pub(crate) effective_brightness: &'a [f32],
    /// One forward-lookahead brightness maximum per animated baked light, in
    /// `AnimatedBakedLights` roster order. This is separate from
    /// `effective_brightness`: baked animated lights do not appear in the
    /// compact dynamic-light array, and promotion must never index them through
    /// that unrelated namespace.
    pub(crate) animated_window_brightness: &'a [f32],
    /// Compose-side descriptor writes for `_animated` (and other slot-bearing)
    /// lights. Each entry is `(animated_slot, 48-byte ANIMATION_DESCRIPTOR
    /// bytes)` — the renderer overwrites the compose descriptor buffer at the
    /// slot. Populated only when the bridge is dirty AND the affected light
    /// has a cached `animated_slot`. Empty otherwise.
    pub(crate) compose_descriptor_writes: &'a [(u32, [u8; ANIMATION_DESCRIPTOR_SIZE])],
}

/// State carried across frames. Owned by the game layer so the renderer never
/// holds component data.
#[derive(Clone)]
pub(crate) struct LightBridge {
    /// Authored map-light prefix followed by runtime-spawned dynamic lights.
    /// Authored indices stay stable. Despawned runtime entries remain as
    /// tombstones until a later spawn reuses their slot.
    entity_ids: Vec<EntityId>,
    authored_light_count: usize,
    /// Reclaimed runtime tombstone indices available for reuse. Until reuse,
    /// their retained slots preserve forward tombstones on every dirty repack
    /// and the GPU packing high-water mark. Runtime lights have no compose slot.
    free_slots: Vec<usize>,
    /// Dirty-tracking snapshots. `None` for an entry means the slot has never
    /// been snapshotted — treated as unconditionally dirty on first visit so
    /// the initial upload lands.
    snapshots: HashMap<EntityId, LightSnapshot>,
    /// Slot-bearing map lights whose compiler descriptor remains authoritative.
    /// The bridge latches a light out of this set on its first component
    /// mutation, after which script-authored clear/settle writes own the slot.
    preserve_baked_descriptors: HashSet<EntityId>,
    /// Shape metadata needed to re-pack. Parallels `entity_ids`.
    shape: Vec<MapLightShape>,
    /// Section-45 `AnimatedBakedLights` roster, expressed as the descriptor
    /// slot that resolves each roster row to its MapLight entity. The vector's
    /// position is the only promotion identity; descriptor slots are lookup
    /// keys and can be sparse or reordered.
    animated_baked_descriptor_indices: Vec<u32>,
    /// Cached raw `AnimatedBakedLights` row -> authored map-light index join.
    /// `None` preserves a sparse or bake-only roster row as a dark hole.
    animated_baked_map_indices: Vec<Option<usize>>,
    /// Static, slotless map lights for which the animation diagnostic has
    /// already been emitted. Map-light indices are stable for the level, so
    /// this avoids tying author-facing diagnostics to runtime `EntityId`s.
    warned_slotless_animation_indices: std::collections::HashSet<usize>,
    dirty: bool,
    /// f64 origins from level load. Preserved so round-tripping through the f32
    /// `LightComponent` doesn't drop precision on non-moving lights.
    cached_origins_f64: Vec<[f64; 3]>,
    /// Influence records parallel to `entity_ids`. Authored records preserve
    /// PRL data; runtime records derive from their spawn-time component.
    cached_influences: Vec<LightInfluence>,
    /// Body-matched render poses for runtime lights that follow their entity.
    /// Kept separately from the authored origin/influence caches so non-follow
    /// map lights retain their exact existing packing path.
    cached_follow_positions: Vec<Option<glam::Vec3>>,
    /// Float index into `anim_samples` where the scripted region starts
    /// (= FGD sample float count). Used to compute per-light absolute offsets.
    fgd_sample_float_count: u32,
    /// CPU mirror of the scripted-animation region in `anim_samples`. The
    /// map-authored prefix preserves full authored order.
    scripted_sample_buf: Vec<f32>,
    /// Reused output storage. `update` returns borrowed views so steady-state
    /// animated-baked frames can restore their raw forward tail without
    /// allocating or transferring these buffers away from the bridge.
    staged_lights_bytes: Vec<u8>,
    staged_descriptor_bytes: Vec<u8>,
    staged_influences: Vec<LightInfluence>,
    staged_influence_bytes: Vec<u8>,
    staged_samples_bytes: Vec<u8>,
    staged_effective_brightness: Vec<f32>,
    staged_animated_window_brightness: Vec<f32>,
    staged_compose_descriptor_writes: Vec<(u32, [u8; ANIMATION_DESCRIPTOR_SIZE])>,
    runtime_capacity_warned: bool,
    /// Last Light-column membership stamp examined by enrollment. Existing light
    /// mutations do not change it, so render frames with no spawn
    /// or removal skip the registry-wide discovery scan.
    observed_light_membership_generation: u64,
    /// Last registry drawn generation the packed buffers reflect. A light on
    /// an undrawn entity packs as a zeroed record while it keeps its slot, so
    /// any flip forces one repack (`entity_model.md` §5).
    observed_drawn_generation: u64,
    /// What lights that follow a glow multiply their intensity by this frame.
    followed_glows: crate::model_glow::FollowedLights,
    #[cfg(test)]
    enrollment_scan_count: usize,
}

/// Per-light fields not carried by `LightComponent` (runtime-only). Kept so
/// the bridge can rebuild a `MapLight` without the renderer re-supplying the
/// original list each frame.
#[derive(Debug, Clone)]
struct MapLightShape {
    is_dynamic: bool,
    cell_index: u32,
    /// Cached `MapLight.animated_slot` so the bridge can route
    /// `setLightAnimation` writes to the animated-compose descriptor buffer
    /// without re-querying the source.
    animated_slot: Option<u32>,
    /// Level-authored cone used by section-45's baked delta and promoted depth
    /// cache. Direction curves may animate other paths, but must never mutate
    /// this rest cone for an animated-baked raw-tail record.
    authored_rest_direction: [f32; 3],
    /// Raw section-45 rows joined to this authored map light. Built once when
    /// the promotion roster is installed so per-frame packing never scans it.
    animated_baked_raw_indices: Vec<usize>,
    /// An area light authored at `light 0` with a compose slot. Its faces'
    /// glow entries take the `light 0` form, which reads brightness and colour
    /// from the compose descriptor's curves alone, so a settle must keep them
    /// there (`check_play_count_completion`). Keyed on the authored
    /// intensity, the one the glow entry was compiled from, so a lit light a
    /// fade settled at 0 keeps folding.
    light_zero_area: bool,
    /// Runtime tombstones are reclaimed exactly once after their entity
    /// disappears. Reuse resets this marker for the new entity.
    reclaimed: bool,
}

impl LightBridge {
    pub(crate) fn new() -> Self {
        Self {
            entity_ids: Vec::new(),
            authored_light_count: 0,
            free_slots: Vec::new(),
            snapshots: HashMap::new(),
            preserve_baked_descriptors: HashSet::new(),
            shape: Vec::new(),
            animated_baked_descriptor_indices: Vec::new(),
            animated_baked_map_indices: Vec::new(),
            warned_slotless_animation_indices: std::collections::HashSet::new(),
            dirty: false,
            cached_origins_f64: Vec::new(),
            cached_influences: Vec::new(),
            cached_follow_positions: Vec::new(),
            fgd_sample_float_count: 0,
            scripted_sample_buf: Vec::new(),
            staged_lights_bytes: Vec::new(),
            staged_descriptor_bytes: Vec::new(),
            staged_influences: Vec::new(),
            staged_influence_bytes: Vec::new(),
            staged_samples_bytes: Vec::new(),
            staged_effective_brightness: Vec::new(),
            staged_animated_window_brightness: Vec::new(),
            staged_compose_descriptor_writes: Vec::new(),
            runtime_capacity_warned: false,
            observed_light_membership_generation: u64::MAX,
            observed_drawn_generation: u64::MAX,
            followed_glows: Default::default(),
            #[cfg(test)]
            enrollment_scan_count: 0,
        }
    }

    /// Take the glow strengths this frame's lights follow, before
    /// [`Self::update`] packs them.
    pub(crate) fn follow_glows(
        &mut self,
        registry: &EntityRegistry,
        strengths: &HashMap<EntityId, f32>,
    ) {
        let surface = registry.presentation();
        self.dirty |= self
            .followed_glows
            .update(strengths, |id| surface.draws(id));
    }

    pub(crate) fn clear(&mut self) {
        self.entity_ids.clear();
        self.authored_light_count = 0;
        self.free_slots.clear();
        self.snapshots.clear();
        self.preserve_baked_descriptors.clear();
        self.shape.clear();
        self.animated_baked_descriptor_indices.clear();
        self.animated_baked_map_indices.clear();
        self.warned_slotless_animation_indices.clear();
        self.dirty = false;
        self.cached_origins_f64.clear();
        self.cached_influences.clear();
        self.cached_follow_positions.clear();
        self.fgd_sample_float_count = 0;
        self.scripted_sample_buf.clear();
        self.staged_lights_bytes.clear();
        self.staged_descriptor_bytes.clear();
        self.staged_influences.clear();
        self.staged_influence_bytes.clear();
        self.staged_samples_bytes.clear();
        self.staged_effective_brightness.clear();
        self.staged_animated_window_brightness.clear();
        self.staged_compose_descriptor_writes.clear();
        self.runtime_capacity_warned = false;
        self.observed_light_membership_generation = u64::MAX;
        self.observed_drawn_generation = u64::MAX;
        self.followed_glows.clear();
        #[cfg(test)]
        {
            self.enrollment_scan_count = 0;
        }
    }

    /// Whether `light`'s animation is the one `id` already runs.
    pub(crate) fn runs_animation(&self, id: EntityId, light: &LightComponent) -> bool {
        self.snapshots.get(&id).is_some_and(|snapshot| {
            snapshot.animation_start_time.is_some()
                && snapshot.component.animation == light.animation
        })
    }

    /// Cache an applied component before normal bridge sampling. `None` keeps
    /// an existing local start, or leaves first sight lazy until `update`.
    pub(crate) fn seed_replicated_state(
        &mut self,
        registry: &EntityRegistry,
        id: EntityId,
        start: Option<f64>,
    ) -> bool {
        if start.is_some_and(|value| !value.is_finite() || !(value as f32).is_finite()) {
            return false;
        }
        let Ok(component) = registry.get_component::<LightComponent>(id) else {
            return false;
        };
        let animation_start_time = component.animation.as_ref().and_then(|_| {
            start.map(|value| value as f32).or_else(|| {
                self.snapshots
                    .get(&id)
                    .and_then(|snapshot| snapshot.animation_start_time)
            })
        });
        self.snapshots.insert(
            id,
            LightSnapshot {
                component: component.clone(),
                animation_start_time,
                animation_cycle_index: 0,
                settled_eligibility_radiance: None,
            },
        );
        self.preserve_baked_descriptors.remove(&id);
        self.dirty = true;
        true
    }

    #[allow(dead_code)]
    pub(crate) fn light_count(&self) -> usize {
        self.entity_ids.len()
    }

    pub(crate) fn entity_for_map_index(&self, map_index: usize) -> Option<EntityId> {
        self.entity_ids
            .get(..self.authored_light_count)?
            .get(map_index)
            .copied()
    }

    pub(crate) fn map_index_for_entity(&self, entity: EntityId) -> Option<usize> {
        self.entity_ids
            .get(..self.authored_light_count)?
            .iter()
            .position(|id| *id == entity)
    }

    pub(crate) fn map_origin_for_entity(&self, entity: EntityId) -> Option<glam::Vec3> {
        let index = self.map_index_for_entity(entity)?;
        Some(glam::Vec3::from_array(
            self.cached_origins_f64[index].map(|value| value as f32),
        ))
    }

    /// Set the section-45 roster used by animated shadow-promotion gating.
    /// Each input value is a compose descriptor slot used only to locate the
    /// corresponding map-light entity; the output brightness vector is always
    /// indexed by this slice's *position* (`AnimatedBakedLights` index).
    pub(crate) fn set_animated_baked_promotion_roster(
        &mut self,
        animation_descriptor_indices: &[u32],
    ) {
        self.animated_baked_descriptor_indices.clear();
        self.animated_baked_descriptor_indices
            .extend_from_slice(animation_descriptor_indices);
        self.rebuild_animated_baked_map_join();
    }

    /// Send the whole payload again at the next update: the renderer rejected
    /// the last one and kept its prior snapshot, or holds another bridge's.
    pub(crate) fn resend(&mut self) {
        self.dirty = true;
    }

    fn rebuild_animated_baked_map_join(&mut self) {
        for shape in &mut self.shape {
            shape.animated_baked_raw_indices.clear();
        }

        let mut descriptor_to_map_index = HashMap::new();
        for (map_index, shape) in self.shape.iter().enumerate() {
            if !shape.is_dynamic
                && let Some(descriptor_index) = shape.animated_slot
            {
                // Match the former linear search: the first authored map light
                // wins if malformed input repeats a descriptor slot.
                descriptor_to_map_index
                    .entry(descriptor_index)
                    .or_insert(map_index);
            }
        }

        self.animated_baked_map_indices.clear();
        self.animated_baked_map_indices
            .reserve(self.animated_baked_descriptor_indices.len());
        for (raw_index, descriptor_index) in self
            .animated_baked_descriptor_indices
            .iter()
            .copied()
            .enumerate()
        {
            let map_index = descriptor_to_map_index.get(&descriptor_index).copied();
            self.animated_baked_map_indices.push(map_index);
            if let Some(map_index) = map_index {
                self.shape[map_index]
                    .animated_baked_raw_indices
                    .push(raw_index);
            }
        }
    }

    /// Collect all tracked lights (FGD map-authored + descriptor-spawned dynamic)
    /// as `(MapLight, brightness_multiplier)` pairs, reading live component
    /// state from the registry.
    ///
    /// Used by `FogVolumeBridge::update_points` so script-spawned dynamic lights
    /// contribute alongside map-authored lights. The brightness multiplier is
    /// paired with each `MapLight` here so the two cannot drift out of alignment
    /// when component lookups fail (the previous parallel-`Vec<f32>` API silently
    /// shifted the multipliers by one slot per missing component).
    ///
    /// `current_time` matches `LightBridge::update`'s clock — seconds since
    /// level load — so animated brightness is sampled the same way the GPU
    /// path samples it. Lights on undrawn entities are omitted, as the GPU
    /// path packs them zeroed.
    pub(crate) fn collect_all_as_map_lights(
        &self,
        registry: &EntityRegistry,
        current_time: f32,
    ) -> Vec<(MapLight, f32)> {
        // An undrawn entity's light is not presented, so it is skipped here as
        // its zeroed GPU record is.
        let surface = registry.presentation();
        self.entity_ids
            .iter()
            .enumerate()
            .filter_map(|(map_idx, &id)| {
                let component = surface
                    .get_component::<postretro_entities::components::light::LightComponent>(id)
                    .ok()?;
                let brightness =
                    eval_effective_brightness(component, self.snapshots.get(&id), current_time);
                let mut map_light = component_to_map_light(
                    component,
                    self.cached_follow_positions[map_idx]
                        .map(position_to_origin_f64)
                        .unwrap_or(self.cached_origins_f64[map_idx]),
                    self.shape[map_idx].is_dynamic,
                    self.shape[map_idx].cell_index,
                );
                if let Some(radius) =
                    eval_animated_radius(component, self.snapshots.get(&id), current_time)
                {
                    map_light.falloff_range = radius;
                }
                self.followed_glows.apply(id, component, &mut map_light);
                Some((map_light, brightness))
            })
            .collect()
    }

    /// Populate the entity registry with one entity per map light. Called once at level load.
    ///
    /// f64 → f32 origin conversion happens here — the only seam that touches
    /// both precisions. The f64 source is cached; script-facing
    /// `LightComponent.origin` is f32.
    #[cfg(test)]
    pub(crate) fn populate_from_level(
        &mut self,
        lights: &[MapLight],
        registry: &mut EntityRegistry,
        fgd_sample_float_count: u32,
    ) {
        self.populate_from_level_with_influences(
            lights,
            &[],
            &[],
            registry,
            fgd_sample_float_count,
        );
    }

    pub(crate) fn populate_from_level_with_influences(
        &mut self,
        lights: &[MapLight],
        light_influences: &[LightInfluence],
        baked_descriptors: &[AnimationDescriptor],
        registry: &mut EntityRegistry,
        fgd_sample_float_count: u32,
    ) {
        self.entity_ids.clear();
        self.authored_light_count = 0;
        self.free_slots.clear();
        self.snapshots.clear();
        self.preserve_baked_descriptors.clear();
        self.shape.clear();
        self.animated_baked_descriptor_indices.clear();
        self.animated_baked_map_indices.clear();
        self.warned_slotless_animation_indices.clear();
        self.cached_origins_f64.clear();
        self.cached_influences.clear();
        self.cached_follow_positions.clear();
        self.entity_ids.reserve(lights.len());
        self.shape.reserve(lights.len());
        self.cached_origins_f64.reserve(lights.len());
        self.cached_influences.reserve(lights.len());
        self.cached_follow_positions.reserve(lights.len());
        self.fgd_sample_float_count = fgd_sample_float_count;
        self.scripted_sample_buf = vec![0.0f32; lights.len() * SCRIPTED_FLOATS_PER_LIGHT];

        self.runtime_capacity_warned = false;

        for (map_idx, light) in lights.iter().enumerate() {
            let baked_descriptor = light
                .animated_slot
                .and_then(|slot| baked_descriptors.get(slot as usize));
            let component = map_light_to_component(light, baked_descriptor);
            let Some(id) = registry.try_spawn(Default::default(), &[]) else {
                log::warn!(
                    "[LightBridge] entity registry exhausted; dropping map light (index {}). \
                     Further map lights in this level will not appear in the scripting surface.",
                    self.entity_ids.len()
                );
                break;
            };
            let _ = registry.set_component(id, component);
            if !light.tags.is_empty() {
                let _ = registry.set_tags(id, light.tags.clone());
            }
            self.entity_ids.push(id);
            self.shape.push(MapLightShape {
                is_dynamic: light.is_dynamic,
                cell_index: light.cell_index,
                animated_slot: light.animated_slot,
                authored_rest_direction: light.cone_direction,
                animated_baked_raw_indices: Vec::new(),
                light_zero_area: matches!(light.light_type, LightType::Area)
                    && light.intensity == 0.0
                    && light.animated_slot.is_some(),
                reclaimed: false,
            });
            self.cached_origins_f64.push(light.origin);
            self.cached_influences.push(
                light_influences
                    .get(map_idx)
                    .cloned()
                    .unwrap_or_else(uncullable_light_influence),
            );
            self.cached_follow_positions.push(None);
            if baked_descriptor.is_some() {
                let component = registry
                    .get_component::<LightComponent>(id)
                    .expect("light component was installed before snapshot")
                    .clone();
                self.snapshots.insert(
                    id,
                    LightSnapshot {
                        component,
                        animation_start_time: None,
                        animation_cycle_index: 0,
                        settled_eligibility_radiance: None,
                    },
                );
                self.preserve_baked_descriptors.insert(id);
            }
        }
        self.authored_light_count = self.entity_ids.len();
        // Force one post-install discovery pass: descriptor/runtime lights may
        // already exist beside the authored prefix when this bridge is populated.
        self.observed_light_membership_generation = u64::MAX;

        // Ensure the initial pack lands even when no script mutates on frame one.
        self.dirty = true;
    }

    /// Pick up `LightComponent` entities that were spawned outside of
    /// `populate_from_level` — typically by the data-archetype sweep, which
    /// runs after `App::resumed()` (where `populate_from_level` is called)
    /// during the first `RedrawRequested` once the data script has populated
    /// the entity-type registry. It may be called every fixed or render frame:
    /// the registry's Light-membership stamp bypasses the discovery scan unless
    /// a light was added or removed.
    ///
    /// Any `LightComponent` entity not already tracked in `self.entity_ids`
    /// reuses a reclaimed runtime slot, or extends the parallel arrays when
    /// needed, so its component participates in the per-frame dirty/pack loop.
    /// Enrollment reads spawn-time origin and influence data but does not mutate
    /// the component. The next `update` produces its initial GPU upload.
    ///
    /// Descriptor-spawned lights are always dynamic
    /// (`data_archetype.rs` forces `is_dynamic = true` regardless of source);
    /// they have no cell assignment yet, so `cell_index` is recorded as
    /// `u32::MAX` — the unassigned sentinel. Replace with a real cell index
    /// when runtime-spawned light cell assignment is implemented.
    /// The cached f64 origin mirrors the f32 component origin
    /// (descriptor-spawn is f32 from the start; there is no f64 source).
    pub(crate) fn absorb_dynamic_lights(&mut self, registry: &EntityRegistry) {
        let membership_generation = registry.light_membership_generation();
        if membership_generation == self.observed_light_membership_generation {
            return;
        }

        // Replicated state may be seeded before reserve admission. Those lights
        // never enter entity_ids when capacity is full, so tracked-slot cleanup
        // cannot retire their snapshots. Keep live pending seeds (and their
        // clocks), checking generation-valid Light membership only when it changes.
        let previous_snapshot_count = self.snapshots.len();
        self.snapshots
            .retain(|id, _| registry.get_component::<LightComponent>(*id).is_ok());
        // Authored removals still need their forward/compose tombstone upload
        // even though the sampling loop will no longer find the old snapshot.
        self.dirty |= self.snapshots.len() != previous_snapshot_count;

        // Reclaim missing tracked lights before checking capacity. A contact can
        // remove its travel light and spawn a short impact flash in one frame; the
        // replacement may safely overwrite that slot in the same full repack.
        self.reclaim_missing_runtime_slots(registry);

        // Runtime spawns are rare. Once membership changes, scan without allocating;
        // membership remains a linear check against the reserve-bounded tracked ids.
        #[cfg(test)]
        {
            self.enrollment_scan_count += 1;
        }
        let mut absorbed_any = false;
        for (id, _) in registry.iter_with_kind(ComponentKind::Light) {
            if self.entity_ids.contains(&id) {
                continue;
            }

            let live_runtime_count =
                self.entity_ids.len() - self.authored_light_count - self.free_slots.len();
            if live_runtime_count >= RUNTIME_DYNAMIC_LIGHT_RESERVE {
                if !self.runtime_capacity_warned {
                    self.runtime_capacity_warned = true;
                    log::warn!(
                        "[LightBridge] runtime dynamic-light reserve ({}) exhausted; \
                         additional spawned lights will not render. Further warnings suppressed.",
                        RUNTIME_DYNAMIC_LIGHT_RESERVE,
                    );
                }
                continue;
            }

            // Read the component to capture the spawn-time f32 origin so the
            // f64 cache matches what the bridge will hand back to the renderer
            // when it round-trips through `component_to_map_light`.
            let (origin_f64, influence) = match registry.get_component::<LightComponent>(id) {
                Ok(component) => (
                    [
                        component.origin[0] as f64,
                        component.origin[1] as f64,
                        component.origin[2] as f64,
                    ],
                    component_to_influence(component),
                ),
                Err(_) => continue,
            };

            let runtime_shape = MapLightShape {
                is_dynamic: true,
                cell_index: u32::MAX,
                // Script-spawned dynamic lights have no baked slot; the
                // bridge routes them via the legacy forward path.
                animated_slot: None,
                authored_rest_direction: [0.0, 0.0, 0.0],
                animated_baked_raw_indices: Vec::new(),
                light_zero_area: false,
                reclaimed: false,
            };
            if let Some(slot) = self.free_slots.pop() {
                self.entity_ids[slot] = id;
                self.shape[slot] = runtime_shape;
                self.cached_origins_f64[slot] = origin_f64;
                self.cached_influences[slot] = influence;
                self.cached_follow_positions[slot] = None;
            } else {
                self.entity_ids.push(id);
                self.shape.push(runtime_shape);
                self.cached_origins_f64.push(origin_f64);
                self.cached_influences.push(influence);
                self.cached_follow_positions.push(None);
            }
            absorbed_any = true;
        }

        self.observed_light_membership_generation = membership_generation;

        if !absorbed_any {
            return;
        }

        // Resize scripted-sample mirror to match the new entity count and
        // mark dirty so the next `update` rebuilds the GPU buffers including
        // the new entries.
        self.scripted_sample_buf
            .resize(self.entity_ids.len() * SCRIPTED_FLOATS_PER_LIGHT, 0.0);
        self.dirty = true;
    }

    fn reclaim_missing_runtime_slots(&mut self, registry: &EntityRegistry) {
        for map_idx in self.authored_light_count..self.entity_ids.len() {
            let id = self.entity_ids[map_idx];
            if registry.get_component::<LightComponent>(id).is_ok() || self.shape[map_idx].reclaimed
            {
                continue;
            }
            self.shape[map_idx].reclaimed = true;
            self.free_slots.push(map_idx);
            self.snapshots.remove(&id);
            self.dirty = true;
        }
    }

    /// Detect mutations, settle completed `play_count`-bounded animations, and
    /// return repacked buffers when anything changed.
    ///
    /// `current_time` is seconds since level load. Only consulted for
    /// `play_count`-bounded animations.
    pub(crate) fn update(
        &mut self,
        registry: &mut EntityRegistry,
        current_time: f32,
        alpha: f32,
    ) -> Option<LightBridgeUpdate<'_>> {
        // Frame-end reactions can spawn lights after the last fixed-tick enrollment.
        // Enroll before sampling on every role, including frames without a tick, so
        // a finite animation starts at the same frame clock captured for replication.
        self.absorb_dynamic_lights(registry);
        if self.entity_ids.is_empty() {
            return None;
        }
        // Lights on undrawn entities pack zeroed; a flip anywhere repacks once.
        let drawn_generation = registry.presentation().drawn_generation();
        if drawn_generation != self.observed_drawn_generation {
            self.observed_drawn_generation = drawn_generation;
            self.dirty = true;
        }

        // Walk stable tracked slots rather than the registry's full iterator.
        // The authored prefix never moves; runtime lights may reuse tombstones
        // in place without changing slot indices.
        // Settled animations are collected and written back after the loop to
        // avoid aliasing the registry borrow.
        let mut settled: Vec<(usize, EntityId, LightComponent, bool)> = Vec::new();
        for (map_idx, &id) in self.entity_ids.iter().enumerate() {
            let Ok(current) = registry.get_component::<LightComponent>(id) else {
                // A tracked light that disappears must force one tombstone
                // upload; otherwise its last forward or compose record stays live.
                if map_idx >= self.authored_light_count && !self.shape[map_idx].reclaimed {
                    self.shape[map_idx].reclaimed = true;
                    self.free_slots.push(map_idx);
                    self.dirty = true;
                }
                if self.snapshots.remove(&id).is_some() {
                    self.dirty = true;
                }
                continue;
            };

            // A hidden light's follow pose is not presented: it neither moves
            // the cache nor dirties the buffers, so a hidden body in flight
            // costs no repack. Its animation clock below keeps running.
            let surface = registry.presentation();
            let followed_position = if surface.draws(id) {
                follow_transform_position(surface, id, current, alpha)
            } else {
                self.cached_follow_positions[map_idx]
            };
            if self.cached_follow_positions[map_idx] != followed_position {
                self.cached_follow_positions[map_idx] = followed_position;
                self.dirty = true;
            }

            let shape = &self.shape[map_idx];
            if !shape.is_dynamic
                && shape.animated_slot.is_none()
                && current.animation.is_some()
                && self.warned_slotless_animation_indices.insert(map_idx)
            {
                let tags = registry.get_tags(id).unwrap_or(&[]);
                log::warn!(
                    "[LightBridge] static map light {map_idx} (tags: {tags:?}) received an animation but has no animated compose slot; its baked contribution will not animate. Use script-derived membership or `_animated 1`."
                );
            }
            let snapshot = self.snapshots.get(&id);

            let changed = match snapshot {
                Some(snap) => snap.component != *current,
                None => true,
            };

            // A replacement starts this frame; its duration cannot use the old start.
            if !changed
                && let Some(settled_component) = check_play_count_completion(
                    current,
                    snapshot,
                    current_time,
                    // An area light has no cone; its loader-zeroed rest
                    // direction must not become a settled cone.
                    (!shape.animated_baked_raw_indices.is_empty()
                        && !matches!(current.light_type, LightKind::Area))
                    .then_some(shape.authored_rest_direction),
                    shape.light_zero_area,
                )
            {
                let had_radius_animation = current
                    .animation
                    .as_ref()
                    .is_some_and(|animation| animation.radius.is_some());
                settled.push((map_idx, id, settled_component, had_radius_animation));
                continue;
            }

            // Radius is evaluated CPU-side and changes the packed forward
            // range plus its paired culling sphere, so it cannot share the
            // GPU-only brightness/color dirty behavior. A stationary impact
            // flash has no follow-pose movement to make this frame dirty.
            if current
                .animation
                .as_ref()
                .is_some_and(|animation| animation.radius.is_some())
            {
                self.dirty = true;
            }

            let cycle_index = if changed {
                0
            } else {
                finite_animation_cycle_index(current, snapshot, current_time)
            };
            let cycle_changed =
                snapshot.is_some_and(|snapshot| snapshot.animation_cycle_index != cycle_index);

            let lazy_start = snapshot
                .is_some_and(|snapshot| snapshot.animation_start_time.is_none())
                && current.animation.as_ref().is_some_and(|animation| {
                    animation.play_count.is_some_and(|count| count > 0)
                        && animation.start_active.unwrap_or(true)
                });
            if changed || cycle_changed || lazy_start {
                if changed {
                    self.preserve_baked_descriptors.remove(&id);
                }
                self.dirty = true;
                let mut new_start = if changed {
                    None
                } else {
                    snapshot.and_then(|snapshot| snapshot.animation_start_time)
                };
                if let Some(anim) = &current.animation
                    && anim.play_count.is_some_and(|count| count > 0)
                    && anim.start_active.unwrap_or(true)
                    && (changed || lazy_start)
                {
                    // Record start time so completion can fire on a future frame.
                    // An observed component change starts at this sample;
                    // identical writes or same-frame restoration retain the start.
                    new_start = Some(current_time);
                }
                self.snapshots.insert(
                    id,
                    LightSnapshot {
                        component: current.clone(),
                        animation_start_time: new_start,
                        animation_cycle_index: cycle_index,
                        settled_eligibility_radiance: None,
                    },
                );
            }
        }

        // Commit settled components so a subsequent `getMapEntities` observes
        // post-animation state: static, or a `light 0` area light's one-key
        // hold (`check_play_count_completion`).
        for (map_idx, id, settled_component, had_radius_animation) in settled {
            // Stale-id error means the entity was despawned between read and write; ignore.
            let _ = registry.set_component(id, settled_component.clone());
            if had_radius_animation {
                // The active-curve pack path above overrides this cache every
                // frame. Keep its final value after clearing `animation` so
                // the completion frame and later static frames retain the
                // radius paired with the settled `GpuLight` range.
                self.cached_influences[map_idx].radius = settled_component.falloff_range;
            }
            let settled_eligibility_radiance = settled_radiance(&settled_component);
            self.snapshots.insert(
                id,
                LightSnapshot {
                    component: settled_component,
                    animation_start_time: None,
                    animation_cycle_index: 0,
                    settled_eligibility_radiance: Some(settled_eligibility_radiance),
                },
            );
            self.dirty = true;
        }

        // Compute before the dirty guard — effective_brightness is time-varying.
        // The GPU evaluates animation curves continuously; the CPU suppression
        // check must track the same curve every frame so shadow slots are gained
        // and lost promptly. Previously frozen at the dirty frame, which locked
        // shadow slot assignment to the state at levelLoad animation time.
        // Read through the presentation surface: a hidden light reports 0 so
        // it wins no shadow slot.
        let surface = registry.presentation();
        self.staged_effective_brightness.clear();
        for (&id, shape) in self.entity_ids.iter().zip(&self.shape) {
            if !shape.is_dynamic {
                continue;
            }
            let brightness = surface
                .get_component::<LightComponent>(id)
                .map(|component| {
                    eval_shadow_eligibility_brightness(
                        component,
                        self.snapshots.get(&id),
                        current_time,
                    )
                })
                .unwrap_or(0.0);
            self.staged_effective_brightness.push(brightness);
        }

        // This is intentionally a separate roster from the dynamic vector
        // above. Its index is the explicit section-45 `AnimatedBakedLights`
        // roster order. `animated_slot` is only a descriptor lookup key, so a
        // missing/bake-only map light leaves a dark hole rather than shifting
        // every later AnimatedBakedLights index into the wrong brightness row.
        self.staged_animated_window_brightness.clear();
        for &map_index in &self.animated_baked_map_indices {
            let brightness = map_index
                .and_then(|map_index| self.entity_ids.get(map_index))
                .and_then(|id| {
                    surface
                        .get_component::<LightComponent>(*id)
                        .ok()
                        .map(|component| {
                            animated_promotion_window_max(
                                component,
                                self.snapshots.get(id),
                                current_time,
                            )
                        })
                })
                .unwrap_or(0.0);
            self.staged_animated_window_brightness.push(brightness);
        }

        // Section-45 forward records are patched with a renderer-owned weight
        // after bridge upload. Re-emit their authored base bytes each frame so
        // a prior frame's `color × w` cannot compound into the next frame.
        let emit_animated_forward_tail = !self.animated_baked_descriptor_indices.is_empty();
        if !self.dirty && !emit_animated_forward_tail {
            self.clear_staged_gpu_data();
            return Some(self.staged_update(false));
        }
        self.dirty = false;

        let dynamic_light_count = self.shape.iter().filter(|shape| shape.is_dynamic).count();
        let animated_baked_count = self.animated_baked_descriptor_indices.len();
        let forward_count = dynamic_light_count + animated_baked_count;
        // Allocate the final compact-prefix + raw-roster layout up front. Raw
        // section-45 position is the promotion identity, so unmatched rows
        // remain zeroed holes rather than compacting later entries.
        self.staged_lights_bytes
            .resize(forward_count * GPU_LIGHT_SIZE, 0);
        self.staged_lights_bytes.fill(0);
        self.staged_descriptor_bytes
            .resize(forward_count * ANIMATION_DESCRIPTOR_SIZE, 0);
        self.staged_descriptor_bytes.fill(0);
        self.staged_influences.resize(
            forward_count,
            LightInfluence {
                center: glam::Vec3::ZERO,
                radius: 0.0,
            },
        );
        self.staged_influences.fill(LightInfluence {
            center: glam::Vec3::ZERO,
            radius: 0.0,
        });
        self.staged_compose_descriptor_writes.clear();
        let mut dynamic_record_index = 0usize;

        self.scripted_sample_buf.fill(0.0);

        for (map_idx, &id) in self.entity_ids.iter().enumerate() {
            // A light on an undrawn entity packs as a missing one does, but
            // keeps its slot: it packs normally again once shown.
            let Ok(component) = surface.get_component::<LightComponent>(id) else {
                // A missing dynamic entity still occupies its compact forward
                // slot. A missing slot-bearing static entity similarly needs
                // an explicit compose tombstone or its last baked delta stays
                // active indefinitely.
                if self.shape[map_idx].is_dynamic {
                    self.staged_influences[dynamic_record_index] =
                        self.cached_influences[map_idx].clone();
                    dynamic_record_index += 1;
                }
                if let Some(slot) = self.shape[map_idx].animated_slot {
                    self.staged_compose_descriptor_writes
                        .push((slot, [0u8; ANIMATION_DESCRIPTOR_SIZE]));
                }
                continue;
            };

            let followed_position = self.cached_follow_positions[map_idx];
            let sampled_radius =
                eval_animated_radius(component, self.snapshots.get(&id), current_time);
            let mut map_light = component_to_map_light(
                component,
                followed_position
                    .map(position_to_origin_f64)
                    .unwrap_or(self.cached_origins_f64[map_idx]),
                self.shape[map_idx].is_dynamic,
                self.shape[map_idx].cell_index,
            );
            if let Some(radius) = sampled_radius {
                map_light.falloff_range = radius;
            }
            self.followed_glows.apply(id, component, &mut map_light);
            if !self.shape[map_idx].animated_baked_raw_indices.is_empty() {
                map_light.cone_direction = self.shape[map_idx].authored_rest_direction;
            }
            // A color curve replaces authored hue. Preserve intensity in the
            // forward record even when the authored base color is black; the
            // renderer later multiplies this record by promotion weight `w`.
            let mut forward_map_light = map_light.clone();
            if component
                .animation
                .as_ref()
                .and_then(|animation| animation.color.as_ref())
                .is_some_and(|samples| !samples.is_empty())
            {
                forward_map_light.color = [1.0; 3];
            }
            let light_base =
                self.fgd_sample_float_count + (map_idx as u32) * (SCRIPTED_FLOATS_PER_LIGHT as u32);
            let brightness_offset = light_base;
            let color_offset = light_base + SCRIPTED_BRIGHTNESS_SLOT as u32;

            let slot_start = map_idx * SCRIPTED_FLOATS_PER_LIGHT;
            if let Some(anim) = &component.animation {
                if let Some(brightness) = &anim.brightness {
                    let count = brightness.len().min(SCRIPTED_BRIGHTNESS_SLOT);
                    self.scripted_sample_buf[slot_start..slot_start + count]
                        .copy_from_slice(&brightness[..count]);
                }
                if let Some(color_samples) = &anim.color {
                    let max_color = SCRIPTED_COLOR_SLOT_F32 / 3;
                    let count = color_samples.len().min(max_color);
                    let color_slot = slot_start + SCRIPTED_BRIGHTNESS_SLOT;
                    for (i, cv) in color_samples.iter().take(count).enumerate() {
                        let rgb = cv.as_f32_3();
                        self.scripted_sample_buf[color_slot + i * 3] = rgb[0];
                        self.scripted_sample_buf[color_slot + i * 3 + 1] = rgb[1];
                        self.scripted_sample_buf[color_slot + i * 3 + 2] = rgb[2];
                    }
                }
            }

            let snapshot = self.snapshots.get(&id);
            let forward_desc = pack_forward_animation_descriptor(
                component,
                snapshot,
                brightness_offset,
                color_offset,
            );
            if self.shape[map_idx].is_dynamic {
                let light_start = dynamic_record_index * GPU_LIGHT_SIZE;
                self.staged_lights_bytes[light_start..light_start + GPU_LIGHT_SIZE]
                    .copy_from_slice(&pack_light(&forward_map_light));
                let descriptor_start = dynamic_record_index * ANIMATION_DESCRIPTOR_SIZE;
                self.staged_descriptor_bytes
                    [descriptor_start..descriptor_start + ANIMATION_DESCRIPTOR_SIZE]
                    .copy_from_slice(&forward_desc);
                let mut influence = self.cached_influences[map_idx].clone();
                if let Some(position) = followed_position {
                    influence.center = position;
                }
                if let Some(radius) = sampled_radius {
                    influence.radius = radius;
                }
                self.staged_influences[dynamic_record_index] = influence;
                dynamic_record_index += 1;
            }

            // A baked animated record is always present in the forward tail,
            // even while unpromoted. Its base color is intentionally unweighted
            // here; `update_dynamic_light_slots` applies the same state.weight
            // that Pass B converts to `(1 - w)`. Direction animation is not
            // packed by `pack_forward_animation_descriptor`, so `map_light`'s
            // authored rest cone is the only runtime direction.
            if !self.shape[map_idx].is_dynamic {
                let mut influence = self.cached_influences[map_idx].clone();
                if let Some(position) = followed_position {
                    influence.center = position;
                }
                if let Some(radius) = sampled_radius {
                    influence.radius = radius;
                }
                let packed_light = pack_light(&forward_map_light);
                for &raw_index in &self.shape[map_idx].animated_baked_raw_indices {
                    let forward_index = dynamic_light_count + raw_index;
                    let light_start = forward_index * GPU_LIGHT_SIZE;
                    self.staged_lights_bytes[light_start..light_start + GPU_LIGHT_SIZE]
                        .copy_from_slice(&packed_light);
                    let descriptor_start = forward_index * ANIMATION_DESCRIPTOR_SIZE;
                    self.staged_descriptor_bytes
                        [descriptor_start..descriptor_start + ANIMATION_DESCRIPTOR_SIZE]
                        .copy_from_slice(&forward_desc);
                    self.staged_influences[forward_index] = influence.clone();
                }
            }

            // For `_animated` (and other slot-bearing) lights, also queue a
            // write into the animated-compose descriptor buffer at the cached
            // section slot. The compose pass reads the same 48-byte stride
            // from its own descriptor buffer (group 1 binding 4) — the offsets
            // we just baked point into the shared `anim_samples` scripted
            // region, which both the forward and compose paths sample.
            if let Some(slot) = self.shape[map_idx].animated_slot
                && !self.preserve_baked_descriptors.contains(&id)
            {
                self.staged_compose_descriptor_writes.push((
                    slot,
                    pack_compose_animation_descriptor(
                        component,
                        snapshot,
                        brightness_offset,
                        color_offset,
                    ),
                ));
            }
        }

        debug_assert_eq!(dynamic_record_index, dynamic_light_count);

        // Matches `postretro_render_cpu::sh_volume` sample packing: native-endian f32 bytes.
        self.staged_samples_bytes.clear();
        self.staged_samples_bytes
            .reserve(self.scripted_sample_buf.len() * size_of::<f32>());
        for &sample in &self.scripted_sample_buf {
            self.staged_samples_bytes
                .extend_from_slice(&sample.to_ne_bytes());
        }
        self.staged_influence_bytes.clear();
        postretro_lighting::influence::pack_influence_into(
            &mut self.staged_influence_bytes,
            &self.staged_influences,
        );

        Some(self.staged_update(true))
    }

    fn clear_staged_gpu_data(&mut self) {
        self.staged_lights_bytes.clear();
        self.staged_descriptor_bytes.clear();
        self.staged_influences.clear();
        self.staged_influence_bytes.clear();
        self.staged_samples_bytes.clear();
        self.staged_compose_descriptor_writes.clear();
    }

    fn staged_update(&self, has_dirty_data: bool) -> LightBridgeUpdate<'_> {
        LightBridgeUpdate {
            has_dirty_data,
            lights_bytes: &self.staged_lights_bytes,
            descriptor_bytes: &self.staged_descriptor_bytes,
            influence_bytes: &self.staged_influence_bytes,
            samples_bytes: &self.staged_samples_bytes,
            effective_brightness: &self.staged_effective_brightness,
            animated_window_brightness: &self.staged_animated_window_brightness,
            compose_descriptor_writes: &self.staged_compose_descriptor_writes,
        }
    }
}

impl Default for LightBridge {
    fn default() -> Self {
        Self::new()
    }
}

fn map_light_to_component(
    light: &MapLight,
    baked_descriptor: Option<&AnimationDescriptor>,
) -> LightComponent {
    let light_type = match light.light_type {
        LightType::Point => LightKind::Point,
        LightType::Spot => LightKind::Spot,
        LightType::Directional => LightKind::Directional,
        LightType::Area => LightKind::Area,
    };
    let falloff_model = match light.falloff_model {
        FalloffModel::Linear => FalloffKind::Linear,
        FalloffModel::InverseDistance => FalloffKind::InverseDistance,
        FalloffModel::InverseSquared => FalloffKind::InverseSquared,
    };
    let is_spot = matches!(light_type, LightKind::Spot);
    let is_directional = matches!(light_type, LightKind::Directional);
    LightComponent {
        origin: [
            light.origin[0] as f32,
            light.origin[1] as f32,
            light.origin[2] as f32,
        ],
        light_type,
        intensity: light.intensity,
        color: light.color,
        falloff_model,
        falloff_range: light.falloff_range,
        cone_angle_inner: if is_spot {
            Some(light.cone_angle_inner)
        } else {
            None
        },
        cone_angle_outer: if is_spot {
            Some(light.cone_angle_outer)
        } else {
            None
        },
        cone_direction: if is_spot || is_directional {
            Some(light.cone_direction)
        } else {
            None
        },
        is_dynamic: light.is_dynamic,
        animated_slot: light.animated_slot,
        follow_transform: false,
        carrier: None,
        animation: baked_descriptor.map(|descriptor| LightAnimation {
            period_ms: descriptor.period * 1000.0,
            phase: Some(descriptor.phase),
            play_count: None,
            start_active: Some(descriptor.start_active != 0),
            brightness: (!descriptor.brightness.is_empty()).then(|| descriptor.brightness.clone()),
            color: (!descriptor.color.is_empty())
                .then(|| descriptor.color.iter().copied().map(Vec3Lit).collect()),
            direction: (!descriptor.direction.is_empty())
                .then(|| descriptor.direction.iter().copied().map(Vec3Lit).collect()),
            radius: None,
        }),
        follow_glow: false,
    }
}

fn component_to_map_light(
    component: &LightComponent,
    origin_f64: [f64; 3],
    is_dynamic: bool,
    cell_index: u32,
) -> MapLight {
    let light_type = match component.light_type {
        LightKind::Point => LightType::Point,
        LightKind::Spot => LightType::Spot,
        LightKind::Directional => LightType::Directional,
        // An area light's light is baked and it is never dynamic or promoted;
        // the record packed from it carries zero colour (`pack_light_with_slot`).
        LightKind::Area => LightType::Area,
    };
    let falloff_model = match component.falloff_model {
        FalloffKind::Linear => FalloffModel::Linear,
        FalloffKind::InverseDistance => FalloffModel::InverseDistance,
        FalloffKind::InverseSquared => FalloffModel::InverseSquared,
    };
    MapLight {
        // Preserve the cached f64 origin — round-tripping through the f32
        // component would drop precision for no reason.
        origin: origin_f64,
        light_type,
        intensity: component.intensity,
        color: component.color,
        falloff_model,
        falloff_range: component.falloff_range,
        cone_angle_inner: component.cone_angle_inner.unwrap_or(0.0),
        cone_angle_outer: component.cone_angle_outer.unwrap_or(0.0),
        cone_direction: component.cone_direction.unwrap_or([0.0, 0.0, 0.0]),
        is_dynamic,
        // Script-spawned lights have no authoring surface for the shadow-pool
        // opt-in, so they remain non-shadow-casting unless that capability is
        // deliberately added to the entity light contract.
        casts_entity_shadows: false,
        animated_slot: None,
        tags: vec![],
        cell_index,
        // Script-spawned lights have no authoring surface for `_shadow_type`
        // and `LightComponent` does not carry it; default `StaticLightMap`
        // (same gap as `casts_entity_shadows` above). Preserving the tag
        // through the component is part of the broader entity-model migration.
        shadow_type: ShadowType::StaticLightMap,
    }
}

/// Resolve a mover-attached light from the exact pose its projectile body uses
/// in the current render frame. Sprite bodies deliberately take the raw tick
/// transform because billboard collection does not interpolate them; rigid
/// model bodies use the same interpolated transform as mesh collection. An
/// unrepresentable carrier composition returns `None`, retaining the authored
/// finite position instead of packing a non-finite GPU position.
fn follow_transform_position(
    surface: PresentationSurface<'_>,
    id: EntityId,
    component: &LightComponent,
    alpha: f32,
) -> Option<glam::Vec3> {
    if let Some(carrier) = component.carrier.as_ref() {
        return surface
            .interpolated_transform(carrier.mover_entity, alpha)
            .ok()
            .and_then(|transform| {
                let rotation = glam::DQuat::from_xyzw(
                    f64::from(transform.rotation.x),
                    f64::from(transform.rotation.y),
                    f64::from(transform.rotation.z),
                    f64::from(transform.rotation.w),
                );
                let local_offset = glam::DVec3::new(
                    f64::from(carrier.local_offset.x),
                    f64::from(carrier.local_offset.y),
                    f64::from(carrier.local_offset.z),
                );
                let position = glam::DVec3::new(
                    f64::from(transform.position.x),
                    f64::from(transform.position.y),
                    f64::from(transform.position.z),
                ) + rotation * local_offset;
                let narrowed =
                    glam::Vec3::new(position.x as f32, position.y as f32, position.z as f32);
                narrowed.is_finite().then_some(narrowed)
            });
    }
    if !component.follow_transform {
        return None;
    }
    if surface.get_component::<SpriteVisual>(id).is_ok() {
        return surface
            .transform(id)
            .ok()
            .map(|transform| transform.position);
    }
    if surface.get_component::<MeshComponent>(id).is_ok() {
        return surface
            .interpolated_transform(id, alpha)
            .ok()
            .map(|transform| transform.position);
    }
    // A follow light is expected to accompany one of the two projectile body
    // components above. If presentation is mid-transition, still use the
    // entity's current live pose rather than the spawn-origin cache.
    surface
        .transform(id)
        .ok()
        .map(|transform| transform.position)
}

fn position_to_origin_f64(position: glam::Vec3) -> [f64; 3] {
    [position.x as f64, position.y as f64, position.z as f64]
}

fn uncullable_light_influence() -> LightInfluence {
    LightInfluence {
        center: glam::Vec3::ZERO,
        radius: f32::MAX,
    }
}

fn component_to_influence(component: &LightComponent) -> LightInfluence {
    LightInfluence {
        center: glam::Vec3::from_array(component.origin),
        radius: if matches!(component.light_type, LightKind::Directional) {
            f32::MAX
        } else {
            component.falloff_range.max(0.0)
        },
    }
}

/// CPU mirror of `sample_curve_catmull_rom` from `curve_eval.wgsl`.
/// Closed-loop uniform Catmull-Rom (tension 0.5) at normalized cycle position
/// `cycle_t` ∈ [0, 1).
///
/// Must stay numerically equivalent to the WGSL helper — drift between
/// CPU/GPU evaluation would let a light flicker into a shadow slot it
/// should not own.
fn sample_brightness_at(samples: &[f32], cycle_t: f32) -> f32 {
    let count = samples.len();
    if count == 0 {
        return 1.0;
    }
    if count == 1 {
        return samples[0];
    }
    let scaled = cycle_t * count as f32;
    let i1 = (scaled.floor() as usize) % count;
    let i0 = (i1 + count - 1) % count;
    let i2 = (i1 + 1) % count;
    let i3 = (i1 + 2) % count;
    let f = scaled.fract();
    let (p0, p1, p2, p3) = (samples[i0], samples[i1], samples[i2], samples[i3]);
    let a = -0.5 * p0 + 1.5 * p1 - 1.5 * p2 + 0.5 * p3;
    let b = p0 - 2.5 * p1 + 2.0 * p2 - 0.5 * p3;
    let c = -0.5 * p0 + 0.5 * p2;
    let d = p1;
    ((a * f + b) * f + c) * f + d
}

/// Endpoint-clamped Catmull-Rom sampling for finite animations. Samples are
/// uniformly spaced over inclusive `[0, 1]`, so `t == 1` is the final keyframe
/// rather than the closed curve's first keyframe.
fn sample_brightness_at_open(samples: &[f32], t: f32) -> f32 {
    let count = samples.len();
    if count == 0 {
        return 1.0;
    }
    if count == 1 {
        return samples[0];
    }
    let last = count - 1;
    let scaled = t.clamp(0.0, 1.0) * last as f32;
    let i1 = (scaled.floor() as usize).min(last);
    let i0 = i1.saturating_sub(1);
    let i2 = (i1 + 1).min(last);
    let i3 = (i1 + 2).min(last);
    let f = scaled.fract();
    let (p0, p1, p2, p3) = (samples[i0], samples[i1], samples[i2], samples[i3]);
    let a = -0.5 * p0 + 1.5 * p1 - 1.5 * p2 + 0.5 * p3;
    let b = p0 - 2.5 * p1 + 2.0 * p2 - 0.5 * p3;
    let c = -0.5 * p0 + 0.5 * p2;
    let d = p1;
    ((a * f + b) * f + c) * f + d
}

fn finite_animation_cycle_index(
    component: &LightComponent,
    snapshot: Option<&LightSnapshot>,
    current_time: f32,
) -> u32 {
    let Some(anim) = component.animation.as_ref() else {
        return 0;
    };
    if !anim.start_active.unwrap_or(true) {
        return 0;
    }
    let Some(play_count) = anim.play_count.filter(|&count| count > 0) else {
        return 0;
    };
    let Some(start) = snapshot.and_then(|snapshot| snapshot.animation_start_time) else {
        return 0;
    };
    let period_s = anim.period_ms / 1000.0;
    if period_s <= 0.0 {
        return 0;
    }
    ((current_time - start).max(0.0) / period_s)
        .floor()
        .min(play_count.saturating_sub(1) as f32) as u32
}

/// Current effective brightness for shadow-slot suppression. Mirrors GPU
/// animation evaluation; called every frame, not just on dirty frames.
fn eval_effective_brightness(
    component: &LightComponent,
    snapshot: Option<&LightSnapshot>,
    current_time: f32,
) -> f32 {
    match &component.animation {
        None => 1.0,
        Some(anim) => {
            if anim.start_active == Some(false) {
                0.0
            } else if let Some(brightness) = &anim.brightness
                && !brightness.is_empty()
            {
                sample_light_animation_curve(anim, snapshot, current_time, brightness)
            } else {
                1.0
            }
        }
    }
}

fn eval_shadow_eligibility_brightness(
    component: &LightComponent,
    snapshot: Option<&LightSnapshot>,
    current_time: f32,
) -> f32 {
    if component.animation.is_none() {
        return snapshot
            .and_then(|snapshot| snapshot.settled_eligibility_radiance)
            .unwrap_or(1.0);
    }
    eval_effective_brightness(component, snapshot, current_time)
}

/// Maximum brightness the animated-baked promotion gate can expect during its
/// fade-in window. The renderer ramps for [`PROMOTE_SECONDS`], so looking ahead
/// by that exact real-time duration lets `w` reach one before a bright curve
/// interval begins. This is an eligibility signal only; GPU curve evaluation
/// remains the radiance source for both compose and forward paths.
fn animated_promotion_window_max(
    component: &LightComponent,
    snapshot: Option<&LightSnapshot>,
    current_time: f32,
) -> f32 {
    let Some(animation) = component.animation.as_ref() else {
        return snapshot
            .and_then(|snapshot| snapshot.settled_eligibility_radiance)
            .unwrap_or(1.0);
    };
    if animation.start_active == Some(false) {
        return 0.0;
    }
    let Some(samples) = animation
        .brightness
        .as_deref()
        .filter(|samples| !samples.is_empty())
    else {
        return 1.0;
    };

    let period_s = animation.period_ms / 1000.0;
    // Degenerate animated periods freeze at the first curve value in the
    // runtime sampler. Reading that exact value prevents both dark lights
    // retaining a slot and bright lights being accidentally suppressed.
    if period_s <= 0.0 {
        return sample_brightness_at(samples, 0.0);
    }

    let phase = animation.phase.unwrap_or(0.0).rem_euclid(1.0);
    if animation.play_count.is_some_and(|count| count > 0)
        && let Some(snapshot) = snapshot
        && let Some(start) = snapshot.animation_start_time
    {
        let cycle_start = start + snapshot.animation_cycle_index as f32 * period_s;
        let start_t = phase + ((current_time - cycle_start) / period_s) * (1.0 - phase);
        let end_t = start_t + PROMOTE_SECONDS * (1.0 - phase) / period_s;
        return open_curve_window_max(samples, start_t, end_t);
    }

    let start_t = (current_time / period_s + phase).rem_euclid(1.0);
    let window_t = PROMOTE_SECONDS / period_s;
    closed_curve_window_max(samples, start_t, window_t)
}

/// Find the closed Catmull-Rom maximum over a normalized forward window.
/// Besides boundaries and knots, each intersected cubic contributes any
/// interior derivative roots. This matters because Catmull-Rom can overshoot
/// above every authored sample between two equal bright knots.
fn closed_curve_window_max(samples: &[f32], start_t: f32, window_t: f32) -> f32 {
    if samples.len() <= 1 || window_t >= 1.0 {
        return closed_curve_full_max(samples);
    }
    let segment_count = samples.len();
    let count = segment_count as f32;
    let start = start_t.rem_euclid(1.0);
    let end = start + window_t.max(0.0);
    let scaled_start = start * count;
    let scaled_end = end * count;
    let first_segment = scaled_start.floor() as usize;
    let last_segment = scaled_end.floor() as usize;
    let mut max_brightness = f32::NEG_INFINITY;
    for unwrapped_segment in first_segment..=last_segment {
        let segment = unwrapped_segment % segment_count;
        let min_f = if unwrapped_segment == first_segment {
            scaled_start - first_segment as f32
        } else {
            0.0
        };
        let max_f = if unwrapped_segment == last_segment {
            scaled_end - last_segment as f32
        } else {
            1.0
        };
        max_brightness =
            max_brightness.max(closed_catmull_segment_max(samples, segment, min_f, max_f));
    }
    max_brightness
}

fn closed_curve_full_max(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 1.0;
    }
    (0..samples.len())
        .map(|segment| closed_catmull_segment_max(samples, segment, 0.0, 1.0))
        .fold(f32::NEG_INFINITY, f32::max)
}

/// Endpoint-clamped equivalent of [`closed_curve_window_max`] for a finite
/// animation. The window cannot wrap past its final keyframe.
fn open_curve_window_max(samples: &[f32], start_t: f32, end_t: f32) -> f32 {
    if samples.len() <= 1 {
        return sample_brightness_at_open(samples, start_t);
    }
    let start = start_t.clamp(0.0, 1.0);
    let end = end_t.clamp(start, 1.0);
    let segment_count = samples.len() - 1;
    let scaled_start = start * segment_count as f32;
    let scaled_end = end * segment_count as f32;
    let first_segment = (scaled_start.floor() as usize).min(segment_count - 1);
    let last_segment = (scaled_end.floor() as usize).min(segment_count - 1);
    let mut max_brightness = f32::NEG_INFINITY;
    for segment in first_segment..=last_segment {
        let min_f = if segment == first_segment {
            scaled_start - segment as f32
        } else {
            0.0
        };
        let max_f = if segment == last_segment {
            scaled_end - segment as f32
        } else {
            1.0
        };
        max_brightness =
            max_brightness.max(open_catmull_segment_max(samples, segment, min_f, max_f));
    }
    max_brightness
}

fn closed_catmull_segment_max(samples: &[f32], segment: usize, min_f: f32, max_f: f32) -> f32 {
    let count = samples.len();
    catmull_segment_max(
        samples[(segment + count - 1) % count],
        samples[segment],
        samples[(segment + 1) % count],
        samples[(segment + 2) % count],
        min_f,
        max_f,
    )
}

fn open_catmull_segment_max(samples: &[f32], segment: usize, min_f: f32, max_f: f32) -> f32 {
    let last = samples.len() - 1;
    catmull_segment_max(
        samples[segment.saturating_sub(1)],
        samples[segment],
        samples[(segment + 1).min(last)],
        samples[(segment + 2).min(last)],
        min_f,
        max_f,
    )
}

fn catmull_segment_max(p0: f32, p1: f32, p2: f32, p3: f32, min_f: f32, max_f: f32) -> f32 {
    let min_f = min_f.clamp(0.0, 1.0);
    let max_f = max_f.clamp(min_f, 1.0);
    let a = -0.5 * p0 + 1.5 * p1 - 1.5 * p2 + 0.5 * p3;
    let b = p0 - 2.5 * p1 + 2.0 * p2 - 0.5 * p3;
    let c = -0.5 * p0 + 0.5 * p2;
    let sample = |f: f32| ((a * f + b) * f + c) * f + p1;
    let mut maximum = sample(min_f).max(sample(max_f));
    let derivative_a = 3.0 * a;
    let derivative_b = 2.0 * b;
    if derivative_a.abs() <= f32::EPSILON {
        if derivative_b.abs() > f32::EPSILON {
            let root = -c / derivative_b;
            if root >= min_f && root <= max_f {
                maximum = maximum.max(sample(root));
            }
        }
        return maximum;
    }
    let discriminant = derivative_b * derivative_b - 4.0 * derivative_a * c;
    if discriminant < 0.0 {
        return maximum;
    }
    let sqrt_discriminant = discriminant.sqrt();
    for root in [
        (-derivative_b - sqrt_discriminant) / (2.0 * derivative_a),
        (-derivative_b + sqrt_discriminant) / (2.0 * derivative_a),
    ] {
        if root >= min_f && root <= max_f {
            maximum = maximum.max(sample(root));
        }
    }
    maximum
}

/// Current sampled falloff range, when an animation owns the radius channel.
/// Radius follows the brightness timing contract exactly, but stays CPU-side:
/// shaders only receive its result through the packed `GpuLight` range.
fn eval_animated_radius(
    component: &LightComponent,
    snapshot: Option<&LightSnapshot>,
    current_time: f32,
) -> Option<f32> {
    let animation = component.animation.as_ref()?;
    let radius = animation.radius.as_deref()?;
    Some(sample_light_animation_curve(
        animation,
        snapshot,
        current_time,
        radius,
    ))
}

/// Sample a scalar light-animation channel using the same closed-loop and
/// finite endpoint-clamped timing as brightness. `sample_brightness_at` names
/// the existing CPU/WGSL Catmull-Rom mirror; scalar radius curves deliberately
/// use that same evaluator.
fn sample_light_animation_curve(
    animation: &LightAnimation,
    snapshot: Option<&LightSnapshot>,
    current_time: f32,
    samples: &[f32],
) -> f32 {
    let period_s = animation.period_ms / 1000.0;
    if period_s <= 0.0 {
        return sample_brightness_at(samples, 0.0);
    }

    let phase = animation.phase.unwrap_or(0.0).rem_euclid(1.0);
    if animation.play_count.is_some_and(|count| count > 0)
        && let Some(snapshot) = snapshot
        && let Some(start) = snapshot.animation_start_time
    {
        let cycle_start = start + snapshot.animation_cycle_index as f32 * period_s;
        let open_t = phase + ((current_time - cycle_start) / period_s) * (1.0 - phase);
        sample_brightness_at_open(samples, open_t)
    } else {
        let cycle_t = (current_time / period_s + phase).rem_euclid(1.0);
        sample_brightness_at(samples, cycle_t)
    }
}

/// Pack one `LightComponent`'s animation state into the 48-byte descriptor
/// layout owned by `postretro_render_cpu::sh_volume` and consumed by WGSL.
///
/// Forward descriptors use an all-zero sentinel for `animation == None` so
/// direct-light shaders fall back to packed `GpuLight` fields. Compose
/// descriptors instead stay active with authored radiance because their baked
/// weight-map path has no direct-light fallback.
///
/// **`play_count` is stripped:** the GPU never sees completion bounds. The
/// CPU-side bridge resets finite descriptors once per period and handles
/// completion by writing final radiance back as static `intensity`/`color`
/// before clearing `animation` (a `light 0` area light instead holds it in a
/// one-key loop: `check_play_count_completion`). A negative packed period
/// selects the shared endpoint-clamped curve mode; positive periods remain
/// closed loops.
///
/// Sample payloads live in a separate `anim_samples` storage buffer addressed
/// by per-descriptor offsets.
fn pack_forward_animation_descriptor(
    component: &LightComponent,
    snapshot: Option<&LightSnapshot>,
    brightness_offset: u32,
    color_offset: u32,
) -> [u8; ANIMATION_DESCRIPTOR_SIZE] {
    let base_color = if component
        .animation
        .as_ref()
        .and_then(|animation| animation.color.as_ref())
        .is_some_and(|samples| !samples.is_empty())
    {
        [1.0; 3]
    } else {
        component.color
    };
    pack_animation_descriptor(
        component,
        brightness_offset,
        color_offset,
        base_color,
        false,
        snapshot,
    )
}

fn pack_compose_animation_descriptor(
    component: &LightComponent,
    snapshot: Option<&LightSnapshot>,
    brightness_offset: u32,
    color_offset: u32,
) -> [u8; ANIMATION_DESCRIPTOR_SIZE] {
    let base_color = if component
        .animation
        .as_ref()
        .and_then(|animation| animation.color.as_ref())
        .is_some_and(|samples| !samples.is_empty())
    {
        [component.intensity; 3]
    } else {
        [
            component.color[0] * component.intensity,
            component.color[1] * component.intensity,
            component.color[2] * component.intensity,
        ]
    };
    pack_animation_descriptor(
        component,
        brightness_offset,
        color_offset,
        base_color,
        true,
        snapshot,
    )
}

pub(crate) fn pack_animation_descriptor(
    component: &LightComponent,
    brightness_offset: u32,
    color_offset: u32,
    base_color: [f32; 3],
    active_without_animation: bool,
    snapshot: Option<&LightSnapshot>,
) -> [u8; ANIMATION_DESCRIPTOR_SIZE] {
    let mut bytes = [0u8; ANIMATION_DESCRIPTOR_SIZE];
    let Some(anim) = &component.animation else {
        // Forward uses the zero sentinel to fall back to `GpuLight`. Compose
        // has no such fallback: a reserved static slot stays active and reads
        // authored radiance from `base_color` when no curve is installed.
        if active_without_animation {
            bytes[0..4].copy_from_slice(&1.0f32.to_ne_bytes());
            bytes[16..20].copy_from_slice(&base_color[0].to_ne_bytes());
            bytes[20..24].copy_from_slice(&base_color[1].to_ne_bytes());
            bytes[24..28].copy_from_slice(&base_color[2].to_ne_bytes());
            bytes[36..40].copy_from_slice(&1u32.to_ne_bytes());
        }
        return bytes;
    };

    // GPU uses seconds; script-side tracks ms. A negative period is the
    // descriptor-only marker for endpoint-clamped finite sampling. Its
    // magnitude and phase map the current authored period from the authored
    // starting phase through t=1 (the final keyframe).
    let period_s = anim.period_ms / 1000.0;
    let authored_phase = anim.phase.unwrap_or(0.0).rem_euclid(1.0);
    let (packed_period, packed_phase) = if anim.play_count.is_some_and(|count| count > 0)
        && let Some(snapshot) = snapshot
        && let Some(start) = snapshot.animation_start_time
    {
        let cycle_start = start + snapshot.animation_cycle_index as f32 * period_s;
        let open_period = period_s / (1.0 - authored_phase).max(1.0e-6);
        (-open_period, authored_phase - cycle_start / open_period)
    } else {
        (period_s, authored_phase)
    };
    bytes[0..4].copy_from_slice(&packed_period.to_ne_bytes());
    bytes[4..8].copy_from_slice(&packed_phase.to_ne_bytes());

    let brightness_count: u32 = anim
        .brightness
        .as_ref()
        .map_or(0, |v| v.len().min(SCRIPTED_BRIGHTNESS_SLOT) as u32);
    bytes[8..12].copy_from_slice(&brightness_offset.to_ne_bytes());
    bytes[12..16].copy_from_slice(&brightness_count.to_ne_bytes());

    bytes[16..20].copy_from_slice(&base_color[0].to_ne_bytes());
    bytes[20..24].copy_from_slice(&base_color[1].to_ne_bytes());
    bytes[24..28].copy_from_slice(&base_color[2].to_ne_bytes());

    let color_count: u32 = anim
        .color
        .as_ref()
        .map_or(0, |v| v.len().min(SCRIPTED_COLOR_SLOT_F32 / 3) as u32);
    bytes[28..32].copy_from_slice(&color_offset.to_ne_bytes());
    bytes[32..36].copy_from_slice(&color_count.to_ne_bytes());

    // `None` defaults to active; `Some(false)` keeps this descriptor dark
    // until an explicit mutation replaces or clears it.
    let active: u32 = u32::from(anim.start_active.unwrap_or(true));
    bytes[36..40].copy_from_slice(&active.to_ne_bytes());

    // bytes[40..48] reserved for the direction channel.
    bytes
}

/// If `current` carries a `play_count`-bounded animation that has elapsed,
/// sample the final keyframe and return the settled static `LightComponent`.
/// Decoupled from mutation so `update`'s diff pass can hold a shared borrow.
///
/// `light_zero_area` (an area light authored at `light 0`, with a compose
/// slot) settles to a looping one-key hold of the final brightness and colour
/// instead of folding them into `intensity` and `color`.
///
/// Why: the fold multiplies the final brightness into an intensity of 0,
/// which loses it, and its glow entry's `light 0` form reads brightness and
/// colour from the compose curves alone, never `intensity` or the component
/// colour (`forward.wgsl` `area_glow_factor`). Folded, a fade or colour shot
/// would snap the faces back to `_glow × _color` on the settle frame. The hold
/// lives in the registry component, as a lit light's folded intensity does, so
/// every peer reaches it the same way: a replicated one-shot settles to the
/// same hold on host, client and late joiner, and a later captured write
/// replaces it as it replaces any animation. Scripts see it as the light's
/// `animation`: `playCount` null, one key per channel the shot carried.
/// Clearing it returns the faces to `_glow × _color`, the light's rest state,
/// where clearing a lit light's settled fold keeps the folded brightness.
/// Lit lights fold as before, byte for byte.
fn check_play_count_completion(
    current: &LightComponent,
    snapshot: Option<&LightSnapshot>,
    current_time: f32,
    baked_rest_direction: Option<[f32; 3]>,
    light_zero_area: bool,
) -> Option<LightComponent> {
    let anim = current.animation.as_ref()?;
    if !anim.start_active.unwrap_or(true) {
        return None;
    }
    let play_count = anim.play_count?;
    // play_count == 0 is nonsensical; treat as "never completes".
    if play_count == 0 || anim.period_ms <= 0.0 {
        return None;
    }
    let start = snapshot.and_then(|s| s.animation_start_time)?;
    let total_duration_s = (play_count as f32) * anim.period_ms / 1000.0;
    if current_time - start < total_duration_s {
        return None;
    }

    let mut settled = current.clone();
    let final_brightness = anim
        .brightness
        .as_ref()
        .and_then(|brightness| brightness.last().copied());
    let final_color = anim.color.as_ref().and_then(|color| color.last().copied());
    let hold = if light_zero_area {
        (final_brightness.is_some() || final_color.is_some()).then(|| LightAnimation {
            period_ms: anim.period_ms,
            phase: None,
            play_count: None,
            start_active: None,
            brightness: final_brightness.map(|brightness| vec![brightness]),
            color: final_color.map(|color| vec![color]),
            direction: None,
            radius: None,
        })
    } else {
        if let Some(final_brightness) = final_brightness {
            settled.intensity *= final_brightness;
        }
        if let Some(final_color) = final_color {
            settled.color = final_color.as_f32_3();
        }
        None
    };
    if let Some(rest_direction) = baked_rest_direction {
        settled.cone_direction = Some(rest_direction);
    } else if let Some(direction) = &anim.direction
        && let Some(final_direction) = direction.last()
    {
        settled.cone_direction = Some(final_direction.as_f32_3());
    }
    if let Some(radius) = &anim.radius
        && let Some(&final_radius) = radius.last()
    {
        settled.falloff_range = final_radius;
    }
    settled.animation = hold;
    Some(settled)
}

fn settled_radiance(component: &LightComponent) -> f32 {
    component
        .color
        .into_iter()
        .map(|channel| (channel * component.intensity).max(0.0))
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::Transform;
    use postretro_level_loader::{FalloffModel, LightType};

    fn sample_point_light() -> MapLight {
        MapLight {
            origin: [1.0, 2.0, 3.0],
            light_type: LightType::Point,
            intensity: 1.5,
            color: [1.0, 0.8, 0.6],
            falloff_model: FalloffModel::InverseSquared,
            falloff_range: 10.0,
            cone_angle_inner: 0.0,
            cone_angle_outer: 0.0,
            cone_direction: [0.0, 0.0, 0.0],
            is_dynamic: false,
            casts_entity_shadows: false,
            animated_slot: None,
            tags: vec![],
            cell_index: 0,
            shadow_type: postretro_level_loader::ShadowType::StaticLightMap,
        }
    }

    fn sample_spot_light() -> MapLight {
        MapLight {
            origin: [-5.0, 4.0, 2.0],
            light_type: LightType::Spot,
            intensity: 2.0,
            color: [0.5, 0.5, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 25.0,
            cone_angle_inner: 0.4,
            cone_angle_outer: 0.8,
            cone_direction: [0.0, -1.0, 0.0],
            is_dynamic: true,
            casts_entity_shadows: true,
            animated_slot: None,
            tags: vec![],
            cell_index: 0,
            shadow_type: postretro_level_loader::ShadowType::StaticLightMap,
        }
    }

    fn sample_dynamic_point_light() -> MapLight {
        let mut light = sample_point_light();
        light.is_dynamic = true;
        light
    }

    fn sample_animation() -> LightAnimation {
        LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: None,
            start_active: None,
            brightness: Some(vec![0.0, 1.0, 0.0]),
            color: None,
            direction: None,
            radius: None,
        }
    }

    fn runtime_component(
        origin: [f32; 3],
        falloff_range: f32,
        animation: Option<LightAnimation>,
    ) -> LightComponent {
        let mut component = map_light_to_component(&sample_dynamic_point_light(), None);
        component.origin = origin;
        component.falloff_range = falloff_range;
        component.animation = animation;
        component
    }

    fn spawn_runtime_light(registry: &mut EntityRegistry, component: LightComponent) -> EntityId {
        let id = registry
            .try_spawn(Default::default(), &[])
            .expect("test registry has capacity");
        registry
            .set_component(id, component)
            .expect("fresh entity accepts light component");
        id
    }

    fn live_runtime_count(bridge: &LightBridge) -> usize {
        bridge.entity_ids.len() - bridge.authored_light_count - bridge.free_slots.len()
    }

    fn packed_dynamic_range(update: &LightBridgeUpdate<'_>) -> f32 {
        f32::from_ne_bytes(update.lights_bytes[44..48].try_into().unwrap())
    }

    fn packed_dynamic_position(bytes: &[u8]) -> glam::Vec3 {
        glam::Vec3::new(
            f32::from_ne_bytes(bytes[0..4].try_into().unwrap()),
            f32::from_ne_bytes(bytes[4..8].try_into().unwrap()),
            f32::from_ne_bytes(bytes[8..12].try_into().unwrap()),
        )
    }

    fn packed_dynamic_direction(bytes: &[u8]) -> glam::Vec3 {
        glam::Vec3::new(
            f32::from_ne_bytes(bytes[32..36].try_into().unwrap()),
            f32::from_ne_bytes(bytes[36..40].try_into().unwrap()),
            f32::from_ne_bytes(bytes[40..44].try_into().unwrap()),
        )
    }

    fn packed_dynamic_influence_center(bytes: &[u8]) -> glam::Vec3 {
        glam::Vec3::new(
            f32::from_ne_bytes(bytes[0..4].try_into().unwrap()),
            f32::from_ne_bytes(bytes[4..8].try_into().unwrap()),
            f32::from_ne_bytes(bytes[8..12].try_into().unwrap()),
        )
    }

    fn packed_dynamic_influence_radius(update: &LightBridgeUpdate<'_>) -> f32 {
        f32::from_ne_bytes(update.influence_bytes[12..16].try_into().unwrap())
    }

    fn assert_packed_radius_in_lockstep(update: &LightBridgeUpdate<'_>, expected: f32) {
        let packed_range = packed_dynamic_range(update);
        let influence_radius = packed_dynamic_influence_radius(update);
        assert!(
            (packed_range - expected).abs() < 1e-6,
            "packed GpuLight range should be {expected}; got {packed_range}"
        );
        assert!(
            (influence_radius - expected).abs() < 1e-6,
            "packed influence radius should be {expected}; got {influence_radius}"
        );
    }

    #[test]
    fn presentation_identity_excludes_runtime_reclaimed_slots_and_keeps_authored_origin() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let authored = sample_point_light();
        bridge.populate_from_level(std::slice::from_ref(&authored), &mut registry, 0);
        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.origin = [90.0; 3];
        registry.set_component(id, component).unwrap();
        assert_eq!(bridge.map_index_for_entity(id), Some(0));
        assert!(
            bridge
                .map_origin_for_entity(id)
                .unwrap()
                .distance(glam::Vec3::from_array(authored.origin.map(|v| v as f32)))
                < 1e-5
        );
        let runtime = spawn_runtime_light(&mut registry, runtime_component([4.0; 3], 2.0, None));
        bridge.absorb_dynamic_lights(&registry);
        assert_eq!(bridge.entity_for_map_index(1), None);
        assert_eq!(bridge.entity_for_map_index(usize::MAX), None);
        assert_eq!(bridge.map_index_for_entity(runtime), None);
        assert_eq!(bridge.map_origin_for_entity(runtime), None);
        registry.despawn(runtime).unwrap();
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let replacement =
            spawn_runtime_light(&mut registry, runtime_component([7.0; 3], 2.0, None));
        bridge.absorb_dynamic_lights(&registry);
        assert_eq!(bridge.entity_ids[1], replacement);
        assert_eq!(bridge.entity_for_map_index(1), None);
        assert_eq!(bridge.map_index_for_entity(replacement), None);
        assert_eq!(bridge.map_origin_for_entity(replacement), None);
        assert_eq!(bridge.entity_for_map_index(0), Some(id));
        bridge.clear();
        assert_eq!(bridge.entity_for_map_index(0), None);
        assert_eq!(bridge.map_origin_for_entity(id), None);
    }

    #[test]
    fn presentation_identity_spawn_failure_keeps_exact_authored_prefix() {
        let mut registry = EntityRegistry::new();
        registry.set_test_capacity_limit(1);
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(
            &[sample_point_light(), sample_spot_light()],
            &mut registry,
            0,
        );
        let id = bridge.entity_for_map_index(0).unwrap();
        assert_eq!(bridge.map_index_for_entity(id), Some(0));
        assert_eq!(bridge.entity_for_map_index(1), None);
        assert_eq!(bridge.light_count(), 1);
        registry.despawn(id).unwrap();
        let replacement =
            spawn_runtime_light(&mut registry, runtime_component([8.0; 3], 2.0, None));
        bridge.absorb_dynamic_lights(&registry);
        assert_eq!(bridge.entity_for_map_index(0), Some(id));
        assert_eq!(bridge.map_index_for_entity(replacement), None);
        assert_eq!(bridge.entity_for_map_index(1), None);
    }

    #[test]
    fn populate_from_level_sets_tag_on_registry_entity() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let mut tagged = sample_point_light();
        tagged.tags = vec!["hallway_wave".to_string()];
        let untagged = sample_spot_light();
        bridge.populate_from_level(&[tagged, untagged], &mut registry, 0);

        let tagged_id = bridge.entity_for_map_index(0).unwrap();
        let untagged_id = bridge.entity_for_map_index(1).unwrap();
        assert_eq!(registry.get_tags(tagged_id).unwrap(), &["hallway_wave"]);
        assert!(registry.get_tags(untagged_id).unwrap().is_empty());
    }

    #[test]
    fn populate_from_level_spawns_one_entity_per_map_light_and_copies_fields() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let lights = vec![sample_point_light(), sample_spot_light()];

        bridge.populate_from_level(&lights, &mut registry, 0);

        assert_eq!(bridge.light_count(), 2);
        let spot_id = bridge.entity_for_map_index(1).unwrap();
        let spot_component = registry.get_component::<LightComponent>(spot_id).unwrap();
        assert_eq!(spot_component.light_type, LightKind::Spot);
        assert_eq!(spot_component.intensity, 2.0);
        assert_eq!(spot_component.cone_angle_inner, Some(0.4));
        assert_eq!(spot_component.cone_direction, Some([0.0, -1.0, 0.0]));
        // f64 origin was cast to f32 at the bridge boundary.
        assert_eq!(spot_component.origin, [-5.0, 4.0, 2.0]);
    }

    fn baked_descriptor(start_active: u32) -> AnimationDescriptor {
        AnimationDescriptor {
            period: 0.5,
            phase: 0.25,
            base_color: [1.5, 1.2, 0.9],
            brightness: vec![0.1, 1.0, 0.1],
            color: vec![[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            direction: vec![[0.0, -1.0, 0.0]],
            start_active,
        }
    }

    // Regression: the mandatory first dirty update replaced the compiler
    // descriptor with an active, curve-free descriptor.
    #[test]
    fn initial_install_preserves_baked_animation_descriptor_until_script_mutation() {
        let mut light = sample_point_light();
        light.animated_slot = Some(0);
        let descriptor = baked_descriptor(0);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level_with_influences(
            &[light],
            &[],
            std::slice::from_ref(&descriptor),
            &mut registry,
            0,
        );

        let id = bridge.entity_for_map_index(0).unwrap();
        let component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        let animation = component.animation.as_ref().expect("baked animation");
        assert_eq!(animation.period_ms, 500.0);
        assert_eq!(animation.phase, Some(0.25));
        assert_eq!(animation.start_active, Some(false));
        assert_eq!(animation.brightness.as_deref(), Some(&[0.1, 1.0, 0.1][..]));
        assert_eq!(
            animation.color.as_ref().unwrap()[1].as_f32_3(),
            [0.0, 0.0, 1.0]
        );
        assert_eq!(
            animation.direction.as_ref().unwrap()[0].as_f32_3(),
            [0.0, -1.0, 0.0]
        );

        let initial = bridge
            .update(&mut registry, 0.0, 0.0)
            .expect("initial dirty");
        assert!(initial.has_dirty_data);
        assert!(
            initial.compose_descriptor_writes.is_empty(),
            "renderer-owned baked descriptor must survive initial install"
        );

        let mut cleared = component.clone();
        cleared.animation = None;
        registry.set_component(id, cleared).unwrap();
        let update = bridge
            .update(&mut registry, 0.1, 0.0)
            .expect("explicit clear is dirty");
        assert_eq!(update.compose_descriptor_writes.len(), 1);
        let (_, descriptor_bytes) = &update.compose_descriptor_writes[0];
        assert_eq!(
            u32::from_ne_bytes(descriptor_bytes[36..40].try_into().unwrap()),
            1,
            "clear restores active authored radiance"
        );
        assert_eq!(
            u32::from_ne_bytes(descriptor_bytes[12..16].try_into().unwrap()),
            0
        );
        assert_eq!(
            u32::from_ne_bytes(descriptor_bytes[32..36].try_into().unwrap()),
            0
        );
    }

    #[test]
    fn first_update_after_populate_returns_initial_upload_bytes() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let lights = vec![sample_dynamic_point_light()];
        bridge.populate_from_level(&lights, &mut registry, 0);

        let update = bridge
            .update(&mut registry, 0.0, 0.0)
            .expect("initial dirty");
        assert!(
            update.has_dirty_data,
            "first update must have dirty GPU data"
        );
        assert_eq!(update.lights_bytes.len(), GPU_LIGHT_SIZE);
        assert_eq!(update.descriptor_bytes.len(), ANIMATION_DESCRIPTOR_SIZE);
    }

    #[test]
    fn update_skips_buffer_reupload_when_no_component_changed_since_last_call() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        // Flush initial upload.
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let update = bridge
            .update(&mut registry, 0.016, 0.0)
            .expect("update always returns Some when lights are present");
        assert!(
            !update.has_dirty_data,
            "idle frame must not re-upload GPU buffers"
        );
        assert_eq!(
            update.lights_bytes.len(),
            0,
            "lights_bytes empty when not dirty"
        );
    }

    #[test]
    fn follow_transform_uses_raw_sprite_pose_and_interpolated_model_pose() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[], &mut registry, 0);

        let sprite = registry.spawn(Transform {
            position: glam::Vec3::new(1.0, 0.0, 0.0),
            ..Transform::default()
        });
        registry
            .set_component(
                sprite,
                postretro_entities::components::sprite_visual::SpriteVisual {
                    collection: "sprites/projectiles/bolt.png".to_string(),
                    size: 0.4,
                    opacity: 1.0,
                    rotation: 0.0,
                    tint: [1.0; 3],
                },
            )
            .unwrap();
        registry.snapshot_transform(sprite);
        registry
            .set_component(
                sprite,
                Transform {
                    position: glam::Vec3::new(9.0, 0.0, 0.0),
                    ..Transform::default()
                },
            )
            .unwrap();
        let mut sprite_light = runtime_component([-10.0, 0.0, 0.0], 5.0, None);
        sprite_light.follow_transform = true;
        registry.set_component(sprite, sprite_light).unwrap();

        let model = registry.spawn(Transform {
            position: glam::Vec3::new(2.0, 0.0, 0.0),
            ..Transform::default()
        });
        registry
            .set_component(
                model,
                postretro_entities::components::mesh::MeshComponent::stateless(
                    "models/projectiles/rocket.gltf".to_string(),
                ),
            )
            .unwrap();
        registry.snapshot_transform(model);
        registry
            .set_component(
                model,
                Transform {
                    position: glam::Vec3::new(10.0, 0.0, 0.0),
                    ..Transform::default()
                },
            )
            .unwrap();
        let mut model_light = runtime_component([-20.0, 0.0, 0.0], 5.0, None);
        model_light.follow_transform = true;
        registry.set_component(model, model_light).unwrap();

        bridge.absorb_dynamic_lights(&registry);
        let update = bridge
            .update(&mut registry, 0.0, 0.25)
            .expect("follow lights are enrolled and packed");
        assert_eq!(update.lights_bytes.len(), 2 * GPU_LIGHT_SIZE);
        assert_eq!(update.influence_bytes.len(), 2 * 16);

        assert!(
            packed_dynamic_position(&update.lights_bytes[..GPU_LIGHT_SIZE])
                .distance(glam::Vec3::new(9.0, 0.0, 0.0))
                <= 1.0e-6,
            "sprite lights use the raw billboard Transform rather than their spawn origin"
        );
        assert!(
            packed_dynamic_influence_center(&update.influence_bytes[..16])
                .distance(glam::Vec3::new(9.0, 0.0, 0.0))
                <= 1.0e-6,
            "the sprite influence sphere follows the same raw pose"
        );

        assert!(
            packed_dynamic_position(&update.lights_bytes[GPU_LIGHT_SIZE..])
                .distance(glam::Vec3::new(4.0, 0.0, 0.0))
                <= 1.0e-6,
            "model lights use the mesh's 25%-interpolated render pose"
        );
        assert!(
            packed_dynamic_influence_center(&update.influence_bytes[16..])
                .distance(glam::Vec3::new(4.0, 0.0, 0.0))
                <= 1.0e-6,
            "the model influence sphere follows the interpolated render pose"
        );
    }

    #[test]
    fn carrier_uses_interpolated_mover_pose_for_light_and_influence() {
        use postretro_entities::components::light::LightCarrier;

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[], &mut registry, 0);

        let mover = registry.spawn(Transform::default());
        registry.snapshot_transform(mover);
        registry
            .set_component(
                mover,
                Transform {
                    position: glam::Vec3::new(4.0, 2.0, 1.0),
                    rotation: glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
                    ..Transform::default()
                },
            )
            .unwrap();

        let light = spawn_runtime_light(
            &mut registry,
            LightComponent {
                follow_transform: true,
                carrier: Some(LightCarrier {
                    mover_entity: mover,
                    local_offset: glam::Vec3::X,
                }),
                ..runtime_component([99.0, 0.0, 0.0], 5.0, None)
            },
        );
        registry
            .set_component(
                light,
                Transform {
                    position: glam::Vec3::new(99.0, 0.0, 0.0),
                    ..Transform::default()
                },
            )
            .unwrap();

        bridge.absorb_dynamic_lights(&registry);
        let update = bridge
            .update(&mut registry, 0.0, 0.5)
            .expect("carried light is enrolled and packed");
        let expected = glam::Vec3::new(2.0, 1.0, 0.5)
            + glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_4) * glam::Vec3::X;

        assert!(
            packed_dynamic_position(update.lights_bytes).distance(expected) <= 1.0e-6,
            "carrier pose overrides the light's own follow-transform pose"
        );
        assert!(
            packed_dynamic_influence_center(update.influence_bytes).distance(expected) <= 1.0e-6,
            "carrier pose relocates the matching dynamic-light influence"
        );
    }

    // Regression: malformed finite V6 carrier inputs composed to infinity and
    // were packed into both the GPU light record and its culling influence.
    #[test]
    fn unrepresentable_carrier_composition_keeps_gpu_positions_finite() {
        use postretro_entities::components::light::LightCarrier;

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let mut light = sample_dynamic_point_light();
        light.origin = [3.0e38, 0.0, 0.0];
        bridge.populate_from_level(&[light], &mut registry, 0);
        bridge.cached_influences[0].center = glam::Vec3::new(3.0e38, 0.0, 0.0);

        let mover = registry.spawn(Transform {
            position: glam::Vec3::new(3.0e38, 0.0, 0.0),
            ..Transform::default()
        });
        let light_entity = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(light_entity)
            .unwrap()
            .clone();
        component.carrier = Some(LightCarrier {
            mover_entity: mover,
            local_offset: glam::Vec3::new(3.0e38, 0.0, 0.0),
        });
        registry.set_component(light_entity, component).unwrap();

        let update = bridge
            .update(&mut registry, 0.0, 1.0)
            .expect("initial bridge update should pack the light");
        let packed_position = packed_dynamic_position(update.lights_bytes);
        let packed_influence = packed_dynamic_influence_center(update.influence_bytes);

        assert!(packed_position.is_finite());
        assert!(packed_influence.is_finite());
        let fallback_x = 3.0e38;
        let epsilon = fallback_x * 1.0e-6;
        assert!((packed_position.x - fallback_x).abs() <= epsilon);
        assert!((packed_influence.x - fallback_x).abs() <= epsilon);
    }

    #[test]
    fn carried_light_matches_mover_interpolation_after_zero_and_two_fixed_ticks() {
        use crate::kinematic_mover::{self, MoverTickStateTable};
        use postretro_entities::components::light::LightCarrier;
        use postretro_entities::{
            KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode,
        };

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);

        let mover = registry.spawn(Transform::default());
        registry
            .set_component(
                mover,
                KinematicMoverComponent::new(
                    12,
                    KinematicMoverConfig {
                        waypoints: vec![glam::Vec3::ZERO, glam::Vec3::new(4.0, 0.0, 0.0)],
                        waypoint_names: vec!["start".to_string(), "finish".to_string()],
                        speed_mps: 4.0,
                        wait_ms: 0.0,
                        mode: KinematicMoverMode::Once,
                        started: true,
                        spin_axis: glam::Vec3::ZERO,
                        initial_spin_rate_rad_s: 0.0,
                        spin_accel_rad_s2: 0.0,
                        carry_yaw: false,
                    },
                ),
            )
            .unwrap();
        let light = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(light)
            .unwrap()
            .clone();
        let local_offset = glam::Vec3::new(2.0, 1.0, 0.0);
        component.carrier = Some(LightCarrier {
            mover_entity: mover,
            local_offset,
        });
        registry.set_component(light, component).unwrap();

        // A render-only frame after load has no fixed tick history to advance.
        // The bridge must read the same spawn pose that mover geometry renders.
        let zero_tick_alpha = 0.73;
        let zero_tick_expected = registry
            .interpolated_transform(mover, zero_tick_alpha)
            .unwrap()
            .position
            + local_offset;
        let zero_tick_update = bridge
            .update(&mut registry, 0.0, zero_tick_alpha)
            .expect("first bridge update packs the bound carrier");
        assert!(
            packed_dynamic_position(zero_tick_update.lights_bytes).distance(zero_tick_expected)
                <= 1.0e-6,
            "zero-tick render frame must compose from the mover's spawn pose"
        );

        // Catch-up can advance two fixed ticks before one render. Interpolation
        // must still use the renderer-visible previous/current pair after tick 2.
        let mut tick_states = MoverTickStateTable::default();
        for _ in 0..2 {
            registry.snapshot_transform(mover);
            kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut tick_states, 0.25);
        }
        let two_tick_alpha = 0.25;
        let two_tick_expected = registry
            .interpolated_transform(mover, two_tick_alpha)
            .unwrap()
            .position
            + local_offset;
        let two_tick_update = bridge
            .update(&mut registry, 0.0, two_tick_alpha)
            .expect("mover movement makes the carrier upload dirty");
        assert!(
            packed_dynamic_position(two_tick_update.lights_bytes).distance(two_tick_expected)
                <= 1.0e-6,
            "two-tick render frame must match geometry's interpolated mover pose"
        );
        assert!(
            packed_dynamic_influence_center(two_tick_update.influence_bytes)
                .distance(two_tick_expected)
                <= 1.0e-6,
            "two-tick light influence must share the geometry-matched position"
        );
    }

    #[test]
    fn carried_light_tracks_ping_pong_reversal_and_stop_hold_without_snapping() {
        use crate::kinematic_mover::{self, MoverTickStateTable, apply_mover_command};
        use postretro_entities::components::light::LightCarrier;
        use postretro_entities::{
            KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode, MoverCommand,
        };

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let mut authored = sample_dynamic_point_light();
        authored.origin = [50.0, 50.0, 50.0];
        bridge.populate_from_level(&[authored], &mut registry, 0);
        let mover = registry.spawn(Transform::default());
        registry
            .set_component(
                mover,
                KinematicMoverComponent::new(
                    13,
                    KinematicMoverConfig {
                        waypoints: vec![glam::Vec3::ZERO, glam::Vec3::new(2.0, 0.0, 0.0)],
                        waypoint_names: vec!["start".to_string(), "finish".to_string()],
                        speed_mps: 1.0,
                        wait_ms: 0.0,
                        mode: KinematicMoverMode::PingPong,
                        started: true,
                        spin_axis: glam::Vec3::ZERO,
                        initial_spin_rate_rad_s: 0.0,
                        spin_accel_rad_s2: 0.0,
                        carry_yaw: false,
                    },
                ),
            )
            .unwrap();
        let light = bridge.entity_for_map_index(0).unwrap();
        let local_offset = glam::Vec3::new(0.0, 1.0, 0.0);
        let mut component = registry
            .get_component::<LightComponent>(light)
            .unwrap()
            .clone();
        component.carrier = Some(LightCarrier {
            mover_entity: mover,
            local_offset,
        });
        registry.set_component(light, component).unwrap();

        let mut tick_states = MoverTickStateTable::default();
        registry.snapshot_transform(mover);
        kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut tick_states, 2.5);
        assert_eq!(
            registry
                .get_component::<KinematicMoverComponent>(mover)
                .unwrap()
                .direction_sign,
            -1,
            "the fixture must cross the ping-pong endpoint and reverse"
        );
        let reversal_alpha = 0.75;
        let reversal_expected = registry
            .interpolated_transform(mover, reversal_alpha)
            .unwrap()
            .position
            + local_offset;
        let reversal_update = bridge
            .update(&mut registry, 0.0, reversal_alpha)
            .expect("reversal movement repacks the carried light");
        assert!(
            packed_dynamic_position(reversal_update.lights_bytes).distance(reversal_expected)
                <= 1.0e-6,
            "the light must remain on the interpolation path through reversal"
        );

        let mut mover_component = registry
            .get_component::<KinematicMoverComponent>(mover)
            .unwrap()
            .clone();
        apply_mover_command(&mut mover_component, &MoverCommand::Stop);
        registry.set_component(mover, mover_component).unwrap();
        registry.snapshot_transform(mover);
        kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut tick_states, 0.5);
        let stop_expected = registry
            .interpolated_transform(mover, 0.5)
            .unwrap()
            .position
            + local_offset;
        let stop_update = bridge
            .update(&mut registry, 0.0, 0.5)
            .expect("the stop frame changes the followed pose from the reversal blend");
        assert!(
            packed_dynamic_position(stop_update.lights_bytes).distance(stop_expected) <= 1.0e-6,
            "a stopped mover keeps its composed carrier position"
        );
        assert!(
            packed_dynamic_position(stop_update.lights_bytes).distance(glam::Vec3::splat(50.0))
                > 1.0,
            "a stop must never snap the light back to its authored origin"
        );

        registry.snapshot_transform(mover);
        kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut tick_states, 0.5);
        let held_update = bridge.update(&mut registry, 0.0, 0.5).unwrap();
        assert!(
            !held_update.has_dirty_data,
            "a stable stop hold preserves the last composed GPU upload"
        );
        let held_origin = bridge.collect_all_as_map_lights(&registry, 0.0)[0].0.origin;
        assert!(
            glam::Vec3::from_array(held_origin.map(|value| value as f32)).distance(stop_expected)
                <= 1.0e-6,
            "the bridge cache retains the stopped carrier pose rather than the authored origin"
        );
    }

    #[test]
    fn carried_light_holds_once_terminus_without_snapping_to_authored_origin() {
        use crate::kinematic_mover::{self, MoverTickStateTable};
        use postretro_entities::components::light::LightCarrier;
        use postretro_entities::{
            KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode,
        };

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let mut authored = sample_dynamic_point_light();
        authored.origin = [-40.0, 0.0, 0.0];
        bridge.populate_from_level(&[authored], &mut registry, 0);
        let mover = registry.spawn(Transform::default());
        registry
            .set_component(
                mover,
                KinematicMoverComponent::new(
                    14,
                    KinematicMoverConfig {
                        waypoints: vec![glam::Vec3::ZERO, glam::Vec3::new(2.0, 0.0, 0.0)],
                        waypoint_names: vec!["start".to_string(), "terminus".to_string()],
                        speed_mps: 1.0,
                        wait_ms: 0.0,
                        mode: KinematicMoverMode::Once,
                        started: true,
                        spin_axis: glam::Vec3::ZERO,
                        initial_spin_rate_rad_s: 0.0,
                        spin_accel_rad_s2: 0.0,
                        carry_yaw: false,
                    },
                ),
            )
            .unwrap();
        let light = bridge.entity_for_map_index(0).unwrap();
        let local_offset = glam::Vec3::new(0.0, 0.0, 1.0);
        let mut component = registry
            .get_component::<LightComponent>(light)
            .unwrap()
            .clone();
        component.carrier = Some(LightCarrier {
            mover_entity: mover,
            local_offset,
        });
        registry.set_component(light, component).unwrap();

        let mut tick_states = MoverTickStateTable::default();
        registry.snapshot_transform(mover);
        kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut tick_states, 2.0);
        assert!(
            registry
                .get_component::<KinematicMoverComponent>(mover)
                .unwrap()
                .completed,
            "fixture must complete at the once terminus"
        );
        let terminus_update = bridge
            .update(&mut registry, 0.0, 1.0)
            .expect("completion frame packs the terminus pose");
        let terminus = glam::Vec3::new(2.0, 0.0, 1.0);
        assert!(
            packed_dynamic_position(terminus_update.lights_bytes).distance(terminus) <= 1.0e-6,
            "completion frame must publish the composed terminus position"
        );

        registry.snapshot_transform(mover);
        kinematic_mover::run_kinematic_mover_tick(&mut registry, &mut tick_states, 0.5);
        let held_update = bridge.update(&mut registry, 0.0, 0.5).unwrap();
        assert!(
            !held_update.has_dirty_data,
            "a completed once mover holds its last bridge upload"
        );
        let held_origin = bridge.collect_all_as_map_lights(&registry, 0.0)[0].0.origin;
        assert!(
            glam::Vec3::from_array(held_origin.map(|value| value as f32)).distance(terminus)
                <= 1.0e-6,
            "once completion must hold at the terminus rather than snapping to authored origin"
        );
    }

    #[test]
    fn carried_spot_tracks_translating_mover_without_rotating_authored_aim() {
        use postretro_entities::components::light::LightCarrier;

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_spot_light()], &mut registry, 0);

        let mover = registry.spawn(Transform {
            position: glam::Vec3::new(-6.0, 1.0, 4.0),
            ..Transform::default()
        });
        registry.snapshot_transform(mover);
        registry
            .set_component(
                mover,
                Transform {
                    position: glam::Vec3::new(2.0, 5.0, -4.0),
                    ..Transform::default()
                },
            )
            .unwrap();

        let local_offset = glam::Vec3::new(1.5, -0.5, 2.0);
        let light = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(light)
            .unwrap()
            .clone();
        let authored_aim = glam::Vec3::from_array(component.cone_direction.unwrap());
        component.carrier = Some(LightCarrier {
            mover_entity: mover,
            local_offset,
        });
        registry.set_component(light, component).unwrap();

        let update = bridge
            .update(&mut registry, 0.0, 0.25)
            .expect("carried spot is packed");
        let interpolated_mover_position = glam::Vec3::new(-4.0, 2.0, 2.0);
        let expected_position = interpolated_mover_position + local_offset;

        assert!(
            packed_dynamic_position(update.lights_bytes).distance(expected_position) <= 1.0e-6,
            "carried spot position must use the translating mover's interpolated pose"
        );
        assert!(
            packed_dynamic_influence_center(update.influence_bytes).distance(expected_position)
                <= 1.0e-6,
            "the carried spot's culling influence must follow its packed position"
        );
        assert!(
            packed_dynamic_direction(update.lights_bytes).distance(authored_aim) <= 1.0e-6,
            "a translating mover must not rotate a carried spot's authored world-space cone aim"
        );
    }

    #[test]
    fn carried_omni_orbits_spinning_mover_at_authored_offset() {
        use postretro_entities::components::light::LightCarrier;

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);

        let mover = registry.spawn(Transform {
            position: glam::Vec3::new(3.0, 2.0, -1.0),
            ..Transform::default()
        });
        registry.snapshot_transform(mover);
        registry
            .set_component(
                mover,
                Transform {
                    position: glam::Vec3::new(3.0, 2.0, -1.0),
                    rotation: glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                    ..Transform::default()
                },
            )
            .unwrap();

        let local_offset = glam::Vec3::new(4.0, 0.0, 0.0);
        let light = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(light)
            .unwrap()
            .clone();
        component.carrier = Some(LightCarrier {
            mover_entity: mover,
            local_offset,
        });
        registry.set_component(light, component).unwrap();

        let update = bridge
            .update(&mut registry, 0.0, 0.5)
            .expect("carried omni is packed");
        let expected_position = glam::Vec3::new(3.0, 2.0, -1.0)
            + glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_4) * local_offset;

        assert!(
            packed_dynamic_position(update.lights_bytes).distance(expected_position) <= 1.0e-6,
            "a carried omni must orbit with the mover's interpolated rotation"
        );
        assert!(
            packed_dynamic_influence_center(update.influence_bytes).distance(expected_position)
                <= 1.0e-6,
            "the orbiting omni's culling influence must share its moved center"
        );
        assert!(
            (packed_dynamic_position(update.lights_bytes)
                .distance(glam::Vec3::new(3.0, 2.0, -1.0))
                - local_offset.length())
            .abs()
                <= 1.0e-6,
            "the spinning mover must preserve the omni's authored orbit radius"
        );
    }

    #[test]
    fn far_moved_carried_light_uses_relocated_influence_for_culling_without_mover_draw() {
        use postretro_entities::components::light::LightCarrier;

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let mut light = sample_dynamic_point_light();
        light.origin = [-80.0, 0.0, 0.0];
        light.falloff_range = 6.0;
        light.cell_index = 91; // Deliberately stale after the carrier moves.
        bridge.populate_from_level_with_influences(
            &[light],
            &[LightInfluence {
                center: glam::Vec3::new(-80.0, 0.0, 0.0),
                radius: 6.0,
            }],
            &[],
            &mut registry,
            0,
        );

        // No Mesh/SpriteVisual is attached: this mover has no beauty draw to
        // keep the light alive. The bridge must still read its Transform.
        let mover = registry.spawn(Transform {
            position: glam::Vec3::new(100.0, 0.0, 0.0),
            ..Transform::default()
        });
        let light_entity = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(light_entity)
            .unwrap()
            .clone();
        component.carrier = Some(LightCarrier {
            mover_entity: mover,
            local_offset: glam::Vec3::new(1.0, 0.0, 0.0),
        });
        registry.set_component(light_entity, component).unwrap();

        let update = bridge
            .update(&mut registry, 0.0, 0.0)
            .expect("far-moved carried light is packed");
        let moved_center = packed_dynamic_influence_center(update.influence_bytes);
        let reachable_receiver = [(
            glam::Vec3::new(99.0, -1.0, -1.0),
            glam::Vec3::new(103.0, 1.0, 1.0),
        )];

        assert!(
            packed_dynamic_position(update.lights_bytes).distance(moved_center) <= 1.0e-6,
            "the direct-light record and culling influence must agree on the carried position"
        );
        assert!(
            postretro_lighting::light_reaches_visible_cell(
                moved_center,
                packed_dynamic_influence_radius(&update),
                &reachable_receiver,
            ),
            "the moved influence, not the stale authored cell or origin, keeps a reachable receiver lit"
        );
        assert!(
            !postretro_lighting::light_reaches_visible_cell(
                glam::Vec3::new(-80.0, 0.0, 0.0),
                packed_dynamic_influence_radius(&update),
                &reachable_receiver,
            ),
            "this fixture must distinguish relocated influence culling from the stale authored origin"
        );
    }

    #[test]
    fn runtime_light_conversion_disables_entity_shadows() {
        let component = runtime_component([1.0, 2.0, 3.0], 5.0, None);
        let converted = component_to_map_light(&component, [1.0, 2.0, 3.0], true, u32::MAX);

        assert!(converted.is_dynamic);
        assert!(
            !converted.casts_entity_shadows,
            "projectile runtime lights must stay outside the entity-shadow pool"
        );
    }

    #[test]
    fn radius_animation_repacks_growing_and_shrinking_range_with_influence() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: Some(0.0),
            play_count: None,
            start_active: None,
            brightness: None,
            color: None,
            direction: None,
            radius: Some(vec![4.0, 12.0]),
        });
        registry.set_component(id, component).unwrap();

        let start = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert!(start.has_dirty_data);
        assert_packed_radius_in_lockstep(&start, 4.0);

        let grown = bridge.update(&mut registry, 0.5, 0.0).unwrap();
        assert!(
            grown.has_dirty_data,
            "an active radius curve must re-pack even while the light is stationary"
        );
        assert_packed_radius_in_lockstep(&grown, 12.0);
        let grown_map_light = bridge.collect_all_as_map_lights(&registry, 0.5);
        assert!(
            (grown_map_light[0].0.falloff_range - 12.0).abs() < 1e-6,
            "CPU MapLight consumers must receive the same current radius"
        );

        let shrunk = bridge.update(&mut registry, 1.0, 0.0).unwrap();
        assert!(shrunk.has_dirty_data);
        assert_packed_radius_in_lockstep(&shrunk, 4.0);
    }

    #[test]
    fn radius_none_keeps_static_range_and_influence_bytes_identical() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let static_update = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        let static_lights_bytes = static_update.lights_bytes.to_vec();
        let static_influence_bytes = static_update.influence_bytes.to_vec();

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: Some(0.0),
            play_count: None,
            start_active: None,
            brightness: Some(vec![0.0, 1.0, 0.0]),
            color: None,
            direction: None,
            radius: None,
        });
        registry.set_component(id, component).unwrap();

        let animated_without_radius = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert_eq!(animated_without_radius.lights_bytes, static_lights_bytes);
        assert_eq!(
            animated_without_radius.influence_bytes, static_influence_bytes,
            "a missing radius curve must retain the existing culling volume byte-for-byte"
        );
    }

    #[test]
    fn finite_radius_animation_settles_final_range_and_influence() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.falloff_range = 3.0;
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: Some(1),
            start_active: None,
            brightness: None,
            color: None,
            direction: None,
            radius: Some(vec![3.0, 18.0]),
        });
        registry.set_component(id, component).unwrap();

        let initial = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert_packed_radius_in_lockstep(&initial, 3.0);

        let settled_update = bridge.update(&mut registry, 1.01, 0.0).unwrap();
        let settled_component = registry.get_component::<LightComponent>(id).unwrap();
        assert!(settled_component.animation.is_none());
        assert!(
            (settled_component.falloff_range - 18.0).abs() < 1e-6,
            "finite completion must write the final radius back to static component state"
        );
        assert_packed_radius_in_lockstep(&settled_update, 18.0);
    }

    // A level that installs in parts starts its animations twice: one already
    // running keeps the start it has.
    #[test]
    fn a_second_install_start_leaves_a_running_light_animation_alone() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: Some(1),
            start_active: None,
            brightness: None,
            color: None,
            direction: None,
            radius: Some(vec![3.0, 18.0]),
        });
        registry.set_component(id, component).unwrap();
        let _ = bridge.update(&mut registry, 3.0, 0.0);
        crate::startup::lifecycle::start_installed_presentation_animations(
            &registry,
            0.0,
            &mut bridge,
            &mut Default::default(),
            &mut crate::scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge::new(),
            &mut Default::default(),
        );
        let _ = bridge.update(&mut registry, 3.5, 0.0);
        let light = registry.get_component::<LightComponent>(id).unwrap();
        assert!(light.animation.is_some(), "it has half its time left");
    }

    // A swap keeps the script clock, so what its level starts begins at the
    // clock of the frame that starts it, not a run already over.
    #[test]
    fn an_install_on_a_running_clock_starts_a_light_animation_at_its_first_sample() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let id = bridge.entity_for_map_index(0).unwrap();
        let light = registry.get_component::<LightComponent>(id).unwrap();
        let mut light = light.clone();
        light.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: Some(1),
            start_active: None,
            brightness: None,
            color: None,
            direction: None,
            radius: Some(vec![3.0, 18.0]),
        });
        registry.set_component(id, light).unwrap();
        crate::startup::lifecycle::start_installed_presentation_animations(
            &registry,
            12.5,
            &mut bridge,
            &mut Default::default(),
            &mut crate::scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge::new(),
            &mut Default::default(),
        );
        let first = bridge.update(&mut registry, 12.5, 0.0).unwrap();
        assert_packed_radius_in_lockstep(&first, 3.0);
        let last = bridge.update(&mut registry, 13.51, 0.0).unwrap();
        assert_packed_radius_in_lockstep(&last, 18.0);
    }

    // One that ended is over: a later pass starts nothing, and takes the same
    // animation, asked for again, for a new run.
    #[test]
    fn an_install_start_takes_an_ended_light_animation_for_no_running_one() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let id = bridge.entity_for_map_index(0).unwrap();
        let light = registry.get_component::<LightComponent>(id).unwrap();
        let mut light = light.clone();
        light.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: Some(1),
            start_active: None,
            brightness: None,
            color: None,
            direction: None,
            radius: Some(vec![3.0, 18.0]),
        });
        let pass = |registry: &EntityRegistry, bridge: &mut LightBridge, start: f64| {
            crate::startup::lifecycle::start_installed_presentation_animations(
                registry,
                start,
                bridge,
                &mut Default::default(),
                &mut crate::scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge::new(),
                &mut Default::default(),
            );
        };
        registry.set_component(id, light.clone()).unwrap();
        let _ = bridge.update(&mut registry, 3.0, 0.0);
        let _ = bridge.update(&mut registry, 4.5, 0.0);
        pass(&registry, &mut bridge, 5.0);
        let _ = bridge.update(&mut registry, 5.0, 0.0);
        let ended = registry.get_component::<LightComponent>(id).unwrap();
        assert!(ended.animation.is_none());
        assert_eq!(ended.falloff_range, 18.0);

        registry.set_component(id, light).unwrap();
        pass(&registry, &mut bridge, 6.0);
        let first = bridge.update(&mut registry, 6.0, 0.0).unwrap();
        assert_packed_radius_in_lockstep(&first, 3.0);
        let last = bridge.update(&mut registry, 7.01, 0.0).unwrap();
        assert_packed_radius_in_lockstep(&last, 18.0);
    }

    #[test]
    fn mutating_intensity_in_registry_produces_repacked_upload_within_one_frame() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0); // flush initial

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.intensity = 7.5;
        registry.set_component(id, component).unwrap();

        let update = bridge
            .update(&mut registry, 0.016, 0.0)
            .expect("dirty after mutation");
        assert!(
            update.has_dirty_data,
            "mutation must trigger GPU buffer repack"
        );
        // Intensity × color pre-multiplies into bytes 16..28 of the GpuLight record.
        let packed_r = f32::from_le_bytes(update.lights_bytes[16..20].try_into().unwrap());
        assert!(
            (packed_r - 7.5 * 1.0).abs() < 1e-5,
            "packed color.r should be intensity × color.r = 7.5; got {packed_r}"
        );
    }

    #[test]
    fn setting_animation_then_clearing_produces_sentinel_descriptor() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: Some(0.0),
            play_count: None,
            start_active: None,
            brightness: Some(vec![0.1, 1.0, 0.1]),
            color: None,
            direction: None,
            radius: None,
        });
        registry.set_component(id, component).unwrap();

        let update = bridge.update(&mut registry, 0.0, 0.0).expect("dirty");
        let brightness_count =
            u32::from_le_bytes(update.descriptor_bytes[12..16].try_into().unwrap());
        assert_eq!(brightness_count, 3);
        let active = u32::from_le_bytes(update.descriptor_bytes[36..40].try_into().unwrap());
        assert_eq!(active, 1);

        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = None;
        registry.set_component(id, component).unwrap();

        let update = bridge
            .update(&mut registry, 0.1, 0.0)
            .expect("dirty after clear");
        let brightness_count =
            u32::from_le_bytes(update.descriptor_bytes[12..16].try_into().unwrap());
        let color_count = u32::from_le_bytes(update.descriptor_bytes[32..36].try_into().unwrap());
        let active = u32::from_le_bytes(update.descriptor_bytes[36..40].try_into().unwrap());
        assert_eq!(brightness_count, 0);
        assert_eq!(color_count, 0);
        assert_eq!(active, 0, "sentinel descriptor must be inactive");
    }

    #[test]
    fn play_count_completion_writes_final_keyframe_back_as_static_state() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 500.0,
            phase: None,
            play_count: Some(2),
            start_active: None,
            brightness: Some(vec![1.0, 0.5, 0.25]),
            color: Some(vec![Vec3Lit([1.0, 0.0, 0.0]), Vec3Lit([0.0, 0.0, 1.0])]),
            direction: None,
            radius: None,
        });
        registry.set_component(id, component).unwrap();

        // Animate starts at t=1.0; completion bound = 2 × 0.5s, fires at t=2.0.
        let _ = bridge.update(&mut registry, 1.0, 0.0);

        let second_period = bridge.update(&mut registry, 1.5, 0.0).unwrap();
        assert!(
            second_period.has_dirty_data,
            "finite descriptors reset to endpoint-clamped sampling each period"
        );
        let packed_period =
            f32::from_ne_bytes(second_period.descriptor_bytes[0..4].try_into().unwrap());
        assert!(
            packed_period < 0.0,
            "negative period selects endpoint-clamped GPU sampling"
        );
        let mid = registry.get_component::<LightComponent>(id).unwrap();
        assert!(
            mid.animation.is_some(),
            "animation still live before completion bound"
        );

        let near_completion = bridge.update(&mut registry, 1.999, 0.0).unwrap();
        assert!(
            (near_completion.effective_brightness[0] - 0.25).abs() < 0.01,
            "finite sampling must approach the final brightness before settlement; got {}",
            near_completion.effective_brightness[0]
        );

        let completed = bridge.update(&mut registry, 2.01, 0.0).unwrap();
        let settled = registry.get_component::<LightComponent>(id).unwrap();
        assert!(
            settled.animation.is_none(),
            "animation cleared on completion"
        );
        assert!(
            (settled.intensity - 0.375).abs() < 1e-6,
            "settled intensity must preserve authored 1.5 × final brightness 0.25; got {}",
            settled.intensity
        );
        assert_eq!(settled.color, [0.0, 0.0, 1.0]);
        let packed_r = f32::from_le_bytes(completed.lights_bytes[16..20].try_into().unwrap());
        let packed_g = f32::from_le_bytes(completed.lights_bytes[20..24].try_into().unwrap());
        let packed_b = f32::from_le_bytes(completed.lights_bytes[24..28].try_into().unwrap());
        assert_eq!(
            [packed_r, packed_g, packed_b],
            [0.0, 0.0, 0.375],
            "forward record must settle to the same final radiance"
        );
    }

    // Regression: an inactive finite animation armed its play-count clock and
    // revived as the final static keyframe when that dormant clock expired.
    #[test]
    fn inactive_finite_animation_stays_dark_after_its_nominal_period_expires() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = bridge.entity_for_map_index(0).unwrap();
        let initial_intensity = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .intensity;
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 100.0,
            phase: None,
            play_count: Some(1),
            start_active: Some(false),
            brightness: Some(vec![0.0, 1.0]),
            color: None,
            direction: None,
            radius: None,
        });
        registry.set_component(id, component).unwrap();

        let started = bridge.update(&mut registry, 1.0, 0.0).unwrap();
        assert_eq!(started.effective_brightness, [0.0]);
        assert_eq!(
            bridge.snapshots.get(&id).unwrap().animation_start_time,
            None,
            "start_active:false must not arm the finite completion clock",
        );

        let expired = bridge.update(&mut registry, 2.0, 0.0).unwrap();
        let dormant = registry.get_component::<LightComponent>(id).unwrap();
        assert!(
            dormant.animation.is_some(),
            "nominal period expiry must not settle an animation that never started",
        );
        assert_eq!(dormant.intensity, initial_intensity);
        assert_eq!(expired.effective_brightness, [0.0]);
    }

    #[test]
    fn rejected_snapshot_is_reemitted_on_the_next_unchanged_update() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);

        let first = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert!(first.has_dirty_data);
        bridge.resend();

        let retry = bridge.update(&mut registry, 0.1, 0.0).unwrap();
        assert!(
            retry.has_dirty_data,
            "renderer rejection must keep the bridge payload dirty until a later commit",
        );
        assert_eq!(retry.lights_bytes.len(), GPU_LIGHT_SIZE);
        assert_eq!(retry.descriptor_bytes.len(), ANIMATION_DESCRIPTOR_SIZE);
    }

    #[test]
    fn slot_bearing_one_shot_settles_compose_descriptor_to_final_radiance() {
        let mut light = sample_point_light();
        light.intensity = 2.0;
        light.color = [0.5, 0.25, 0.125];
        light.animated_slot = Some(2);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[light], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: Some(1),
            start_active: None,
            brightness: Some(vec![1.0, 0.25]),
            color: Some(vec![Vec3Lit([1.0, 0.0, 0.0]), Vec3Lit([0.0, 0.0, 1.0])]),
            direction: None,
            radius: None,
        });
        registry.set_component(id, component).unwrap();

        let playing = bridge.update(&mut registry, 1.0, 0.0).unwrap();
        assert!(
            f32::from_ne_bytes(
                playing.compose_descriptor_writes[0].1[0..4]
                    .try_into()
                    .unwrap()
            ) < 0.0,
            "finite compose descriptors must use endpoint-clamped sampling"
        );

        let settled = bridge.update(&mut registry, 2.01, 0.0).unwrap();
        let (slot, descriptor) = &settled.compose_descriptor_writes[0];
        assert_eq!(*slot, 2);
        assert_eq!(
            u32::from_ne_bytes(descriptor[36..40].try_into().unwrap()),
            1,
            "settled slot stays active"
        );
        let final_radiance = [
            f32::from_ne_bytes(descriptor[16..20].try_into().unwrap()),
            f32::from_ne_bytes(descriptor[20..24].try_into().unwrap()),
            f32::from_ne_bytes(descriptor[24..28].try_into().unwrap()),
        ];
        assert_eq!(final_radiance, [0.0, 0.0, 0.5]);
    }

    /// A settled compose descriptor as the forward pass's area glow and the
    /// compose pass read it: curveless, so no sample buffer is needed.
    fn settled_compose(
        bytes: &[u8; ANIMATION_DESCRIPTOR_SIZE],
    ) -> postretro_render_cpu::sh_compose::AnimatedLightScaleDescriptor<'static> {
        let f = |at: usize| f32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        let u = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(
            (u(12), u(32)),
            (0, 0),
            "a settled descriptor carries no curve"
        );
        postretro_render_cpu::sh_compose::AnimatedLightScaleDescriptor {
            period: f(0),
            phase: f(4),
            base_color: [f(16), f(20), f(24)],
            brightness: &[],
            color: &[],
            is_active: u(36) != 0,
        }
    }

    /// One area light at compose slot 0 with its glow entry: `_glow` 4.
    fn area_light_with_glow(color: [f32; 3]) -> (MapLight, [f32; 4]) {
        let mut light = sample_point_light();
        light.light_type = LightType::Area;
        light.intensity = 2.0;
        light.color = color;
        light.animated_slot = Some(0);
        let entry = postretro_render_cpu::emissive_volume::area_glow_entry(
            &postretro_level_format::area_glow::AreaGlowLight {
                glow: 4.0,
                color,
                intensity: light.intensity,
                compose_slot: Some(0),
                faces: vec![0],
            },
        );
        (light, entry)
    }

    /// Run a one-shot `animation` (1 s, one play) on map light 0 from time 1
    /// and return the compose descriptor writes on the settle frame and on two
    /// frames after it.
    fn settle_one_shot(
        light: MapLight,
        animation: LightAnimation,
    ) -> Vec<[u8; ANIMATION_DESCRIPTOR_SIZE]> {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[light], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(animation);
        registry.set_component(id, component).unwrap();
        let _ = bridge.update(&mut registry, 1.0, 0.0).unwrap();
        let mut seen = Vec::new();
        let mut last = None;
        for time in [2.01, 2.5, 3.0] {
            let update = bridge.update(&mut registry, time, 0.0).unwrap();
            if let Some((slot, bytes)) = update.compose_descriptor_writes.first() {
                assert_eq!(*slot, 0);
                last = Some(*bytes);
            }
            seen.push(last.expect("the settle frame writes the compose descriptor"));
        }
        seen
    }

    // Acceptance row 53 (research.md O1): a script fade from 1 to 0.25 on an
    // animated area light settles with its faces' emissive multiplier at
    // 0.25, equal to the room's settled scale, on the settle frame and after.
    #[test]
    fn an_area_light_fade_settles_its_glow_with_the_room() {
        let color = [1.0, 0.8, 0.6];
        let (light, entry) = area_light_with_glow(color);
        let intensity = light.intensity;
        let frames = settle_one_shot(
            light,
            LightAnimation {
                period_ms: 1000.0,
                phase: None,
                play_count: Some(1),
                start_active: None,
                brightness: Some(vec![1.0, 0.25]),
                color: None,
                direction: None,
                radius: None,
            },
        );
        for (frame, bytes) in frames.iter().enumerate() {
            let descriptor = settled_compose(bytes);
            let time = 2.01 + frame as f32;
            let glow = postretro_render_cpu::emissive_volume::area_glow_factor(
                entry,
                Some(descriptor),
                time,
            );
            let room =
                postretro_render_cpu::sh_compose::animated_light_scale(Some(descriptor), time);
            for channel in 0..3 {
                let glow_multiplier = glow[channel] / (4.0 * color[channel]);
                let room_scale = room[channel] / (intensity * color[channel]);
                assert!(
                    (glow_multiplier - 0.25).abs() < 1e-6,
                    "frame {frame}: {glow:?}"
                );
                assert!((room_scale - 0.25).abs() < 1e-6, "frame {frame}: {room:?}");
            }
        }
    }

    // Acceptance row 54 (research.md O17): a one-shot colour animation from
    // white to amber settles with the faces' glow colour amber, equal to the
    // room's settled colour, on the settle frame and after; it never returns
    // to `_color`.
    #[test]
    fn an_area_light_colour_shot_settles_its_glow_amber_with_the_room() {
        let (light, entry) = area_light_with_glow([1.0; 3]);
        let intensity = light.intensity;
        let amber = [1.0, 0.6, 0.1];
        let frames = settle_one_shot(
            light,
            LightAnimation {
                period_ms: 1000.0,
                phase: None,
                play_count: Some(1),
                start_active: None,
                brightness: None,
                color: Some(vec![Vec3Lit([1.0, 1.0, 1.0]), Vec3Lit(amber)]),
                direction: None,
                radius: None,
            },
        );
        for (frame, bytes) in frames.iter().enumerate() {
            let descriptor = settled_compose(bytes);
            let time = 2.01 + frame as f32;
            let glow = postretro_render_cpu::emissive_volume::area_glow_factor(
                entry,
                Some(descriptor),
                time,
            );
            let room =
                postretro_render_cpu::sh_compose::animated_light_scale(Some(descriptor), time);
            for channel in 0..3 {
                let glow_colour = glow[channel] / 4.0;
                let room_colour = room[channel] / intensity;
                assert!(
                    (glow_colour - amber[channel]).abs() < 1e-6,
                    "frame {frame}: {glow:?}"
                );
                assert!(
                    (room_colour - amber[channel]).abs() < 1e-6,
                    "frame {frame}: {room:?}"
                );
            }
        }
    }

    /// One `light 0` area light at compose slot 0 with its glow entry:
    /// `_glow` 4, `(glow, 0, packed _color, slot)`.
    fn light_zero_area_light_with_glow(color: [f32; 3]) -> (MapLight, [f32; 4]) {
        let (mut light, _) = area_light_with_glow(color);
        light.intensity = 0.0;
        let entry = postretro_render_cpu::emissive_volume::area_glow_entry(
            &postretro_level_format::area_glow::AreaGlowLight {
                glow: 4.0,
                color,
                intensity: 0.0,
                compose_slot: Some(0),
                faces: vec![0],
            },
        );
        assert_eq!(entry[1], 0.0, "the `light 0` entry form");
        (light, entry)
    }

    /// A compose descriptor write and the bridge's scripted sample region
    /// that frame, which its curve offsets index (`fgd_sample_float_count` 0).
    type ComposeFrame = ([u8; ANIMATION_DESCRIPTOR_SIZE], Vec<f32>);

    /// [`settle_one_shot`] keeping the curve samples, for a settled descriptor
    /// that still carries curves; also returns the settled component.
    fn settle_one_shot_with_samples(
        light: MapLight,
        animation: LightAnimation,
    ) -> (LightComponent, Vec<ComposeFrame>) {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[light], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(animation);
        registry.set_component(id, component).unwrap();
        let _ = bridge.update(&mut registry, 1.0, 0.0).unwrap();
        let mut seen = Vec::new();
        let mut last: Option<ComposeFrame> = None;
        for time in [2.01, 2.5, 3.0] {
            let update = bridge.update(&mut registry, time, 0.0).unwrap();
            if let Some((slot, bytes)) = update.compose_descriptor_writes.first() {
                assert_eq!(*slot, 0);
                let samples = update
                    .samples_bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| f32::from_ne_bytes(*chunk))
                    .collect();
                last = Some((*bytes, samples));
            }
            seen.push(
                last.clone()
                    .expect("the settle frame writes the compose descriptor"),
            );
        }
        let settled = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        (settled, seen)
    }

    /// The brightness and colour curves a compose descriptor names.
    fn descriptor_curves(
        bytes: &[u8; ANIMATION_DESCRIPTOR_SIZE],
        samples: &[f32],
    ) -> (Vec<f32>, Vec<[f32; 3]>) {
        let u = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let brightness = samples[u(8)..u(8) + u(12)].to_vec();
        let color = (0..u(32))
            .map(|key| {
                let at = u(28) + key * 3;
                [samples[at], samples[at + 1], samples[at + 2]]
            })
            .collect();
        (brightness, color)
    }

    /// The glow and room a `light 0` area light presents at `time` from one
    /// settled compose frame, through the CPU mirrors of the forward glow and
    /// the compose pass.
    fn light_zero_glow_and_room(
        entry: [f32; 4],
        (bytes, samples): &ComposeFrame,
        time: f32,
    ) -> ([f32; 3], [f32; 3]) {
        let f = |at: usize| f32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        let (brightness, color) = descriptor_curves(bytes, samples);
        let descriptor = postretro_render_cpu::sh_compose::AnimatedLightScaleDescriptor {
            period: f(0),
            phase: f(4),
            base_color: [f(16), f(20), f(24)],
            brightness: &brightness,
            color: &color,
            is_active: u32::from_ne_bytes(bytes[36..40].try_into().unwrap()) != 0,
        };
        assert!(f(0) > 0.0, "a settled hold loops; it never reads as a run");
        (
            postretro_render_cpu::emissive_volume::area_glow_factor(entry, Some(descriptor), time),
            postretro_render_cpu::sh_compose::animated_light_scale(Some(descriptor), time),
        )
    }

    fn one_shot(brightness: Option<Vec<f32>>, color: Option<Vec<Vec3Lit>>) -> LightAnimation {
        LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: Some(1),
            start_active: None,
            brightness,
            color,
            direction: None,
            radius: None,
        }
    }

    // Acceptance row 53 (research.md O1) on a `light 0` area light: its fade
    // to 0.25 settles with the faces' emissive multiplier at 0.25, on the
    // settle frame and after, and never snaps back to `_glow × _color`. The
    // room stays unlit. The settled component holds the end value as a
    // looping one-key curve.
    #[test]
    fn a_light_zero_area_light_fade_settles_its_glow_at_the_end_value() {
        let (light, entry) = light_zero_area_light_with_glow([1.0, 0.8, 0.6]);
        let rest = postretro_render_cpu::emissive_volume::unpack_area_glow_color(entry[2]);
        let (settled, frames) =
            settle_one_shot_with_samples(light, one_shot(Some(vec![1.0, 0.25]), None));
        for (frame, compose) in frames.iter().enumerate() {
            let (glow, room) = light_zero_glow_and_room(entry, compose, 2.01 + frame as f32);
            for channel in 0..3 {
                let multiplier = glow[channel] / (4.0 * rest[channel]);
                assert!((multiplier - 0.25).abs() < 1e-6, "frame {frame}: {glow:?}");
            }
            assert_eq!(room, [0.0; 3], "frame {frame}: `light 0` lights nothing");
        }
        assert_eq!(settled.intensity, 0.0);
        let hold = settled
            .animation
            .expect("a `light 0` settle holds its curve");
        assert_eq!(hold.play_count, None);
        assert_eq!(hold.brightness, Some(vec![0.25]));
        assert_eq!(hold.color, None);
    }

    #[test]
    fn a_light_zero_area_light_fade_to_zero_settles_dark() {
        let (light, entry) = light_zero_area_light_with_glow([1.0, 0.8, 0.6]);
        let (_, frames) = settle_one_shot_with_samples(light, one_shot(Some(vec![1.0, 0.0]), None));
        for (frame, compose) in frames.iter().enumerate() {
            let (glow, room) = light_zero_glow_and_room(entry, compose, 2.01 + frame as f32);
            assert_eq!(glow, [0.0; 3], "frame {frame}");
            assert_eq!(room, [0.0; 3], "frame {frame}");
        }
    }

    // Acceptance row 54 (research.md O17) on a `light 0` area light: a
    // one-shot colour change settles at its final colour, never `_color`.
    #[test]
    fn a_light_zero_area_light_colour_shot_settles_at_the_final_colour() {
        let (light, entry) = light_zero_area_light_with_glow([1.0; 3]);
        let amber = [1.0, 0.6, 0.1];
        let (settled, frames) = settle_one_shot_with_samples(
            light,
            one_shot(None, Some(vec![Vec3Lit([1.0, 1.0, 1.0]), Vec3Lit(amber)])),
        );
        for (frame, compose) in frames.iter().enumerate() {
            let (glow, room) = light_zero_glow_and_room(entry, compose, 2.01 + frame as f32);
            for channel in 0..3 {
                assert!(
                    (glow[channel] / 4.0 - amber[channel]).abs() < 1e-6,
                    "frame {frame}: {glow:?}"
                );
            }
            assert_eq!(room, [0.0; 3], "frame {frame}");
        }
        let hold = settled
            .animation
            .expect("a `light 0` settle holds its curve");
        assert_eq!(hold.brightness, None);
        assert_eq!(hold.color, Some(vec![Vec3Lit(amber)]));
    }

    #[test]
    fn setanimation_restart_resets_play_count_clock() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let id = bridge.entity_for_map_index(0).unwrap();

        let make_anim = || LightAnimation {
            period_ms: 500.0,
            phase: None,
            play_count: Some(2),
            start_active: None,
            brightness: Some(vec![1.0, 0.25]),
            color: None,
            direction: None,
            radius: None,
        };

        let mut comp = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        comp.animation = Some(make_anim());
        registry.set_component(id, comp).unwrap();
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        // Re-write at t=0.6 resets the clock; completion now at t=1.6.
        // Phase change makes this a distinct animation value so the bridge detects a mutation.
        let mut comp = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        let mut anim = make_anim();
        anim.phase = Some(0.5);
        comp.animation = Some(anim);
        registry.set_component(id, comp).unwrap();
        let _ = bridge.update(&mut registry, 0.6, 0.0);

        // t=1.1 would fire with the original clock (started at 0.0) but not
        // with the restarted clock (started at 0.6, completion at 1.6).
        let _ = bridge.update(&mut registry, 1.1, 0.0);
        assert!(
            registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .animation
                .is_some(),
            "restart must reset completion clock; animation should still be live at t=1.1"
        );

        let _ = bridge.update(&mut registry, 1.7, 0.0);
        assert!(
            registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .animation
                .is_none(),
            "animation settles once restarted completion bound is crossed"
        );
    }

    #[test]
    fn pack_animation_descriptor_honors_start_active_false() {
        // `active` lives at bytes 36..40. `None`/`Some(true)` → 1; `Some(false)` → 0.
        let component = LightComponent {
            origin: [0.0, 0.0, 0.0],
            light_type: LightKind::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffKind::InverseSquared,
            falloff_range: 10.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            is_dynamic: true,
            animated_slot: None,
            follow_transform: false,
            carrier: None,
            animation: Some(LightAnimation {
                period_ms: 500.0,
                phase: None,
                play_count: None,
                start_active: Some(false),
                brightness: Some(vec![0.1, 1.0]),
                color: None,
                direction: None,
                radius: None,
            }),
            follow_glow: false,
        };
        let bytes =
            pack_forward_animation_descriptor(&component, None, 0, SCRIPTED_BRIGHTNESS_SLOT as u32);
        let active = u32::from_ne_bytes(bytes[36..40].try_into().unwrap());
        assert_eq!(active, 0, "start_active: Some(false) must pack as inactive");
    }

    #[test]
    fn phase_outside_unit_interval_is_wrapped_via_rem_euclid_in_descriptor() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let id = bridge.entity_for_map_index(0).unwrap();

        let mut comp = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        comp.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: Some(2.75),
            play_count: None,
            start_active: None,
            brightness: Some(vec![0.1, 1.0]),
            color: None,
            direction: None,
            radius: None,
        });
        registry.set_component(id, comp).unwrap();
        let update = bridge.update(&mut registry, 0.0, 0.0).expect("dirty");
        let phase = f32::from_le_bytes(update.descriptor_bytes[4..8].try_into().unwrap());
        assert!(
            (phase - 0.75).abs() < 1e-5,
            "phase 2.75 should wrap to 0.75; got {phase}"
        );
    }

    #[test]
    fn idempotent_update_after_settled_component_does_not_re_trigger_completion() {
        // Regression guard: after completion writes back, the snapshot carries
        // `animation_start_time: None` and `animation: None`, so subsequent
        // ticks must not re-enter the completion branch.
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let id = bridge.entity_for_map_index(0).unwrap();

        let mut comp = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        comp.animation = Some(LightAnimation {
            period_ms: 100.0,
            phase: None,
            play_count: Some(1),
            start_active: None,
            brightness: Some(vec![1.0, 0.0]),
            color: None,
            direction: None,
            radius: None,
        });
        registry.set_component(id, comp).unwrap();
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let _ = bridge.update(&mut registry, 0.2, 0.0); // past completion
        let idle1 = bridge.update(&mut registry, 0.3, 0.0).unwrap();
        assert!(
            !idle1.has_dirty_data,
            "settled idle frame must not re-upload"
        );
        let idle2 = bridge.update(&mut registry, 10.0, 0.0).unwrap();
        assert!(
            !idle2.has_dirty_data,
            "subsequent idle frame must not re-upload"
        );
    }

    #[test]
    fn absorb_dynamic_lights_picks_up_components_spawned_after_populate() {
        // Mirrors the data-archetype sweep: a `LightComponent` lands in the
        // registry after `populate_from_level`. The bridge must enroll the
        // new entity so it ends up in the GPU upload on the next `update`.
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        assert_eq!(bridge.light_count(), 1);

        // Simulate descriptor-spawn: a fresh entity with a `LightComponent`.
        let new_id = registry.try_spawn(Default::default(), &[]).unwrap();
        let component = LightComponent {
            origin: [9.0, -2.0, 4.5],
            light_type: LightKind::Point,
            intensity: 3.0,
            color: [1.0, 0.5, 0.25],
            falloff_model: FalloffKind::InverseSquared,
            falloff_range: 12.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            is_dynamic: true,
            animated_slot: None,
            follow_transform: false,
            carrier: None,
            animation: None,
            follow_glow: false,
        };
        registry.set_component(new_id, component).unwrap();

        bridge.absorb_dynamic_lights(&registry);
        assert_eq!(
            bridge.light_count(),
            2,
            "absorb must enroll the new dynamic light",
        );
        assert_eq!(bridge.entity_ids.get(1).copied(), Some(new_id));
        assert_eq!(bridge.entity_for_map_index(1), None);
        assert_eq!(bridge.map_index_for_entity(new_id), None);

        // Idempotent: a second pass with no new lights must not double-enroll.
        let scans_after_enrollment = bridge.enrollment_scan_count;
        bridge.absorb_dynamic_lights(&registry);
        assert_eq!(bridge.light_count(), 2);
        assert_eq!(bridge.enrollment_scan_count, scans_after_enrollment);

        // Next update produces a GPU upload that includes both lights.
        let update = bridge.update(&mut registry, 0.0, 0.0).expect("dirty");
        assert!(update.has_dirty_data);
        assert_eq!(update.lights_bytes.len(), 2 * GPU_LIGHT_SIZE);
        assert_eq!(update.descriptor_bytes.len(), 2 * ANIMATION_DESCRIPTOR_SIZE,);
        assert_eq!(bridge.enrollment_scan_count, scans_after_enrollment);
    }

    #[test]
    fn effective_brightness_tracks_animation_curve_on_idle_frames() {
        // Regression: effective_brightness was frozen at the levelLoad dirty
        // frame. Lights dark at that instant were permanently suppressed; bright
        // lights held shadow slots regardless of their actual state.
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_spot_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut comp = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        comp.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: Some(0.0),
            play_count: None,
            start_active: None,
            brightness: Some(vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            color: None,
            direction: None,
            radius: None,
        });
        registry.set_component(id, comp).unwrap();
        let _ = bridge.update(&mut registry, 0.0, 0.0); // flush dirty frame

        let dark = bridge.update(&mut registry, 0.5, 0.0).unwrap();
        assert!(
            !dark.has_dirty_data,
            "no mutation, GPU buffers must not re-upload"
        );
        assert!(
            dark.effective_brightness[0] < 0.01,
            "light is dark at T=0.5s; effective_brightness must reflect live curve; got {}",
            dark.effective_brightness[0]
        );

        let bright = bridge.update(&mut registry, 1.0, 0.0).unwrap();
        assert!(!bright.has_dirty_data);
        assert!(
            bright.effective_brightness[0] > 0.5,
            "light is bright at T=1.0s (cycle wrap); got {}",
            bright.effective_brightness[0]
        );
    }

    /// `setLightAnimation` on a static `_animated` light (one with a cached
    /// `animated_slot`) feeds a compose-side descriptor write. The bridge
    /// produces `compose_descriptor_writes` keyed on the cached slot, not on
    /// map-light index; the descriptor bytes carry the live brightness count.
    /// Asserted: brightness-only animation reaches the compose descriptor
    /// without going through the `is_dynamic` forward path.
    #[test]
    fn animated_light_routes_set_animation_through_compose_buffer() {
        let mut light = sample_point_light();
        // Static geometry; intensity arrives from script. Compiler assigned
        // slot 3 (arbitrary; the bridge keys on this value).
        light.is_dynamic = false;
        light.animated_slot = Some(3);

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[light], &mut registry, 0);
        // Flush the initial dirty upload (no script animation yet — bytes
        // present but they're the sentinel descriptor for the slot).
        let initial = bridge
            .update(&mut registry, 0.0, 0.0)
            .expect("initial dirty");
        assert!(initial.has_dirty_data);
        assert_eq!(
            initial.compose_descriptor_writes.len(),
            1,
            "every populated `_animated` light writes its initial descriptor"
        );
        assert_eq!(initial.compose_descriptor_writes[0].0, 3);

        // Now run a setLightAnimation on the light.
        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: None,
            start_active: None,
            brightness: Some(vec![0.0, 1.0, 0.0]),
            color: None,
            direction: None,
            radius: None,
        });
        registry.set_component(id, component).unwrap();

        let update = bridge
            .update(&mut registry, 0.0, 0.0)
            .expect("dirty after setLightAnimation");
        assert!(update.has_dirty_data);
        assert_eq!(
            update.compose_descriptor_writes.len(),
            1,
            "dirty frame emits one compose-side write for the slot-bearing light"
        );
        let (slot, bytes) = &update.compose_descriptor_writes[0];
        assert_eq!(*slot, 3, "write targets the cached `animated_slot`");
        // Bytes[12..16] = brightness_count (matches `pack_animation_descriptor`).
        let brightness_count = u32::from_ne_bytes(bytes[12..16].try_into().unwrap());
        assert_eq!(
            brightness_count, 3,
            "compose descriptor carries the scripted brightness curve length"
        );
        // active (bytes[36..40]) = 1: animation is live, not sentinel.
        let active = u32::from_ne_bytes(bytes[36..40].try_into().unwrap());
        assert_eq!(active, 1);
    }

    // Regression: the scripting bridge was populated from the renderer's
    // dynamic-only list, so a script-reserved baked light was absent from
    // getMapEntities and could never install its compose descriptor.
    #[test]
    fn full_authored_order_exposes_static_light_without_entering_direct_buffer() {
        let mut scripted_static = sample_point_light();
        scripted_static.tags = vec!["script_wave".into()];
        scripted_static.animated_slot = Some(4);
        let dynamic = sample_spot_light();

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(
            &[scripted_static, dynamic],
            &mut registry,
            ANIMATION_DESCRIPTOR_SIZE as u32 / 4,
        );

        let static_id = bridge.entity_for_map_index(0).expect("authored slot 0");
        assert_eq!(
            registry
                .query_by_component_and_tag(ComponentKind::Light, Some("script_wave"))
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
            vec![static_id],
        );

        let mut component = registry
            .get_component::<LightComponent>(static_id)
            .unwrap()
            .clone();
        component.animation = Some(sample_animation());
        registry.set_component(static_id, component).unwrap();

        assert_eq!(
            bridge.light_count(),
            2,
            "both authored lights stay queryable"
        );
        let update = bridge
            .update(&mut registry, 0.0, 0.0)
            .expect("initial dirty");
        assert_eq!(
            update.lights_bytes.len(),
            GPU_LIGHT_SIZE,
            "only the dynamic light enters the direct forward buffer",
        );
        assert_eq!(
            update.descriptor_bytes.len(),
            ANIMATION_DESCRIPTOR_SIZE,
            "forward descriptors stay index-parallel to dynamic lights",
        );
        assert_eq!(update.effective_brightness.len(), 1);
        assert_eq!(
            update.samples_bytes.len(),
            2 * SCRIPTED_FLOATS_PER_LIGHT * 4,
            "script samples retain stable full-authored map-light slots",
        );
        assert_eq!(update.compose_descriptor_writes.len(), 1);
        let (slot, descriptor) = &update.compose_descriptor_writes[0];
        assert_eq!(*slot, 4);
        assert_eq!(
            u32::from_ne_bytes(descriptor[8..12].try_into().unwrap()),
            ANIMATION_DESCRIPTOR_SIZE as u32 / 4,
            "authored map-light index 0 starts at the scripted sample region",
        );
        assert_eq!(
            u32::from_ne_bytes(descriptor[12..16].try_into().unwrap()),
            3,
        );
    }

    /// A light without a baked slot (legacy / non-`_animated`) produces no
    /// compose-side descriptor writes — the bridge falls back to the legacy
    /// forward path entirely.
    #[test]
    fn non_animated_light_produces_no_compose_descriptor_writes() {
        let light = sample_dynamic_point_light(); // animated_slot = None
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[light], &mut registry, 0);
        let update = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert!(update.has_dirty_data);
        assert!(
            update.compose_descriptor_writes.is_empty(),
            "lights without `animated_slot` must not feed the compose buffer"
        );
    }

    #[test]
    fn slotless_static_animation_warns_once_with_stable_map_index_and_tags() {
        let mut light = sample_point_light();
        light.tags = vec!["hallway_wave".into(), "alarm".into()];
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[light], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(sample_animation());
        registry.set_component(id, component).unwrap();

        let captured = crate::scripting::reactions::log_capture::capture(|| {
            let _ = bridge.update(&mut registry, 0.1, 0.0);

            // A subsequent dirty update while the same animation remains live
            // must not repeat the author-facing warning.
            let mut component = registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .clone();
            component.intensity = 2.0;
            registry.set_component(id, component).unwrap();
            let _ = bridge.update(&mut registry, 0.2, 0.0);
        });

        let warnings: Vec<_> = captured
            .iter()
            .filter(|(level, message)| {
                *level == log::Level::Warn && message.contains("static map light")
            })
            .collect();
        assert_eq!(
            warnings.len(),
            1,
            "expected one slotless-light warning: {captured:?}"
        );
        let message = &warnings[0].1;
        assert!(message.contains("map light 0"));
        assert!(message.contains("hallway_wave"));
        assert!(message.contains("alarm"));
        assert!(message.contains("baked contribution will not animate"));
        assert!(message.contains("script-derived membership or `_animated 1`"));
    }

    #[test]
    fn only_slotless_static_light_animations_warn() {
        let mut slot_backed_static = sample_point_light();
        slot_backed_static.animated_slot = Some(7);
        let lights = vec![
            sample_spot_light(),
            slot_backed_static,
            sample_point_light(),
        ];
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&lights, &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        // Dynamic and slot-backed static lights receive animations; the final
        // static slotless light remains unanimated. None meet the diagnostic gate.
        for map_idx in [0, 1] {
            let id = bridge.entity_for_map_index(map_idx).unwrap();
            let mut component = registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .clone();
            component.animation = Some(sample_animation());
            registry.set_component(id, component).unwrap();
        }

        let captured = crate::scripting::reactions::log_capture::capture(|| {
            let _ = bridge.update(&mut registry, 0.1, 0.0);
        });
        assert!(
            !captured.iter().any(|(level, message)| {
                *level == log::Level::Warn && message.contains("static map light")
            }),
            "dynamic, slot-backed, and unanimated lights must not warn: {captured:?}"
        );
    }

    // Regression: maps with no authored dynamic lights allocated a zero-length
    // forward contract, so the first runtime-spawned light could not render.
    #[test]
    fn runtime_light_on_static_only_map_emits_complete_dynamic_record_set() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = registry.try_spawn(Default::default(), &[]).unwrap();
        let mut component = map_light_to_component(&sample_dynamic_point_light(), None);
        component.animation = Some(sample_animation());
        registry.set_component(id, component).unwrap();
        bridge.absorb_dynamic_lights(&registry);

        let update = bridge
            .update(&mut registry, 0.0, 0.0)
            .expect("runtime light dirty");
        assert_eq!(update.lights_bytes.len(), GPU_LIGHT_SIZE);
        assert_eq!(update.influence_bytes.len(), 16);
        assert_eq!(update.descriptor_bytes.len(), ANIMATION_DESCRIPTOR_SIZE);
        assert_eq!(
            u32::from_ne_bytes(update.descriptor_bytes[12..16].try_into().unwrap()),
            3,
            "runtime light animation descriptor reaches the compact forward slot",
        );
        assert_eq!(update.effective_brightness.len(), 1);
    }

    // Regression: disappearance did not dirty the bridge, leaving the last
    // live GPU record illuminating the scene after entity despawn.
    #[test]
    fn despawned_dynamic_light_emits_one_zero_tombstone() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_dynamic_point_light()], &mut registry, 0);
        let id = bridge.entity_for_map_index(0).unwrap();
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        registry.despawn(id).unwrap();
        let update = bridge
            .update(&mut registry, 0.1, 0.0)
            .expect("despawn dirty");
        assert!(update.has_dirty_data);
        assert_eq!(update.lights_bytes, vec![0; GPU_LIGHT_SIZE]);
        assert_eq!(update.descriptor_bytes, vec![0; ANIMATION_DESCRIPTOR_SIZE]);
        assert_eq!(update.effective_brightness, vec![0.0]);

        assert!(
            !bridge
                .update(&mut registry, 0.2, 0.0)
                .unwrap()
                .has_dirty_data
        );
    }

    /// A sprite-bodied entity carrying a follow light, previous pose at the
    /// origin and current pose at `current`.
    fn spawn_sprite_follow_light(registry: &mut EntityRegistry, current: glam::Vec3) -> EntityId {
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                postretro_entities::components::sprite_visual::SpriteVisual {
                    collection: "sprites/projectiles/bolt.png".to_string(),
                    size: 0.4,
                    opacity: 1.0,
                    rotation: 0.0,
                    tint: [1.0; 3],
                },
            )
            .unwrap();
        registry.snapshot_transform(id);
        registry
            .set_component(
                id,
                Transform {
                    position: current,
                    ..Transform::default()
                },
            )
            .unwrap();
        let mut light = runtime_component([-10.0, 0.0, 0.0], 5.0, None);
        light.follow_transform = true;
        registry.set_component(id, light).unwrap();
        id
    }

    // AC 17d (coop--remote-presentation-timeline, research O55, O56): a follow
    // light packs at its body's pose plus the emergence offset: a sprite body's
    // raw pose plus the current offset, a mesh body's blend plus the blended
    // offset.
    #[test]
    fn follow_lights_pack_at_their_bodys_pose_plus_the_emergence_offset() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[], &mut registry, 0);
        let sprite = spawn_sprite_follow_light(&mut registry, glam::Vec3::new(8.0, 0.0, 0.0));
        let mesh = spawn_sprite_follow_light(&mut registry, glam::Vec3::new(8.0, 0.0, 0.0));
        registry
            .remove_component::<postretro_entities::components::sprite_visual::SpriteVisual>(mesh)
            .unwrap();
        registry
            .set_component(mesh, MeshComponent::stateless("bolt".to_string()))
            .unwrap();
        for id in [sprite, mesh] {
            registry
                .set_emergence_offset(
                    id,
                    Some(glam::Vec3::new(-2.0, 1.0, 0.0)),
                    glam::Vec3::new(-4.0, 0.0, 0.0),
                )
                .unwrap();
        }
        bridge.absorb_dynamic_lights(&registry);
        let update = bridge.update(&mut registry, 0.0, 0.25).unwrap();
        let sprite_light = packed_dynamic_position(&update.lights_bytes[..GPU_LIGHT_SIZE]);
        let mesh_light = packed_dynamic_position(&update.lights_bytes[GPU_LIGHT_SIZE..]);
        assert_eq!(bridge.entity_ids, [sprite, mesh]);
        assert!(
            sprite_light.distance(glam::Vec3::new(4.0, 0.0, 0.0)) <= 1.0e-5,
            "raw sprite pose plus the current offset: {sprite_light:?}"
        );
        assert!(
            mesh_light.distance(glam::Vec3::new(-0.5, 0.75, 0.0)) <= 1.0e-5,
            "blended mesh pose plus the blended offset: {mesh_light:?}"
        );
    }

    // AC 16 (coop--remote-presentation-timeline): a light on an undrawn entity
    // packs a zeroed record in its kept slot, ranks for no shadow slot and is
    // absent from the map-light view; a hidden body in flight costs no repack;
    // shown again it packs at its body's raw sprite pose.
    #[test]
    fn light_bridge_packs_undrawn_follow_light_zeroed_and_keeps_its_slot() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[], &mut registry, 0);
        let hidden = spawn_sprite_follow_light(&mut registry, glam::Vec3::new(7.0, 0.0, 0.0));
        let shown = spawn_sprite_follow_light(&mut registry, glam::Vec3::new(9.0, 0.0, 0.0));
        registry.set_drawn(hidden, false).unwrap();

        bridge.absorb_dynamic_lights(&registry);
        let update = bridge.update(&mut registry, 0.0, 0.25).unwrap();
        assert!(update.has_dirty_data);
        assert_eq!(update.lights_bytes.len(), 2 * GPU_LIGHT_SIZE);
        assert_eq!(
            &update.lights_bytes[..GPU_LIGHT_SIZE],
            &[0u8; GPU_LIGHT_SIZE][..],
            "the hidden light packs a zeroed record"
        );
        assert!(
            packed_dynamic_position(&update.lights_bytes[GPU_LIGHT_SIZE..])
                .distance(glam::Vec3::new(9.0, 0.0, 0.0))
                <= 1.0e-6,
            "the drawn light keeps its body's raw sprite pose, not the blend"
        );
        assert_eq!(update.effective_brightness[0], 0.0, "no shadow ranking");
        assert!(update.effective_brightness[1] > 0.0);
        assert_eq!(
            live_runtime_count(&bridge),
            2,
            "the hidden light keeps its slot"
        );
        assert_eq!(bridge.entity_ids, [hidden, shown]);
        assert!(!bridge.shape[0].reclaimed && bridge.free_slots.is_empty());
        assert_eq!(bridge.collect_all_as_map_lights(&registry, 0.0).len(), 1);

        // The hidden body moves: nothing presented changed, so no repack.
        registry
            .set_component(
                hidden,
                Transform {
                    position: glam::Vec3::new(8.0, 0.0, 0.0),
                    ..Transform::default()
                },
            )
            .unwrap();
        assert!(
            !bridge
                .update(&mut registry, 0.1, 0.25)
                .unwrap()
                .has_dirty_data
        );

        registry.set_drawn(hidden, true).unwrap();
        let update = bridge.update(&mut registry, 0.2, 0.25).unwrap();
        assert!(update.has_dirty_data, "emergence repacks");
        assert!(
            packed_dynamic_position(&update.lights_bytes[..GPU_LIGHT_SIZE])
                .distance(glam::Vec3::new(8.0, 0.0, 0.0))
                <= 1.0e-6,
            "shown again, the light packs at its body's current raw pose"
        );
        assert!(update.effective_brightness[0] > 0.0);
        assert_eq!(bridge.collect_all_as_map_lights(&registry, 0.2).len(), 2);
    }

    // AC 16: a light that never follows its entity (an enemy descriptor light)
    // has no pose change to dirty the bridge, so hiding its entity repacks on
    // the drawn generation alone.
    #[test]
    fn light_bridge_repacks_static_light_zeroed_when_its_entity_hides() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[], &mut registry, 0);
        let id = spawn_runtime_light(&mut registry, runtime_component([1.0, 2.0, 3.0], 5.0, None));
        bridge.absorb_dynamic_lights(&registry);
        let lit = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert_ne!(lit.lights_bytes, vec![0; GPU_LIGHT_SIZE]);
        let lit = lit.lights_bytes.to_vec();
        assert!(
            !bridge
                .update(&mut registry, 0.1, 0.0)
                .unwrap()
                .has_dirty_data
        );

        registry.set_drawn(id, false).unwrap();
        let hidden = bridge.update(&mut registry, 0.2, 0.0).unwrap();
        assert!(
            hidden.has_dirty_data,
            "the drawn generation forces a repack"
        );
        assert_eq!(hidden.lights_bytes, vec![0; GPU_LIGHT_SIZE]);
        assert_eq!(hidden.effective_brightness, vec![0.0]);
        assert!(
            !bridge
                .update(&mut registry, 0.3, 0.0)
                .unwrap()
                .has_dirty_data
        );

        registry.set_drawn(id, true).unwrap();
        let shown = bridge.update(&mut registry, 0.4, 0.0).unwrap();
        assert!(shown.has_dirty_data);
        assert_eq!(shown.lights_bytes, lit, "shown again it packs as before");
    }

    // Regression: connected clients skip authoritative simulate_tick, so their
    // predicted and observer impact lights never advanced their deferred despawn.
    #[test]
    fn connected_client_impact_lights_advance_and_reclaim_runtime_slots() {
        let mut registry = EntityRegistry::new();
        let config = postretro_foundation::ProjectileImpactLight {
            color: [0.4, 0.8, 1.0],
            intensity: 4.0,
            radius: 6.0,
            peak_radius: None,
            fade_ms: 10.0,
        };
        crate::weapon::spawn_projectile_impact_light(
            &mut registry,
            glam::Vec3::new(1.0, 0.0, 0.0),
            &config,
        );
        crate::weapon::spawn_projectile_impact_light(
            &mut registry,
            glam::Vec3::new(2.0, 0.0, 0.0),
            &config,
        );

        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[], &mut registry, 0);
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        assert_eq!(live_runtime_count(&bridge), 2);

        crate::sim::advance_client_presentation_effects(&mut registry, 0.020);
        crate::impact_effects::run_end_of_frame_removal_pass(&mut registry, |_| {});
        let lights_bytes = bridge
            .update(&mut registry, 0.020, 0.0)
            .expect("client-side despawns dirty the bridge")
            .lights_bytes
            .to_vec();

        assert_eq!(registry.iter_with_kind(ComponentKind::Light).count(), 0);
        assert_eq!(live_runtime_count(&bridge), 0);
        assert_eq!(bridge.free_slots.len(), 2);
        assert_eq!(lights_bytes, vec![0; 2 * GPU_LIGHT_SIZE]);
    }

    // Regression: slot-bearing baked lights have no dynamic-forward record.
    // Their compose descriptor must still be tombstoned on despawn or the
    // renderer keeps composing the stale baked delta.
    #[test]
    fn despawned_slot_bearing_static_light_emits_compose_tombstone() {
        let mut light = sample_point_light();
        light.animated_slot = Some(5);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[light], &mut registry, 0);
        let id = bridge.entity_for_map_index(0).unwrap();
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        registry.despawn(id).unwrap();
        let update = bridge
            .update(&mut registry, 0.1, 0.0)
            .expect("despawn dirty");

        assert!(update.has_dirty_data);
        assert!(update.lights_bytes.is_empty());
        assert!(update.descriptor_bytes.is_empty());
        assert_eq!(
            update.compose_descriptor_writes,
            vec![(5, [0u8; ANIMATION_DESCRIPTOR_SIZE])]
        );
        assert!(
            !bridge
                .update(&mut registry, 0.2, 0.0)
                .unwrap()
                .has_dirty_data
        );
    }

    // Regression: the compose path has no `GpuLight` fallback. A zero sentinel
    // on install or clear turned a script-reserved static light black.
    #[test]
    fn static_compose_descriptor_stays_active_with_authored_radiance() {
        let mut light = sample_point_light();
        light.intensity = 2.5;
        light.color = [0.4, 0.2, 0.1];
        light.animated_slot = Some(0);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[light], &mut registry, 0);

        let initial = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        let initial_desc = &initial.compose_descriptor_writes[0].1;
        assert_eq!(
            u32::from_ne_bytes(initial_desc[36..40].try_into().unwrap()),
            1
        );
        assert!((f32::from_ne_bytes(initial_desc[16..20].try_into().unwrap()) - 1.0).abs() < 1e-6);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(sample_animation());
        registry.set_component(id, component).unwrap();
        let _ = bridge.update(&mut registry, 0.1, 0.0);

        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = None;
        registry.set_component(id, component).unwrap();
        let cleared = bridge.update(&mut registry, 0.2, 0.0).unwrap();
        let cleared_desc = &cleared.compose_descriptor_writes[0].1;
        assert_eq!(
            u32::from_ne_bytes(cleared_desc[36..40].try_into().unwrap()),
            1
        );
        assert!((f32::from_ne_bytes(cleared_desc[16..20].try_into().unwrap()) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn runtime_light_churn_far_past_reserve_reuses_peak_concurrent_slots() {
        const CONCURRENT_LIGHTS: usize = 3;
        const { assert!(CONCURRENT_LIGHTS < RUNTIME_DYNAMIC_LIGHT_RESERVE) };

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        for cycle in 0..(RUNTIME_DYNAMIC_LIGHT_RESERVE * 2) {
            let ids: Vec<_> = (0..CONCURRENT_LIGHTS)
                .map(|offset| {
                    spawn_runtime_light(
                        &mut registry,
                        runtime_component([cycle as f32, offset as f32, 0.0], 8.0, None),
                    )
                })
                .collect();
            bridge.absorb_dynamic_lights(&registry);
            assert_eq!(live_runtime_count(&bridge), CONCURRENT_LIGHTS);

            let live = bridge
                .update(&mut registry, cycle as f32 + 0.1, 0.0)
                .unwrap();
            assert_eq!(live.lights_bytes.len(), CONCURRENT_LIGHTS * GPU_LIGHT_SIZE);
            assert!(
                live.lights_bytes
                    .as_chunks::<GPU_LIGHT_SIZE>()
                    .0
                    .iter()
                    .all(|record| record.iter().any(|&byte| byte != 0)),
                "every live runtime light must produce a non-zero forward record"
            );

            for id in ids {
                registry.despawn(id).unwrap();
            }
            let tombstones = bridge
                .update(&mut registry, cycle as f32 + 0.2, 0.0)
                .unwrap();
            assert_eq!(
                tombstones.lights_bytes.len(),
                CONCURRENT_LIGHTS * GPU_LIGHT_SIZE
            );
            assert!(tombstones.lights_bytes.iter().all(|&byte| byte == 0));
            assert_eq!(bridge.free_slots.len(), CONCURRENT_LIGHTS);
        }

        assert_eq!(
            bridge.entity_ids.len(),
            bridge.authored_light_count + CONCURRENT_LIGHTS
        );
    }

    #[test]
    fn zero_duration_unsnapshotted_runtime_despawn_reclaims_and_tombstones() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let mut zero_duration = sample_animation();
        zero_duration.period_ms = 0.0;
        zero_duration.play_count = Some(1);
        let id = spawn_runtime_light(
            &mut registry,
            runtime_component([7.0, 8.0, 9.0], 10.0, Some(zero_duration)),
        );
        bridge.absorb_dynamic_lights(&registry);
        let runtime_slot = bridge.authored_light_count;

        registry.despawn(id).unwrap();
        let update = bridge.update(&mut registry, 0.1, 0.0).unwrap();

        assert!(update.has_dirty_data);
        assert_eq!(update.lights_bytes, vec![0; GPU_LIGHT_SIZE]);
        assert_eq!(update.descriptor_bytes, vec![0; ANIMATION_DESCRIPTOR_SIZE]);
        assert_eq!(bridge.free_slots, vec![runtime_slot]);
        assert!(bridge.shape[runtime_slot].reclaimed);
    }

    #[test]
    fn disappeared_runtime_light_emits_forward_tombstone_in_its_reclaim_frame() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let id = spawn_runtime_light(&mut registry, runtime_component([1.0, 2.0, 3.0], 9.0, None));
        let survivor =
            spawn_runtime_light(&mut registry, runtime_component([4.0, 5.0, 6.0], 7.0, None));
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 0.1, 0.0);

        registry.despawn(id).unwrap();
        let disappeared = bridge.update(&mut registry, 0.2, 0.0).unwrap();
        assert_eq!(
            &disappeared.lights_bytes[..GPU_LIGHT_SIZE],
            &[0; GPU_LIGHT_SIZE]
        );
        assert_eq!(
            &disappeared.descriptor_bytes[..ANIMATION_DESCRIPTOR_SIZE],
            &[0; ANIMATION_DESCRIPTOR_SIZE]
        );
        assert_eq!(disappeared.effective_brightness, vec![0.0, 1.0]);
        assert!(bridge.shape[bridge.authored_light_count].is_dynamic);
        assert!(bridge.shape[bridge.authored_light_count].reclaimed);

        let mut survivor_component = registry
            .get_component::<LightComponent>(survivor)
            .unwrap()
            .clone();
        survivor_component.intensity = 12.0;
        registry
            .set_component(survivor, survivor_component)
            .unwrap();
        let repacked = bridge.update(&mut registry, 0.3, 0.0).unwrap();
        assert!(repacked.has_dirty_data);
        assert_eq!(
            &repacked.lights_bytes[..GPU_LIGHT_SIZE],
            &[0; GPU_LIGHT_SIZE]
        );
    }

    #[test]
    fn disappeared_slot_bearing_dynamic_light_keeps_forward_and_compose_tombstones() {
        let mut slot_bearing = sample_dynamic_point_light();
        slot_bearing.animated_slot = Some(6);
        let survivor = sample_dynamic_point_light();
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[slot_bearing, survivor], &mut registry, 0);
        let missing_id = bridge.entity_for_map_index(0).unwrap();
        let survivor_id = bridge.entity_for_map_index(1).unwrap();
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        registry.despawn(missing_id).unwrap();
        let disappeared = bridge.update(&mut registry, 0.1, 0.0).unwrap();
        assert_eq!(
            &disappeared.lights_bytes[..GPU_LIGHT_SIZE],
            &[0; GPU_LIGHT_SIZE]
        );
        assert_eq!(
            disappeared.compose_descriptor_writes,
            vec![(6, [0u8; ANIMATION_DESCRIPTOR_SIZE])]
        );

        let mut survivor_component = registry
            .get_component::<LightComponent>(survivor_id)
            .unwrap()
            .clone();
        survivor_component.intensity = 3.0;
        registry
            .set_component(survivor_id, survivor_component)
            .unwrap();
        let repacked = bridge.update(&mut registry, 0.2, 0.0).unwrap();
        assert_eq!(
            &repacked.lights_bytes[..GPU_LIGHT_SIZE],
            &[0; GPU_LIGHT_SIZE]
        );
        assert_eq!(
            repacked.compose_descriptor_writes,
            vec![(6, [0u8; ANIMATION_DESCRIPTOR_SIZE])]
        );
    }

    #[test]
    fn runtime_reclamation_leaves_authored_forward_and_compose_output_unchanged() {
        let mut static_slot_light = sample_point_light();
        static_slot_light.animated_slot = Some(4);
        let authored_dynamic = sample_dynamic_point_light();
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[authored_dynamic, static_slot_light], &mut registry, 0);
        let initial = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        let authored_forward = initial.lights_bytes.to_vec();
        let authored_compose = initial.compose_descriptor_writes.to_vec();

        let first =
            spawn_runtime_light(&mut registry, runtime_component([4.0, 5.0, 6.0], 7.0, None));
        bridge.absorb_dynamic_lights(&registry);
        let with_runtime = bridge.update(&mut registry, 0.1, 0.0).unwrap();
        assert_eq!(
            &with_runtime.lights_bytes[..GPU_LIGHT_SIZE],
            authored_forward.as_slice()
        );
        assert_eq!(with_runtime.compose_descriptor_writes, authored_compose);

        registry.despawn(first).unwrap();
        let tombstone = bridge.update(&mut registry, 0.2, 0.0).unwrap();
        assert_eq!(
            &tombstone.lights_bytes[..GPU_LIGHT_SIZE],
            authored_forward.as_slice()
        );
        assert_eq!(tombstone.compose_descriptor_writes, authored_compose);

        let second = spawn_runtime_light(
            &mut registry,
            runtime_component([6.0, 5.0, 4.0], 11.0, None),
        );
        bridge.absorb_dynamic_lights(&registry);
        let reused = bridge.update(&mut registry, 0.3, 0.0).unwrap();
        assert_eq!(
            &reused.lights_bytes[..GPU_LIGHT_SIZE],
            authored_forward.as_slice()
        );
        assert_eq!(reused.compose_descriptor_writes, authored_compose);
        assert_eq!(
            bridge.entity_ids.get(bridge.authored_light_count).copied(),
            Some(second)
        );
    }

    #[test]
    fn reused_runtime_slot_overwrites_origin_influence_and_script_samples() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let old = spawn_runtime_light(
            &mut registry,
            runtime_component([1.0, 2.0, 3.0], 19.0, Some(sample_animation())),
        );
        bridge.absorb_dynamic_lights(&registry);
        let populated = bridge.update(&mut registry, 0.1, 0.0).unwrap();
        assert!(populated.samples_bytes.iter().any(|&byte| byte != 0));

        registry.despawn(old).unwrap();
        let _ = bridge.update(&mut registry, 0.2, 0.0);

        let new_component = runtime_component([-4.0, 5.0, -6.0], 3.5, None);
        let new = spawn_runtime_light(&mut registry, new_component.clone());
        bridge.absorb_dynamic_lights(&registry);
        let (reused_lights_bytes, reused_influence_bytes, reused_samples_bytes) = {
            let reused = bridge.update(&mut registry, 0.3, 0.0).unwrap();
            (
                reused.lights_bytes.to_vec(),
                reused.influence_bytes.to_vec(),
                reused.samples_bytes.to_vec(),
            )
        };
        let runtime_slot = bridge.authored_light_count;

        assert_eq!(bridge.entity_ids[runtime_slot], new);
        for (actual, expected) in bridge.cached_origins_f64[runtime_slot]
            .iter()
            .zip([-4.0, 5.0, -6.0])
        {
            assert!((actual - expected).abs() < 1e-6);
        }
        assert!(
            (bridge.cached_influences[runtime_slot].center - glam::Vec3::new(-4.0, 5.0, -6.0))
                .length()
                < 1e-6
        );
        assert!((bridge.cached_influences[runtime_slot].radius - 3.5).abs() < 1e-6);
        let expected = component_to_map_light(&new_component, [-4.0, 5.0, -6.0], true, u32::MAX);
        assert_eq!(reused_lights_bytes, pack_light(&expected).to_vec());
        assert_eq!(
            reused_influence_bytes,
            postretro_lighting::influence::pack_influence(&[component_to_influence(
                &new_component
            )])
        );
        assert!(reused_samples_bytes.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn runtime_reserve_counts_live_slots_and_accepts_reclaimed_boundary_slot() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let ids: Vec<_> = (0..RUNTIME_DYNAMIC_LIGHT_RESERVE)
            .map(|index| {
                spawn_runtime_light(
                    &mut registry,
                    runtime_component([index as f32, 0.0, 0.0], 4.0, None),
                )
            })
            .collect();
        bridge.absorb_dynamic_lights(&registry);
        assert_eq!(live_runtime_count(&bridge), RUNTIME_DYNAMIC_LIGHT_RESERVE);
        let _ = bridge.update(&mut registry, 0.1, 0.0);

        let overflow = spawn_runtime_light(
            &mut registry,
            runtime_component([999.0, 0.0, 0.0], 4.0, None),
        );
        bridge.absorb_dynamic_lights(&registry);
        assert!(!bridge.entity_ids.contains(&overflow));

        registry.despawn(ids[0]).unwrap();
        // Sampling now enrolls as well as reclaims: the previously refused
        // light fills the freed slot in this frame, without growing the reserve.
        let update = bridge.update(&mut registry, 0.2, 0.0).unwrap();
        assert_eq!(
            update.lights_bytes.len(),
            RUNTIME_DYNAMIC_LIGHT_RESERVE * GPU_LIGHT_SIZE
        );
        assert_eq!(live_runtime_count(&bridge), RUNTIME_DYNAMIC_LIGHT_RESERVE);
        assert!(bridge.free_slots.is_empty());
        assert_eq!(
            bridge.light_count(),
            bridge.authored_light_count + RUNTIME_DYNAMIC_LIGHT_RESERVE
        );
        assert_eq!(bridge.entity_ids[bridge.authored_light_count], overflow);
        assert_eq!(
            &bridge.entity_ids[bridge.authored_light_count + 1..],
            &ids[1..]
        );

        bridge.absorb_dynamic_lights(&registry);
        assert_eq!(live_runtime_count(&bridge), RUNTIME_DYNAMIC_LIGHT_RESERVE);
        assert!(bridge.entity_ids.contains(&overflow));
    }

    // Regression: seeded lights refused by the reserve retained snapshots after despawn.
    #[test]
    fn replicated_overflow_churn_releases_snapshots_and_preserves_pending_age() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let ids: Vec<_> = (0..RUNTIME_DYNAMIC_LIGHT_RESERVE)
            .map(|index| {
                spawn_runtime_light(
                    &mut registry,
                    runtime_component([index as f32, 0.0, 0.0], 4.0, None),
                )
            })
            .collect();
        let _ = bridge.update(&mut registry, 10.0, 0.0);
        assert_eq!(bridge.snapshots.len(), RUNTIME_DYNAMIC_LIGHT_RESERVE);

        let mut animation = sample_animation();
        animation.period_ms = 5000.0;
        animation.play_count = Some(1);
        animation.brightness = Some(vec![0.0, 1.0]);
        let pending = spawn_runtime_light(
            &mut registry,
            runtime_component([999.0, 0.0, 0.0], 4.0, Some(animation.clone())),
        );
        assert!(bridge.seed_replicated_state(&registry, pending, Some(8.0)));
        let _ = bridge.update(&mut registry, 10.0, 0.0);
        assert!(!bridge.entity_ids.contains(&pending));

        animation.brightness = Some(vec![0.5; 64]);
        for _ in 0..RUNTIME_DYNAMIC_LIGHT_RESERVE * 2 {
            let overflow = spawn_runtime_light(
                &mut registry,
                runtime_component([1000.0, 0.0, 0.0], 4.0, Some(animation.clone())),
            );
            assert!(bridge.seed_replicated_state(&registry, overflow, Some(8.0)));
            let _ = bridge.update(&mut registry, 10.0, 0.0);
            assert!(!bridge.entity_ids.contains(&overflow));
            assert_eq!(bridge.snapshots.len(), RUNTIME_DYNAMIC_LIGHT_RESERVE + 2);

            registry.despawn(overflow).unwrap();
            let _ = bridge.update(&mut registry, 10.0, 0.0);
            assert!(!bridge.snapshots.contains_key(&overflow));
            assert_eq!(bridge.snapshots.len(), RUNTIME_DYNAMIC_LIGHT_RESERVE + 1);
            assert!(bridge.snapshots.contains_key(&pending));
            assert_eq!(live_runtime_count(&bridge), RUNTIME_DYNAMIC_LIGHT_RESERVE);
        }

        let scans = bridge.enrollment_scan_count;
        let _ = bridge.update(&mut registry, 10.5, 0.0);
        assert_eq!(bridge.enrollment_scan_count, scans);

        registry.despawn(ids[0]).unwrap();
        let update = bridge.update(&mut registry, 11.0, 0.0).unwrap();
        assert_eq!(
            update.lights_bytes.len(),
            RUNTIME_DYNAMIC_LIGHT_RESERVE * GPU_LIGHT_SIZE
        );
        assert!(
            (update.effective_brightness[0] - sample_brightness_at_open(&[0.0, 1.0], 0.6)).abs()
                < 1e-5
        );
        assert_eq!(bridge.entity_ids[0], pending);
        assert_eq!(live_runtime_count(&bridge), RUNTIME_DYNAMIC_LIGHT_RESERVE);
        assert_eq!(bridge.snapshots.len(), RUNTIME_DYNAMIC_LIGHT_RESERVE);
        assert!((bridge.snapshots[&pending].animation_start_time.unwrap() - 8.0).abs() < 1e-5);

        let _ = bridge.update(&mut registry, 13.0, 0.0);
        assert!(
            registry
                .get_component::<LightComponent>(pending)
                .unwrap()
                .animation
                .is_none()
        );
    }

    #[test]
    fn replicated_overflow_cleanup_checks_generation_and_light_component_membership() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        for index in 0..RUNTIME_DYNAMIC_LIGHT_RESERVE {
            spawn_runtime_light(
                &mut registry,
                runtime_component([index as f32, 0.0, 0.0], 4.0, None),
            );
        }
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let retired = spawn_runtime_light(
            &mut registry,
            runtime_component([999.0, 0.0, 0.0], 4.0, Some(sample_animation())),
        );
        assert!(bridge.seed_replicated_state(&registry, retired, None));
        let _ = bridge.update(&mut registry, 0.1, 0.0);
        registry.despawn(retired).unwrap();
        let replacement = spawn_runtime_light(
            &mut registry,
            runtime_component([1000.0, 0.0, 0.0], 4.0, Some(sample_animation())),
        );
        // `EntityId::to_raw` packs the slot index into the low 16 bits and
        // the generation into the high 16 bits.
        assert_eq!(
            replacement.to_raw() & u32::from(u16::MAX),
            retired.to_raw() & u32::from(u16::MAX)
        );
        assert_ne!(replacement, retired);
        assert!(bridge.seed_replicated_state(&registry, replacement, None));
        let _ = bridge.update(&mut registry, 0.2, 0.0);
        assert!(!bridge.snapshots.contains_key(&retired));
        assert!(bridge.snapshots.contains_key(&replacement));
        assert_eq!(bridge.snapshots.len(), RUNTIME_DYNAMIC_LIGHT_RESERVE + 1);

        registry
            .remove_component::<LightComponent>(replacement)
            .unwrap();
        let _ = bridge.update(&mut registry, 0.3, 0.0);
        assert!(registry.exists(replacement));
        assert!(!bridge.snapshots.contains_key(&replacement));
        assert_eq!(bridge.snapshots.len(), RUNTIME_DYNAMIC_LIGHT_RESERVE);
    }

    #[test]
    fn runtime_reserve_overflow_warns_once_without_disturbing_enrolled_lights() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[], &mut registry, 0);
        let ids: Vec<_> = (0..=RUNTIME_DYNAMIC_LIGHT_RESERVE)
            .map(|index| {
                spawn_runtime_light(
                    &mut registry,
                    runtime_component([index as f32, 0.0, 0.0], 4.0, None),
                )
            })
            .collect();

        let captured = crate::scripting::reactions::log_capture::capture(|| {
            bridge.absorb_dynamic_lights(&registry);
            bridge.absorb_dynamic_lights(&registry);
        });
        let warnings = captured
            .iter()
            .filter(|(level, message)| {
                *level == log::Level::Warn && message.contains("runtime dynamic-light reserve")
            })
            .count();
        assert_eq!(warnings, 1, "reserve exhaustion has one actionable warning");
        assert_eq!(live_runtime_count(&bridge), RUNTIME_DYNAMIC_LIGHT_RESERVE);
        assert_eq!(
            bridge
                .entity_ids
                .get(RUNTIME_DYNAMIC_LIGHT_RESERVE - 1)
                .copied(),
            Some(ids[RUNTIME_DYNAMIC_LIGHT_RESERVE - 1]),
            "the last admitted light retains its stable slot"
        );
        assert!(
            !bridge
                .entity_ids
                .contains(&ids[RUNTIME_DYNAMIC_LIGHT_RESERVE]),
            "the surplus light is dropped without corrupting admitted lights"
        );

        let update = bridge
            .update(&mut registry, 0.0, 0.0)
            .expect("enrolled runtime lights pack normally");
        assert_eq!(
            update.lights_bytes.len(),
            RUNTIME_DYNAMIC_LIGHT_RESERVE * GPU_LIGHT_SIZE
        );
    }

    #[test]
    fn reserve_full_same_frame_despawn_and_spawn_reuses_reclaimed_slot_immediately() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let ids: Vec<_> = (0..RUNTIME_DYNAMIC_LIGHT_RESERVE)
            .map(|index| {
                spawn_runtime_light(
                    &mut registry,
                    runtime_component([index as f32, 0.0, 0.0], 4.0, None),
                )
            })
            .collect();
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 0.1, 0.0);

        registry.despawn(ids[0]).unwrap();
        let replacement = spawn_runtime_light(
            &mut registry,
            runtime_component([777.0, 0.0, 0.0], 4.0, None),
        );
        bridge.absorb_dynamic_lights(&registry);
        // Regression: absorb used to test reserve capacity before update reclaimed
        // the removed travel light, dropping a same-frame short impact flash.
        assert_eq!(bridge.entity_ids[bridge.authored_light_count], replacement);
        assert_eq!(live_runtime_count(&bridge), RUNTIME_DYNAMIC_LIGHT_RESERVE);
        assert!(bridge.free_slots.is_empty());

        let update = bridge
            .update(&mut registry, 0.2, 0.0)
            .expect("same-frame replacement forces one complete repack");
        assert_eq!(
            update.lights_bytes.len(),
            RUNTIME_DYNAMIC_LIGHT_RESERVE * GPU_LIGHT_SIZE
        );
    }

    #[test]
    fn batched_runtime_absorb_reuses_three_slots_then_appends_two() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let first_batch: Vec<_> = (0..3)
            .map(|index| {
                spawn_runtime_light(
                    &mut registry,
                    runtime_component([index as f32, 0.0, 0.0], 4.0, None),
                )
            })
            .collect();
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 0.1, 0.0);
        for id in first_batch {
            registry.despawn(id).unwrap();
        }
        let _ = bridge.update(&mut registry, 0.2, 0.0);
        let prior_len = bridge.entity_ids.len();
        assert_eq!(bridge.free_slots.len(), 3);

        let second_batch: Vec<_> = (0..5)
            .map(|index| {
                spawn_runtime_light(
                    &mut registry,
                    runtime_component([10.0 + index as f32, 0.0, 0.0], 4.0, None),
                )
            })
            .collect();
        bridge.absorb_dynamic_lights(&registry);

        assert!(bridge.free_slots.is_empty());
        assert_eq!(bridge.entity_ids.len(), prior_len + 2);
        assert_eq!(live_runtime_count(&bridge), 5);
        let update = bridge.update(&mut registry, 0.3, 0.0).unwrap();
        assert!(update.has_dirty_data);
        assert_eq!(update.lights_bytes.len(), 5 * GPU_LIGHT_SIZE);
        assert!(
            update
                .lights_bytes
                .as_chunks::<GPU_LIGHT_SIZE>()
                .0
                .iter()
                .all(|record| record.iter().any(|&byte| byte != 0)),
            "batched runtime enrollment must upload every live forward record"
        );
        for id in second_batch {
            assert!(bridge.entity_ids.contains(&id));
        }
    }

    #[test]
    fn reused_runtime_slot_reclaims_exactly_once_after_second_despawn() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let first =
            spawn_runtime_light(&mut registry, runtime_component([1.0, 0.0, 0.0], 4.0, None));
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 0.1, 0.0);
        registry.despawn(first).unwrap();
        let _ = bridge.update(&mut registry, 0.2, 0.0);

        let reused =
            spawn_runtime_light(&mut registry, runtime_component([2.0, 0.0, 0.0], 4.0, None));
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 0.3, 0.0);
        registry.despawn(reused).unwrap();
        let _ = bridge.update(&mut registry, 0.4, 0.0);
        assert_eq!(bridge.free_slots.len(), 1);

        let idle = bridge.update(&mut registry, 0.5, 0.0).unwrap();
        assert!(!idle.has_dirty_data);
        assert_eq!(bridge.free_slots.len(), 1);
    }

    #[test]
    fn retained_gpu_packing_stays_at_high_water_while_live_collection_filters_tombstones() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);

        let runtime_ids: Vec<_> = (0..3)
            .map(|index| {
                spawn_runtime_light(
                    &mut registry,
                    runtime_component([index as f32, 0.0, 0.0], 4.0, None),
                )
            })
            .collect();
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 0.1, 0.0);

        registry.despawn(runtime_ids[0]).unwrap();
        registry.despawn(runtime_ids[1]).unwrap();
        let update = bridge.update(&mut registry, 0.2, 0.0).unwrap();
        assert_eq!(update.lights_bytes.len(), 3 * GPU_LIGHT_SIZE);
        assert_eq!(update.effective_brightness.len(), 3);
        assert_eq!(bridge.collect_all_as_map_lights(&registry, 0.2).len(), 2);
    }

    #[test]
    fn clear_and_populate_reset_free_slots_before_a_new_authored_prefix() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[sample_point_light()], &mut registry, 0);
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let runtime =
            spawn_runtime_light(&mut registry, runtime_component([1.0, 0.0, 0.0], 4.0, None));
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 0.1, 0.0);
        registry.despawn(runtime).unwrap();
        let _ = bridge.update(&mut registry, 0.2, 0.0);
        assert_eq!(bridge.free_slots.len(), 1);

        bridge.clear();
        assert!(bridge.free_slots.is_empty());

        let mut next_registry = EntityRegistry::new();
        let next_lights = [sample_point_light(), sample_spot_light()];
        bridge.populate_from_level(&next_lights, &mut next_registry, 0);
        assert!(bridge.free_slots.is_empty());
        assert_eq!(bridge.authored_light_count, next_lights.len());
        assert_eq!(bridge.entity_ids.len(), next_lights.len());

        let next_runtime = spawn_runtime_light(
            &mut next_registry,
            runtime_component([2.0, 0.0, 0.0], 4.0, None),
        );
        bridge.absorb_dynamic_lights(&next_registry);
        let _ = bridge.update(&mut next_registry, 0.3, 0.0);
        next_registry.despawn(next_runtime).unwrap();
        let _ = bridge.update(&mut next_registry, 0.4, 0.0);
        assert_eq!(bridge.free_slots.len(), 1);

        let mut replacement_registry = EntityRegistry::new();
        bridge.populate_from_level(
            &[sample_dynamic_point_light()],
            &mut replacement_registry,
            0,
        );
        assert!(bridge.free_slots.is_empty());
        assert_eq!(bridge.authored_light_count, 1);
        assert_eq!(bridge.entity_ids.len(), 1);

        let authored_forward = bridge
            .update(&mut replacement_registry, 0.5, 0.0)
            .unwrap()
            .lights_bytes
            .to_vec();
        let final_runtime = spawn_runtime_light(
            &mut replacement_registry,
            runtime_component([3.0, 0.0, 0.0], 6.0, None),
        );
        bridge.absorb_dynamic_lights(&replacement_registry);
        let with_runtime_lights_bytes = bridge
            .update(&mut replacement_registry, 0.6, 0.0)
            .unwrap()
            .lights_bytes
            .to_vec();
        let runtime_slot = bridge
            .entity_ids
            .iter()
            .position(|&id| id == final_runtime)
            .expect("final runtime light is enrolled");
        assert!(runtime_slot >= bridge.authored_light_count);
        assert_eq!(
            &with_runtime_lights_bytes[..bridge.authored_light_count * GPU_LIGHT_SIZE],
            authored_forward.as_slice()
        );
    }

    fn promotion_brightness_animation(period_ms: f32, samples: Vec<f32>) -> LightAnimation {
        LightAnimation {
            period_ms,
            phase: Some(0.0),
            play_count: None,
            start_active: Some(true),
            brightness: Some(samples),
            color: None,
            direction: None,
            radius: None,
        }
    }

    #[test]
    fn animated_promotion_window_looks_ahead_for_strobes_and_narrow_peaks() {
        let mut component = map_light_to_component(&sample_point_light(), None);
        component.animation = Some(promotion_brightness_animation(
            1000.0,
            vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        ));

        // The instant at t=.8 is dark, but its 0.3s promotion window
        // wraps through the bright knot at t=1.0, so the bridge keeps the
        // candidate eligible before the bright interval starts.
        assert!(
            eval_effective_brightness(&component, None, 0.8) < 0.01,
            "instantaneous strobe sample should be dark"
        );
        assert!(
            animated_promotion_window_max(&component, None, 0.8) > 0.99,
            "lookahead must retain a strobe slot across a short dark trough"
        );

        // P6b: a long all-dark interval has no bright knot in its window and
        // therefore lets the sticky/demote lifecycle release shared capacity.
        assert!(
            animated_promotion_window_max(&component, None, 0.3) < 0.01,
            "a long dark pulse must not remain eligible forever"
        );

        // Scan authored knots as well as endpoints; otherwise this
        // narrow peak is missed when no rendered frame lands on t=.375.
        component.animation = Some(promotion_brightness_animation(
            1000.0,
            vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        ));
        assert!(
            animated_promotion_window_max(&component, None, 0.1) > 0.99,
            "lookahead must include a bright authored knot inside the window"
        );
    }

    #[test]
    fn animated_promotion_degenerate_period_reads_first_brightness_sample() {
        let mut component = map_light_to_component(&sample_point_light(), None);
        component.animation = Some(promotion_brightness_animation(0.0, vec![0.0, 1.0]));
        assert_eq!(
            animated_promotion_window_max(&component, None, 42.0),
            0.0,
            "a degenerate dark animation must not borrow a later sample"
        );

        component.animation = Some(promotion_brightness_animation(-10.0, vec![0.75, 0.0]));
        assert_eq!(
            animated_promotion_window_max(&component, None, 42.0),
            0.75,
            "a degenerate bright animation reads brightness[0]"
        );
    }

    #[test]
    fn animated_promotion_window_uses_open_sampler_for_finite_animation() {
        let mut component = map_light_to_component(&sample_point_light(), None);
        let mut animation = promotion_brightness_animation(1000.0, vec![0.0, 0.0, 1.0]);
        animation.play_count = Some(1);
        component.animation = Some(animation);
        let snapshot = LightSnapshot {
            component: component.clone(),
            animation_start_time: Some(0.0),
            animation_cycle_index: 0,
            settled_eligibility_radiance: None,
        };

        assert!(
            animated_promotion_window_max(&component, Some(&snapshot), 0.9) > 0.99,
            "finite animation windows must endpoint-clamp onto their final bright key"
        );
    }

    #[test]
    fn bridge_keys_animated_promotion_brightness_by_section_45_roster_position() {
        let mut descriptor_two = sample_point_light();
        descriptor_two.animated_slot = Some(2);
        let mut descriptor_seven = sample_point_light();
        descriptor_seven.animated_slot = Some(7);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[descriptor_two, descriptor_seven], &mut registry, 0);
        // This intentionally disagrees with both authored order and descriptor
        // slot order. The result must remain keyed [section45 index 0, 1].
        bridge.set_animated_baked_promotion_roster(&[7, 2]);

        for (map_index, brightness) in [(0, 0.2), (1, 0.8)] {
            let id = bridge.entity_for_map_index(map_index).unwrap();
            let mut component = registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .clone();
            component.animation = Some(promotion_brightness_animation(0.0, vec![brightness]));
            registry.set_component(id, component).unwrap();
        }

        let update = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert_eq!(update.animated_window_brightness, vec![0.8, 0.2]);

        bridge.clear();
        assert!(
            bridge.animated_baked_descriptor_indices.is_empty(),
            "level unload clears the section-45 promotion roster"
        );
        assert!(
            bridge.animated_baked_map_indices.is_empty(),
            "level unload clears the cached section-45 map-light join"
        );
    }

    #[test]
    fn animated_promotion_roster_preserves_sparse_rows_and_duplicate_joins() {
        let mut baked = sample_point_light();
        baked.animated_slot = Some(7);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[baked], &mut registry, 0);
        bridge.set_animated_baked_promotion_roster(&[99, 7, 7]);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(promotion_brightness_animation(0.0, vec![0.6]));
        registry.set_component(id, component).unwrap();

        let update = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert_eq!(update.animated_window_brightness, vec![0.0, 0.6, 0.6]);
        let records: Vec<&[u8; GPU_LIGHT_SIZE]> = update
            .lights_bytes
            .as_chunks::<GPU_LIGHT_SIZE>()
            .0
            .iter()
            .collect();
        assert_eq!(records.len(), 3);
        assert!(records[0].iter().all(|&byte| byte == 0));
        assert_eq!(records[1], records[2]);
    }

    // Regression: the animated-baked tail made the render-frame bridge rebuild
    // fresh Vecs on every update, and reused storage must still clear tombstones.
    #[test]
    fn animated_forward_tail_reuses_staging_and_clears_stale_dynamic_prefix_fields() {
        let dynamic = sample_dynamic_point_light();
        let mut baked = sample_point_light();
        baked.animated_slot = Some(7);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[dynamic, baked], &mut registry, 0);
        bridge.set_animated_baked_promotion_roster(&[7]);
        let dynamic_id = bridge.entity_for_map_index(0).unwrap();
        let mut dynamic_component = registry
            .get_component::<LightComponent>(dynamic_id)
            .unwrap()
            .clone();
        dynamic_component.animation = Some(sample_animation());
        registry
            .set_component(dynamic_id, dynamic_component)
            .unwrap();

        let first = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert_eq!(first.lights_bytes.len(), 2 * GPU_LIGHT_SIZE);
        assert_eq!(first.effective_brightness.len(), 1);
        assert!(
            first.descriptor_bytes[..ANIMATION_DESCRIPTOR_SIZE]
                .iter()
                .any(|&byte| byte != 0)
                && first.samples_bytes[..SCRIPTED_FLOATS_PER_LIGHT * size_of::<f32>()]
                    .iter()
                    .any(|&byte| byte != 0),
            "the fixture must populate dynamic animation fields before testing their tombstones",
        );
        let baked_tail = first.lights_bytes[GPU_LIGHT_SIZE..].to_vec();
        let staging_addresses = [
            first.lights_bytes.as_ptr() as usize,
            first.descriptor_bytes.as_ptr() as usize,
            first.influence_bytes.as_ptr() as usize,
            first.samples_bytes.as_ptr() as usize,
            first.effective_brightness.as_ptr() as usize,
            first.animated_window_brightness.as_ptr() as usize,
            first.compose_descriptor_writes.as_ptr() as usize,
        ];

        registry.despawn(dynamic_id).unwrap();
        let second = bridge.update(&mut registry, 0.1, 0.0).unwrap();
        assert!(
            second.lights_bytes[..GPU_LIGHT_SIZE]
                .iter()
                .all(|&byte| byte == 0),
            "a disappeared dynamic prefix record must not retain any prior packed field",
        );
        assert!(
            second.descriptor_bytes[..ANIMATION_DESCRIPTOR_SIZE]
                .iter()
                .all(|&byte| byte == 0)
                && second.samples_bytes[..SCRIPTED_FLOATS_PER_LIGHT * size_of::<f32>()]
                    .iter()
                    .all(|&byte| byte == 0),
            "descriptor and sample staging must clear every disappeared dynamic field",
        );
        assert_eq!(second.lights_bytes[GPU_LIGHT_SIZE..], baked_tail);
        assert_eq!(second.effective_brightness, [0.0]);
        assert_eq!(
            [
                second.lights_bytes.as_ptr() as usize,
                second.descriptor_bytes.as_ptr() as usize,
                second.influence_bytes.as_ptr() as usize,
                second.samples_bytes.as_ptr() as usize,
                second.effective_brightness.as_ptr() as usize,
                second.animated_window_brightness.as_ptr() as usize,
                second.compose_descriptor_writes.as_ptr() as usize,
            ],
            staging_addresses,
            "steady bridge updates must retain every staging allocation",
        );
    }

    #[test]
    fn animated_forward_tail_uses_rest_cone_and_reemits_authored_base_every_frame() {
        let mut baked_spot = sample_spot_light();
        baked_spot.is_dynamic = false;
        baked_spot.animated_slot = Some(7);
        let authored_rest_direction = glam::Vec3::from_array(baked_spot.cone_direction);

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[baked_spot], &mut registry, 0);
        bridge.set_animated_baked_promotion_roster(&[7]);

        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: Some(0.0),
            play_count: None,
            start_active: Some(true),
            brightness: Some(vec![0.25, 1.0]),
            color: Some(vec![Vec3Lit([1.0, 0.0, 0.0]), Vec3Lit([0.0, 1.0, 0.0])]),
            // This curve affects neither the injected GpuLight direction nor
            // its forward descriptor, so static-world depth can be cached
            // against the authored rest cone.
            direction: Some(vec![Vec3Lit([1.0, 0.0, 0.0]), Vec3Lit([0.0, 0.0, 1.0])]),
            radius: None,
        });
        registry.set_component(id, component).unwrap();

        let first = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        assert!(first.has_dirty_data);
        assert_eq!(first.lights_bytes.len(), GPU_LIGHT_SIZE);
        assert!(
            packed_dynamic_direction(first.lights_bytes).distance(authored_rest_direction)
                <= 1.0e-6,
            "the injected promoted light must hold its authored rest direction",
        );
        assert!(
            first.descriptor_bytes[40..48].iter().all(|&byte| byte == 0),
            "forward tail descriptors omit direction curves",
        );
        let authored_lights = first.lights_bytes.to_vec();
        let staging_addresses = [
            first.lights_bytes.as_ptr() as usize,
            first.descriptor_bytes.as_ptr() as usize,
            first.influence_bytes.as_ptr() as usize,
            first.samples_bytes.as_ptr() as usize,
            first.animated_window_brightness.as_ptr() as usize,
        ];

        let second = bridge.update(&mut registry, 0.1, 0.0).unwrap();
        assert!(
            second.has_dirty_data,
            "the tail must overwrite prior color×w every frame"
        );
        assert_eq!(
            second.lights_bytes, authored_lights,
            "the bridge reemits the same unweighted authored base before renderer-side weighting",
        );
        assert_eq!(
            [
                second.lights_bytes.as_ptr() as usize,
                second.descriptor_bytes.as_ptr() as usize,
                second.influence_bytes.as_ptr() as usize,
                second.samples_bytes.as_ptr() as usize,
                second.animated_window_brightness.as_ptr() as usize,
            ],
            staging_addresses,
            "steady animated-tail updates must reuse every renderer-facing staging allocation",
        );
    }

    #[test]
    fn promotion_window_includes_catmull_rom_interior_overshoot() {
        let samples = [0.0, 1.0, 1.0, 0.0];
        let closed = closed_curve_window_max(&samples, 0.25, 0.25);
        let open = open_curve_window_max(&samples, 1.0 / 3.0, 2.0 / 3.0);

        assert!((closed - 1.125).abs() < 1.0e-6, "closed max was {closed}");
        assert!((open - 1.125).abs() < 1.0e-6, "open max was {open}");
    }

    #[test]
    fn finite_baked_direction_completion_retains_rest_cone_and_terminal_dark_gate() {
        let mut baked = sample_spot_light();
        baked.is_dynamic = false;
        baked.animated_slot = Some(7);
        let rest = baked.cone_direction;
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[baked], &mut registry, 0);
        bridge.set_animated_baked_promotion_roster(&[7]);
        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 100.0,
            phase: None,
            play_count: Some(1),
            start_active: Some(true),
            brightness: Some(vec![1.0, 0.0]),
            color: None,
            direction: Some(vec![Vec3Lit(rest), Vec3Lit([1.0, 0.0, 0.0])]),
            radius: None,
        });
        registry.set_component(id, component).unwrap();
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let completed = bridge.update(&mut registry, 0.11, 0.0).unwrap();

        assert_eq!(
            registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .cone_direction,
            Some(rest)
        );
        assert!(
            packed_dynamic_direction(completed.lights_bytes).distance(glam::Vec3::from_array(rest))
                < 1.0e-6
        );
        assert_eq!(completed.animated_window_brightness, [0.0]);
    }

    #[test]
    fn finite_dynamic_completion_reports_bright_and_black_terminal_radiance() {
        let lights = [sample_dynamic_point_light(), sample_dynamic_point_light()];
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&lights, &mut registry, 0);
        for index in 0..2 {
            let id = bridge.entity_for_map_index(index).unwrap();
            let mut component = registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .clone();
            component.animation = Some(LightAnimation {
                period_ms: 100.0,
                phase: None,
                play_count: Some(1),
                start_active: Some(true),
                brightness: Some(vec![1.0, 0.5]),
                color: (index == 1).then(|| vec![Vec3Lit([1.0; 3]), Vec3Lit([0.0; 3])]),
                direction: None,
                radius: None,
            });
            registry.set_component(id, component).unwrap();
        }
        let _ = bridge.update(&mut registry, 0.0, 0.0);
        let completed = bridge.update(&mut registry, 0.11, 0.0).unwrap();

        assert!((completed.effective_brightness[0] - 0.75).abs() < 1.0e-6);
        assert_eq!(completed.effective_brightness[1], 0.0);
    }

    #[test]
    fn black_base_color_curve_preserves_compose_forward_energy_at_all_weights() {
        let mut baked = sample_point_light();
        baked.intensity = 2.0;
        baked.color = [0.0; 3];
        baked.animated_slot = Some(0);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level(&[baked], &mut registry, 0);
        bridge.set_animated_baked_promotion_roster(&[0]);
        let id = bridge.entity_for_map_index(0).unwrap();
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.animation = Some(LightAnimation {
            period_ms: 1000.0,
            phase: None,
            play_count: None,
            start_active: Some(true),
            brightness: Some(vec![1.0]),
            color: Some(vec![Vec3Lit([1.0, 0.25, 0.0])]),
            direction: None,
            radius: None,
        });
        registry.set_component(id, component).unwrap();
        let update = bridge.update(&mut registry, 0.0, 0.0).unwrap();
        let packed = [16, 20, 24].map(|offset| {
            f32::from_ne_bytes(update.lights_bytes[offset..offset + 4].try_into().unwrap())
        });
        let forward_base = [16, 20, 24].map(|offset| {
            f32::from_ne_bytes(
                update.descriptor_bytes[offset..offset + 4]
                    .try_into()
                    .unwrap(),
            )
        });
        let compose = &update.compose_descriptor_writes[0].1;
        let compose_base = [16, 20, 24]
            .map(|offset| f32::from_ne_bytes(compose[offset..offset + 4].try_into().unwrap()));
        assert_eq!(packed, [2.0; 3]);
        assert_eq!(forward_base, [1.0; 3]);
        assert_eq!(compose_base, [2.0; 3]);
        let sample = [1.0, 0.25, 0.0];
        for weight in [0.0, 0.5, 1.0] {
            let total = sample.map(|channel| {
                channel * compose_base[0] * (1.0 - weight) + channel * packed[0] * weight
            });
            assert_eq!(total, [2.0, 0.5, 0.0]);
        }
    }
    #[test]
    fn replicated_seed_survives_enrollment_and_same_frame_sampling() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let mut component = runtime_component([0.0; 3], 4.0, None);
        component.animation = Some(LightAnimation {
            period_ms: 5000.0,
            phase: None,
            play_count: Some(1),
            start_active: Some(true),
            brightness: Some(vec![0.0, 1.0]),
            color: None,
            direction: None,
            radius: None,
        });
        let id = spawn_runtime_light(&mut registry, component);
        assert!(bridge.seed_replicated_state(&registry, id, Some(8.0)));
        bridge.absorb_dynamic_lights(&registry);
        let update = bridge.update(&mut registry, 10.0, 0.0).unwrap();
        assert!(update.has_dirty_data);
        assert!(
            (update.effective_brightness[0] - sample_brightness_at_open(&[0.0, 1.0], 0.4)).abs()
                < 1e-5
        );
        assert_eq!(bridge.snapshots[&id].animation_start_time, Some(8.0));
        // A scalar-only write must keep the running animation's local start.
        let mut component = registry
            .get_component::<LightComponent>(id)
            .unwrap()
            .clone();
        component.intensity = 3.0;
        registry.set_component(id, component).unwrap();
        assert!(bridge.seed_replicated_state(&registry, id, None));
        let update = bridge.update(&mut registry, 11.0, 0.0).unwrap();
        assert!(update.has_dirty_data);
        assert!(
            (update.effective_brightness[0] - sample_brightness_at_open(&[0.0, 1.0], 0.6)).abs()
                < 1e-5
        );
        assert!(bridge.seed_replicated_state(&registry, id, Some(4.0)));
        let _ = bridge.update(&mut registry, 11.0, 0.0);
        assert!(
            registry
                .get_component::<LightComponent>(id)
                .unwrap()
                .animation
                .is_none()
        );
        bridge.clear();
        assert!(bridge.snapshots.is_empty());
    }

    // Regression: replacing a finite light settled the new animation against the old start.
    #[test]
    fn replicated_finite_replacement_matches_host_start_and_completion() {
        let mut host_registry = EntityRegistry::new();
        let mut host = LightBridge::new();
        let mut animation = sample_animation();
        animation.period_ms = 5000.0;
        animation.play_count = Some(1);
        animation.brightness = Some(vec![1.0, 0.25]);
        let mut component = runtime_component([0.0; 3], 4.0, Some(animation));
        let host_id = spawn_runtime_light(&mut host_registry, component.clone());
        host.absorb_dynamic_lights(&host_registry);
        let _ = host.update(&mut host_registry, 10.0, 0.0);

        // Restoring the frame-start component before sampling keeps A's clock.
        let mut intermediate = component.clone();
        intermediate.animation.as_mut().unwrap().period_ms = 2000.0;
        host_registry.set_component(host_id, intermediate).unwrap();
        host_registry
            .set_component(host_id, component.clone())
            .unwrap();
        let _ = host.update(&mut host_registry, 12.0, 0.0);
        assert!((host.snapshots[&host_id].animation_start_time.unwrap() - 10.0).abs() < 1e-5);

        component.animation.as_mut().unwrap().period_ms = 1000.0;
        host_registry
            .set_component(host_id, component.clone())
            .unwrap();
        // Capture publishes B's start at host 13; this client's clock is 100 s ahead.
        let mut client_registry = EntityRegistry::new();
        let client_id = spawn_runtime_light(&mut client_registry, component.clone());
        let mut client = LightBridge::new();
        assert!(client.seed_replicated_state(&client_registry, client_id, Some(113.0)));
        client.absorb_dynamic_lights(&client_registry);

        for (host_time, client_time, complete) in [
            (13.0, 113.0, false),
            (13.5, 113.5, false),
            (14.0, 114.0, true),
        ] {
            if host_time == 13.5 {
                // An identical rewrite must not restart B.
                host_registry
                    .set_component(host_id, component.clone())
                    .unwrap();
            }
            let host_brightness = host
                .update(&mut host_registry, host_time, 0.0)
                .unwrap()
                .effective_brightness[0];
            let client_brightness = client
                .update(&mut client_registry, client_time, 0.0)
                .unwrap()
                .effective_brightness[0];
            assert!((host_brightness - client_brightness).abs() < 1e-5);
            let host_component = host_registry
                .get_component::<LightComponent>(host_id)
                .unwrap();
            let client_component = client_registry
                .get_component::<LightComponent>(client_id)
                .unwrap();
            assert_eq!(host_component.animation.is_none(), complete);
            assert_eq!(client_component.animation.is_none(), complete);
            assert!((host_component.intensity - client_component.intensity).abs() < 1e-5);
            if !complete {
                let host_start = host.snapshots[&host_id].animation_start_time.unwrap();
                let client_start = client.snapshots[&client_id].animation_start_time.unwrap();
                assert!((host_start - 13.0).abs() < 1e-5);
                assert!((client_start - host_start - 100.0).abs() < 1e-5);
            }
        }
        assert!(
            (host_registry
                .get_component::<LightComponent>(host_id)
                .unwrap()
                .intensity
                - component.intensity * 0.25)
                .abs()
                < 1e-5
        );
    }

    #[test]
    fn replicated_none_light_seed_keeps_first_start_lazy() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let mut component = runtime_component([0.0; 3], 4.0, None);
        let mut animation = sample_animation();
        animation.play_count = Some(1);
        component.animation = Some(animation);
        let id = spawn_runtime_light(&mut registry, component);
        assert!(bridge.seed_replicated_state(&registry, id, None));
        bridge.absorb_dynamic_lights(&registry);
        let _ = bridge.update(&mut registry, 20.0, 0.0);
        assert_eq!(bridge.snapshots[&id].animation_start_time, Some(20.0));
        assert!(!bridge.seed_replicated_state(&registry, id, Some(f64::NAN)));
        registry.despawn(id).unwrap();
        assert!(!bridge.seed_replicated_state(&registry, id, Some(0.0)));
    }
    #[test]
    fn replicated_clear_drops_old_light_start_before_unseeded_replacement() {
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        let mut component = runtime_component([0.0; 3], 4.0, None);
        let mut animation = sample_animation();
        animation.play_count = Some(1);
        component.animation = Some(animation);
        let id = spawn_runtime_light(&mut registry, component.clone());
        assert!(bridge.seed_replicated_state(&registry, id, Some(8.0)));
        bridge.absorb_dynamic_lights(&registry);
        let mut cleared = component.clone();
        cleared.animation = None;
        registry.set_component(id, cleared).unwrap();
        assert!(bridge.seed_replicated_state(&registry, id, None));
        assert_eq!(bridge.snapshots[&id].animation_start_time, None);
        registry.set_component(id, component).unwrap();
        assert!(bridge.seed_replicated_state(&registry, id, None));
        let _ = bridge.update(&mut registry, 20.0, 0.0);
        assert_eq!(bridge.snapshots[&id].animation_start_time, Some(20.0));
    }
}
