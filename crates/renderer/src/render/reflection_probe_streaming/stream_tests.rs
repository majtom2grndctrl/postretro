//! Adapter-backed proofs of probe batches built on the stream thread: which
//! thread does the byte work, what each drain lands, and what the map and
//! share table hold against probes evicted or replaced while a batch is out.
//! Each test holds the thread and orders it by handshake, never by a clock.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency; Streaming frame bounds)

mod drops;
mod lanes;
mod leftover;

use std::sync::mpsc;

use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_NO_TILE, ReflectionProbeClassTiles, ReflectionProbeWorldBinding,
    ReflectionProbesSection,
};
use postretro_level_loader::ReflectionProbeStreamingMode;
use postretro_render_cpu::fluid_surface::reflection::{FLUID_PROBE_STRIDE, FluidProbeGpu};
use postretro_render_cpu::reflection_probe_pool::{
    PROBE_INSTALL_SETTLED_TIME, PROBE_SLOT_ENTRY_BYTES, ProbeSlotEntry,
};

use super::*;
use crate::render::fluid_reflection_sums_frame_test_fixtures::{probe, probe_section};
use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
use crate::render::reflection_probe_resources::{
    ReflectionProbeLevelLayout, probe_sums_pass_bind_group_layout_entries, row_offset,
};
use crate::render::stream_thread::{StreamThread, without_waiting};
use crate::render::uploads::UploadQueue;
use crate::render::uploads::work_counters::{self, StreamWork};

use ProbeInstallMode::Settled;
use ReflectionProbeClass::{Water, World};

/// The permits a level's probe reads hold at most, and so the most installs
/// out (`probe_streaming::MAX_PROBE_STREAM_PERMITS`).
const PERMITS: usize = 16;
/// The largest water tile edge a level ships.
const LARGEST_EDGE: u32 = 512;

fn play(scene_time: f32) -> ProbeInstallMode {
    ProbeInstallMode::Play { scene_time }
}

/// `water` water probes, then `world` world-face probes of half their edge,
/// each bound to a face of its own: records and tile layouts with no tile
/// byte, as a streamed level holds them.
fn section(water: u32, world: u32, edge: u32) -> ReflectionProbesSection {
    let mut section = probe_section(
        (0..water + world).map(|index| probe(index, &[])).collect(),
        &(0..water)
            .map(|probe| (0, probe, probe))
            .collect::<Vec<_>>(),
    );
    for (index, record) in (0u32..).zip(section.probes.iter_mut()) {
        // A row of its own, so a slot's row names its probe.
        record.box_max[0] = 10.0 + index as f32;
        (record.water_tile, record.world_tile) = if index < water {
            (index, REFLECTION_PROBE_NO_TILE)
        } else {
            (REFLECTION_PROBE_NO_TILE, index - water)
        };
    }
    section.world_bindings = (water..water + world)
        .map(|probe| ReflectionProbeWorldBinding { face: probe, probe })
        .collect();
    let layout = |count: u32, tile_dimension, colour_mip_count| {
        if count == 0 {
            return ReflectionProbeClassTiles::EMPTY;
        }
        ReflectionProbeClassTiles {
            tile_dimension,
            colour_mip_count,
            ..ReflectionProbeClassTiles::EMPTY
        }
    };
    section.water = layout(water, edge, 1);
    section.world = layout(world, edge / 2, 2);
    (section.water_pool_bound, section.world_pool_bound) = (water, world);
    section
}

/// Streamed pools over a section, on a stream thread the test holds, landing
/// bounded as play does.
struct Rig {
    ctx: GpuCtx,
    queue: UploadQueue,
    section: ReflectionProbesSection,
    pools: ReflectionProbeResources,
    thread: StreamThread,
}

