// Source-derived upload ownership and staging-mechanism gates.
// See: context/plans/done/per-frame-upload-batching, AC 2/7/18

mod classes;
mod gpu_create_gate;
mod scanner;
use classes::*;
use scanner::*;
use std::path::Path;

#[test]
fn renderer_direct_uploads_and_submissions_have_lifecycle_owners() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let sources = load_sources(&root);
    let (sites, _) = scan(&sources);
    assert!(
        !sites.is_empty(),
        "module scan must reach renderer upload sites"
    );
    for site in &sites {
        if site.method != "submit"
            && (site.receiver == Receiver::RawQueue
                || site.receiver == Receiver::Named(QUEUE_WRITES.into())
                || site.method == "direct_write_buffer")
        {
            println!(
                "{}: {}",
                direct_class(site).unwrap_or("UNCLASSIFIED"),
                site.location()
            );
        }
    }
    let errors = violations(&sites);
    assert!(
        errors.is_empty(),
        "upload ownership drift:\n{}",
        errors.join("\n")
    );
}

#[test]
fn renderer_maps_staging_only_in_the_frames_pool_and_the_upload_threads_blocks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (_, errors) = scan(&load_sources(&root));
    assert!(
        errors.is_empty(),
        "upload mechanism drift:\n{}",
        errors.join("\n")
    );
}

/// Every function of the renderer's that writes on the raw queue itself (not
/// through glyphon or egui, both the frame's), and the method: the raw
/// queue's own router, the frame writer's direct paths, and those that take
/// the queue the main thread alone holds.
const MAIN_THREAD_RAW_WRITES: [(&str, &str, &str, &str); 8] = [
    (
        "render/mesh_pass/frame_upload.rs",
        "MeshPass",
        "upload_identity_palette",
        "write_buffer",
    ),
    (
        "render/queue_writes.rs",
        "Queue",
        "write_buffer",
        "write_buffer",
    ),
    (
        "render/queue_writes.rs",
        "Queue",
        "write_texture",
        "write_texture",
    ),
    (
        "render/splash_pass.rs",
        "BootSplashPass",
        "encode",
        "write_buffer",
    ),
    (
        "render/splash_pass.rs",
        "BootSplashPass",
        "install_logo",
        "write_texture",
    ),
    ("render/ui/mod.rs", "", "upload_ui_texture", "write_texture"),
    (
        "render/uploads/mod.rs",
        "UploadQueue",
        "direct_write_buffer",
        "write_buffer",
    ),
    (
        "render/uploads/mod.rs",
        "UploadQueue",
        "write_texture_mip",
        "write_texture",
    ),
];

// A raw write on the upload thread stalls frames: a texture's holds wgpu's
// pending-writes lock, which every submit takes, while it allocates and
// copies, and a buffer's leaves staging for a frame's submit to free. So the
// raw-queue sites are the main thread's own, by name.
#[test]
fn raw_queue_writes_stay_on_the_main_thread() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (sites, _) = scan(&load_sources(&root));
    let mut raw: Vec<_> = sites
        .iter()
        .filter(|site| site.receiver == Receiver::RawQueue && site.method != "submit")
        .map(|site| {
            (
                site.path.as_str(),
                site.owner.as_str(),
                site.function.as_str(),
                site.method.as_str(),
            )
        })
        .collect();
    raw.sort_unstable();
    raw.dedup();
    assert_eq!(raw, MAIN_THREAD_RAW_WRITES);
}

