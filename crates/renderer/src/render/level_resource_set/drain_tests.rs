//! Streaming drains that name a level set: a built, unpublished set fills
//! beside the published one without touching it, keeps what it holds when it
//! publishes, grows on its own ledger rows, and leaves alone; a set that is
//! gone never reads as one that streams nothing.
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

use crate::lighting::lightmap::LightmapResidencyDrainError;
use crate::lighting::lightmap::test_fixtures::{BlockFixture, block_fixture, zero_texels};
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::mover_channel::depth_test_support::{depth_section, ramp_tile};
use crate::render::reflection_probe_drain_frame_test::class_drain;
use crate::render::reflection_probe_pool_frame_test::{Scene, read_buffer};
use crate::render::renderer_textures::tests::with_one_triangle;
use crate::render::stream_thread::without_waiting;
use crate::render::uploads::stream_landing::LandingPolicy;
use crate::render::{
    LevelGeometry, LevelGeometryLightmapStreaming, LevelSetId, LevelSetMiss, LightmapPoolResize,
    MoverTravel, PreviousLevelSet, ReflectionProbeDrainBatch, ReflectionProbeDrainError, Renderer,
    ShPoolResize, ShPoolResizeEnd, ShSetDrainError, level_world_to_geometry,
};

mod fit_guard;
mod lightmap_resize;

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

fn fills_alone(test: &str, resource: Resource) {
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, unpublished) = (sets.published, sets.unpublished);
    assert_eq!(sets.drain(resource, published, true, &[0]), [0]);
    let running = sets.reading(resource, published);
    let empty = sets.reading(resource, unpublished);

    assert_eq!(sets.drain(resource, unpublished, true, &[0]), [0]);
    assert_eq!(
        sets.reading(resource, published),
        running,
        "{resource:?}: the published set is as it was"
    );
    let filled = sets.reading(resource, unpublished);
    assert_ne!(filled.0, empty.0, "{resource:?}: the drained set filled");
    assert_ne!(filled.1, empty.1, "{resource:?}: and its table names it");

    sets.renderer
        .publish_level_set(unpublished, PreviousLevelSet::KeepResident);
    assert_eq!(
        sets.reading(resource, unpublished),
        filled,
        "{resource:?}: publishing keeps what it holds"
    );
}

#[test]
fn an_sh_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it() {
    let test = "an_sh_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it";
    fills_alone(test, Resource::Sh);
}

#[test]
fn a_lightmap_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it() {
    let test = "a_lightmap_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it";
    fills_alone(test, Resource::Lightmap);
}

#[test]
fn a_probe_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it() {
    let test = "a_probe_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it";
    fills_alone(test, Resource::Probes);
}

/// `resource` asked for on both sets with the stream thread held, then the
/// unpublished set released: the release returns while the thread is held,
/// the thread builds one batch, and it lands on the set that asked for it.
fn released_lanes(test: &str, resource: Resource) {
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, unpublished) = (sets.published, sets.unpublished);
    for set in [published, unpublished] {
        sets.open_for_play(resource, set);
    }
    sets.renderer.full().stream_thread.take_work();
    let park = sets.renderer.full().stream_thread.park();
    for set in [unpublished, published] {
        assert!(sets.drain(resource, set, false, &[0]).is_empty());
    }
    let (open, waited) = without_waiting(park, || {
        sets.renderer.release_level_set(unpublished);
        sets.open_work(unpublished)
    });
    assert!(!waited, "{resource:?}: the release waits on no thread");
    assert!(open > 0, "{resource:?}: its lane could still build");

    let ledger = sets.settled_ledger();
    let work = sets.renderer.full().stream_thread.take_work();
    assert_eq!(
        work.encoders_finished, 1,
        "{resource:?}: the released set's queued batch is never built"
    );
    assert_eq!(
        set_bytes(&ledger, None, unpublished),
        0,
        "{resource:?}: nothing of the released set is left"
    );
    assert_eq!(sets.open_work(unpublished), 0, "{resource:?}");
    let mut landed = Vec::new();
    for _ in 0..8 {
        landed.extend(sets.drain(resource, published, false, &[]));
        sets.renderer.full().stream_thread.wait_idle();
    }
    assert_eq!(landed, [0], "{resource:?}: the other set's work lands");
}

