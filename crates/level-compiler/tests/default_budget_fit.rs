//! The default `--cache-max-size` holds a real workspace's SH ray records:
//! at the default budget, a warm one-brush edit prices its records under the
//! ceiling and traces SH locally, with no ceiling or eviction warning, from an
//! empty cache on stress-street (RW-17, F2) and from a cache holding every
//! regular `content/dev` map plus stress-warren-crates (RW-18, F3).
//! Heavy and on demand: real dev maps through the real CLI. F2 takes about 260 s and F3
//! about 1,714 s (about half an hour):
//! `cargo test -p postretro-level-compiler --test default_budget_fit -- --ignored`
//! `POSTRETRO_HEAVY_JOBS` caps prl-build's workers.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

mod prl_build_support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use prl_build_support::{REACH_VERIFY_ENV, prl_build};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dev_maps() -> PathBuf {
    workspace().join("content/dev/maps")
}

/// A scope fixture, not a regular dev map: RW-18 leaves these out.
fn is_scope_fixture(name: &str) -> bool {
    name.starts_with("stress-") || name.starts_with("emissive-volumes-stress-")
}

/// A content root holding a copy of `map` (and its generated script, when it
/// has one), with every other `content/dev` entry linked beside `maps/`, so
/// the copy can be edited in place and keep its path.
fn scratch_content(root: &Path, map: &str) -> PathBuf {
    let maps = root.join("content/maps");
    std::fs::create_dir_all(&maps).expect("create scratch maps");
    for entry in std::fs::read_dir(workspace().join("content/dev")).expect("content/dev") {
        let entry = entry.expect("content/dev entry");
        if entry.file_name() != "maps" {
            #[cfg(unix)]
            std::os::unix::fs::symlink(entry.path(), root.join("content").join(entry.file_name()))
                .expect("link a content/dev entry");
        }
    }
    let copy = maps.join(format!("{map}.map"));
    std::fs::copy(dev_maps().join(format!("{map}.map")), &copy).expect("copy the map");
    let script = dev_maps().join(format!("{map}.generated.ts"));
    if script.exists() {
        #[cfg(unix)]
        std::os::unix::fs::symlink(&script, maps.join(format!("{map}.generated.ts")))
            .expect("link the generated script");
    }
    copy
}

/// Move every point of brush `brush` in entity `entity` up one unit.
fn raise_brush(map: &Path, entity: usize, brush: usize) {
    let text = std::fs::read_to_string(map).expect("read the map");
    let (mut current_entity, mut current_brush, mut edited) = (None, None, 0);
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            if let Some(rest) = line.strip_prefix("// entity ") {
                current_entity = rest.trim().parse().ok();
                current_brush = None;
            } else if let Some(rest) = line.strip_prefix("// brush ") {
                current_brush = rest.trim().parse().ok();
            } else if current_entity == Some(entity)
                && current_brush == Some(brush)
                && line.starts_with('(')
            {
                edited += 1;
                return raise_points(line);
            }
            line.to_owned()
        })
        .collect();
    assert_eq!(edited, 6, "entity {entity} brush {brush} has six planes");
    std::fs::write(map, lines.join("\n")).expect("write the edited map");
}

/// `( x y z )` → `( x y z+1 )` for each of a plane line's three points.
fn raise_points(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find("( ") {
        let close = rest[open..].find(" )").expect("a point closes") + open;
        let coords: Vec<&str> = rest[open + 2..close].split(' ').collect();
        let z: i64 = coords[2].parse().expect("integer z");
        out.push_str(&rest[..open]);
        out.push_str(&format!("( {} {} {} )", coords[0], coords[1], z + 1));
        rest = &rest[close + 2..];
    }
    out.push_str(rest);
    out
}

/// One cached build at the default budget; its stdout and stderr together.
fn build(map: &Path, cache: &Path, out: &Path, baked: &Path) -> String {
    let started = Instant::now();
    let mut command: Command = prl_build();
    command
        .env(REACH_VERIFY_ENV, "0")
        .env("RUST_LOG", "info")
        .arg(map)
        .arg("-o")
        .arg(out)
        .arg("--no-tui")
        .arg("--cache-dir")
        .arg(cache)
        .arg("--baked-root")
        .arg(baked);
    if let Ok(jobs) = std::env::var("POSTRETRO_HEAVY_JOBS") {
        command.arg("-j").arg(jobs);
    }
    let output = command.output().expect("spawn prl-build");
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success(),
        "{} failed to compile:\n{}",
        map.display(),
        tail(&text)
    );
    println!(
        "{} built in {:.1} s",
        map.file_name().unwrap().to_string_lossy(),
        started.elapsed().as_secs_f64()
    );
    text
}

fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(60)..].join("\n")
}

/// The Build Summary's ray-record line: records priced against the ceiling,
/// not past it.
fn assert_records_fit(text: &str) {
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with("ray records:"))
        .unwrap_or_else(|| panic!("no ray-record footprint line:\n{}", tail(text)));
    println!("{}", line.trim());
    assert!(
        line.contains(" priced against a ") && !line.contains("SH baked whole"),
        "records must price under the ceiling: {line}"
    );
}

/// No ceiling, eviction or budget warning anywhere in the build's output.
fn assert_no_budget_warning(text: &str) {
    for needle in [
        "past their ceiling",
        "because the cache sweep evicted",
        "exceeds cache budget",
    ] {
        assert!(
            !text.contains(needle),
            "unexpected `{needle}`:\n{}",
            tail(text)
        );
    }
}

/// The warm edit's SH trace was local: it diffed against a baseline, and
/// re-evaluated rays from their records rather than tracing them all.
fn assert_sh_local(text: &str) {
    let line = text
        .lines()
        .find(|line| line.contains("[cache] sh_ray_records: diffed against the nearest baseline"))
        .unwrap_or_else(|| panic!("SH did not diff against a baseline:\n{}", tail(text)));
    println!("{line}");
    for kind in ["patch rays ", "probe rays "] {
        let at = line.find(kind).expect("ray counts") + kind.len();
        let counts = &line[at..];
        let retraced: u64 = counts
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .expect("re-traced count");
        let evaluated_at = counts.find("), ").expect("re-evaluated count") + 3;
        let mut words = counts[evaluated_at..].split(' ');
        let evaluated: u64 = words.next().unwrap().parse().expect("re-evaluated");
        assert!(
            evaluated > 0 && retraced < evaluated,
            "{kind}: {retraced} re-traced against {evaluated} re-evaluated is no local trace"
        );
    }
}

fn assert_local_edit(text: &str) {
    assert_records_fit(text);
    assert_sh_local(text);
    assert_no_budget_warning(text);
}

// F2 (RW-17): an empty cache at the default budget, cold stress-street, then
// the arm edit.
#[test]
#[ignore = "heavy, about 260 s; see the file header for the run command"]
fn stress_street_edit_is_local_at_the_default_budget() {
    let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("scratch root");
    let map = scratch_content(root.path(), "stress-street");
    let (cache, baked) = (root.path().join("cache"), root.path().join("baked"));

    let cold = build(&map, &cache, &root.path().join("cold.prl"), &baked);
    assert_records_fit(&cold);
    assert_no_budget_warning(&cold);

    raise_brush(&map, 2, 1);
    let warm = build(&map, &cache, &root.path().join("warm.prl"), &baked);
    assert_local_edit(&warm);
}

// F3 (RW-18): every regular dev map plus stress-warren-crates built into one
// cache at the default budget, then a one-brush edit on stress-warren-crates.
#[test]
#[ignore = "heavy, about 1,714 s; see the file header for the run command"]
fn crates_edit_is_local_beside_every_regular_dev_map_at_the_default_budget() {
    let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("scratch root");
    let (cache, baked) = (root.path().join("cache"), root.path().join("baked"));
    let out = root.path().join("out");
    std::fs::create_dir_all(&out).expect("output directory");

    let mut regular: Vec<PathBuf> = std::fs::read_dir(dev_maps())
        .expect("content/dev/maps")
        .map(|entry| entry.expect("map entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "map"))
        .filter(|path| !is_scope_fixture(&path.file_stem().unwrap().to_string_lossy()))
        .collect();
    regular.sort();
    assert!(regular.len() > 50, "the regular dev maps are listed");
    for map in &regular {
        let name = map.file_stem().unwrap().to_string_lossy().into_owned();
        let prl = out.join(format!("{name}.prl"));
        let text = build(map, &cache, &prl, &baked);
        assert_no_budget_warning(&text);
        // Only the cache matters here; the PRLs would only fill the disk.
        let _ = std::fs::remove_file(&prl);
    }

    let crates = scratch_content(root.path(), "stress-warren-crates");
    let cold = build(&crates, &cache, &out.join("crates-cold.prl"), &baked);
    assert_records_fit(&cold);
    assert_no_budget_warning(&cold);

    raise_brush(&crates, 0, 700);
    let warm = build(&crates, &cache, &out.join("crates-warm.prl"), &baked);
    assert_local_edit(&warm);
}