// Regression: a write method passed as a value, not called, went unseen.
#[test]
fn drift_scanner_reports_write_methods_taken_as_values() {
    let (sites, mechanisms) = scan(&fixture(
        r#"
        fn copy(queue: &wgpu::Queue) {
            let write = wgpu::Queue::write_texture;
            each(queue, wgpu::Queue::write_buffer);
        }
        fn staged() { each(UploadQueue::write_buffer); }
        fn bare() { each(write_texture); }
        impl Writer { fn own(&self) { each(Self::write_buffer); } }
        fn qualified(queue: &wgpu::Queue) {
            each(<wgpu::Queue>::write_texture);
            <wgpu::Queue>::write_texture(queue, target, bytes, layout, size);
        }
    "#,
    ));
    assert_eq!(
        sites
            .iter()
            .map(|site| (site.method.as_str(), &site.receiver))
            .collect::<Vec<_>>(),
        vec![
            ("write_texture", &Receiver::RawQueue),
            ("write_buffer", &Receiver::RawQueue),
            ("write_buffer", &Receiver::UploadQueue),
            ("write_buffer", &Receiver::Named("Writer".into())),
            ("write_texture", &Receiver::RawQueue),
            ("write_texture", &Receiver::RawQueue),
        ]
    );
    assert_eq!(violations(&sites).len(), 5, "all but the frame writer's");
    assert!(mechanisms.is_empty());
}

#[test]
fn drift_scanner_admits_mapped_staging_only_in_its_owners() {
    let scan_at = |path: &str, usage: &str, mapped: &str| {
        let source = format!(
            "fn make(device: &GpuDevice) {{
                device.new_buffer(&wgpu::BufferDescriptor {{
                    usage: {usage},
                    mapped_at_creation: {mapped},
                    ..descriptor
                }});
            }}"
        );
        let sources = vec![Source {
            path: path.into(),
            syntax: syn::parse_file(&source).unwrap(),
        }];
        scan(&sources).1
    };
    let staging = "wgpu::BufferUsages::COPY_SRC | extra";
    for owner in STAGING_OWNERS {
        assert!(scan_at(owner, staging, "true").is_empty(), "{owner}");
    }
    let sibling = "render/upload_writes/zeroing.rs";
    for mapped in ["true", "should_map"] {
        assert_eq!(scan_at(sibling, staging, mapped).len(), 1, "{mapped}");
    }
    assert!(scan_at(sibling, staging, "false").is_empty());
    // wgpu stages what a buffer with no mappable usage was given mapped.
    let uniform = "wgpu::BufferUsages::UNIFORM";
    assert_eq!(scan_at(sibling, uniform, "true").len(), 1);
    let inherited = "fn make(device: &GpuDevice) {
        device.new_buffer(&wgpu::BufferDescriptor { usage, ..descriptor });
    }";
    assert_eq!(scan(&fixture(inherited)).1.len(), 1);
}

// Regression: staging filled at its creation named no mapping and went unseen.
#[test]
fn drift_scanner_reports_a_buffer_created_with_contents_only_to_copy_out() {
    let mechanisms = |usage: &str| {
        let source = format!(
            "fn make(device: &GpuDevice) {{
                device.new_buffer_init(&wgpu::util::BufferInitDescriptor {{
                    label: None,
                    contents,
                    usage: {usage},
                }});
            }}"
        );
        scan(&fixture(&source)).1.len()
    };
    assert_eq!(mechanisms("wgpu::BufferUsages::COPY_SRC"), 1);
    let read_back = "wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC";
    assert_eq!(mechanisms(read_back), 0);
}

fn fixture(source: &str) -> Vec<Source> {
    vec![Source {
        path: "fixture.rs".into(),
        syntax: syn::parse_file(source).unwrap(),
    }]
}

#[test]
fn drift_scanner_distinguishes_typed_receivers_fields_aliases_and_raw_escape() {
    let (sites, _) = scan(&fixture(
        r#"
        struct Renderer { queue: UploadQueue }
        impl Renderer {
            fn frame(&self, staging: &mut StagedUploads) {
                let Self { queue, .. } = self;
                queue.write_buffer(target, 0, bytes);
                self.queue.submit(commands);
                staging.write_buffer(target, 0, bytes);
                let direct = self.queue.raw();
                direct.write_buffer(target, 0, bytes);
            }
        }
        fn raw(queue: &wgpu::Queue) { queue.submit(commands); }
    "#,
    ));
    assert_eq!(
        sites.iter().map(|site| &site.receiver).collect::<Vec<_>>(),
        vec![
            &Receiver::UploadQueue,
            &Receiver::UploadQueue,
            &Receiver::StagedUploads,
            &Receiver::RawQueue,
            &Receiver::RawQueue,
        ]
    );
    assert_eq!(
        violations(&sites).len(),
        2,
        "both raw escapes must fail while staged calls pass"
    );
}