#[test]
fn releasing_an_unpublished_set_drops_its_sh_batch_and_the_published_ones_lands() {
    let test = "releasing_an_unpublished_set_drops_its_sh_batch_and_the_published_ones_lands";
    released_lanes(test, Resource::Sh);
}

#[test]
fn releasing_an_unpublished_set_drops_its_lightmap_batch_and_the_published_ones_lands() {
    let test = "releasing_an_unpublished_set_drops_its_lightmap_batch_and_the_published_ones_lands";
    released_lanes(test, Resource::Lightmap);
}

#[test]
fn releasing_an_unpublished_set_drops_its_probe_batch_and_the_published_ones_lands() {
    let test = "releasing_an_unpublished_set_drops_its_probe_batch_and_the_published_ones_lands";
    released_lanes(test, Resource::Probes);
}

// A creation queued when its level goes has made nothing yet, so the ledger
// alone reads that level as gone while its job still waits to run.
#[test]
fn a_released_level_has_not_left_while_its_growth_waits_on_the_upload_thread() {
    let test = "a_released_level_has_not_left_while_its_growth_waits_on_the_upload_thread";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let set = sets.unpublished;
    let wait_until = |what: &str, done: &mut dyn FnMut() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < deadline, "{what}: never happened");
        }
    };
    // The first cluster grows the fixture's pool. What that replaced goes
    // before the thread is held, so it cannot stand in for the job below.
    assert_eq!(sets.drain_sh(set, true, &[0]), [0]);
    sets.land_in_later_drains(Resource::Sh, set);
    wait_until("the first growth's end", &mut || {
        sets.drain_sh(set, false, &[]);
        sets.settled_bytes(set).1 == 0
    });

    let (reached, held) = mpsc::channel();
    let (resume, resumed) = mpsc::channel::<()>();
    sets.renderer.full().upload_thread.submit_then(
        move |_| {
            let _ = reached.send(());
            let _ = resumed.recv();
            Ok(())
        },
        |_| {},
    );
    held.recv().expect("the upload thread reaches the hold");
    let idle = sets.open_work(set);
    sets.drain_sh_growth_until(set, |sets, _| sets.open_work(set) > idle);

    sets.settled_ledger();
    assert!(sets.renderer.release_level_set(set));
    wait_until("the released level's bytes leaving", &mut || {
        sets.settled_bytes(set) == (0, 0)
    });
    assert_eq!(sets.open_work(set), 1, "its creation, still queued");
    assert!(!sets.renderer.level_set_has_left(set));

    resume.send(()).expect("the held job waits");
    wait_until("the released level's end", &mut || {
        sets.settled_ledger();
        sets.renderer.level_set_has_left(set)
    });
    assert_eq!(sets.open_work(set), 0);
    assert_eq!(sets.settled_bytes(set), (0, 0));
}

/// The batch out on an unpublished set as it publishes lands on it after.
#[test]
fn a_batch_out_at_publish_lands_on_the_published_set() {
    let test = "a_batch_out_at_publish_lands_on_the_published_set";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let unpublished = sets.unpublished;
    let all = [Resource::Sh, Resource::Lightmap, Resource::Probes];
    for resource in all {
        sets.open_for_play(resource, unpublished);
    }
    let park = sets.renderer.full().stream_thread.park();
    for resource in all {
        assert!(sets.drain(resource, unpublished, false, &[0]).is_empty());
    }
    sets.renderer
        .publish_level_set(unpublished, PreviousLevelSet::Retire);
    drop(park);
    for resource in all {
        let mut landed = Vec::new();
        for _ in 0..8 {
            sets.renderer.full().stream_thread.wait_idle();
            landed.extend(sets.drain(resource, unpublished, false, &[]));
        }
        assert_eq!(landed, [0], "{resource:?}");
    }
}