fn build_pools(ctx: &GpuCtx, section: &ReflectionProbesSection) -> ReflectionProbeResources {
    let sums_layout = ctx
        .device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("probe stream proof sums"),
            entries: &probe_sums_pass_bind_group_layout_entries(),
        });
    let mut pools = ReflectionProbeLevelLayout { sums_layout }
        .build(
            &ctx.device,
            &ctx.queue,
            Some(section),
            ReflectionProbeStreamingMode::Stream,
        )
        .expect("the section builds pools");
    pools.set_stream_landing_policy(LandingPolicy::Bounded);
    pools
}

impl Rig {
    fn new(test: &str, section: ReflectionProbesSection) -> Option<Self> {
        let ctx = gpu_or_skip(test)?;
        let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
        let thread = StreamThread::spawn(ctx.device.clone()).expect("spawn the stream thread");
        let mut pools = build_pools(&ctx, &section);
        pools.attach_stream(&ctx.device, &thread, &Default::default());
        Some(Self {
            ctx,
            queue,
            section,
            pools,
            thread,
        })
    }

    /// `class`'s share of a batch, every install carrying tiles of its pool's
    /// size.
    fn class(
        &self,
        class: ReflectionProbeClass,
        evict: &[u32],
        install: &[u32],
    ) -> ReflectionProbeClassDrain {
        let (colour, distance) = self.pools.class(class).tile_bytes();
        ReflectionProbeClassDrain {
            class,
            evict: evict.to_vec(),
            installs: install
                .iter()
                .map(|&probe| ReflectionProbeInstall {
                    probe,
                    record: self.section.probes[probe as usize],
                    colour: vec![0; colour],
                    distance: vec![0; distance],
                })
                .collect(),
        }
    }

    /// A drain as a level alone makes it: lifted while it settles.
    fn try_drain(
        &mut self,
        mode: ProbeInstallMode,
        classes: Vec<ReflectionProbeClassDrain>,
    ) -> Result<ReflectionProbeDrainReport, ReflectionProbeStreamFailed> {
        let bounds = match mode {
            ProbeInstallMode::Settled => DrainBounds::Lifted,
            ProbeInstallMode::Play { .. } => DrainBounds::Play,
        };
        self.drain_within(mode, bounds, classes)
    }

    fn drain_within(
        &mut self,
        mode: ProbeInstallMode,
        bounds: DrainBounds<ProbeLeft>,
        classes: Vec<ReflectionProbeClassDrain>,
    ) -> Result<ReflectionProbeDrainReport, ReflectionProbeStreamFailed> {
        let batch = ReflectionProbeDrainBatch {
            set: LevelSetId::for_test(1),
            mode,
            bounds,
            classes,
        };
        self.pools.drain(&self.ctx.device, &self.queue, batch)
    }

    /// A drain the pools take, and the probes it landed with whether each
    /// entry was written.
    fn drain(
        &mut self,
        mode: ProbeInstallMode,
        classes: Vec<ReflectionProbeClassDrain>,
    ) -> Vec<(u32, bool)> {
        let report = self.try_drain(mode, classes).expect("the stream runs");
        let outcome = report.outcome.expect("the pools take the batch");
        assert!(outcome.refused.is_empty());
        report
            .landed
            .iter()
            .map(|landed| (landed.probe, landed.shown))
            .collect()
    }

    /// Water alone: evict, then install.
    fn water(
        &mut self,
        mode: ProbeInstallMode,
        evict: &[u32],
        install: &[u32],
    ) -> Vec<(u32, bool)> {
        let batch = vec![self.class(Water, evict, install)];
        self.drain(mode, batch)
    }

    fn tile_bytes(&self, class: ReflectionProbeClass) -> u64 {
        let (colour, distance) = self.pools.class(class).tile_bytes();
        (colour + distance) as u64
    }

    /// `class`'s map as the GPU holds it once every staged write is in.
    fn map(&self, class: ReflectionProbeClass) -> Vec<ProbeSlotEntry> {
        let bytes = read(&self.queue, &self.ctx, self.pools.class(class).buffers()[2]);
        bytes
            .as_chunks::<PROBE_SLOT_ENTRY_BYTES>()
            .0
            .iter()
            .map(|entry| bytemuck::pod_read_unaligned(entry))
            .collect()
    }

