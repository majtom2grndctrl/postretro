// The builder a load queues its parts through: each part one job on the
// upload thread, and `finish`, which joins them into the set.
// See: context/plans/done/level-load-pipeline/index.md (Staged pipeline, Off-main GPU creation)

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use postretro_memory::{Family, Lifetime};
use postretro_model::gltf_loader::LoadedModel;
use postretro_render_cpu::texture_prep::{PreparedModelMaterials, PreparedWorldTextures};
use postretro_render_data::material::TextureMaterial;

use super::geometry::build_geometry_set;
use super::parking::BuildPart;
#[cfg(test)]
use super::shared::SettlePanic;
use super::shared::{BuildShared, PartDone};
use super::{
    GeometryExtras, GeometryRest, GeometrySource, LevelBuildError, LevelBuildEvent, LevelBuildPart,
    LevelGeometryParts,
};
use crate::render::gpu_create::{gpu_creation_counts, in_family, metered};
use crate::render::level_resource_set::LevelResourceSet;
use crate::render::level_world_to_geometry;
use crate::render::loaded_texture::upload_prepared_textures;
use crate::render::model_cache::{CachedModel, ModelCacheHandle, ModelCacheOffer};
use crate::render::renderer_models;
use crate::render::renderer_textures::{build_level_textures, placeholder_level_textures};
use crate::render::shadow_tier::{ShadowCaches, ShadowTier};
use crate::render::smoke::{SpriteCollectionAssetSource, SpriteCollectionRegistration};
use crate::render::upload_thread::{self, UploadContext, UploadError};
#[cfg(feature = "test-seams")]
use crate::render::{GpuDevice, queue_writes::QueueWrites};

/// One sprite collection to register into the set, owned for the upload
/// thread. The asset's baked file is read there.
#[derive(Clone, Debug)]
pub struct SmokeCollectionRequest {
    pub collection_id: String,
    pub asset: String,
    pub texture_roots: Vec<PathBuf>,
    pub prm_cache_root: PathBuf,
    pub registration: SpriteCollectionRegistration,
}

/// Whether a build's every builder and queued part is gone, read without
/// keeping the build alive.
#[derive(Clone)]
pub struct LevelSetBuilderProbe {
    shared: Weak<BuildShared>,
}

impl LevelSetBuilderProbe {
    /// Every builder clone dropped and every queued part ran (or dropped
    /// with a retired upload thread): nothing holds the upload thread's
    /// channel for this build any more.
    pub fn is_released(&self) -> bool {
        self.shared.strong_count() == 0
    }

    pub(in crate::render) fn progress(&self) -> BuildProgress {
        let Some(shared) = self.shared.upgrade() else {
            return BuildProgress::Released;
        };
        let state = shared.state();
        match (state.failed, state.finished) {
            (true, _) => BuildProgress::Failed,
            (false, true) => BuildProgress::Released,
            (false, false) if state.finish_parked() => BuildProgress::Parked,
            (false, false) => BuildProgress::Open,
        }
    }

    /// The build itself, where it still stands.
    pub(in crate::render) fn builder(&self) -> Option<LevelSetBuilder> {
        let shared = self.shared.upgrade()?;
        Some(LevelSetBuilder { shared })
    }

    /// Bytes of shadow maps the geometry part, once queued, has yet to make:
    /// the depth caches its lights ask for and the tier it shares does not hold
    /// now, or a tier of its own.
    pub(in crate::render) fn shadow_bytes_to_make(&self) -> u64 {
        let Some(shared) = self.shared.upgrade() else {
            return 0;
        };
        let caches = shared.state().shadow_caches;
        let context = &shared.context;
        match &context.shadow_tier {
            Some(tier) => tier.bytes_to_make(caches),
            None => ShadowTier::bytes_of_new(context.tiers.spot_shadow_map_resolution, caches),
        }
    }

    /// Bytes the build's models hold as the device's, not as its set's: those
    /// it offers the shared cache, one still being made among them. `None` once
    /// every part of it has run.
    pub(in crate::render) fn device_model_bytes(&self) -> Option<u64> {
        let shared = self.shared.upgrade()?;
        let bytes = shared.state().device_model_bytes.load(Ordering::Acquire);
        Some(bytes)
    }
}

