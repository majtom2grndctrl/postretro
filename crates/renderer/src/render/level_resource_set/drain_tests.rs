//! Streaming drains that name a level set: a published set and a built,
//! unpublished one, and each resource's drain driven on either.
//! See: context/lib/rendering_pipeline.md §3 (Per-load sets, Stream by key),
//! §12 (Memory Accounting)

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};
use postretro_level_format::sh_pool_size::ShPoolBound;
use postretro_level_loader::{
    LevelWorld, LightmapBlockClass, LightmapDrainBatch, LightmapTarget, PreparedLightmapBlock,
    PreparedShCluster, ReflectionProbeStreamingMode, ShDrainBatch, ShDrainOutcome,
    ShStreamManifest,
};
use postretro_memory::{Family, Lifetime, MemorySnapshot};
use postretro_render_cpu::lightmap_pool::{GrowthHold, PerPool, PoolKind, StreamedPoolSizing};
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;
use postretro_render_data::material::TextureMaterial;

use crate::lighting::lightmap::test_fixtures::{BlockFixture, block_fixture, zero_texels};
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::reflection_probe_drain_frame_test::class_drain;
use crate::render::reflection_probe_pool_frame_test::{Scene, read_buffer};
use crate::render::uploads::stream_landing::LandingPolicy;
use crate::render::{
    LevelGeometry, LevelGeometryLightmapStreaming, LevelSetId, LightmapPoolResize,
    PreviousLevelSet, ReflectionProbeDrainBatch, Renderer, ShPoolResize, ShPoolResizeEnd,
    level_world_to_geometry,
};

mod fills;
mod fit_guard;
mod frame;
mod growth;
mod lightmap_resize;
mod misses;

const TAG: [u8; 32] = [7; 32];
/// Wider than half a pool layer and taller than half of one, so each block
/// fills a layer of its own.
const LAYER_BLOCK: (u32, u32) = (1028, 1100);
/// The published set's controller generation; the other set's is above it, as
/// a later load's is.
const PUBLISHED_GENERATION: u64 = 1;
const UNPUBLISHED_GENERATION: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resource {
    Sh,
    Lightmap,
    Probes,
}

/// Two sets of one level that streams all three resources: one published,
/// one built and unpublished, neither drained.
struct Sets {
    renderer: Renderer,
    manifest: Arc<ShStreamManifest>,
    lightmap: BlockFixture,
    probes: ReflectionProbesSection,
    published: LevelSetId,
    unpublished: LevelSetId,
}

fn load_world() -> LevelWorld {
    let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
    postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap()
}

impl Sets {
    /// Two lightmap blocks the pools' first layer cannot both hold.
    fn new(test: &str) -> Option<Self> {
        Self::with_lightmap_blocks(test, 2)
    }

    fn with_lightmap_blocks(test: &str, blocks: u32) -> Option<Self> {
        let mut renderer = offscreen_renderer_or_skip(test, 16, 16)?;
        let extents = vec![LAYER_BLOCK; blocks as usize];
        let lightmap = block_fixture(&extents, 4, &zero_texels());
        let mut scene = Scene::mixed(128);
        (
            scene.section.water_pool_bound,
            scene.section.world_pool_bound,
        ) = (2, 1);
        let probes = scene.section;
        let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
        let mut manifest = None;
        let mut build = |renderer: &mut Renderer| {
            let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
            manifest = Some(world.sh_stream_manifest().expect("SH streams").clone());
            renderer.normalize_world_uvs(&mut world);
            let payloads = world.take_gpu_lighting_payloads();
            let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
            let geometry = LevelGeometry {
                lightmap: Some(&lightmap.index),
                shadowmask_atlas: lightmap.shadowmask.as_ref(),
                lightmap_streaming: Some(LevelGeometryLightmapStreaming {
                    content_tag: TAG,
                    pool_sizing: StreamedPoolSizing {
                        bound: PerPool {
                            lightmap: blocks - 1,
                            mask: 2 * (blocks - 1),
                        },
                        first_bound: None,
                        first_generation_override: PerPool {
                            lightmap: Some(1),
                            mask: Some(2),
                        },
                    },
                }),
                ..level_world_to_geometry(&world, &materials)
            };
            let set = renderer
                .build_level_set(&geometry, payloads)
                .expect("the streamed set builds");
            renderer.publish_level_set(set, PreviousLevelSet::KeepResident);
            // The main-thread build installs probes into the published set.
            renderer.install_fluid_surfaces_in_mode(
                &[],
                Some(&probes),
                ReflectionProbeStreamingMode::Stream,
            );
            set
        };
        let unpublished = build(&mut renderer);
        let published = build(&mut renderer);
        assert_eq!(renderer.active_level_set(), Some(published));
        assert_eq!(renderer.resident_level_sets(), [unpublished]);
        Some(Self {
            manifest: manifest.unwrap(),
            renderer,
            lightmap,
            probes,
            published,
            unpublished,
        })
    }