/// Demand past an unpublished set's pool grows it, and the bytes the growth
/// added stand on that set's rows until it retires.
fn growth_rows(test: &str, resource: Resource, family: Family) {
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, unpublished) = (sets.published, sets.unpublished);
    for set in [published, unpublished] {
        sets.drain(resource, set, true, &[0]);
    }
    let before = sets.settled_ledger();
    let capacity = |sets: &Sets| match resource {
        Resource::Sh => {
            let snapshot = sets.renderer.sh_residency_snapshot(unpublished).unwrap();
            snapshot.active_capacity_bytes
        }
        _ => {
            let counters = sets.renderer.lightmap_stream_counters(unpublished).unwrap();
            counters.active_pool_bytes.total()
        }
    };
    let capacity_before = capacity(&sets);

    sets.grow(resource, unpublished);
    let grown_by = capacity(&sets) - capacity_before;
    assert!(grown_by > 0, "{resource:?}: the pool grew");
    let rows = |ledger: &MemorySnapshot, set| set_bytes(ledger, Some(family), set);
    // The replaced generation leaves some frames on, once no thread and no
    // submitted work holds it.
    let deadline = Instant::now() + Duration::from_secs(30);
    let grown = loop {
        let ledger = sets.settled_ledger();
        let left = rows(&ledger, unpublished) == rows(&before, unpublished) + grown_by;
        if left || Instant::now() >= deadline {
            break ledger;
        }
        sets.drain(resource, unpublished, false, &[]);
    };
    assert_eq!(
        rows(&grown, unpublished) - rows(&before, unpublished),
        grown_by,
        "{resource:?}: the growth stands on the set's own rows"
    );
    assert_eq!(
        rows(&grown, published),
        rows(&before, published),
        "{resource:?}: and none of it on the published set's"
    );
    assert!(grown.unclaimed.is_empty(), "{:?}", grown.unclaimed);

    sets.renderer
        .publish_level_set(unpublished, PreviousLevelSet::KeepResident);
    assert_eq!(
        rows(&sets.settled_ledger(), unpublished),
        rows(&grown, unpublished),
        "{resource:?}: publishing keeps the rows"
    );
    sets.renderer
        .publish_level_set(published, PreviousLevelSet::Retire);
    assert_eq!(
        set_bytes(&sets.settled_ledger(), None, unpublished),
        0,
        "{resource:?}: retirement takes them"
    );
}

#[test]
fn sh_growth_on_an_unpublished_set_stands_on_its_own_ledger_rows() {
    let test = "sh_growth_on_an_unpublished_set_stands_on_its_own_ledger_rows";
    growth_rows(test, Resource::Sh, Family::Sh);
}

#[test]
fn lightmap_growth_on_an_unpublished_set_stands_on_its_own_ledger_rows() {
    let test = "lightmap_growth_on_an_unpublished_set_stands_on_its_own_ledger_rows";
    growth_rows(test, Resource::Lightmap, Family::Lightmap);
}

// Its replaced generation leaves with its batches, and the memory report,
// which no later drain corrects, says so.
#[test]
fn dropping_a_lightmaps_batches_takes_its_replaced_generation_off_the_report() {
    let test = "dropping_a_lightmaps_batches_takes_its_replaced_generation_off_the_report";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let set = sets.unpublished;
    assert_eq!(sets.drain_lightmap(set, true, &[0]), [0]);
    sets.drain_lightmap(set, false, &[1]);
    while sets.lightmap_held(set) {
        sets.renderer.settle_lightmap_plan(set).unwrap();
        sets.drain_lightmap(set, false, &[]);
    }
    let reported = |sets: &Sets| {
        let level = sets.renderer.level_set(set).unwrap();
        level.lightmap_residency_report.retiring_bytes
    };
    assert!(reported(&sets) > 0, "the growth's old generation");

    sets.renderer.drop_lightmap_batches(set).unwrap();
    assert_eq!(reported(&sets), 0);
}

/// How a growth holds its level is each set's own choice. The set told to make
/// a sized growth wait streams on unheld and asks for no generation, however
/// often its pair comes back, until its growth is permitted; the other set's
/// grows at once.
#[test]
fn a_set_told_to_make_its_growth_wait_does_and_the_other_does_not() {
    let test = "a_set_told_to_make_its_growth_wait_does_and_the_other_does_not";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, unpublished) = (sets.published, sets.unpublished);
    for set in [published, unpublished] {
        sets.drain(Resource::Lightmap, set, true, &[0]);
    }
    let renderer = &mut sets.renderer;
    renderer
        .hold_lightmap_growth(unpublished, GrowthHold::OnceBegun)
        .unwrap();
    renderer.permit_lightmap_growth(unpublished, false).unwrap();

    assert!(
        sets.drain_lightmap(unpublished, false, &[1]).is_empty(),
        "no room"
    );
    while sets.lightmap_held(unpublished) {
        sets.renderer.settle_lightmap_plan(unpublished).unwrap();
        sets.drain_lightmap(unpublished, false, &[]);
    }
    let sets_made = |sets: &Sets| {
        let counters = sets.renderer.lightmap_stream_counters(unpublished).unwrap();
        counters.pool_texture_sets.lightmap
    };
    for _ in 0..4 {
        assert!(sets.drain_lightmap(unpublished, false, &[1]).is_empty());
        assert!(!sets.lightmap_held(unpublished), "a wait holds nothing");
        assert_eq!(sets_made(&sets), 1, "and asks for no generation");
    }
    sets.grow(Resource::Lightmap, published);

    sets.renderer
        .permit_lightmap_growth(unpublished, true)
        .unwrap();
    sets.grow(Resource::Lightmap, unpublished);
    assert_eq!(sets_made(&sets), 2);
}