/// How far a build is, read off its probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) enum BuildProgress {
    /// Its set is not built yet.
    Open,
    /// All of it is queued, its geometry and finish held back: releasing them
    /// leaves only upload jobs to its end.
    Parked,
    /// It ended, or let everything go: a set it built may wait to be received.
    Released,
    /// It failed or was cancelled: no set comes of it.
    Failed,
}

/// Queues one build's parts on the upload thread, from any thread. Parts run
/// in submission order on the one upload thread, each under its own
/// Validation and OOM scopes, with its writes submitted (in bounded batches)
/// before the next starts. Textures, geometry, models and smoke may arrive in
/// any order: each stores its partial state with the build, never in the
/// renderer, and [`Self::finish`], which must be queued after every other
/// part's submission returned, joins them into the set (binding one
/// placeholder material when no textures part came). Every part after a
/// failure does nothing.
#[derive(Clone)]
pub struct LevelSetBuilder {
    pub(super) shared: Arc<BuildShared>,
}

// Compile-time guard: the builder crosses to pool threads, and the set it
// builds crosses back from the upload thread.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    fn assert_send<T: Send>() {}
    assert_send_sync::<LevelSetBuilder>();
    assert_send::<LevelResourceSet>();
    assert_send::<LevelGeometryParts>();
};

impl LevelSetBuilder {
    /// Report each part's completion and the build's failure to `hook`, from
    /// the upload thread. Set once, before the first part; a second hook is
    /// refused (returns `false`). The hook must not hold a builder: it lives
    /// as long as the build. A hook that panics ends the build with
    /// [`UploadError::Panicked`] (and is then handed
    /// [`LevelBuildEvent::Failed`]).
    pub fn on_event(&self, hook: impl Fn(LevelBuildEvent) + Send + Sync + 'static) -> bool {
        self.shared.events.set(Box::new(hook)).is_ok()
    }

    /// End the build now: every queued, parked and later part does nothing,
    /// its partial resources drop, and the pending handle reports
    /// [`LevelBuildError::Cancelled`] unless the build already ended. Never
    /// waits on the upload thread.
    pub fn cancel(&self) {
        // A parked part owns the level's decoded data. Queued to the ended
        // build, it drops that on the upload thread, as a queued part does,
        // not in the caller's frame.
        for part in self.shared.end(LevelBuildError::Cancelled) {
            self.send_part(part);
        }
    }

    /// The model cache of the renderer this build belongs to: a load looks
    /// its models up here and hands each hit to [`Self::cached_model`]. A
    /// hit's entry is then always one of this renderer's.
    pub fn model_cache(&self) -> ModelCacheHandle {
        self.shared.context.model_cache.clone()
    }

    /// A probe that tells when this build's builders and queued parts are
    /// all gone.
    pub fn probe(&self) -> LevelSetBuilderProbe {
        LevelSetBuilderProbe {
            shared: Arc::downgrade(&self.shared),
        }
    }

    /// The set's world materials: upload the prepared sidecars and build one
    /// material bind group per texture at the build's Surface Depth tier.
    pub fn textures(
        &self,
        prepared: PreparedWorldTextures,
        texture_materials: Vec<TextureMaterial>,
    ) {
        self.queue_or_park(LevelBuildPart::Textures, move |shared, upload| {
            let _materials = postretro_memory::family(Family::Materials);
            let (loaded, _timing) =
                upload_prepared_textures(&upload.device, &upload.writes, &prepared);
            let textures = build_level_textures(
                &upload.device,
                &upload.writes,
                &shared.context.material_bind(),
                loaded,
                &texture_materials,
            );
            let mut state = shared.state();
            if state.ended() {
                // Ended (a cancel) while this part built: its product drops
                // here instead of lingering in the ended state.
                drop(state);
                upload.device.calls().time("free", || drop(textures));
                return Ok(PartDone::Skipped);
            }
            if state.textures.is_some() {
                return Err(LevelBuildError::DuplicatePart("textures"));
            }
            state.textures = Some(textures);
            Ok(PartDone::Stored)
        });
    }

