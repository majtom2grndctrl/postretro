// Source-derived gate: no thread but the frame's zero-fills a whole staging buffer in one call, and none finishes an encoder of its own making. wgpu does both under a lock that presenting a frame waits for.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads), §4 (Streaming frame bounds, Writes)

use super::gpu_create_gate::uses;
use super::scanner::{Source, load_sources};
use std::path::Path;

/// Where the at-once fill is defined, and the pool that may ask for it.
const FILL_OWNERS: [&str; 2] = ["render/mapped_staging.rs", "render/uploads/staging_pool.rs"];

/// The one pool the frame thread alone owns: `UploadQueue`'s.
const FRAME_POOL_OWNER: &str = "render/uploads/mod.rs";

/// Every file that makes a command encoder. Background threads record through
/// the first, which bounds what one finish encodes; the rest run on the frame
/// thread.
const ENCODER_MAKERS: [&str; 11] = [
    "render/copy_encoders.rs",
    "render/renderer_capture.rs",
    "render/renderer_debug_ui.rs",
    "render/renderer_render_frame.rs",
    "render/renderer_shadow_passes.rs",
    "render/renderer_splash.rs",
    "render/renderer_timed_frame.rs",
    "render/renderer_world_less_capture.rs",
    "render/sh_streaming/gpu/growth/whole.rs",
    "render/sh_streaming/gpu/pool_readback_test_support.rs",
    "render/uploads/mod.rs",
];

fn at_once(name: &str) -> bool {
    matches!(name, "AtOnceOnTheFrameThread" | "on_the_frame_thread")
}

fn makes_encoder(name: &str) -> bool {
    name == "create_command_encoder"
}

/// Uses of the at-once fill outside its owners.
fn strays(sources: &[Source]) -> Vec<String> {
    let mut found = uses(sources, at_once);
    found.retain(|site| match site.method.as_str() {
        "on_the_frame_thread" => site.path != FRAME_POOL_OWNER,
        _ => !FILL_OWNERS.contains(&site.path.as_str()),
    });
    found.iter().map(ToString::to_string).collect()
}

fn makers(sources: &[Source]) -> Vec<String> {
    let mut files: Vec<String> = uses(sources, makes_encoder)
        .into_iter()
        .map(|site| site.path)
        .collect();
    files.sort_unstable();
    files.dedup();
    files
}

fn sources() -> Vec<Source> {
    load_sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

#[test]
fn only_the_frame_threads_pool_fills_a_new_buffer_at_once() {
    let sources = sources();
    let found = strays(&sources);
    assert!(
        found.is_empty(),
        "a thread that may not present must fill in pieces:\n{}",
        found.join("\n")
    );
    let pools = uses(&sources, |name| name == "on_the_frame_thread");
    assert_eq!(pools.len(), 1, "one pool, the frame's: {pools:?}");
}

#[test]
fn background_threads_record_only_through_bounded_encoders() {
    assert_eq!(
        makers(&sources()),
        ENCODER_MAKERS,
        "off the frame thread, record through `CopyEncoders`"
    );
}

#[test]
fn the_gate_finds_a_fill_and_an_encoder_put_on_a_background_thread() {
    let fixture = |path: &str, text: &str| {
        vec![Source {
            path: path.into(),
            syntax: syn::parse_file(text).unwrap(),
        }]
    };
    let fill = "fn make(d: &GpuDevice) {
        new_mapped_staging(d, label, size, FirstFill::AtOnceOnTheFrameThread);
        let pool = StagingPool::new(d).on_the_frame_thread();
    }";
    assert_eq!(strays(&fixture("render/growth_lane.rs", fill)).len(), 2);
    let pieces =
        "fn make(d: &GpuDevice) { new_mapped_staging(d, label, size, FirstFill::InPieces); }";
    assert!(strays(&fixture("render/growth_lane.rs", pieces)).is_empty());
    let encoder =
        "fn build(d: &GpuDevice) { let e = d.create_command_encoder(&desc); e.finish(); }";
    assert_eq!(
        makers(&fixture("render/stream_thread/thread.rs", encoder)),
        ["render/stream_thread/thread.rs"]
    );
}
