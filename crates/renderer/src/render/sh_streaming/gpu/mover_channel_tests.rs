//! GPU proof of the mover channel on the streamed direct compose: a drained
//! cluster's channel row composes the same gating the whole-load passes do,
//! and only when the mover's t′ moves.
//! See: context/lib/rendering_pipeline.md §4 (Mover state lighting, Cluster
//! SH residency)

use super::*;
use crate::render::GpuDevice;
use crate::render::MoverTravel;
use crate::render::animated_direct_sh_compose::AnimatedDirectShDebugOverride;
use crate::render::direct_sh_compose::DirectShDebugOverride;
use crate::render::fluid_surface_frame_test::f16_rgb;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::{ShSampleRegion, ShSampleRegionSets};
use postretro_level_format::mover_probe_channel::{
    MoverChannelCell, MoverDirectRecord, MoverLightNamespace, MoverPayloadPlacement,
    MoverProbeChannelSection, MoverRecord,
};
use postretro_render_cpu::frame_uniforms::{LightTermMask, UNIFORM_SIZE};

/// f16 0.25 base radiance, and the gated light's own tile.
const FILL: PayloadFill = PayloadFill {
    atlas: 0x3400,
    sparse_tile: 0x3000,
};
const TERM: f32 = 0.125;
const TOLERANCE: f32 = 1.0e-3;

/// One bake-only light at row 0, probe 0, closed by mover 7 at terminus 0.
pub(super) fn channel() -> MoverProbeChannelSection {
    MoverProbeChannelSection {
        affinity_factor: 4,
        affinity_dims: [2, 1, 1],
        direct_placement: MoverPayloadPlacement::Resident,
        bounce_placement: MoverPayloadPlacement::Resident,
        cells: vec![MoverChannelCell {
            cell: 0,
            valid_probe_mask: u64::MAX,
        }],
        direct_offsets: vec![0, 1],
        direct_records: vec![MoverDirectRecord {
            namespace: MoverLightNamespace::BakeOnlyStaticLight,
            carries_own_tile: true,
            light_index: 0,
            probe_mask: 1,
        }],
        mover_offsets: vec![0, 1],
        direct_movers: vec![7],
        visibility: vec![0, 255],
        own_tiles: vec![0x3000; 108],
        bounce_offsets: vec![0, 0],
        bounce_entries: Vec::new(),
        bounce_tiles: Vec::new(),
        depth_records: Vec::new(),
        depth_tiles: Vec::new(),
        mover_records: vec![MoverRecord::termini(7, 0.0, 1.0)],
    }
}

/// One planned and recorded streamed frame at mover 7's `t`. Returns the
/// promotion-free pool's RGB and the rows Pass A composed.
fn compose_at(
    fixture: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    states: &[MoverTravel],
) -> (Vec<f32>, usize) {
    use wgpu::util::DeviceExt;
    let mask = LightTermMask::ALL;
    let promotion = DirectShDebugOverride::default();
    let animated = AnimatedDirectShDebugOverride::default();
    let regions = [ShSampleRegion::new(
        glam::Vec3::ZERO,
        glam::Vec3::splat(8.0),
    )];
    fixture.sh.mover_channel.set_states(states);
    let changes = fixture.sh.mover_channel.observe_t_changes().to_vec();
    fixture.sh.mover_channel.upload_t(queue);
    fixture
        .state
        .prepare_compose_frame(
            ShSampleRegionSets {
                visible_cells: &postretro_visibility::VisibleCells::DrawAll,
                fog_cells: &[],
                movers: &regions,
            },
            None,
            false,
            false,
            true,
            false,
            false,
            false,
            mask,
            promotion,
            animated,
            &[],
            &[],
            &changes,
        )
        .expect("streamed compose plan");
    fixture.sh.mover_channel.commit_t_changes();
    let mut uniform_bytes = [0u8; UNIFORM_SIZE];
    uniform_bytes[88..92].copy_from_slice(&mask.bits().to_ne_bytes());
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("streamed mover channel uniforms"),
        contents: &uniform_bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("streamed mover channel uniforms"),
        layout: &fixture.uniforms,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    fixture
        .state
        .dispatch_indirect_compose(queue, &mut encoder, &binding, false, mask, None)
        .expect("streamed indirect compose");
    fixture
        .state
        .dispatch_direct_compose(
            queue,
            &mut encoder,
            &binding,
            false,
            mask,
            promotion,
            animated,
            &[],
            None,
            None,
        )
        .expect("streamed direct compose");
    queue.submit([encoder.finish()]);
    // The counter reports the last recorded frame's rows.
    let composed = fixture.state.snapshot().static_direct_compose.rows_composed;
    let gpu = fixture.state.gpu.as_ref().unwrap();
    let pool = super::pool_readback_test_support::read_pool(
        device,
        queue,
        &gpu.direct_atlas.as_ref().unwrap().texture,
    );
    let rgb = pool
        .as_chunks::<8>()
        .0
        .iter()
        .flat_map(|texel| {
            let half = |at: usize| u16::from_le_bytes([texel[at], texel[at + 1]]);
            f16_rgb([half(0), half(2), half(4)]).to_array()
        })
        .collect();
    (rgb, composed as usize)
}