    /// Every geometry family, in today's intra-install order: world buffers,
    /// lights and the shadow tier, promoted state, SH (residency plan and
    /// first pool generation), compose, lightmap family, SDF shadow, cull,
    /// kinematic geometry and the extent-bound groups at the snapshot extent
    /// and the level's fog pixel scale; then the reflection probes, the fluid
    /// surfaces with the set's own reflection targets at the snapshot reflection tier, and the
    /// fog cell masks.
    pub fn geometry(&self, parts: LevelGeometryParts) {
        let LevelGeometryParts {
            world,
            texture_materials,
            gpu_lighting_payloads,
            sh_residency,
            lightmap_family,
            fluid,
            planar_candidate,
        } = parts;
        self.geometry_from(
            Box::new(move |visit| {
                let geometry = level_world_to_geometry(&world, &texture_materials);
                visit(
                    &geometry,
                    GeometryExtras {
                        volumes: &world.environment_volumes.volumes,
                        reflection_probes: world.reflection_probes.as_ref(),
                        reflection_probe_mode: world.reflection_probe_streaming,
                        fog_pixel_scale: world.fog_pixel_scale,
                        fog_cell_masks: world.fog_cell_masks.as_deref(),
                    },
                );
            }),
            GeometryRest {
                gpu_lighting_payloads,
                sh_plan: sh_residency,
                lightmap_plan: Some(lightmap_family),
                fluid,
                planar_candidate,
            },
        );
    }

    /// The geometry part over any owned level data that lends a
    /// [`LevelGeometry`] (a world, or a test fixture).
    pub(in crate::render) fn geometry_from(&self, mut source: GeometrySource, rest: GeometryRest) {
        let cubes = self.shared.context.cube_array_supported;
        let mut caches = ShadowCaches::default();
        source(&mut |geometry, _| caches = ShadowCaches::of_level(geometry, cubes));
        self.shared.state().shadow_caches = caches;
        self.queue_or_park(LevelBuildPart::Geometry, move |shared, upload| {
            let context = &shared.context;
            if shared.state().set.is_some() {
                return Err(LevelBuildError::DuplicatePart("geometry"));
            }
            let pipelines = context
                .pipelines
                .try_get()
                .ok_or(LevelBuildError::PipelinesUnavailable)?;
            let mut rest = Some(rest);
            let mut built = None;
            source(&mut |geometry, extras| {
                if let Some(rest) = rest.take() {
                    built = Some(build_geometry_set(
                        context, &pipelines, upload, geometry, extras, rest,
                    ));
                }
            });
            // The part's share of the level goes before its result is delivered.
            drop(source);
            let set = built.unwrap_or(Err(LevelBuildError::MissingGeometry))?;
            let mut state = shared.state();
            if state.ended() {
                return Ok(PartDone::Skipped);
            }
            state.set = Some(set);
            Ok(PartDone::Stored)
        });
    }

    /// One skinned model into the set's models under `handle`: upload its
    /// prepared materials and its mesh, as `upload_parsed_skinned_model`.
    pub fn model(
        &self,
        handle: impl Into<String>,
        model: LoadedModel,
        materials: PreparedModelMaterials,
    ) {
        self.model_part(handle.into(), model, materials, None);
    }

    /// [`Self::model`] for a model the shared cache missed: the set also
    /// carries `offer`, so the entry joins the cache when the set commits
    /// (`Renderer::enter_model_cache_offers`). A set that never commits drops the
    /// offer with it, so no later lookup ever sees the entry.
    pub fn offered_model(
        &self,
        handle: impl Into<String>,
        model: LoadedModel,
        materials: PreparedModelMaterials,
        offer: ModelCacheOffer,
    ) {
        self.model_part(handle.into(), model, materials, Some(offer));
    }

    /// A model the shared cache held, into the set's models under `handle`:
    /// the set shares the entry and creates nothing. Still a part, run in
    /// order on the upload thread, so it reports like any other.
    pub fn cached_model(&self, handle: impl Into<String>, cached: CachedModel) {
        let handle = postretro_model::ModelHandle::from(handle.into());
        self.queue_part(Some(LevelBuildPart::CachedModel), move |shared, _| {
            let mut state = shared.state();
            if state.ended() {
                return Ok(PartDone::Skipped);
            }
            state.models.insert(handle, cached.entry);
            Ok(PartDone::Stored)
        });
    }