/// The staging a probe drain makes is the drained set's, not the device's:
/// it leaves with the set.
#[test]
fn a_probe_drains_staging_stands_on_the_drained_sets_rows() {
    let test = "a_probe_drains_staging_stands_on_the_drained_sets_rows";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let unpublished = sets.unpublished;
    let staging = |ledger: &MemorySnapshot| set_bytes(ledger, Some(Family::Staging), unpublished);
    let before = staging(&sets.settled_ledger());
    assert_eq!(sets.drain_probes(unpublished, &[0]), [0]);
    assert!(staging(&sets.settled_ledger()) > before);
}

/// Every planned-resize entry point's answer for `set`.
fn resize_misses(renderer: &mut Renderer, set: LevelSetId) -> Vec<Option<LevelSetMiss>> {
    let missed = |result: Result<(), ShSetDrainError>| match result {
        Err(ShSetDrainError::Missed { miss, .. }) => Some(miss),
        _ => None,
    };
    let bound = ShPoolBound::default();
    vec![
        missed(renderer.ask_sh_pool_resize(set, ShPoolResize::Shrink(bound.clone()))),
        missed(renderer.expect_sh_pool_growth_within(set, Some(bound))),
        renderer.asked_sh_pool_resize(set).err(),
        renderer.withdraw_sh_pool_resize(set).err(),
        renderer.permit_sh_pool_resize(set, true).err(),
        renderer.permit_sh_pool_growth(set, true).err(),
        renderer.sh_pool_step(set).err(),
        renderer.sh_pool_held(set).err(),
        renderer.take_sh_pool_resize_end(set).err(),
    ]
}

/// A planned resize costs its set's own ledger rows what it said before it
/// began, at its peak and once it is done, and the published set's nothing.
#[test]
fn a_planned_sh_resize_moves_its_sets_ledger_rows_by_what_it_said() {
    let test = "a_planned_sh_resize_moves_its_sets_ledger_rows_by_what_it_said";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, set) = (sets.published, sets.unpublished);
    for set in [published, set] {
        assert_eq!(sets.drain_sh(set, true, &[0]), [0]);
    }
    sets.land_in_later_drains(Resource::Sh, set);
    let rows = |sets: &Sets, set| set_bytes(&sets.settled_ledger(), Some(Family::Sh), set);
    let others = rows(&sets, published);
    let whole = {
        let level = sets.renderer.level_set(set).unwrap();
        level.sh_streaming.as_ref().unwrap().whole_bound()
    };
    // What the one resident cluster takes: nothing past it is to move.
    let one = sets.renderer.sh_pool_held(set).unwrap();
    assert!(one.dense_slots > 0 && one.dense_slots < whole.dense_slots);
    for resize in [ShPoolResize::Regrow(whole), ShPoolResize::Shrink(one)] {
        let grows = matches!(resize, ShPoolResize::Regrow(_));
        let before = rows(&sets, set);
        sets.renderer.ask_sh_pool_resize(set, resize).unwrap();
        let said = sets.renderer.sh_pool_step(set).unwrap().unwrap();
        assert_eq!(said.added_bytes > said.freed_bytes, grows);
        let mut peak = before;
        let deadline = Instant::now() + Duration::from_secs(30);
        while sets.renderer.take_sh_pool_resize_end(set).unwrap() != Some(ShPoolResizeEnd::Done) {
            let step = sets.renderer.sh_pool_step(set).unwrap();
            assert!(
                Instant::now() < deadline,
                "the resize never ended: {step:?}"
            );
            sets.drain_sh(set, false, &[]);
            peak = peak.max(rows(&sets, set));
        }
        if grows {
            assert_eq!(peak, before + said.added_bytes);
        } else {
            assert!(peak <= before + said.added_bytes);
        }
        assert_eq!(
            rows(&sets, set),
            before + said.added_bytes - said.freed_bytes
        );
        assert_eq!(rows(&sets, published), others);
    }
}

