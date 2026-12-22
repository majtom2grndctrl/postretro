// The lifecycle classes the upload drift gate holds each scanned site to:
// the functions that own a direct write or submission, and the violations
// an unowned site reads as. Split from `scanner.rs`, which finds the sites.
// See: context/plans/done/per-frame-upload-batching, AC 2/7/18

use super::scanner::{QUEUE_WRITES, Receiver, Site};

// These are lifecycle contracts, not a second site list: each discovered raw
// write must be owned by one of these functions, irrespective of line/count.
pub(super) fn direct_class(site: &Site) -> Option<&'static str> {
    match (
        site.path.as_str(),
        site.owner.as_str(),
        site.function.as_str(),
    ) {
        ("render/uploads/mod.rs", "UploadQueue", "direct_write_buffer")
            if site.receiver == Receiver::RawQueue && site.method == "write_buffer" =>
        {
            Some("guarded chokepoint")
        }
        ("render/uploads/mod.rs", "UploadQueue", "write_buffer")
            if site.receiver == Receiver::UploadQueue && site.method == "direct_write_buffer" =>
        {
            Some("guarded chokepoint")
        }
        // The texture twin of `write_buffer`, at any mip: direct only while
        // staging is disabled (boot and installs), staged otherwise.
        ("render/uploads/mod.rs", "UploadQueue", "write_texture_mip")
            if site.receiver == Receiver::RawQueue && site.method == "write_texture" =>
        {
            Some("guarded chokepoint")
        }
        // The upload thread's own queue timeline: it submits each job's staged
        // writes before handing the job's result back.
        ("render/upload_thread.rs", "", "flush_staged_writes")
            if site.receiver == Receiver::RawQueue && site.method == "submit" =>
        {
            Some("off-main upload flush")
        }
        // Off-main level-build writes: the upload thread's metered writer
        // stages each write on its raw queue and submits in bounded batches
        // through `flush_staged_writes`. Its callers stay classified below.
        ("render/upload_thread.rs", "ChunkedWrites", "write_buffer" | "write_texture")
            if site.receiver == Receiver::RawQueue && site.method != "submit" =>
        {
            Some("off-main build write (metered, chunked submits)")
        }
        // The main thread's install writes: the raw queue implementing the
        // same router, writing at once (the frame's submit carries them).
        ("render/queue_writes.rs", "Queue", "write_buffer" | "write_texture")
            if site.receiver == Receiver::RawQueue && site.method != "submit" =>
        {
            Some("install write routing (direct)")
        }
        // A `test-seams` fault for the app's failure tests: one deliberately
        // invalid build write (past a buffer's end) through the upload
        // thread's metered writer, compiled only with that feature.
        ("render/level_build.rs", "", "write_past_buffer_end")
            if site.receiver == Receiver::Named(QUEUE_WRITES.into())
                && site.method == "write_buffer" =>
        {
            Some("test-seams fault (off-main build write)")
        }
        (
            "render/loaded_texture/upload.rs",
            "",
            "upload_texture_data" | "upload_texture_array_data",
        ) => Some("load"),
        ("render/sh_atlas.rs", "", "upload_depth_moment_texture") => Some("load"),
        ("render/sh_depth_tiles.rs", "ShDepthTiles", "new") => Some("load"),
        ("render/sdf_atlas.rs", "SdfAtlasResources", "new") => Some("load"),
        ("render/smoke.rs", "", "create_sprite_placeholder_array") => Some("load"),
        ("render/smoke.rs", "SmokePass", "upload_sprite_asset") => Some("install"),
        ("render/ui/mod.rs", "", "upload_ui_texture") => Some("load"),
        ("render/mesh_pass/frame_upload.rs", "MeshPass", "upload_identity_palette") => {
            Some("install")
        }
        ("render/fluid_surface/install.rs", "InstalledFluidSurfaces", "set_drift") => {
            Some("install/commit/tuning refresh (drift re-resolve; never batched)")
        }
        ("lighting/lightmap/pool.rs", "", "upload_static_pool") => Some("install"),
        // A streamed SH pool's first generation is created in the state a
        // session clear leaves: its tiled probes' moment texels, written at
        // load in the set build (upload thread).
        ("render/sh_streaming/gpu/setup.rs", "", "write_clean_moments")
            if site.receiver == Receiver::Named(QUEUE_WRITES.into()) =>
        {
            Some("load (clean first generation)")
        }
        // A growing lightmap pool's layers no slice copies, zeroed by an
        // upload-thread job through its metered writer, a bounded count a
        // drain, before the generation is offered to the frame thread.
        ("lighting/lightmap/stream/textures.rs", "PoolTextures", "zero_layers")
            if site.receiver == Receiver::Named(QUEUE_WRITES.into())
                && site.method == "write_texture" =>
        {
            Some("off-main growth zeroing (upload thread, metered)")
        }
        // A growing SH generation's every dense layer and sparse range,
        // zeroed by upload-thread jobs through their metered writer, at most
        // the zero bound a job, before the generation reaches the frame
        // thread (`sh_streaming/growth/lane.rs`).
        ("render/sh_streaming/gpu/growth/generation.rs", "ZeroItem", "zero")
            if site.receiver == Receiver::Named(QUEUE_WRITES.into()) =>
        {
            Some("off-main growth zeroing (upload thread, metered)")
        }
        // A probe pool's install and eviction writes, issued through the
        // caller's writer: tiles, a slot's row and a probe's map entry on the
        // raw queue at level install; an entry or a freed row alone on the
        // frame writer (`UploadQueue`, staged) where a streamed batch lands.
        (
            "render/reflection_probe_resources/pool.rs",
            "ProbePool",
            "issue" | "issue_frame_write" | "write_entry" | "write_tiles",
        ) if site.receiver == Receiver::Named(QUEUE_WRITES.into()) => {
            Some("install or probe landing (probe pool install/evict, plan order)")
        }
        ("render/direct_sh_resources.rs", "DirectShResources", "enable_streamed_atlas") => {
            Some("install (has_direct guards growth)")
        }
        ("render/splash_pass.rs", "BootSplashPass", "install_logo" | "encode") => {
            Some("boot splash")
        }
        (
            "render/sh_streaming/gpu/upload/probe_words.rs",
            "StreamingGpuPools",
            "upload_compose_words",
        ) => Some("drain-internal"),
        (
            "render/sh_streaming/gpu/indirect/runtime.rs",
            "StreamingIndirectCompose",
            "clear_all_row_pairs",
        ) => Some("drain-internal"),
        (
            "render/sh_streaming/direct_compose/sparse.rs",
            "StreamingSparseBuffers",
            "clear_all_row_pairs",
        ) => Some("drain-internal"),
        _ => None,
    }
}

