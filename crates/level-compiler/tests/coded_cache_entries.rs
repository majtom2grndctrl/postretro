//! Coded cache entries through the real compiler CLI: a cached build stores
//! its large entries zstd-coded, and both it and a warm build served from
//! those entries write the PRL a `--no-cache` build writes.
//! See: context/lib/build_pipeline.md §Build Cache (Entry format)

mod prl_build_support;

use std::path::{Path, PathBuf};

use prl_build_support::{BuildDir, REACH_VERIFY_ENV, prl_build};

fn fixture_map() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content/dev/maps/test_animated_weight_maps_mixed.map")
}

fn bake(out: &Path, baked: &Path, cache: Option<&Path>) {
    let mut command = prl_build();
    // Production's walk: reach verify mode bypasses the lightmap caches.
    command
        .env(REACH_VERIFY_ENV, "0")
        .arg(fixture_map())
        .arg("-o")
        .arg(out)
        .arg("--no-tui")
        .arg("--baked-root")
        .arg(baked);
    match cache {
        Some(cache) => command.arg("--cache-dir").arg(cache),
        None => command.arg("--no-cache"),
    };
    let output = command.output().expect("spawn prl-build");
    assert!(
        output.status.success(),
        "bake failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Entry files directly in the cache directory whose marker names zstd.
fn coded_entries(cache: &Path) -> usize {
    std::fs::read_dir(cache)
        .expect("cache directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter(|path| std::fs::read(path).is_ok_and(|bytes| bytes.starts_with(b"PRZ3")))
        .count()
}

#[test]
fn a_warm_build_from_coded_entries_writes_the_cold_prl() {
    let dir = BuildDir::temp();
    let root = dir.path();
    let (cache, baked) = (root.join("cache"), root.join("baked"));
    let (first, warm, cold) = (
        root.join("first.prl"),
        root.join("warm.prl"),
        root.join("cold.prl"),
    );

    bake(&first, &baked, Some(&cache));
    assert!(
        coded_entries(&cache) > 0,
        "the fixture's cache must hold zstd-coded entries"
    );
    bake(&warm, &baked, Some(&cache));
    bake(&cold, &baked, None);

    let cold_bytes = std::fs::read(&cold).expect("cold PRL");
    assert!(
        std::fs::read(&warm).expect("warm PRL") == cold_bytes,
        "a warm build served from coded entries writes the cold PRL"
    );
    assert!(
        std::fs::read(&first).expect("first PRL") == cold_bytes,
        "the cache-writing build writes the cold PRL"
    );
}