/// Every per-set entry point's answer for `set`.
fn misses(renderer: &mut Renderer, set: LevelSetId) -> Vec<Option<LevelSetMiss>> {
    let resizes = resize_misses(renderer, set);
    let sh = match renderer.drain_sh_residency(set, ShDrainBatch::default()) {
        Err(ShSetDrainError::Missed { miss, .. }) => Some(miss),
        _ => None,
    };
    let lightmap = match renderer.drain_lightmap_residency(set, LightmapDrainBatch::default()) {
        Err(LightmapResidencyDrainError::UnknownSet(set)) => Some(LevelSetMiss::UnknownSet(set)),
        Err(LightmapResidencyDrainError::NotStreaming) => Some(LevelSetMiss::NotStreaming(set)),
        _ => None,
    };
    let probes = renderer
        .drain_reflection_probe_residency(ReflectionProbeDrainBatch {
            set,
            mode: ProbeInstallMode::Settled,
            bounds: postretro_level_loader::DrainBounds::Lifted,
            classes: Vec::new(),
        })
        .expect("no stream failed");
    let probes = match probes.outcome {
        Err(ReflectionProbeDrainError::UnknownSet(set)) => Some(LevelSetMiss::UnknownSet(set)),
        Err(ReflectionProbeDrainError::NotStreaming) => Some(LevelSetMiss::NotStreaming(set)),
        _ => None,
    };
    let others = vec![
        sh,
        lightmap,
        probes,
        renderer.sh_residency_snapshot(set).err(),
        renderer.sh_chunk_checker(set).err(),
        renderer.land_sh_synchronously(set).err(),
        renderer.lightmap_stream_counters(set).err(),
        renderer.settle_lightmap_plan(set).err(),
        renderer.land_lightmap_synchronously(set).err(),
        renderer
            .hold_lightmap_growth(set, GrowthHold::OnceBegun)
            .err(),
        renderer.permit_lightmap_growth(set, true).err(),
        renderer
            .ask_lightmap_pool_resize(set, PoolKind::Lightmap, LightmapPoolResize::Shrink(1))
            .err(),
        renderer
            .asked_lightmap_pool_resize(set, PoolKind::Lightmap)
            .err(),
        renderer
            .withdraw_lightmap_pool_resize(set, PoolKind::Lightmap)
            .err(),
        renderer.permit_lightmap_pool_resize(set, true).err(),
        renderer.lightmap_pool_step(set, PoolKind::Lightmap).err(),
        renderer
            .take_lightmap_pool_resize_end(set, PoolKind::Lightmap)
            .err(),
        renderer.lightmap_whole_map_bound(set).err(),
        renderer.drop_lightmap_batches(set).err(),
        renderer.land_reflection_probes_synchronously(set).err(),
        renderer.drop_reflection_probe_batches(set).err(),
    ];
    resizes.into_iter().chain(others).collect()
}

#[test]
fn a_released_set_reads_unknown_never_not_streaming_and_changes_nothing() {
    let test = "a_released_set_reads_unknown_never_not_streaming_and_changes_nothing";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, gone) = (sets.published, sets.unpublished);
    let all = [Resource::Sh, Resource::Lightmap, Resource::Probes];
    for resource in all {
        sets.drain(resource, published, true, &[0]);
    }
    let before = all.map(|resource| sets.reading(resource, published));
    sets.renderer.release_level_set(gone);

    let unknown = misses(&mut sets.renderer, gone);
    assert_eq!(
        unknown,
        vec![Some(LevelSetMiss::UnknownSet(gone)); unknown.len()]
    );
    assert_eq!(
        all.map(|resource| sets.reading(resource, published)),
        before
    );
}

#[test]
fn a_set_that_streams_nothing_reads_not_streaming_published_or_not() {
    let test = "a_set_that_streams_nothing_reads_not_streaming_published_or_not";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let [unpublished, published] = [(); 2].map(|()| {
        with_one_triangle(&[TextureMaterial::DEFAULT], None, None, &[], |geometry| {
            let set = renderer
                .build_level_set(geometry, Default::default())
                .expect("the whole-loaded set builds");
            renderer.publish_level_set(set, PreviousLevelSet::KeepResident);
            set
        })
    });
    for set in [unpublished, published] {
        let answers = misses(&mut renderer, set);
        assert_eq!(
            answers,
            vec![Some(LevelSetMiss::NotStreaming(set)); answers.len()]
        );
    }
}