#[test]
fn drift_scanner_skips_test_items_and_ignores_comments_and_strings() {
    let (sites, mechanisms) = scan(&fixture(
        r##"
        // raw.write_buffer(..); wgpu::util::StagingBelt
        const TEXT: &str = r#"queue.submit(); BufferUsages::MAP_WRITE"#;
        #[cfg(test)] mod tests { fn hidden(q: &wgpu::Queue) { q.submit(commands); } }
        #[cfg(all(test, feature = "dev-tools"))]
        fn hidden(q: &wgpu::Queue) { q.write_buffer(target, 0, bytes); }
        impl Renderer {
            #[cfg(test)] fn hidden(&self) { self.raw.submit(commands); }
        }
        fn expression_gate(q: &wgpu::Queue) {
            #[cfg(test)] { q.submit(commands); }
        }
        #[cfg(any(test, feature = "dev-tools"))]
        fn production(q: &wgpu::Queue) { q.write_buffer(target, 0, bytes); }
    "##,
    ));
    assert_eq!(
        sites.len(),
        1,
        "a feature-enabled production branch must still be scanned"
    );
    assert_eq!(sites[0].function, "production");
    assert!(mechanisms.is_empty());
}

#[test]
fn drift_scanner_follows_production_modules_and_excludes_test_only_files() {
    let root = std::env::temp_dir().join(format!(
        "postretro-upload-module-gate-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(root.join("nested")).unwrap();
    std::fs::write(
        root.join("lib.rs"),
        "mod nested; #[cfg(test)] mod missing_test_file;",
    )
    .unwrap();
    std::fs::write(
        root.join("nested.rs"),
        "mod leaf; #[cfg(test)] mod missing_test_file;",
    )
    .unwrap();
    std::fs::write(
        root.join("nested/leaf.rs"),
        "fn frame(queue: &wgpu::Queue) { queue.submit(commands); }",
    )
    .unwrap();
    let sources = load_sources(&root);
    std::fs::remove_dir_all(&root).unwrap();
    let (sites, _) = scan(&sources);
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].path, "nested/leaf.rs");
    assert_eq!(violations(&sites).len(), 1);
}

#[test]
fn drift_scanner_rejects_ufcs_and_macro_upload_escapes() {
    let (sites, mechanisms) = scan(&fixture(
        r#"
        fn raw(queue: &wgpu::Queue) {
            wgpu::Queue::write_buffer(queue, target, 0, bytes);
            wgpu::Queue::submit(queue, commands);
            opaque_macro!(queue.write_buffer(target, 0, bytes));
            opaque_macro!(wgpu::BufferUsages::MAP_WRITE);
        }
    "#,
    ));
    assert_eq!(violations(&sites).len(), 3);
    assert_eq!(mechanisms.len(), 1);
}

#[test]
fn drift_scanner_rejects_new_writers_unresolved_receivers_and_staging_mechanisms() {
    let (sites, mechanisms) = scan(&fixture(
        r#"
        fn frame(q: &wgpu::Queue) { q.write_buffer(target, 0, bytes); }
        fn untyped() { untracked.write_texture(target, bytes, layout, size); }
        fn staging() {
            let belt = wgpu::util::StagingBelt::new(1024);
            let usage = wgpu::BufferUsages::MAP_WRITE;
        }
    "#,
    ));
    assert_eq!(violations(&sites).len(), 2);
    assert_eq!(mechanisms.len(), 2);
}