pub(super) fn state(t: f32) -> MoverTravel {
    MoverTravel { mover_id: 7, t }
}

/// Streamed half (the whole-load half is `compose_tests`): a drained
/// cluster composes the channel's gating, S₀ at t′ = 0 against the ungated
/// pool at t′ = 1 on exactly one probe tile, and their mix at 0.5. A
/// frame whose t′ holds composes no row; one whose t′ moves composes only
/// the mover's row.
#[test]
fn a_drained_cluster_composes_the_channel_gate_and_only_the_movers_row() {
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("a_drained_cluster_composes_the_channel_gate_and_only_the_movers_row")
    else {
        return;
    };
    let section = channel();
    let mut fixture =
        UploadOrderSh::with_static_direct_compose_and_channel(&device, &raw, &section);
    fixture.payload_fill = FILL;
    let queue = UploadQueue::new(&device, raw, true);
    fixture.drain(&device, &queue, 0);

    let (open, settling) = compose_at(&mut fixture, &device, &queue, &[state(1.0)]);
    assert!(settling > 0, "the install composes its rows");
    let (held, composed) = compose_at(&mut fixture, &device, &queue, &[state(1.0)]);
    assert_eq!(held, open);
    assert_eq!(composed, 0, "t′ held: no row recomposes");

    for (t, loss) in [(0.0, TERM), (0.5, TERM * 0.5)] {
        let (gated, composed) = compose_at(&mut fixture, &device, &queue, &[state(t)]);
        assert_eq!(composed, 1, "t′ {t}: only row 0, the mover's, recomposes");
        let mut changed = 0;
        for (open, gated) in open.iter().zip(&gated) {
            if (open - gated).abs() > TOLERANCE {
                assert!(
                    (open - gated - loss).abs() <= TOLERANCE,
                    "t′ {t}: a channel lost {}, expected {loss}",
                    open - gated
                );
                changed += 1;
            }
        }
        assert_eq!(changed, 36 * 3, "t′ {t}: one probe's 6×6 RGB tile moves");
    }
}

/// Every cluster covering a pooled channel cell carries its id-57 row. A
/// cluster whose dense rows cover one without it would leave the cell's
/// payload unplaced, composing it ungated with nothing said, so the cluster
/// is refused as malformed and installs nothing, as a chunk omitting a
/// required dense member is.
#[test]
fn a_dense_row_without_its_pooled_cells_channel_row_refuses_the_cluster() {
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("a_dense_row_without_its_pooled_cells_channel_row_refuses_the_cluster")
    else {
        return;
    };
    // The direct payload streams with id 50's cells; this fixture's clusters
    // carry no id-57 rows.
    let mut section = channel();
    section.direct_placement = MoverPayloadPlacement::Streamed;
    section.visibility.clear();
    section.own_tiles.clear();
    let mut fixture =
        UploadOrderSh::with_static_direct_compose_and_channel(&device, &raw, &section);
    assert!(fixture.sh.mover_channel.pools_cell(0));
    fixture.payload_fill = FILL;
    let queue = UploadQueue::new(&device, raw, true);
    let error = fixture
        .drain_many(&device, &queue, &[0])
        .expect_err("a dense row without its channel row is refused");
    assert!(
        matches!(
            error,
            ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "MoverProbeChannel (id 57) cell is malformed or incomplete",
            }
        ),
        "{error:?}"
    );
    assert!(fixture.state.installed.is_empty(), "nothing installs");
    assert_eq!(
        fixture.sh.mover_channel.pool_bytes().1,
        0,
        "no cell is resident"
    );
}