    fn model_part(
        &self,
        handle: String,
        model: LoadedModel,
        materials: PreparedModelMaterials,
        offer: Option<ModelCacheOffer>,
    ) {
        let handle = postretro_model::ModelHandle::from(handle);
        self.queue_or_park(LevelBuildPart::Model, move |shared, upload| {
            // An entry offered to the shared model cache outlives the set.
            let _models = match offer {
                Some(_) => postretro_memory::scope(Family::Models, Lifetime::Device),
                None => postretro_memory::family(Family::Models),
            };
            let (mut samplers, device_bytes) = {
                let mut state = shared.state();
                let samplers = std::mem::take(&mut state.samplers);
                (samplers, Arc::clone(&state.device_model_bytes))
            };
            let before = gpu_creation_counts();
            let build = || {
                renderer_models::build_model_entry(
                    &upload.device,
                    &upload.writes,
                    &shared.context.material_bind(),
                    &mut samplers,
                    &model,
                    materials,
                )
            };
            let entry = Arc::new(match offer {
                Some(_) => metered(&device_bytes, build),
                None => build(),
            });
            let created = gpu_creation_counts().since(before);
            let mut state = shared.state();
            state.model_creations.add(created);
            if state.ended() {
                // The entry (and its cache offer) drops here.
                return Ok(PartDone::Skipped);
            }
            state.samplers.merge(samplers);
            if let Some(offer) = offer {
                let (key, cached) = offer.into_cached(&entry);
                state.models.offer(key, cached);
            }
            state.models.insert(handle, entry);
            Ok(PartDone::Stored)
        });
    }

    /// One sprite collection into the set's smoke part, as
    /// `register_smoke_collection` registers it. Collections of one asset share
    /// its upload.
    pub fn smoke(&self, collection: SmokeCollectionRequest) {
        self.queue_part(Some(LevelBuildPart::Smoke), move |shared, upload| {
            let mut level = {
                let mut state = shared.state();
                if state.ended() {
                    return Ok(PartDone::Skipped);
                }
                std::mem::take(&mut state.smoke)
            };
            let _particles = postretro_memory::family(Family::Particles);
            shared.context.smoke.register_collection(
                &mut level,
                &upload.device,
                &upload.writes,
                &collection.collection_id,
                SpriteCollectionAssetSource {
                    asset: &collection.asset,
                    texture_roots: &collection.texture_roots,
                    prm_cache_root: &collection.prm_cache_root,
                },
                collection.registration,
            );
            let mut state = shared.state();
            if state.ended() {
                return Ok(PartDone::Skipped);
            }
            state.smoke = level;
            Ok(PartDone::Stored)
        });
    }

    /// Join the parts into the set and deliver it, after this job's writes
    /// (and so every earlier part's) are submitted.
    pub fn finish(&self) {
        self.queue_or_park(LevelBuildPart::Finish, |shared, upload| {
            // The parts come out under the lock; the placeholder material is
            // created outside it, since a main-thread cancel takes this lock
            // and must never wait on GPU work.
            let (mut set, textures) = {
                let mut state = shared.state();
                if state.ended() {
                    return Ok(PartDone::Skipped);
                }
                let set = state.set.take().ok_or(LevelBuildError::MissingGeometry)?;
                (set, state.textures.take())
            };
            let textures = match textures {
                Some(textures) => textures,
                None => in_family(Family::Materials, || {
                    placeholder_level_textures(
                        &upload.device,
                        &upload.writes,
                        &shared.context.material_bind(),
                    )
                }),
            };
            set.install_textures(textures);
            // A cancelled load compiles nothing; the lock is not held over it.
            if shared.state().ended() {
                upload.device.calls().time("free", || drop(set));
                return Ok(PartDone::Skipped);
            }
            shared.context.cutout_fill.prepare(&upload.device, &set);
            shared
                .context
                .see_through_movers
                .prepare(&upload.device, &set);
            shared.context.cutout_ghosts.prepare(&upload.device, &set);
            let mut state = shared.state();
            if state.ended() {
                // A cancel landed while the set was joined: it drops here.
                drop(state);
                upload.device.calls().time("free", || drop(set));
                return Ok(PartDone::Skipped);
            }
            set.samplers.absorb(&mut state.samplers);
            set.models = std::mem::take(&mut state.models);
            set.smoke = std::mem::take(&mut state.smoke);
            Ok(PartDone::Finished(Box::new(set)))
        });
    }