    /// The probe whose row `class`'s table holds at `slot`, `None` for a free
    /// row.
    fn row_holder(&self, class: ReflectionProbeClass, slot: u32) -> Option<u32> {
        let bytes = read(&self.queue, &self.ctx, self.pools.class(class).buffers()[0]);
        let at = row_offset(slot) as usize;
        let row = &bytes[at..at + FLUID_PROBE_STRIDE];
        if row == bytemuck::bytes_of(&FluidProbeGpu::free()) {
            return None;
        }
        let holder = (0u32..)
            .zip(&self.section.probes)
            .find(|(_, record)| row == bytemuck::bytes_of(&FluidProbeGpu::pack(record, slot)));
        Some(holder.expect("a held slot's row is a probe's").0)
    }

    /// Every entry readers see names a slot whose row is that probe's, and
    /// the GPU map is the slot map's.
    fn assert_entries_name_their_own_rows(&self, class: ReflectionProbeClass) {
        let map = self.map(class);
        let slots = self.pools.class(class).slots();
        assert_eq!(&map[..slots.entries().len()], slots.entries());
        for probe in 0..self.section.probes.len() as u32 {
            if let Some(slot) = slots.slot_of(probe) {
                assert_eq!(self.row_holder(class, slot), Some(probe), "{class} {probe}");
            }
        }
    }
}

fn read(queue: &UploadQueue, ctx: &GpuCtx, source: &wgpu::Buffer) -> Vec<u8> {
    let output = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("probe stream proof readback"),
        size: source.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &output, 0, source.size());
    queue.submit([encoder.finish()]);
    let (send, recv) = mpsc::channel();
    output
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    recv.recv().unwrap().unwrap();
    let bytes = output
        .slice(..)
        .get_mapped_range()
        .expect("buffer mapped for readback")
        .to_vec();
    output.unmap();
    bytes
}

// AC 1 (P1, the probe part): at N and 4N installs in both classes, the frame
// thread stages no tile and no row, creates no staging buffer, records no
// copy and finishes no encoder: it writes one map entry a landed probe, and
// an eviction's entry clear and row free. The stream thread does the rest.
#[test]
fn the_frame_thread_writes_only_entries_and_freed_rows() {
    let Some(mut rig) = Rig::new(
        "the_frame_thread_writes_only_entries_and_freed_rows",
        section(8, 8, 64),
    ) else {
        return;
    };
    let entry = PROBE_SLOT_ENTRY_BYTES as u64;
    let mut first = 0u32;
    for per_class in [1u32, 4] {
        let water: Vec<u32> = (first..first + per_class).collect();
        let world: Vec<u32> = water.iter().map(|probe| probe + 8).collect();
        first += per_class;
        let probes = u64::from(per_class) * 2;
        let tiles = u64::from(per_class) * (rig.tile_bytes(Water) + rig.tile_bytes(World));
        rig.thread.take_work();
        let batch = vec![rig.class(Water, &[], &water), rig.class(World, &[], &world)];
        work_counters::take();
        let _scope = work_counters::scope();

        let writes = rig.queue.counts().writes;
        assert!(rig.drain(play(1.0), batch).is_empty());
        assert_eq!(work_counters::take(), StreamWork::default(), "placing");
        assert_eq!(rig.queue.counts().writes, writes, "placing writes nothing");

        rig.thread.wait_idle();
        assert_eq!(rig.drain(play(2.0), Vec::new()).len() as u64, probes);
        assert_eq!(
            work_counters::take(),
            StreamWork {
                staged_bytes: probes * entry,
                ..StreamWork::default()
            },
            "{probes} probes: landing stages their entries alone"
        );
        let built = rig.thread.take_work();
        assert!(
            built.staged_bytes >= tiles && built.copies_recorded > 0 && built.encoders_finished > 0,
            "{probes} probes: the stream thread staged the tiles: {built:?}"
        );

        let evict = vec![rig.class(Water, &water, &[]), rig.class(World, &world, &[])];
        rig.drain(play(3.0), evict);
        rig.drain(play(4.0), Vec::new());
        assert_eq!(
            work_counters::take(),
            StreamWork {
                staged_bytes: probes * (entry + FLUID_PROBE_STRIDE as u64),
                ..StreamWork::default()
            },
            "{probes} probes: an eviction stages its entry and its row"
        );
        assert_eq!(
            rig.thread.take_work(),
            StreamWork::default(),
            "an eviction builds nothing"
        );
    }
    assert!(
        rig.map(Water)
            .iter()
            .all(|entry| *entry == ProbeSlotEntry::NON_RESIDENT)
    );
}