/// Placement per run against the per-patch reference
/// (`placement_reference.rs`) on the channel's cells: a drained cluster
/// places, lands and composes the same gating at every t′, with the same
/// placed writes and channel pool; and a dense row without its pooled
/// cell's channel row is refused both ways with the same error, placing
/// nothing.
#[test]
fn mover_cells_place_per_run_as_the_per_patch_reference_places_them() {
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("mover_cells_place_per_run_as_the_per_patch_reference_places_them")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let section = channel();
    let placed = [false, true].map(|reference| {
        let mut fixture =
            UploadOrderSh::with_static_direct_compose_and_channel(&device, &raw, &section);
        fixture.state.placement_reference = reference;
        fixture.payload_fill = FILL;
        fixture.drain(&device, &queue, 0);
        let frames: Vec<_> = [1.0, 1.0, 0.0, 0.5]
            .into_iter()
            .map(|t| compose_at(&mut fixture, &device, &queue, &[state(t)]))
            .collect();
        (
            frames,
            fixture.state.placed_log.clone(),
            fixture.state.storage_refs.clone(),
            fixture.sh.mover_channel.pool_bytes(),
        )
    });
    assert!(!placed[0].1.is_empty(), "the cluster placed");
    assert_eq!(placed[0], placed[1]);

    let mut streamed = channel();
    streamed.direct_placement = MoverPayloadPlacement::Streamed;
    streamed.visibility.clear();
    streamed.own_tiles.clear();
    let refused = [false, true].map(|reference| {
        let mut fixture =
            UploadOrderSh::with_static_direct_compose_and_channel(&device, &raw, &streamed);
        fixture.state.placement_reference = reference;
        fixture.payload_fill = FILL;
        let error = fixture
            .drain_many(&device, &queue, &[0])
            .expect_err("a dense row without its channel row is refused");
        (
            error,
            fixture.state.installed.is_empty(),
            fixture.state.storage_refs.clone(),
            fixture.state.compose_words.clone(),
            fixture.sh.mover_channel.pool_bytes(),
        )
    });
    assert!(refused[0].1, "nothing installs");
    assert_eq!(refused[0], refused[1]);
}

/// An id-57 row a chunk carries: `(affinity cell, direct bytes, bounce bytes)`.
pub(super) type MoverRow = (u32, Vec<u8>, Vec<u8>);

/// `channel()` with its direct payload streamed with id 50's cells, and the
/// row cell 0's chunks carry: its q bytes, then its own tile's halves.
pub(super) fn streamed_channel() -> (MoverProbeChannelSection, Vec<MoverRow>) {
    streamed(channel())
}

/// `channel()` whose one record gates `probes` probes of cell 0, each with
/// its q at both termini and its own tile: a direct payload of 218 bytes a
/// probe.
fn channel_of(probes: u32) -> MoverProbeChannelSection {
    let mut section = channel();
    section.direct_records[0].probe_mask = u64::MAX >> (64 - probes);
    section.visibility = [0u8, 255].repeat(probes as usize);
    section.own_tiles = vec![0x3000; 108 * probes as usize];
    section
}

/// `held` with its direct payload streamed, and the row cell 0's chunks
/// carry.
fn streamed(held: MoverProbeChannelSection) -> (MoverProbeChannelSection, Vec<MoverRow>) {
    let mut direct = held.visibility.clone();
    for half in &held.own_tiles {
        direct.extend_from_slice(&half.to_le_bytes());
    }
    let mut section = held;
    section.direct_placement = MoverPayloadPlacement::Streamed;
    section.visibility.clear();
    section.own_tiles.clear();
    (section, vec![(0, direct, Vec::new())])
}