    fn generation(&self, set: LevelSetId) -> u64 {
        if set == self.unpublished {
            UNPUBLISHED_GENERATION
        } else {
            PUBLISHED_GENERATION
        }
    }

    /// SH's drain on `set`, `ready` in view and offered. Returns the clusters
    /// installed.
    fn drain_sh(&mut self, set: LevelSetId, first: bool, ready: &[u32]) -> Vec<u32> {
        let targets = ready.iter().fold(0u64, |bits, id| bits | 1 << id);
        let batch = ShDrainBatch {
            target_reset: first.then(|| vec![targets]),
            target_add: if first { Vec::new() } else { ready.to_vec() },
            ..self.sh_batch(set, ready)
        };
        self.renderer
            .drain_sh_residency(set, batch)
            .expect("SH drains")
            .installed
    }

    /// A batch offering `ready` to `set`, each mandatory, targets unchanged.
    fn sh_batch(&self, set: LevelSetId, ready: &[u32]) -> ShDrainBatch {
        let generation = self.generation(set);
        let content_tag = self.manifest.content_tag();
        ShDrainBatch {
            generation,
            content_tag,
            mandatory: ready.to_vec(),
            ready: ready
                .iter()
                .map(|&cluster| {
                    let chunk = self.manifest.read_and_decode_cluster(cluster).unwrap();
                    PreparedShCluster {
                        verdict: self.renderer.check_sh_chunk(set, &chunk),
                        generation,
                        content_tag,
                        chunk,
                    }
                })
                .collect(),
            ..ShDrainBatch::default()
        }
    }

    /// Cluster 1 in view on `set`, past its pool, drained as play drains it
    /// until it installs: the growth's generation comes from the upload
    /// thread, and the cluster is offered again whenever the pool is not held.
    fn grow_sh_in_play(&mut self, set: LevelSetId) {
        self.land_in_later_drains(Resource::Sh, set);
        let before = self.renderer.sh_residency_snapshot(set).unwrap();
        self.drain_sh_growth_until(set, |_, outcome| outcome.installed == [1]);
        let after = self.renderer.sh_residency_snapshot(set).unwrap();
        assert!(after.dense_slot_capacity > before.dense_slot_capacity);
    }