// Regression: shadowing closure arguments inherited the outer staged queue type.
#[test]
fn drift_scanner_scopes_typed_and_untyped_closure_arguments() {
    let (sites, _) = scan(&fixture(
        r#"
        fn frame(queue: &UploadQueue) {
            let raw = |queue: &wgpu::Queue| {
                queue.write_buffer(target, 0, bytes);
                let nested = |queue: &mut StagedUploads| {
                    queue.write_buffer(target, 0, bytes);
                };
                queue.submit(commands);
            };
            let untyped = |queue| {
                let alias = queue;
                alias.write_buffer(target, 0, bytes);
                queue.submit(commands);
            };
            raw(queue.raw());
            untyped(queue.raw());
            queue.write_buffer(target, 0, bytes);
            queue.submit(commands);
        }
    "#,
    ));
    assert_eq!(
        sites.iter().map(|site| &site.receiver).collect::<Vec<_>>(),
        vec![
            &Receiver::RawQueue,
            &Receiver::StagedUploads,
            &Receiver::RawQueue,
            &Receiver::Unknown,
            &Receiver::Unknown,
            &Receiver::UploadQueue,
            &Receiver::UploadQueue,
        ]
    );
    assert_eq!(violations(&sites).len(), 4);
}

#[test]
fn drift_scanner_resolves_shadowed_closure_fields_and_aliases() {
    let (sites, _) = scan(&fixture(
        r#"
        struct Staged { queue: UploadQueue }
        struct Direct { queue: wgpu::Queue }
        fn frame(holder: &Staged) {
            let raw = |holder: &Direct| {
                let alias = &holder.queue;
                alias.write_buffer(target, 0, bytes);
                holder.queue.submit(commands);
            };
            let staged = |holder: &Staged| holder.queue.submit(commands);
            holder.queue.write_buffer(target, 0, bytes);
        }
    "#,
    ));
    assert_eq!(
        sites.iter().map(|site| &site.receiver).collect::<Vec<_>>(),
        vec![
            &Receiver::RawQueue,
            &Receiver::RawQueue,
            &Receiver::UploadQueue,
            &Receiver::UploadQueue,
        ]
    );
    assert_eq!(violations(&sites).len(), 2);
}

// Regression: untyped pattern shadows hid raw operations behind an outer UploadQueue.
#[test]
fn drift_scanner_rejects_pattern_shadows_and_restores_outer_scope() {
    for branch in [
        "match Some(queue.raw()) { Some(queue) => { WRITE; SUBMIT; }, _ => {} }",
        "match Some(queue.raw()) { Some(queue) if { SUBMIT; true } => { WRITE; }, _ => {} }",
        "for queue in [queue.raw()] { WRITE; SUBMIT; }",
        "for (queue, _) in [(queue.raw(), ())] { WRITE; SUBMIT; }",
        "if let Some(queue) = Some(queue.raw()) { WRITE; SUBMIT; }",
        "while let Some(queue) = Some(queue.raw()) { WRITE; SUBMIT; break; }",
        "match (queue.raw(), ()) { (queue, _) => { WRITE; SUBMIT; } }",
        "match [queue.raw()] { [queue] => { WRITE; SUBMIT; } }",
        "match Ok(queue.raw()) { Ok(queue) | Err(queue) => { WRITE; SUBMIT; } }",
        "match queue.raw() { queue @ _ => { WRITE; SUBMIT; } }",
        "match holder { Holder { queue } => { WRITE; SUBMIT; } }",
    ] {
        let branch = branch
            .replace("WRITE", "queue.write_buffer(target, 0, bytes)")
            .replace("SUBMIT", "queue.submit(commands)");
        let source = format!(
            "fn frame(queue: &UploadQueue) {{ {branch} queue.write_buffer(target, 0, bytes); }}"
        );
        let (sites, _) = scan(&fixture(&source));
        assert_eq!(sites.len(), 3, "{branch}");
        assert_eq!(sites[0].receiver, Receiver::Unknown, "{branch}");
        assert_eq!(sites[1].receiver, Receiver::Unknown, "{branch}");
        assert_eq!(sites[2].receiver, Receiver::UploadQueue, "{branch}");
        assert_eq!(violations(&sites).len(), 2, "{branch}");
    }
}

