//! Source gates for the write streams: what the request builders and the
//! stream thread may name, where SH, lightmap and probe streaming record GPU
//! work, and that production lands bounded and never waits on the stream
//! thread.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Streaming frame bounds)

use crate::render::uploads::stream_landing::LandingPolicy;

fn source(path: &str) -> String {
    let full = format!("{}/src/render/{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&full).unwrap_or_else(|error| panic!("{full}: {error}"))
}

/// Production source of `path`: every line outside a `#[cfg(test)]` item.
fn production(path: &str) -> String {
    without_test_items(&source(path))
}

fn without_test_items(text: &str) -> String {
    let mut out = String::new();
    let mut skip_depth: Option<i32> = None;
    let mut depth = 0i32;
    let mut pending_test = false;
    let mut item_started = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if skip_depth.is_none() && trimmed.starts_with("#[cfg(test)]") {
            pending_test = true;
            item_started = false;
            continue;
        }
        let opens = line.matches('{').count() as i32;
        let closes = line.matches('}').count() as i32;
        if pending_test && skip_depth.is_none() {
            let first_line =
                !item_started && !trimmed.starts_with('#') && !trimmed.starts_with("//");
            item_started |= first_line;
            if opens > closes {
                // The test item's body.
                pending_test = false;
                skip_depth = Some(depth);
                depth += opens - closes;
            } else if trimmed.ends_with(';')
                || trimmed.ends_with('}')
                || (first_line && trimmed.ends_with(','))
            {
                // A test item, field or arm on one line ends here.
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

/// The production files under `dir`, or `dir` itself when it is a file, each
/// path relative to `src/render/` and joined by `/`.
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
        let parts: Vec<String> = path
            .strip_prefix(&root)
            .unwrap()
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        let relative = parts.join("/");
        let name = path.file_name().unwrap().to_string_lossy();
        let test_only = parts.iter().any(|part| part.contains("test"))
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

/// The app's production files, each path relative to its `src/`.
fn engine_files() -> Vec<(String, String)> {
    let root =
        std::path::PathBuf::from(format!("{}/../postretro/src/", env!("CARGO_MANIFEST_DIR")));
    let mut files = Vec::new();
    let mut stack = vec![root.clone()];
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
        if relative.ends_with(".rs") && !relative.contains("test") {
            files.push((relative, std::fs::read_to_string(&path).unwrap()));
        }
    }
    assert!(files.iter().any(|(path, _)| path == "capture/prepared.rs"));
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

/// P19 (AC 41): lightmap and probe stream requests are plain data and shared
/// handles: the wire batch each controller sends, the jobs and notes each
/// drain asks the stream for, and the files that build them name no wgpu
/// type. The stream thread never calls the queue: neither its module nor the
/// jobs it builds submits, names a queue, or writes a buffer or texture except
/// through the job's `uploads` recorder (a queue reached through a renamed
/// binding still shows as a bare `write_buffer(` or `write_texture(`).
#[test]
fn lightmap_and_probe_requests_name_no_wgpu_and_the_stream_never_calls_the_queue() {
    let level_loader = |path: &str| {
        let full = format!("{}/../level-loader/src/{path}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&full).unwrap_or_else(|error| panic!("{full}: {error}"))
    };
    let requests = [
        (
            "level-loader lightmap_stream/boundary.rs",
            level_loader("lightmap_stream/boundary.rs"),
        ),
        (
            "../lighting/lightmap/stream/install_job.rs",
            production("../lighting/lightmap/stream/install_job.rs"),
        ),
        (
            "../lighting/lightmap/stream/landing.rs",
            production("../lighting/lightmap/stream/landing.rs"),
        ),
        (
            "reflection_probe_streaming.rs",
            production("reflection_probe_streaming.rs"),
        ),
        (
            "reflection_probe_streaming/install_job.rs",
            production("reflection_probe_streaming/install_job.rs"),
        ),
        (
            "reflection_probe_streaming/landing.rs",
            production("reflection_probe_streaming/landing.rs"),
        ),
    ];
    // The scan reaches each request type.
    for (path, code) in [
        (
            "level-loader lightmap_stream/boundary.rs",
            "struct LightmapDrainBatch",
        ),
        (
            "../lighting/lightmap/stream/install_job.rs",
            "struct PlanJob",
        ),
        ("../lighting/lightmap/stream/landing.rs", "struct Asked"),
        (
            "reflection_probe_streaming.rs",
            "struct ReflectionProbeDrainBatch",
        ),
        (
            "reflection_probe_streaming/install_job.rs",
            "struct InstallJob",
        ),
        ("reflection_probe_streaming/landing.rs", "enum Asked"),
    ] {
        assert!(
            requests
                .iter()
                .any(|(file, text)| *file == path && text.contains(code)),
            "{path}: {code} is not scanned"
        );
    }
    for (path, text) in &requests {
        let named = needles_in(text, &["wgpu"]);
        assert!(named.is_empty(), "{path} names a wgpu type");
    }

    const QUEUE: [&str; 6] = [
        ".submit(",
        "Queue",
        "queue.",
        "queue(",
        "QueueWrites",
        "on_submitted_work_done",
    ];
    let mut stream_side = production_files("stream_thread");
    assert!(
        stream_side
            .iter()
            .any(|(path, _)| path == "stream_thread/thread.rs"),
        "the stream thread's module is scanned"
    );
    for job in [
        "../lighting/lightmap/stream/install_job.rs",
        "reflection_probe_streaming/install_job.rs",
    ] {
        stream_side.push((job.to_owned(), production(job)));
    }
    for (path, text) in &stream_side {
        let calls = needles_in(text, &QUEUE);
        assert!(calls.is_empty(), "{path} calls the queue: {calls:?}");
        let writes = writes_outside_uploads(text);
        assert!(
            writes.is_empty(),
            "{path} writes outside the uploads recorder: {writes:?}"
        );
    }
    // A write through a renamed queue binding is found; the jobs' own
    // `uploads` chain, split across lines, is not.
    assert_eq!(
        writes_outside_uploads("let q = &gpu.queue;\nq.write_buffer(&b, 0, &d);\n"),
        ["write_buffer("]
    );
    assert!(
        writes_outside_uploads("uploads\n    .write_texture(a, b)\n    .map_err(f)?;\n").is_empty()
    );
    assert!(writes_outside_uploads("self.uploads.write_buffer(&b, 0, &d);\n").is_empty());
    // A receiver that only ends in `uploads` is another binding.
    assert_eq!(
        writes_outside_uploads("gpu_uploads.write_buffer(&b, 0, &d);\n"),
        ["write_buffer("]
    );
    // The scan finds a queue call put on the stream thread.
    assert_eq!(
        needles_in(
            "let queue = &device.queue;\nqueue.submit([buffer]);\n",
            &QUEUE
        ),
        [".submit(", "queue."]
    );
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

/// What creates, fills or finishes an encoder, acquires staging, or submits.
const RECORDING: [&str; 11] = [
    "create_command_encoder",
    ".finish()",
    ".acquire(",
    "record_slice(",
    "record_reusing(",
    "submit_now(",
    ".submit(",
    ".submit_marked(",
    "copy_texture_to_texture(",
    "copy_buffer_to_buffer(",
    "copy_buffer_to_texture(",
];

/// What stages bytes, or starts a batch that does.
const STAGING: [&str; 5] = [
    "StagedUploads::",
    "begin_uploads(",
    ".write_buffer(",
    ".write_texture(",
    ".write_texture_mip(",
];

/// Each of `needles` a code line of `text` holds.
fn needles_in<'a>(text: &str, needles: &[&'a str]) -> Vec<&'a str> {
    needles
        .iter()
        .copied()
        .filter(|needle| {
            text.lines()
                .any(|line| !line.trim_start().starts_with("//") && line.contains(needle))
        })
        .collect()
}

/// The buffer and texture write calls in `text` whose receiver is not
/// `uploads` (or `self.uploads`), the job's staging recorder: every other
/// receiver, `gpu_uploads` among them, is a queue (or something that reaches
/// one) under a name the `QUEUE` needles cannot know.
fn writes_outside_uploads(text: &str) -> Vec<&'static str> {
    let code: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    ["write_buffer(", "write_texture(", "write_texture_mip("]
        .into_iter()
        .filter(|call| {
            code.match_indices(call).any(|(at, _)| {
                let receiver = code[..at].trim_end().strip_suffix('.');
                !receiver.is_some_and(is_uploads_receiver)
            })
        })
        .collect()
}

/// Whether the code before a call's `.` ends in the whole identifier
/// `uploads`, alone or as `self.uploads`.
fn is_uploads_receiver(before: &str) -> bool {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let Some(head) = before.trim_end().strip_suffix("uploads") else {
        return false;
    };
    match head.strip_suffix('.') {
        Some(owner) => owner
            .trim_end()
            .strip_suffix("self")
            .is_some_and(|rest| !rest.ends_with(is_ident)),
        None => !head.ends_with(is_ident),
    }
}

/// P1: nothing in lightmap or probe streaming records a copy, finishes an
/// encoder, acquires staging or submits, with no exception: a raw encoder put
/// back on the frame thread counts in no work counter, so only its source
/// shows it. Bytes are staged in three files alone:
/// - each stream's `install_job.rs`, whose jobs build on the stream thread;
/// - the probes' `pool.rs`, which holds an all-resident load's tiles and the
///   entries and freed rows a landing writes on the frame thread.
#[test]
fn lightmap_and_probe_streaming_record_nothing_and_stage_only_in_their_jobs() {
    let files: Vec<(String, String)> = [
        "../lighting/lightmap/stream.rs",
        "../lighting/lightmap/stream",
        "reflection_probe_streaming.rs",
        "reflection_probe_streaming",
        "reflection_probe_resources/pool.rs",
    ]
    .into_iter()
    .flat_map(|path| {
        let found = production_files(path);
        assert!(!found.is_empty(), "{path}: nothing to scan");
        found
    })
    .collect();
    // The scan reaches the code that plans, asks and lands, past each file's
    // test items.
    for (path, code) in [
        ("../lighting/lightmap/stream.rs", "impl Drop for"),
        ("../lighting/lightmap/stream/execute.rs", "fn record_drain("),
        ("../lighting/lightmap/stream/landing.rs", "fn request_plan("),
        ("reflection_probe_streaming.rs", "fn streamed_probes("),
        ("reflection_probe_streaming/landing.rs", "fn apply_landed("),
    ] {
        assert!(
            files
                .iter()
                .any(|(file, text)| file == path && text.contains(code)),
            "{path}: {code} is not scanned"
        );
    }

    let mut staging = Vec::new();
    for (path, text) in &files {
        let recording = needles_in(text, &RECORDING);
        assert!(recording.is_empty(), "{path}: {recording:?}");
        if !needles_in(text, &STAGING).is_empty() {
            staging.push(path.as_str());
        }
    }
    staging.sort_unstable();
    assert_eq!(
        staging,
        [
            "../lighting/lightmap/stream/install_job.rs",
            "reflection_probe_resources/pool.rs",
            "reflection_probe_streaming/install_job.rs",
        ]
    );

    // The same scan finds the stream thread's own recording, and a copy
    // recorded right after a test-only field and item.
    let thread = needles_in(&production("stream_thread/thread.rs"), &RECORDING);
    assert_eq!(
        thread,
        ["create_command_encoder", ".finish()", "record_slice("]
    );
    let put_back = without_test_items(
        "Self {\n    #[cfg(test)]\n    fail: false,\n};\n#[cfg(test)]\nfn hook() {\n    \
         one();\n}\nlet mut encoder = device.create_command_encoder(&desc);\n\
         encoder.copy_texture_to_texture(a, b, size);\nqueue.submit([encoder.finish()]);\n",
    );
    assert_eq!(
        needles_in(&put_back, &RECORDING),
        [
            "create_command_encoder",
            ".finish()",
            ".submit(",
            "copy_texture_to_texture(",
        ]
    );
}

/// Rulings 2, 5, 8 and AC 45 (P58): production lands Bounded and never
/// waits, a growth included: no growth flush lands what is out, and a
/// growth's size and generation are waited for only under a model test's
/// fixed count. Only a capture frame sets another landing, and says which.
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
    let mut unlimited = Vec::new();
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
                if line.contains("limits_off =") {
                    unlimited.push(path.clone());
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
        ["sh_streaming.rs"],
        "only a capture frame's landing sets one"
    );
    assert_eq!(unlimited, ["sh_streaming.rs"], "one place lifts the limits");
    let setter = production("sh_streaming.rs");
    let setter = setter
        .split("fn set_capture_landing(")
        .nth(1)
        .and_then(|rest| rest.split("\n    }\n").next())
        .expect("the capture setter");
    assert!(
        setter.contains("ShLanding::Whole => LandingPolicy::Synchronous")
            && setter.contains("ShLanding::AsPlay => LandingPolicy::BUILD_DEFAULT"),
        "a capture frame lands as play by the policy play is created with: {setter}"
    );
    for (path, text) in engine_files() {
        assert!(
            !text.contains("set_capture_sh_landing(")
                || path.starts_with("capture/")
                || path.starts_with("observability/capture_run/"),
            "{path}: only capture lands synchronously"
        );
    }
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