// AC 39 (P29) and AC 30's landing clock: batches asked in drains k and k+1,
// both ready at k+2, land one a drain, in order, each with the clock of the
// drain that landed it. Each is out, and unreadable, until then.
#[test]
fn two_ready_batches_land_one_a_drain_each_on_its_own_landing_clock() {
    let Some(mut rig) = Rig::new(
        "two_ready_batches_land_one_a_drain_each_on_its_own_landing_clock",
        section(4, 0, 64),
    ) else {
        return;
    };
    let park = rig.thread.park();
    let (landed, waited) = without_waiting(park, || {
        let mut landed = rig.water(play(1.0), &[], &[0, 1]);
        landed.extend(rig.water(play(2.0), &[], &[2]));
        landed
    });
    assert!(!waited, "a play drain never waits for a build");
    assert!(landed.is_empty());
    assert_eq!(rig.pools.class(Water).slots().resident(), 0, "placed only");
    assert!(
        rig.map(Water)
            .iter()
            .all(|entry| *entry == ProbeSlotEntry::NON_RESIDENT)
    );

    rig.thread.wait_idle();
    assert_eq!(rig.water(play(3.0), &[], &[]), [(0, true), (1, true)]);
    assert_eq!(rig.map(Water)[2], ProbeSlotEntry::NON_RESIDENT);
    assert_eq!(rig.water(play(4.0), &[], &[]), [(2, true)]);
    let installed: Vec<f32> = rig.map(Water)[..3]
        .iter()
        .map(|entry| entry.installed)
        .collect();
    assert_eq!(installed, [3.0, 3.0, 4.0]);
    rig.assert_entries_name_their_own_rows(Water);
    let drains: Vec<u64> = rig
        .pools
        .stream_landings()
        .iter()
        .map(|&(at, _)| at)
        .collect();
    assert_eq!(drains, [3, 4]);
}

// With the stream keeping up, a probe placed in drain k has its entry in
// drain k+1, every drain, in step.
#[test]
fn a_probe_placed_in_one_drain_is_drawn_from_the_next_while_the_stream_keeps_up() {
    let Some(mut rig) = Rig::new(
        "a_probe_placed_in_one_drain_is_drawn_from_the_next_while_the_stream_keeps_up",
        section(6, 0, 64),
    ) else {
        return;
    };
    for probe in 0..6u32 {
        let landed = rig.water(play(probe as f32), &[], &[probe]);
        let expected: Vec<(u32, bool)> = probe
            .checked_sub(1)
            .map(|last| (last, true))
            .into_iter()
            .collect();
        assert_eq!(landed, expected);
        rig.thread.wait_idle();
    }
}