#[test]
fn drift_scanner_restores_staged_receivers_between_match_arms_and_if_branches() {
    let (sites, _) = scan(&fixture(
        r#"
        fn frame(queue: &UploadQueue) {
            match Some(queue.raw()) {
                Some(queue) => queue.submit(commands),
                None => queue.submit(commands),
            }
            if let Some(queue) = Some(queue.raw()) {
                queue.submit(commands);
            } else {
                queue.write_buffer(target, 0, bytes);
            }
            if let Some(queue) = Some(queue.raw()) && { queue.submit(commands); true } {
                queue.write_buffer(target, 0, bytes);
            }
            queue.submit(commands);
        }
    "#,
    ));
    assert_eq!(
        sites.iter().map(|site| &site.receiver).collect::<Vec<_>>(),
        vec![
            &Receiver::Unknown,
            &Receiver::UploadQueue,
            &Receiver::Unknown,
            &Receiver::UploadQueue,
            &Receiver::Unknown,
            &Receiver::Unknown,
            &Receiver::UploadQueue,
        ]
    );
    assert_eq!(violations(&sites).len(), 4);
}

#[test]
fn drift_scanner_admits_only_the_upload_thread_flush_and_its_job_queue() {
    let sources = vec![Source {
        path: "render/upload_writes.rs".into(),
        syntax: syn::parse_file(
            r#"
            fn flush_staged_writes(queue: &wgpu::Queue) { queue.submit(std::iter::empty()); }
            fn run_job(queue: &wgpu::Queue) { queue.submit(commands); }
            fn begin(thread: &UploadThread) { thread.submit(job); }
        "#,
        )
        .unwrap(),
    }];
    let (sites, _) = scan(&sources);
    assert_eq!(sites.len(), 3);
    assert_eq!(direct_class(&sites[0]), Some("off-main upload flush"));
    assert_eq!(sites[2].receiver, Receiver::Named("UploadThread".into()));
    let errors = violations(&sites);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("run_job"), "{errors:?}");
}

#[test]
fn drift_scanner_admits_no_raw_write_in_the_upload_threads_writer() {
    let parse = |source: &str| syn::parse_file(source).unwrap();
    let sources = vec![
        Source {
            path: "render/upload_writes.rs".into(),
            syntax: parse(
                r#"
                struct ChunkedWrites { queue: wgpu::Queue }
                impl QueueWrites for ChunkedWrites {
                    fn write_buffer(&self, b: &wgpu::Buffer, o: u64, d: &[u8]) {
                        self.queue.write_buffer(b, o, d);
                    }
                    fn write_texture(&self, t: Info, d: &[u8]) {
                        self.queue.write_texture(t, d, l, s);
                    }
                }
                struct Other { queue: wgpu::Queue }
                impl Other {
                    fn write_buffer(&self, b: &wgpu::Buffer) { self.queue.write_buffer(b, 0, d); }
                }
            "#,
            ),
        },
        Source {
            path: "render/frame.rs".into(),
            syntax: parse(
                r#"
                fn frame(writes: &dyn QueueWrites) { writes.write_buffer(b, 0, d); }
                fn routed(writes: &impl QueueWrites) { writes.write_texture(t, d, l, s); }
            "#,
            ),
        },
    ];
    let (sites, _) = scan(&sources);
    assert_eq!(
        sites.iter().map(|site| &site.receiver).collect::<Vec<_>>(),
        vec![
            &Receiver::RawQueue,
            &Receiver::RawQueue,
            &Receiver::RawQueue,
            &Receiver::Named(QUEUE_WRITES.into()),
            &Receiver::Named(QUEUE_WRITES.into()),
        ]
    );
    let errors = violations(&sites);
    assert_eq!(
        errors.len(),
        5,
        "the writer stages everything, and a routed write still needs its own lifecycle class: {errors:?}"
    );
}