    /// [`Self::grow_sh_in_play`]'s drains, up to the one `done` ends at. They
    /// never wait on the upload thread.
    fn drain_sh_growth_until(
        &mut self,
        set: LevelSetId,
        mut done: impl FnMut(&Self, &ShDrainOutcome) -> bool,
    ) {
        let mut batch = ShDrainBatch {
            target_add: vec![1],
            ..self.sh_batch(set, &[1])
        };
        let mut waiting = false;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            assert!(Instant::now() < deadline, "the growth never got there");
            let outcome = self
                .renderer
                .drain_sh_residency(set, batch)
                .expect("SH drains");
            if done(self, &outcome) {
                break;
            }
            let back = !outcome.waiting.is_empty() || !outcome.deferred.is_empty();
            waiting |= back;
            let offer = waiting && !outcome.pool_held;
            waiting &= !offer;
            // Ready in the controller's hands or offered, it stays mandatory.
            batch = ShDrainBatch {
                mandatory: vec![1],
                ..self.sh_batch(set, if offer { &[1] } else { &[] })
            };
            self.settled_ledger();
        }
    }

    /// What `set` and replaced generations hold on the ledger, settled.
    fn settled_bytes(&self, set: LevelSetId) -> (u64, u64) {
        self.settled_ledger();
        let ledger = self.renderer.device.ledger();
        (
            ledger.lifetime_bytes(set.lifetime()),
            ledger.lifetime_bytes(Lifetime::Retiring),
        )
    }

    /// How much of `set`'s work is queued or running on other threads.
    fn open_work(&self, set: LevelSetId) -> usize {
        self.renderer.device.level_work().open(set.lifetime())
    }

    /// The lightmap's drain on `set`, `ready` in view and offered. Returns the
    /// blocks installed.
    fn drain_lightmap(&mut self, set: LevelSetId, first: bool, ready: &[u32]) -> Vec<u32> {
        self.drain_lightmap_batch(set, first, ready, &[])
    }

    /// [`Self::drain_lightmap`], `waiters` of `ready` having waited out a hold.
    fn drain_lightmap_batch(
        &mut self,
        set: LevelSetId,
        first: bool,
        ready: &[u32],
        waiters: &[u32],
    ) -> Vec<u32> {
        let generation = self.generation(set);
        let targets: Vec<_> = ready
            .iter()
            .map(|&block| LightmapTarget {
                block,
                class: LightmapBlockClass::Mandatory,
                lead: 0,
            })
            .collect();
        let batch = LightmapDrainBatch {
            generation,
            content_tag: TAG,
            target_reset: first.then(|| targets.clone()),
            target_set: if first { Vec::new() } else { targets },
            waiters: waiters.to_vec(),
            ready: ready
                .iter()
                .map(|&block| PreparedLightmapBlock {
                    generation,
                    content_tag: TAG,
                    block,
                    payload: self.lightmap.payloads[block as usize].clone(),
                })
                .collect(),
            ..LightmapDrainBatch::default()
        };
        self.renderer
            .drain_lightmap_residency(set, batch)
            .expect("the lightmap drains")
            .installed
    }

    fn lightmap_held(&self, set: LevelSetId) -> bool {
        let level = self.renderer.level_set(set).unwrap();
        let stream = level.lightmap_resources.stream_state().unwrap();
        stream.model().level_held()
    }

    /// The probes' drain on `set`, installing `ready` water probes. Returns
    /// the probes landed.
    fn drain_probes(&mut self, set: LevelSetId, ready: &[u32]) -> Vec<u32> {
        let classes = if ready.is_empty() {
            Vec::new()
        } else {
            vec![class_drain(
                &self.probes,
                ReflectionProbeClass::Water,
                &[],
                ready,
            )]
        };
        let report = self
            .renderer
            .drain_reflection_probe_residency(ReflectionProbeDrainBatch {
                set,
                mode: ProbeInstallMode::Settled,
                bounds: postretro_level_loader::DrainBounds::Lifted,
                classes,
            })
            .expect("the probe stream runs");
        report.outcome.expect("the batch is taken");
        report.landed.iter().map(|landed| landed.probe).collect()
    }

    /// `resource`'s drain on `set`: what landed in it.
    fn drain(
        &mut self,
        resource: Resource,
        set: LevelSetId,
        first: bool,
        ready: &[u32],
    ) -> Vec<u32> {
        match resource {
            Resource::Sh => self.drain_sh(set, first, ready),
            Resource::Lightmap => self.drain_lightmap(set, first, ready),
            Resource::Probes => self.drain_probes(set, ready),
        }
    }

    /// Everything `resource` holds on `set`: its residency and counters, and
    /// the bytes of the tables its shaders read.
    fn reading(&self, resource: Resource, set: LevelSetId) -> (String, Vec<Vec<u8>>) {
        self.renderer.queue.flush_skipped_frame();
        let level = self.renderer.level_set(set).expect("a built set");
        let read = |buffer: &wgpu::Buffer| read_buffer(&self.renderer, buffer);
        match resource {
            Resource::Sh => {
                let state = level.sh_streaming.as_ref().unwrap();
                (
                    format!("{:?} {:?}", state.snapshot(), state.meter.counters()),
                    vec![read(state.compose_table().unwrap())],
                )
            }
            Resource::Lightmap => (
                format!("{:?}", level.lightmap_resources.stream_counters()),
                vec![read(level.lightmap_resources.streamed_table().unwrap())],
            ),
            Resource::Probes => {
                let pools = level.reflection_probes.as_ref().unwrap();
                let classes = [ReflectionProbeClass::Water, ReflectionProbeClass::World]
                    .map(|class| pools.class(class));
                (
                    format!(
                        "{:?} {:?}",
                        classes.map(|pool| pool.slots().entries().to_vec()),
                        pools.stream_landings()
                    ),
                    classes.map(|pool| read(pool.map_buffer())).to_vec(),
                )
            }
        }
    }

    /// Open `resource`'s session on `set` with item 0 not resident and room
    /// for it, then have its batches land in later drains, as play's do.
    fn open_for_play(&mut self, resource: Resource, set: LevelSetId) {
        if resource == Resource::Sh {
            // The fixture's pool grows for its first cluster: have it grow
            // now, then free the room.
            assert_eq!(self.drain_sh(set, true, &[0]), [0]);
            let batch = ShDrainBatch {
                generation: self.generation(set),
                content_tag: self.manifest.content_tag(),
                target_remove: vec![0],
                evictions: vec![0],
                ..ShDrainBatch::default()
            };
            let outcome = self.renderer.drain_sh_residency(set, batch);
            assert_eq!(outcome.expect("SH evicts").evicted, [0]);
            self.settled_ledger();
        } else {
            assert!(self.drain(resource, set, true, &[]).is_empty());
        }
        self.land_in_later_drains(resource, set);
    }

    fn land_in_later_drains(&mut self, resource: Resource, set: LevelSetId) {
        let level = self.renderer.level_set_mut(set).unwrap();
        let policy = LandingPolicy::Bounded;
        match resource {
            Resource::Sh => level
                .sh_streaming
                .as_mut()
                .unwrap()
                .set_landing_policy(policy),
            Resource::Lightmap => level.lightmap_resources.set_stream_landing_policy(policy),
            Resource::Probes => level
                .reflection_probes
                .as_mut()
                .unwrap()
                .set_stream_landing_policy(policy),
        }
    }

    /// The ledger once every submitted write and every retired object is done.
    fn settled_ledger(&self) -> MemorySnapshot {
        self.renderer.full().stream_thread.wait_idle();
        self.renderer.queue.flush_skipped_frame();
        self.renderer.queue.complete_frame();
        self.renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        self.renderer.memory_snapshot()
    }

    /// Drain a growth of `set`'s pool until its generation is live and its
    /// waiting item installed.
    fn grow(&mut self, resource: Resource, set: LevelSetId) {
        match resource {
            Resource::Sh => self.grow_sh_in_play(set),
            Resource::Lightmap => {
                let mut installed = self.drain_lightmap(set, false, &[1]);
                // The pools hold until the generation swaps in: only then
                // may the waiting pair come back.
                while self.lightmap_held(set) {
                    self.renderer.settle_lightmap_plan(set).unwrap();
                    installed.extend(self.drain_lightmap(set, false, &[]));
                }
                assert!(installed.is_empty(), "no room before the swap");
                assert_eq!(self.drain_lightmap_batch(set, false, &[1], &[1]), [1]);
                let counters = self.renderer.lightmap_stream_counters(set).unwrap();
                assert_eq!(counters.growths.lightmap, 1);
            }
            Resource::Probes => unreachable!("the probe pools take their bound at install"),
        }
    }
}

fn set_bytes(snapshot: &MemorySnapshot, family: Option<Family>, set: LevelSetId) -> u64 {
    snapshot
        .families
        .iter()
        .filter(|row| row.lifetime == set.lifetime())
        .filter(|row| family.is_none_or(|family| row.family == family))
        .map(|row| row.bytes())
        .sum()
}