// AC 40 (P18): the probes' stream-wait count is the renderer's, from its
// batches out: installs placed whose batch has not landed, and those batches.
// An eviction's request out is no batch, and a landing takes its batch off.
#[cfg(feature = "dev-tools")]
#[test]
fn the_probe_stream_wait_counts_the_installs_and_batches_out() {
    let Some(mut rig) = Rig::new(
        "the_probe_stream_wait_counts_the_installs_and_batches_out",
        section(4, 0, 64),
    ) else {
        return;
    };
    let wait = |rig: &Rig| {
        rig.pools
            .stream_wait()
            .map(|wait| (wait.items, wait.batches))
    };
    assert_eq!(wait(&rig), Some((0, 0)));
    let park = rig.thread.park();
    rig.water(play(1.0), &[], &[0, 1]);
    rig.water(play(1.5), &[], &[2]);
    assert_eq!(wait(&rig), Some((3, 2)));
    rig.water(play(1.75), &[0], &[]);
    assert_eq!(wait(&rig), Some((3, 2)), "an eviction out is no batch");
    drop(park);
    rig.thread.wait_idle();
    rig.water(play(2.0), &[], &[]);
    assert_eq!(wait(&rig), Some((1, 1)), "one batch a play drain");
    rig.water(play(3.0), &[], &[]);
    rig.water(play(4.0), &[], &[]);
    assert_eq!(wait(&rig), Some((0, 0)));
    assert_eq!(rig.pools.stream_requests_out(), 0);
}

// AC 35's and 34's renderer half (P27, P17): a settling drain lands every
// ready batch at full weight; one asked for while settling and landed by a
// play drain fades in from that drain, never at full weight.
#[test]
fn the_landing_drains_mode_starts_the_fade_not_the_asking_drains() {
    let Some(mut rig) = Rig::new(
        "the_landing_drains_mode_starts_the_fade_not_the_asking_drains",
        section(4, 0, 64),
    ) else {
        return;
    };
    for probe in 0..3 {
        rig.water(Settled, &[], &[probe]);
    }
    // However many of the three landed on the way, the rest land together.
    rig.thread.wait_idle();
    rig.water(Settled, &[], &[]);
    assert_eq!(rig.pools.stream_requests_out(), 0);
    let map = rig.map(Water);
    assert!(
        map[..3]
            .iter()
            .all(|entry| entry.installed == PROBE_INSTALL_SETTLED_TIME && entry.slot != 0)
    );

    rig.water(Settled, &[], &[3]);
    rig.thread.wait_idle();
    assert_eq!(rig.water(play(7.5), &[], &[]), [(3, true)]);
    assert_eq!(rig.map(Water)[3].installed, 7.5);
}

// AC 31, 36 and 38 (P15, P28, P36): a probe evicted while its batch is out,
// in the drain that lands it or earlier, gets no entry; its clear and free
// land behind its own batch. With nothing else in the slot the row then reads
// free; with a later install there, the slot holds that probe's row.
#[test]
fn a_probe_evicted_while_its_batch_is_out_gets_no_entry_and_frees_its_row_behind_it() {
    for in_landing_drain in [false, true] {
        for reuse in [false, true] {
            let Some(mut rig) = Rig::new(
                "a_probe_evicted_while_its_batch_is_out_gets_no_entry_and_frees_its_row_behind_it",
                section(2, 0, 64),
            ) else {
                return;
            };
            let case = format!("in its landing drain {in_landing_drain}, reused {reuse}");
            let later: &[u32] = if reuse { &[1] } else { &[] };
            let park = rig.thread.park();
            rig.water(play(1.0), &[], &[0]);
            if in_landing_drain {
                drop(park);
                rig.thread.wait_idle();
                assert_eq!(rig.water(play(2.0), &[0], later), [(0, false)], "{case}");
            } else {
                let writes = rig.queue.counts().writes;
                assert!(rig.water(play(1.5), &[0], later).is_empty(), "{case}");
                assert_eq!(
                    rig.queue.counts().writes,
                    writes,
                    "{case}: the eviction waits behind the batch"
                );
                drop(park);
                rig.thread.wait_idle();
                assert_eq!(rig.water(play(2.0), &[], &[]), [(0, false)], "{case}");
            }
            assert_eq!(rig.map(Water)[0], ProbeSlotEntry::NON_RESIDENT, "{case}");
            rig.thread.wait_idle();
            let landed = rig.water(play(3.0), &[], &[]);
            assert_eq!(rig.pools.stream_requests_out(), 0, "{case}");
            assert_eq!(rig.map(Water)[0], ProbeSlotEntry::NON_RESIDENT, "{case}");
            if reuse {
                assert_eq!(landed, [(1, true)], "{case}");
                assert_eq!(rig.pools.class(Water).slots().slot_of(1), Some(0), "{case}");
                assert_eq!(rig.row_holder(Water, 0), Some(1), "{case}");
                rig.assert_entries_name_their_own_rows(Water);
            } else {
                assert!(landed.is_empty(), "{case}");
                assert_eq!(rig.row_holder(Water, 0), None, "{case}: the row reads free");
            }
        }
    }
}