pub(super) fn violations(sites: &[Site]) -> Vec<String> {
    let mut errors = Vec::new();
    for site in sites {
        if site.receiver == Receiver::Unknown {
            errors.push(format!("unresolved upload receiver: {}", site.location()));
            continue;
        }
        if site.method == "submit" {
            // Queues a job on the renderer's upload thread; not a GPU submission.
            if site.receiver == Receiver::Named("UploadThread".into()) {
                continue;
            }
            if site.receiver == Receiver::RawQueue
                && !(site.path == "render/uploads/mod.rs"
                    && site.owner == "UploadQueue"
                    && site.function == "submit")
                && direct_class(site).is_none()
            {
                errors.push(format!(
                    "raw submission bypasses upload boundary: {}",
                    site.location()
                ));
            }
            if !matches!(
                site.receiver,
                Receiver::RawQueue | Receiver::UploadQueue | Receiver::StagedUploads
            ) {
                errors.push(format!(
                    "unexpected submission receiver: {}",
                    site.location()
                ));
            }
        } else if site.receiver == Receiver::RawQueue
            || site.receiver == Receiver::Named(QUEUE_WRITES.into())
            || site.method == "direct_write_buffer"
        {
            if direct_class(site).is_none() {
                errors.push(format!(
                    "unclassified direct write (per-frame writers must stage): {}",
                    site.location()
                ));
            }
        } else if site.receiver != Receiver::UploadQueue && site.receiver != Receiver::StagedUploads
        {
            errors.push(format!("unexpected upload receiver: {}", site.location()));
        }
    }
    errors
}
