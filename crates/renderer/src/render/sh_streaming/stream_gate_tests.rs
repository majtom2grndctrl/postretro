//! Source gates for the SH write stream: what the request builders and the
//! stream thread may name, where SH streaming records GPU work, and that
//! production lands bounded and never waits on the stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use crate::render::uploads::stream_landing::LandingPolicy;

fn source(path: &str) -> String {
    let full = format!("{}/src/render/{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&full).unwrap_or_else(|error| panic!("{full}: {error}"))
}

/// Production source of `path`: everything before its first `#[cfg(test)]`
/// module, and with no `#[cfg(test)]` item.
fn production(path: &str) -> String {
    let text = source(path);
    let mut out = String::new();
    let mut skip_depth: Option<i32> = None;
    let mut depth = 0i32;
    let mut pending_test = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if skip_depth.is_none() && trimmed.starts_with("#[cfg(test)]") {
            pending_test = true;
            continue;
        }
        let opens = line.matches('{').count() as i32;
        let closes = line.matches('}').count() as i32;
        if pending_test && skip_depth.is_none() {
            if opens > closes {
                // The test item's body.
                pending_test = false;
                skip_depth = Some(depth);
                depth += opens - closes;
            } else if trimmed.ends_with(';') || trimmed.ends_with('}') {
                // A test item on one line ends here.
                pending_test = false;
            }
            // Its attributes and signature lines are skipped too.
            continue;
        }
        depth += opens - closes;
        if let Some(start) = skip_depth {
            if depth <= start {
                skip_depth = None;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn production_files(dir: &str) -> Vec<(String, String)> {
    let root = format!("{}/src/render/", env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    let mut stack = vec![std::path::PathBuf::from(format!("{root}{dir}"))];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            stack.extend(
                std::fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            continue;
        }
        let relative = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let name = path.file_name().unwrap().to_string_lossy();
        let test_only = name.contains("test")
            || name.contains("fixture")
            || name.contains("measurement")
            || name.contains("oracle")
            || name.contains("support");
        if relative.ends_with(".rs") && !test_only {
            files.push((relative.clone(), production(&relative)));
        }
    }
    files.sort();
    files
}

/// AC 24: the code that builds a request names no wgpu type, and the stream
/// thread's module never submits and imports nothing from SH streaming.
#[test]
fn request_builders_name_no_wgpu_and_the_stream_thread_never_submits() {
    assert!(
        !source("sh_streaming/requests.rs").contains("wgpu"),
        "requests.rs names a wgpu type"
    );
    for (path, text) in production_files("stream_thread") {
        assert!(!text.contains(".submit("), "{path} submits");
        assert!(
            !text.contains("sh_streaming"),
            "{path} imports SH streaming"
        );
    }
}

/// AC 4 and AC 48: within SH streaming, encoders are created and finished and
/// staging acquired only by capture's synchronous whole growth (and the
/// stream thread, which lives outside it); every other byte, a growth's
/// slices included, goes through the stream. The mover
/// channel records nothing: its tables hold the whole payload from load and
/// never grow (AC 55).
#[test]
fn sh_streaming_records_and_finishes_encoders_only_for_growth() {
    for (path, text) in production_files("sh_streaming") {
        if path == "sh_streaming/gpu/growth/whole.rs" {
            continue;
        }
        for needle in [
            "create_command_encoder",
            ".finish()",
            ".acquire(",
            "record_slice(",
            "record_reusing(",
            "submit_now(",
        ] {
            let hits = text
                .lines()
                .filter(|line| line.contains(needle) && !line.contains("debug_set"))
                .count();
            assert_eq!(hits, 0, "{path}: {needle}");
        }
    }
    for (path, text) in production_files("mover_channel") {
        for needle in [
            "create_command_encoder",
            "copy_buffer_to_buffer",
            ".submit(",
        ] {
            assert!(!text.contains(needle), "{path}: {needle}");
        }
    }
}

/// Rulings 2, 5, 8 and AC 45 (P58): production lands Bounded and never
/// waits, a growth included: no growth flush lands what is out, and a
/// growth's size and generation are waited for only under a model test's
/// fixed count. Only capture sets the synchronous landing.
#[test]
fn production_lands_bounded_and_never_waits() {
    assert_eq!(LandingPolicy::BUILD_DEFAULT, LandingPolicy::Synchronous);
    let landing = source("uploads/stream_landing.rs");
    let start = landing.find("const BUILD_DEFAULT").expect("the default");
    let body = &landing[start..start + landing[start..].find(';').unwrap()];
    assert!(
        body.contains("if cfg!(test)")
            && body.contains("Self::Bounded")
            && !body.contains("feature"),
        "the default is Bounded outside the renderer's unit tests, whatever the features: {body}"
    );
    let mut setters = Vec::new();
    let mut flushes = Vec::new();
    for dir in ["sh_streaming", ""] {
        let files = if dir.is_empty() {
            [
                "sh_streaming.rs",
                "renderer_capture.rs",
                "renderer_render_frame.rs",
            ]
            .into_iter()
            .map(|path| (path.to_owned(), production(path)))
            .collect()
        } else {
            production_files(dir)
        };
        for (path, text) in files {
            for line in text.lines() {
                if line.contains("set_landing_policy(") && !line.contains("fn set_landing_policy") {
                    setters.push(path.clone());
                }
                if line.contains("land_sh_synchronously(") && !line.contains("fn land_sh") {
                    setters.push(format!("{path} (capture)"));
                }
                if line.contains(".flush_stream(") {
                    flushes.push(path.clone());
                }
            }
        }
    }
    setters.sort();
    assert_eq!(
        setters,
        [
            "renderer_capture.rs (capture)",
            "renderer_capture.rs (capture)",
            "sh_streaming.rs"
        ],
        "only capture lands synchronously"
    );
    assert!(
        flushes.is_empty(),
        "no production flush lands what is out: {flushes:?}"
    );
    // The growth's waits: each under a fixed count's due drain only.
    let mut growth_waits = 0;
    for (path, text) in production_files("sh_streaming") {
        if !path.contains("growth") {
            continue;
        }
        for line in text.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            if line.contains(".recv()") || line.contains(".settle()") {
                let waits_in_lane =
                    path.ends_with("growth/lane.rs") || path.ends_with("growth/ledger.rs");
                assert!(
                    waits_in_lane || trimmed.starts_with("Some(true) =>"),
                    "{path}: a growth waits outside a fixed count's due drain: {line}"
                );
                growth_waits += usize::from(!waits_in_lane);
            }
        }
    }
    assert_eq!(
        growth_waits, 2,
        "the size's and the generation's fixed-count waits"
    );
}

/// AC 4 and AC 24 (install half): placement reads payload headers only and
/// stages nothing. Only the stream thread's install build parses tile
/// bodies, the id-57 cells' borrowed terms included (placement checks them
/// in the chunk's bytes, `parse_sparse_row_views`); nothing outside the
/// stream's jobs starts a staged batch, a replacement clear included; and the
/// install request is plain data.
#[test]
fn placement_parses_no_tile_body_and_stages_nothing() {
    let mut body_parsers = Vec::new();
    let mut batch_starts = Vec::new();
    for (path, text) in production_files("sh_streaming") {
        for line in text.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") || trimmed.starts_with("use ") {
                continue;
            }
            if (line.contains("parse_sparse_rows(") || line.contains("collect_sparse_rows("))
                && !line.contains("fn parse_sparse_rows")
                && !line.contains("fn collect_sparse_rows")
            {
                body_parsers.push(path.clone());
            }
            if line.contains("begin_uploads(") && !line.contains("fn begin_uploads") {
                batch_starts.push(path.clone());
            }
        }
    }
    body_parsers.sort();
    body_parsers.dedup();
    assert_eq!(
        body_parsers,
        ["sh_streaming/gpu/install_job.rs"],
        "only the stream build reads tile bodies"
    );
    assert!(
        batch_starts.is_empty(),
        "frame-packed batches: {batch_starts:?}"
    );
    let requests = source("sh_streaming/requests.rs");
    assert!(requests.contains("pub(super) struct InstallRequest"));
    assert!(!requests.contains("wgpu"));
}