// AC 38 (P36): a landed probe's eviction waits its turn behind a batch still
// out, its entry and row untouched meanwhile, and lands right behind it. The
// next batch into that slot lands a drain later, its row over the freed one.
#[test]
fn an_eviction_lands_behind_the_batch_out_and_ahead_of_the_one_that_reuses_its_slot() {
    let Some(mut rig) = Rig::new(
        "an_eviction_lands_behind_the_batch_out_and_ahead_of_the_one_that_reuses_its_slot",
        section(3, 0, 64),
    ) else {
        return;
    };
    rig.water(play(0.0), &[], &[0]);
    rig.thread.wait_idle();
    rig.water(play(0.5), &[], &[]);

    let park = rig.thread.park();
    rig.water(play(1.0), &[], &[1]);
    rig.water(play(2.0), &[0], &[2]);
    assert!(rig.water(play(2.5), &[], &[]).is_empty());
    assert_ne!(
        rig.map(Water)[0],
        ProbeSlotEntry::NON_RESIDENT,
        "still drawn"
    );
    assert_eq!(rig.row_holder(Water, 0), Some(0), "still its own row");
    drop(park);
    rig.thread.wait_idle();

    assert_eq!(rig.water(play(3.0), &[], &[]), [(1, true)]);
    assert_eq!(rig.map(Water)[0], ProbeSlotEntry::NON_RESIDENT);
    assert_eq!(rig.row_holder(Water, 0), None, "freed right behind it");
    assert_eq!(rig.water(play(4.0), &[], &[]), [(2, true)]);
    assert_eq!(rig.row_holder(Water, 0), Some(2));
    rig.assert_entries_name_their_own_rows(Water);
}

// AC 37 (P34): a probe evicted while its batch is out and installed again
// before that batch lands, into the same slot or another, gets one entry:
// from the later batch, on that batch's landing clock.
#[test]
fn a_probe_installed_twice_gets_its_entry_from_the_later_batch_alone() {
    for same_slot in [true, false] {
        let Some(mut rig) = Rig::new(
            "a_probe_installed_twice_gets_its_entry_from_the_later_batch_alone",
            section(3, 0, 64),
        ) else {
            return;
        };
        let park = rig.thread.park();
        rig.water(play(1.0), &[], &[0]);
        rig.water(play(2.0), &[0], &[]);
        // Into another slot: probe 1 takes slot 0 first.
        let again: &[u32] = if same_slot { &[0] } else { &[1, 0] };
        rig.water(play(3.0), &[], again);
        drop(park);
        rig.thread.wait_idle();
        assert_eq!(rig.water(play(4.0), &[], &[]), [(0, false)]);
        assert_eq!(rig.map(Water)[0], ProbeSlotEntry::NON_RESIDENT);
        let landed = rig.water(play(5.0), &[], &[]);
        assert!(landed.contains(&(0, true)), "{landed:?}");
        let entry = rig.map(Water)[0];
        assert_eq!(entry.installed, 5.0, "its fade starts once");
        assert_eq!(
            rig.pools.class(Water).slots().slot_of(0),
            Some(u32::from(!same_slot))
        );
        rig.assert_entries_name_their_own_rows(Water);
    }
}