    /// A part that writes 32 bytes into a 16-byte buffer: a real wgpu
    /// validation error on the upload thread, which the part's error scope
    /// turns into this build's one failure. For the app's failure tests.
    #[cfg(feature = "test-seams")]
    pub fn fault_write_past_buffer_end(&self) {
        self.queue_part(None, |_, upload| {
            write_past_buffer_end(&upload.device, &upload.writes);
            Ok(PartDone::Stored)
        });
    }

    /// A part that panics on the upload thread, which the part's
    /// `catch_unwind` turns into this build's one failure. For the app's
    /// failure tests.
    #[cfg(feature = "test-seams")]
    pub fn fault_panic_in_part(&self) {
        self.queue_part(None, |_, _| panic!("injected level build panic"));
    }

    /// Run `work` as one of this build's parts, under the same failure rules
    /// (tests inject holds, wgpu errors and panics through it).
    #[cfg(test)]
    pub(crate) fn test_part(
        &self,
        work: impl FnOnce(&UploadContext) -> Result<(), LevelBuildError> + Send + 'static,
    ) {
        self.queue_part(None, move |_, upload| {
            work(upload).map(|()| PartDone::Stored)
        });
    }

    /// Make this build's settling panic at `at`, on the upload thread and
    /// outside every part's `catch_unwind`: the path a hook panic never
    /// reaches, since `report` contains those. Set once, before the first
    /// part; a second is refused (returns `false`).
    #[cfg(test)]
    pub(crate) fn panic_while_settling(&self, at: SettlePanic) -> bool {
        self.shared.settle_panic.set(at).is_ok()
    }

    fn queue_part(
        &self,
        part: Option<LevelBuildPart>,
        work: impl FnOnce(&BuildShared, &UploadContext) -> Result<PartDone, LevelBuildError>
        + Send
        + 'static,
    ) {
        self.queue(BuildPart {
            part,
            work: Box::new(work),
        });
    }

    pub(super) fn queue(&self, part: BuildPart) {
        if !self.send_part(part) {
            self.shared
                .fail(LevelBuildError::Upload(UploadError::ThreadGone));
        }
    }

    /// Hand `part` to the upload thread. Returns `false`, with the part
    /// dropped unrun, when the thread is gone. Takes no lock of the build's.
    pub(super) fn send_part(&self, part: BuildPart) -> bool {
        let BuildPart { part, work } = part;
        // Every part creates for this build's set. Opened here, on the
        // submitting thread, so the job carries the set's lifetime onto the
        // upload thread and each part's family scope reads under it.
        let _set_lifetime = postretro_memory::lifetime(self.shared.context.id.lifetime());
        let job_shared = Arc::clone(&self.shared);
        let deliver_shared = Arc::clone(&self.shared);
        self.shared.submitter.as_ref().is_some_and(|submitter| {
            submitter.submit_then(
                move |upload: &UploadContext| {
                    if job_shared.state().ended() {
                        return Ok(Ok(PartDone::Skipped));
                    }
                    if let Some(part) = part {
                        job_shared.report(LevelBuildEvent::PartStarted(part))?;
                    }
                    let before = gpu_creation_counts();
                    let outcome = work(&job_shared, upload);
                    let created = gpu_creation_counts().since(before);
                    job_shared.state().creations.add(created);
                    Ok(outcome)
                },
                move |result| {
                    // Settling runs outside the part's `catch_unwind`. A panic
                    // in it must still end this build, or the pending handle
                    // (whose builder clones keep the build alive) never
                    // reports.
                    let settled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        deliver_shared.settle(part, result)
                    }));
                    if let Err(payload) = settled {
                        deliver_shared.fail_after_settle_panic(UploadError::Panicked(
                            upload_thread::panic_message(payload.as_ref()),
                        ));
                    }
                },
            )
        })
    }
}

/// 32 bytes into a 16-byte buffer: a wgpu validation error.
#[cfg(feature = "test-seams")]
fn write_past_buffer_end(device: &GpuDevice, writes: &dyn QueueWrites) {
    use crate::render::gpu_create::GpuCreate;
    let buffer = device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("level build fault: overrun target"),
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    writes.write_buffer(&buffer, 0, &[0u8; 32]);
}
