//! Span packing regressions: coalescing, gap bridging and the G channel.

use super::span_packing::*;
use super::*;
use postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences;

#[test]
fn depth_moment_updates_coalesce_rows_and_keep_last_duplicate() {
    // Regression: one eight-byte Metal write per promoted probe stalled the next frame.
    let words = [
        0x0002_0001,
        0x0004_0003,
        0,
        0x0006_0005,
        0x0008_0007,
        0,
        0,
        0,
    ];
    let spans = pack_moment_upload_spans(
        &words,
        &[
            (1, 10, 11),
            (0, 20, 21),
            (1, 30, 31),
            (3, 40, 41),
            (4, 50, 51),
        ],
        [4, 2, 1],
        &ProbeDepthTileReferences::default(),
    )
    .unwrap();
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[0].origin, wgpu::Origin3d { x: 0, y: 0, z: 0 });
    assert_eq!(spans[0].bytes.len(), 16);
    assert_eq!(
        &spans[0].bytes[8..16],
        &[30u16, 31, 3, 4]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    );
    assert_eq!(spans[1].origin, wgpu::Origin3d { x: 3, y: 0, z: 0 });
    assert_eq!(spans[2].origin, wgpu::Origin3d { x: 0, y: 1, z: 0 });
    assert_eq!(spans[2].bytes.len(), 8);
}

#[test]
fn depth_moment_texels_take_g_from_the_tile_table_and_keep_r() {
    use postretro_level_format::probe_depth_tiles::{
        MomentSecondChannel, PROBE_DEPTH_TILE_TEXELS, ProbeDepthTilesSection,
        decode_moment_second_channel,
    };
    let references = ProbeDepthTileReferences::from_section(
        Some(&ProbeDepthTilesSection {
            probe_indices: vec![1],
            texels: vec![[0, 0]; PROBE_DEPTH_TILE_TEXELS],
        }),
        0,
    );
    let words = [0x24, 0x44, 0];
    let spans = pack_moment_upload_spans(
        &words,
        &[(0, 0x3c00, 0x4000), (1, 0x3e00, 0x4200), (2, 0, 0)],
        [3, 1, 1],
        &references,
    )
    .unwrap();
    let halves: Vec<u16> = spans[0]
        .bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&half| u16::from_le_bytes(half))
        .collect();
    assert_eq!(halves[0..4], [0x3c00, 0x4000, 0x24, 0], "untiled");
    assert_eq!(halves[4], 0x3e00, "a tiled probe's R stays E[d]");
    assert_eq!(
        decode_moment_second_channel(halves[5]),
        MomentSecondChannel::Tile(0)
    );
    assert_eq!(halves[6..8], [0x44, 0]);
    assert_eq!(halves[8..12], [0, 0, 0, 0], "an invalid untiled texel");
}

#[test]
fn depth_moment_rows_of_equal_extent_stack_into_one_region() {
    // Regression: one copy per probe row made promotion cost scale with
    // a cluster's row count.
    let grid = [4, 3, 2];
    let words = vec![0; 24];
    // Rows y=0..2 of x=1..3 in slice z=0, then x=1..3 at y=1 in z=1, then
    // a narrower row that cannot join.
    let mut updates = Vec::new();
    for y in 0..2 {
        for x in 1..3 {
            updates.push((x + y * 4, 1, 2));
        }
    }
    updates.extend([(1 + 4 + 12, 3, 4), (2 + 4 + 12, 3, 4), (1 + 8 + 12, 5, 6)]);
    let spans =
        pack_moment_upload_spans(&words, &updates, grid, &ProbeDepthTileReferences::default())
            .unwrap();
    assert_eq!(
        spans
            .iter()
            .map(|span| (span.origin, span.rows, span.bytes.len()))
            .collect::<Vec<_>>(),
        [
            (wgpu::Origin3d { x: 1, y: 0, z: 0 }, 2, 32),
            (wgpu::Origin3d { x: 1, y: 1, z: 1 }, 1, 16),
            (wgpu::Origin3d { x: 1, y: 2, z: 1 }, 1, 8),
        ]
    );
}

#[test]
fn sampled_word_uploads_scale_with_changed_probes() {
    // Regression: promotion uploaded the complete sampled-word mirror for a few probes.
    let mut words = vec![0; 4_096];
    words[2] = 0x0002_0001;
    words[3] = 0x0004_0003;
    words[1_024] = 0x0006_0005;
    let spans = pack_word_upload_spans(&words, [1_024, 2, 3, 1_024]).unwrap();

    assert_eq!(
        spans,
        [
            WordUploadSpan {
                dense_start: 2,
                bytes: u32_bytes(&[0x0002_0001, 0x0004_0003]),
            },
            WordUploadSpan {
                dense_start: 1_024,
                bytes: u32_bytes(&[0x0006_0005]),
            },
        ]
    );
    assert_eq!(spans.iter().map(|span| span.bytes.len()).sum::<usize>(), 12);
    assert!(spans.iter().map(|span| span.bytes.len()).sum::<usize>() < words.len() * 4);
}

#[test]
fn word_spans_bridge_short_gaps_from_the_mirror() {
    let mut words = vec![0; 4_096];
    words[10] = 0xa;
    words[11] = 0xb; // Unchanged, but inside a bridgeable gap.
    words[12] = 0xc;
    // One word past the longest bridgeable gap after index 12.
    let far = 13 + WORD_SPAN_MAX_GAP + 1;
    words[far as usize] = 0xd;
    let spans = pack_word_upload_spans(&words, [12, 10, far]).unwrap();
    assert_eq!(
        spans,
        [
            WordUploadSpan {
                dense_start: 10,
                bytes: u32_bytes(&[0xa, 0xb, 0xc]),
            },
            WordUploadSpan {
                dense_start: far,
                bytes: u32_bytes(&[0xd]),
            },
        ]
    );
}

#[test]
fn compose_word_uploads_cover_only_installed_or_evicted_dense_probes() {
    let mut words = vec![0; 4_096];
    words[1] = 0x1111_1111; // An unchanged resident probe.
    words[2] = 0x2222_2222;
    words[3] = 0x3333_3333;
    words[1_024] = 0x4444_4444;

    let installed = pack_word_upload_spans(&words, [1_024, 3, 2, 2]).unwrap();
    assert_eq!(
        installed,
        [
            WordUploadSpan {
                dense_start: 2,
                bytes: u32_bytes(&[words[2], words[3]]),
            },
            WordUploadSpan {
                dense_start: 1_024,
                bytes: u32_bytes(&[words[1_024]]),
            },
        ]
    );

    words[2] = 0;
    words[3] = 0;
    let evicted = pack_word_upload_spans(&words, [3, 2]).unwrap();
    assert_eq!(
        evicted,
        [WordUploadSpan {
            dense_start: 2,
            bytes: u32_bytes(&[0, 0]),
        }]
    );
    assert!(pack_word_upload_spans(&words, []).unwrap().is_empty());
    assert!(matches!(
        pack_word_upload_spans(&words, [words.len() as u32]),
        Err(ShResidencyDrainError::SlotOverflow)
    ));
}