/// AC 55 (P62), and AC 4's equal frame work on a mover level: a streamed
/// level's id-57 tables hold the whole payload from load. Over drains that
/// install a cluster with a pooled cell, evict it and install it again, no
/// drain creates, grows or copies a table (each stays the buffer and size
/// the load made), the install places in the drain that offers it, and the
/// frame thread stages and reads no byte of it: the stream thread builds
/// the cell's words, which equal the whole-load table's.
#[test]
fn id_57_tables_hold_the_whole_payload_from_load_and_no_drain_touches_them() {
    use crate::render::uploads::work_counters::{self, StreamWork};
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("id_57_tables_hold_the_whole_payload_from_load_and_no_drain_touches_them")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut resident =
        UploadOrderSh::with_static_direct_compose_and_channel(&device, &raw, &channel());
    resident.payload_fill = FILL;
    resident.drain(&device, &queue, 0);
    let expected = resident.sh.mover_channel.resident_cell_words(&device, &raw)[0][&0].clone();

    let (section, rows) = streamed_channel();
    let mut fixture =
        UploadOrderSh::with_static_direct_compose_and_channel(&device, &raw, &section);
    fixture.payload_fill = FILL;
    fixture.mover_rows = rows;
    let tables = fixture.sh.mover_channel.table_buffers();
    let sizes = tables.clone().map(|table| table.size());
    let (whole, live) = fixture.sh.mover_channel.pool_bytes();
    assert_eq!(
        (whole, live),
        (expected.len() as u64 * 4, 0),
        "the pool holds the whole payload at load, nothing resident"
    );
    let unchanged = |fixture: &UploadOrderSh, when: &str| {
        let now = fixture.sh.mover_channel.table_buffers();
        assert!(
            now[0] == tables[0] && now[1] == tables[1],
            "{when}: no table was replaced"
        );
        assert_eq!(
            now.map(|table| table.size()),
            sizes,
            "{when}: no table grew"
        );
        assert_eq!(fixture.sh.mover_channel.pool_bytes().0, whole, "{when}");
    };

    let _ = work_counters::take();
    let outcome = fixture.drain_many(&device, &queue, &[0]).unwrap();
    let frame = work_counters::take();
    assert_eq!(outcome.placed, [0], "placed in the drain that offers it");
    assert_eq!(
        frame,
        StreamWork::default(),
        "no frame byte work for its cells"
    );
    assert_eq!(fixture.growth_events(), 0);
    unchanged(&fixture, "install");
    let words = fixture.sh.mover_channel.resident_cell_words(&device, &raw);
    assert_eq!(words[0].get(&0), Some(&expected), "the whole load's words");
    assert_eq!(fixture.sh.mover_channel.pool_bytes().1, whole);

    let outcome = fixture
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                target_remove: vec![0],
                evictions: vec![0],
                ..ShDrainBatch::default()
            },
            &[],
        )
        .unwrap();
    assert_eq!(outcome.evicted, [0]);
    unchanged(&fixture, "eviction");
    assert!(
        fixture.sh.mover_channel.resident_cell_words(&device, &raw)[0].is_empty(),
        "the cell reads not resident"
    );
    assert_eq!(fixture.sh.mover_channel.pool_bytes().1, 0);

    let outcome = fixture
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                target_add: vec![0],
                mandatory: vec![0],
                ..ShDrainBatch::default()
            },
            &[0],
        )
        .unwrap();
    assert_eq!(outcome.placed, [0]);
    unchanged(&fixture, "reinstall");
    let words = fixture.sh.mover_channel.resident_cell_words(&device, &raw);
    assert_eq!(words[0].get(&0), Some(&expected), "the same words again");
    eprintln!("[MoverChannelProof] id-57 tables whole from load, untouched by drains; GPU");
}