// AC 33's renderer half (P16): a batch refused while an earlier one is out
// places and asks for nothing, and the earlier one lands in that same drain.
#[test]
fn a_refused_batch_moves_no_slot_and_the_batch_out_still_lands() {
    let Some(mut rig) = Rig::new(
        "a_refused_batch_moves_no_slot_and_the_batch_out_still_lands",
        section(4, 0, 64),
    ) else {
        return;
    };
    rig.water(play(1.0), &[], &[0]);
    rig.thread.wait_idle();
    let given: Vec<Option<u32>> = (0..4)
        .map(|slot| rig.pools.class(Water).slots().holder(slot))
        .collect();
    let mut bad = rig.class(Water, &[0], &[1]);
    bad.installs[0].distance.pop();
    let report = rig
        .try_drain(play(2.0), vec![bad])
        .expect("not the stream's failure");
    assert!(matches!(
        report.outcome,
        Err(ReflectionProbeDrainError::InvalidBatch(_))
    ));
    assert_eq!(
        report.landed,
        [ReflectionProbeLanded {
            class: Water,
            probe: 0,
            shown: true
        }],
        "its eviction was refused with it"
    );
    let after: Vec<Option<u32>> = (0..4)
        .map(|slot| rig.pools.class(Water).slots().holder(slot))
        .collect();
    assert_eq!(after, given);
    assert_eq!(rig.pools.stream_requests_out(), 0);
    rig.assert_entries_name_their_own_rows(Water);
}

// AC 11 (P22, the byte half): the permits' worth of the largest tiles out,
// builds held back, the stream holds those tiles' bytes and no more, under a
// fixed bound at N and 4N installs. Once built, staging holds at most a buffer
// a batch, round after round; landed, the payload returns to none.
#[test]
fn tiles_out_stay_under_a_fixed_byte_bound_and_return() {
    let Some(mut rig) = Rig::new(
        "tiles_out_stay_under_a_fixed_byte_bound_and_return",
        section(PERMITS as u32, 0, LARGEST_EDGE),
    ) else {
        return;
    };
    let tile = rig.tile_bytes(Water);
    // The size class one install's batch stages into (`StagingPool`).
    const BATCH_STAGING: u64 = 4 << 20;
    assert!((BATCH_STAGING / 2..BATCH_STAGING).contains(&tile), "{tile}");
    let staging = |rig: &Rig| -> u64 {
        rig.ctx
            .device
            .ledger()
            .snapshot()
            .rows
            .iter()
            .filter(|row| {
                row.row.label.as_deref() == Some("Renderer Upload Staging")
                    && row.row.bytes == BATCH_STAGING
            })
            .map(|row| row.row.bytes)
            .sum()
    };
    let mut held: Vec<u32> = Vec::new();
    for installs in [PERMITS / 4, PERMITS, PERMITS] {
        // Leave every slot first.
        let evict = std::mem::take(&mut held);
        rig.water(play(0.0), &evict, &[]);
        rig.water(play(0.0), &[], &[]);

        let before = staging(&rig);
        let park = rig.thread.park();
        for probe in 0..installs as u32 {
            rig.water(play(0.0), &[], &[probe]);
            held.push(probe);
        }
        assert_eq!(rig.pools.stream_payload_bytes(), tile * installs as u64);
        assert!(rig.pools.stream_payload_bytes() <= tile * PERMITS as u64);
        assert_eq!(staging(&rig), before, "a held build stages nothing");

        drop(park);
        rig.thread.wait_idle();
        assert_eq!(rig.pools.stream_payload_bytes(), 0, "built, the tiles drop");
        assert!(rig.pools.stream_staging_live() <= PERMITS as u64);
        assert!((1..=BATCH_STAGING * PERMITS as u64).contains(&staging(&rig)));
        for _ in 0..installs {
            assert_eq!(rig.water(play(1.0), &[], &[]).len(), 1);
        }
        assert_eq!(rig.pools.stream_requests_out(), 0);
        // The landed buffers go back to the lane before the next round.
        rig.thread.wait_idle();
        rig.ctx
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        assert!(staging(&rig) <= BATCH_STAGING * PERMITS as u64);
    }
}