/// A gone set's SH drain hands its clusters back by id, for the controller
/// that offered them.
#[test]
fn an_unknown_sets_sh_drain_names_the_clusters_it_did_not_take() {
    let test = "an_unknown_sets_sh_drain_names_the_clusters_it_did_not_take";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let gone = sets.unpublished;
    sets.renderer.release_level_set(gone);
    let ready = [2, 5].map(|cluster| PreparedShCluster {
        verdict: Default::default(),
        generation: 1,
        content_tag: sets.manifest.content_tag(),
        chunk: sets.manifest.read_and_decode_cluster(cluster).unwrap(),
    });
    let batch = ShDrainBatch {
        ready: ready.into(),
        ..ShDrainBatch::default()
    };
    assert_eq!(
        sets.renderer.drain_sh_residency(gone, batch).unwrap_err(),
        ShSetDrainError::Missed {
            miss: LevelSetMiss::UnknownSet(gone),
            ready: vec![2, 5],
        }
    );
}

/// With a mover handed over, no drain writes its live depth tiles, the
/// unpublished set's or the published one's; one frame writes the published
/// set's once.
#[test]
fn only_the_frame_writes_mover_depth_tiles_and_only_on_the_published_set() {
    let test = "only_the_frame_writes_mover_depth_tiles_and_only_on_the_published_set";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let channel = depth_section(vec![(4, 3, ramp_tile(0.25), ramp_tile(2.25))]);
    let mut world = load_world();
    renderer.normalize_world_uvs(&mut world);
    let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
    let [unpublished, published] = [(); 2].map(|()| {
        let geometry = LevelGeometry {
            mover_probe_channel: Some(&channel),
            ..level_world_to_geometry(&world, &materials)
        };
        let set = renderer
            .build_level_set(&geometry, Default::default())
            .expect("the streamed set builds");
        renderer.publish_level_set(set, PreviousLevelSet::KeepResident);
        set
    });
    let written = |renderer: &Renderer| {
        [unpublished, published].map(|set| {
            let level = renderer.level_set(set).unwrap();
            level
                .sh_volume_resources
                .mover_channel
                .depth_tiles_written()
        })
    };
    renderer.set_mover_travel(&[MoverTravel {
        mover_id: 4,
        t: 1.0,
    }]);
    let manifest = world.sh_stream_manifest().unwrap();
    for set in [unpublished, published] {
        let batch = ShDrainBatch {
            generation: 1,
            content_tag: manifest.content_tag(),
            target_reset: Some(vec![0]),
            ..ShDrainBatch::default()
        };
        renderer.drain_sh_residency(set, batch).expect("SH drains");
    }
    assert_eq!(written(&renderer), [0, 0], "a drain writes no live tile");
    crate::render::level_resource_set_tests::capture(&mut renderer, true);
    assert_eq!(
        written(&renderer),
        [0, 1],
        "the frame writes its own level's"
    );
}

/// The drain runs ahead of the frame call, whose CPU stages start clear: its
/// time still reads under the frame's SH stage.
#[test]
fn a_drain_ahead_of_the_frame_counts_in_that_frames_sh_stage() {
    use crate::render::cpu_stages::RenderStage;
    let test = "a_drain_ahead_of_the_frame_counts_in_that_frames_sh_stage";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let published = sets.published;
    let frame_sh = |renderer: &Renderer| {
        let stages = renderer.cpu_stages();
        stages.value(RenderStage::ShDrain).unwrap_or(0)
    };
    sets.renderer
        .set_cpu_timing(postretro_stage_timing::TimingGate::ON);
    sets.drain_sh(published, true, &[0]);
    let drained = sets.renderer.drain_cpu.value(RenderStage::ShDrain).unwrap();
    assert!(drained > 0);
    crate::render::level_resource_set_tests::capture(&mut sets.renderer, true);
    assert!(frame_sh(&sets.renderer) >= drained);
    crate::render::level_resource_set_tests::capture(&mut sets.renderer, true);
    assert!(
        frame_sh(&sets.renderer) < drained,
        "one frame's, never the next one's too"
    );
}