/// The Decision's frame-thread bound on id 57: a cluster whose id-57 row
/// carries N or 4N payload bytes places with the same frame-thread work:
/// no payload byte read or staged there, and the same placement records.
/// The content checks read every byte, the added 3N included, where the
/// chunk is decoded (`ShChunkChecks`, run here as a worker runs it), and
/// the verdict rides the chunk to placement.
#[test]
fn placement_reads_no_id_57_byte_on_the_frame_thread_at_n_and_4n() {
    use crate::render::sh_streaming::chunk_check::ShChunkChecks;
    use crate::render::uploads::work_counters::{self, StreamWork};
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("placement_reads_no_id_57_byte_on_the_frame_thread_at_n_and_4n")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut runs = Vec::new();
    for probes in [8, 32] {
        let (section, rows) = streamed(channel_of(probes));
        let payload = rows[0].1.len() as u64;
        let mut f = UploadOrderSh::with_static_direct_compose_and_channel(&device, &raw, &section);
        f.payload_fill = FILL;
        f.mover_rows = rows;
        let prepared = f.prepared(0);
        assert_eq!(
            prepared.verdict,
            postretro_level_loader::ShChunkVerdict::Valid
        );
        let checks = ShChunkChecks::for_level(&f.sh.mover_channel).expect("a streamed payload");
        let checked = {
            let _scope = work_counters::scope();
            let _ = work_counters::take();
            checks.check(&prepared.chunk);
            work_counters::take().payload_bytes_read
        };
        assert!(checked >= payload, "the checks read the whole row");

        let _ = work_counters::take();
        let outcome = f.drain_many(&device, &queue, &[0]).unwrap();
        let frame = work_counters::take();
        assert_eq!(outcome.placed, [0], "{probes} probes: placed");
        assert_eq!(
            frame,
            StreamWork::default(),
            "{probes} probes: no frame byte work"
        );
        runs.push((payload, checked, f.state.last_drain_work));
    }
    let [
        (small, small_checked, small_work),
        (large, large_checked, large_work),
    ] = runs[..]
    else {
        unreachable!()
    };
    assert_eq!(large, 4 * small, "N and 4N id-57 bytes");
    assert_eq!(
        large_checked - small_checked,
        large - small,
        "the checks read every added id-57 byte (the borrowed id-41 rows stay fixed)"
    );
    assert_eq!(small_work, large_work, "the same placement records");
    eprintln!(
        "[MoverChannelProof] id-57 rows of {small} and {large} B: checks read {small_checked} and {large_checked} B off the frame thread, placement read none; GPU"
    );
}

/// A chunk the decode workers' checks refused is refused at placement in
/// the drain that admits it, as a malformed row always was: nothing
/// installs and no cell is resident. A chunk handed in with no verdict on a
/// level whose id-57 cells need one breaks the drain's contract. Either
/// fails as its placement opens: it holds no placement and takes no
/// placement or eviction record.
#[test]
fn placement_refuses_from_the_decode_workers_verdict() {
    use postretro_level_loader::ShChunkVerdict;
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("placement_refuses_from_the_decode_workers_verdict")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut held = channel();
    held.own_tiles[3] = 0x7e00;
    let (section, rows) = streamed(held);
    let mut f = UploadOrderSh::with_static_direct_compose_and_channel(&device, &raw, &section);
    f.payload_fill = FILL;
    f.mover_rows = rows;
    let mut prepared = f.prepared(0);
    let ShChunkVerdict::Refused(reason) = &prepared.verdict else {
        panic!(
            "the workers' checks refuse a non-finite own tile: {:?}",
            prepared.verdict
        );
    };
    assert!(reason.contains("non-finite"), "{reason}");
    let drain = |f: &mut UploadOrderSh, prepared| {
        f.state.drain(
            &device,
            &queue,
            &mut f.sh,
            &f.weights,
            ShDrainBatch {
                generation: f.state.generation,
                content_tag: f.state.content_tag,
                mandatory: vec![0],
                ready: vec![prepared],
                ..ShDrainBatch::default()
            },
        )
    };
    let again = f.prepared(0);
    let error = drain(&mut f, again).expect_err("refused from its verdict");
    assert!(
        matches!(
            error,
            ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "MoverProbeChannel (id 57) cell is malformed or incomplete",
            }
        ),
        "{error:?}"
    );
    assert!(f.state.installed.is_empty(), "nothing installs");
    assert_eq!(f.sh.mover_channel.pool_bytes().1, 0, "no cell is resident");
    let nothing_taken = |f: &UploadOrderSh| {
        assert!(f.state.open_placement.is_none(), "no placement held");
        let work = f.state.last_drain_work;
        let taken = [
            work.place_rows,
            work.place_patches,
            work.place_nodes,
            work.evict_walked,
        ];
        assert_eq!(taken, [0; 4], "failed as its placement opened: {work:?}");
    };
    nothing_taken(&f);

    prepared.verdict = ShChunkVerdict::Unchecked;
    let error = drain(&mut f, prepared).expect_err("no verdict");
    assert!(
        matches!(error, ShResidencyDrainError::InvalidBatch(_)),
        "{error:?}"
    );
    nothing_taken(&f);
}
