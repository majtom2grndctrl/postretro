//! Heavy warm-equals-cold rows on real dev maps, through the binary, on demand: a re-save
//! that writes every brush's sides and every entity's brushes in reverse order, the fluid
//! brush's included, on the water map `reflection-lake-test` and on `glossy-reflections-test`
//! with glossy reflections on, the default (L18, RW-22). Each builds the map cold into a fresh cache,
//! then the re-saved map warm over it and cold with `--no-cache`, and compares the PRLs
//! byte for byte, probe bindings (id 54) included. W14's glossy rows run in process
//! (`reflection_probes::probe_cap_warm_tests`), where a test lowers the probe cap.
//! L3b moves the glossy map's dividing middle block, re-cutting faces across most lights'
//! reach: past the dense-change threshold those lights bake whole, and the warm build takes
//! no longer than cold. `POSTRETRO_HEAVY_JOBS` caps prl-build's workers (default 6).
//! Run on demand, several minutes in all (each row builds a real dev map two or three
//! times):
//! `cargo test -p postretro-level-compiler --test warm_equals_cold_heavy -- --ignored`
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

mod prl_build_support;

use std::path::{Path, PathBuf};
use std::time::Instant;

use prl_build_support::{REACH_VERIFY_ENV, prl_build};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A content root under `root` holding a copy of `map`, every other
/// `content/dev` entry linked beside `maps/`.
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
    std::fs::copy(
        workspace().join(format!("content/dev/maps/{map}.map")),
        &copy,
    )
    .expect("copy the map");
    copy
}

/// `text` re-saved with every entity's brushes in reverse order and every
/// brush's side lines in reverse order. Key-value lines and entity order
/// stay; comments inside an entity are dropped, since they name brushes by
/// position.
fn reversed(text: &str) -> String {
    let mut out = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim() != "{" {
            out.push(line.to_owned());
            continue;
        }
        let mut keys = Vec::new();
        let mut brushes: Vec<Vec<String>> = Vec::new();
        loop {
            let line = lines.next().expect("an entity closes");
            let trimmed = line.trim();
            if trimmed == "}" {
                break;
            }
            if trimmed == "{" {
                let mut sides = Vec::new();
                loop {
                    let side = lines.next().expect("a brush closes");
                    if side.trim() == "}" {
                        break;
                    }
                    if !side.trim_start().starts_with("//") {
                        sides.push(side.to_owned());
                    }
                }
                sides.reverse();
                brushes.push(sides);
            } else if !trimmed.starts_with("//") {
                keys.push(line.to_owned());
            }
        }
        brushes.reverse();
        out.push("{".to_owned());
        out.extend(keys);
        for sides in brushes {
            out.push("{".to_owned());
            out.extend(sides);
            out.push("}".to_owned());
        }
        out.push("}".to_owned());
    }
    out.join("\n") + "\n"
}

fn jobs() -> String {
    std::env::var("POSTRETRO_HEAVY_JOBS").unwrap_or_else(|_| "6".to_owned())
}

/// Build `map` to `out`, warm over `cache` or cold; the wall time.
fn build(map: &Path, out: &Path, cache: Option<&Path>, extra: &[&str]) -> f32 {
    build_logged(map, out, cache, extra).0
}

/// [`build`], with the build's standard output: its Build Summary.
fn build_logged(map: &Path, out: &Path, cache: Option<&Path>, extra: &[&str]) -> (f32, String) {
    let started = Instant::now();
    let mut command = prl_build();
    command
        .arg(map)
        .arg("-o")
        .arg(out)
        .args(["--no-tui", "--jobs", &jobs()])
        .args(extra);
    match cache {
        Some(cache) => {
            command
                .env(REACH_VERIFY_ENV, "0")
                .arg("--cache-dir")
                .arg(cache);
        }
        None => {
            command.arg("--no-cache");
        }
    }
    let output = command.output().expect("spawn prl-build");
    assert!(
        output.status.success(),
        "prl-build {} failed\n{}{}",
        map.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (
        started.elapsed().as_secs_f32(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// L18 on `map`: base cold into a cache, the reversed re-save warm over it
/// and cold; the PRLs equal byte for byte.
fn reversed_resave_equals_cold(map: &str, extra: &[&str]) {
    let root = tempfile::tempdir().expect("scratch root");
    let input = scratch_content(root.path(), map);
    let cache = root.path().join("cache");
    let base = build(&input, &root.path().join("base.prl"), Some(&cache), extra);
    let text = std::fs::read_to_string(&input).expect("read the map");
    let resaved = reversed(&text);
    assert_ne!(resaved, text, "the re-save changes the file");
    std::fs::write(&input, resaved).expect("write the re-save");
    let (warm_prl, cold_prl) = (root.path().join("warm.prl"), root.path().join("cold.prl"));
    let warm = build(&input, &warm_prl, Some(&cache), extra);
    let cold = build(&input, &cold_prl, None, extra);
    println!("{map}: base {base:.1} s, re-save warm {warm:.1} s, cold {cold:.1} s");
    let (a, b) = (
        std::fs::read(&warm_prl).unwrap(),
        std::fs::read(&cold_prl).unwrap(),
    );
    assert!(
        a == b,
        "{map}: the re-save's warm PRL ({} B) differs from cold ({} B) at byte {:?}",
        a.len(),
        b.len(),
        a.iter().zip(&b).position(|(a, b)| a != b)
    );
}

// The re-save reverses what it says: brush and side order, nothing else.
#[test]
fn a_reversed_resave_reverses_brushes_and_sides_only() {
    let text = "// c\n{\n\"classname\" \"worldspawn\"\n// brush 0\n{\n( a )\n( b )\n}\n{\n( c )\n( d )\n}\n}\n";
    assert_eq!(
        reversed(text),
        "// c\n{\n\"classname\" \"worldspawn\"\n{\n( d )\n( c )\n}\n{\n( b )\n( a )\n}\n}\n"
    );
}

// L18 (RW-22), water map.
#[test]
#[ignore = "heavy, several minutes; see the file header for the run command"]
fn l18_reversed_resave_of_the_water_map_equals_cold() {
    reversed_resave_equals_cold("reflection-lake-test", &[]);
}

// L18 (RW-22), the glossy reflections test map with glossy reflections on,
// the default.
#[test]
#[ignore = "heavy, several minutes; see the file header for the run command"]
fn l18_reversed_resave_of_the_glossy_map_equals_cold() {
    reversed_resave_equals_cold("glossy-reflections-test", &[]);
}

/// `text` with the brush after `// brush middle_block` moved 16 u along +x:
/// every plane point's x.
fn middle_block_moved(text: &str) -> String {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in text.lines() {
        if line.trim() == "// brush middle_block" {
            in_block = true;
        } else if in_block && line.trim() == "}" {
            in_block = false;
        }
        if in_block && line.starts_with('(') {
            let mut parts: Vec<String> = line.split(' ').map(str::to_owned).collect();
            // `( x y z ) ( x y z ) ( x y z ) ...`: x follows each `(`.
            for at in 0..parts.len() {
                if parts[at] == "(" && at < 12 {
                    let x: i64 = parts[at + 1].parse().expect("an integer plane point");
                    parts[at + 1] = (x + 16).to_string();
                }
            }
            out.push(parts.join(" "));
        } else {
            out.push(line.to_owned());
        }
    }
    out.join("\n") + "\n"
}

// L3b, timed. Moving the glossy map's middle block moves BSP splits and
// re-cuts faces in many lights' reach; diffed, the warm build took about
// 5% longer than cold. Past the dense-change threshold those lights bake
// whole: the warm build equals cold, takes no longer than cold within
// run-to-run noise (10%), and its Build Summary names each light baked
// whole with the reason.
#[test]
#[ignore = "heavy, several minutes; see the file header for the run command"]
fn l3b_a_dense_repartition_bakes_whole_no_slower_than_cold() {
    // Glossy reflections are on by default.
    let extra: [&str; 0] = [];
    let root = tempfile::tempdir().expect("scratch root");
    let input = scratch_content(root.path(), "glossy-reflections-test");
    let cache = root.path().join("cache");
    let base = build(&input, &root.path().join("base.prl"), Some(&cache), &extra);
    let text = std::fs::read_to_string(&input).expect("read the map");
    let moved = middle_block_moved(&text);
    assert_ne!(moved, text, "the edit moves the block");
    std::fs::write(&input, moved).expect("write the edit");
    let (warm_prl, cold_prl) = (root.path().join("warm.prl"), root.path().join("cold.prl"));
    let (warm, summary) = build_logged(&input, &warm_prl, Some(&cache), &extra);
    let cold = build(&input, &cold_prl, None, &extra);
    println!("L3b: base {base:.1} s, dense edit warm {warm:.1} s, cold {cold:.1} s");
    assert!(
        std::fs::read(&warm_prl).unwrap() == std::fs::read(&cold_prl).unwrap(),
        "the dense edit's warm PRL equals cold"
    );
    let named: Vec<&str> = summary
        .lines()
        .filter(|line| line.trim_start().starts_with("baked whole:"))
        .collect();
    assert!(
        !named.is_empty()
            && named
                .iter()
                .all(|line| line.ends_with("past the dense-change threshold)")),
        "the Summary names each light baked whole and why:\n{summary}"
    );
    assert!(
        warm <= cold * 1.10,
        "warm {warm:.1} s takes materially longer than cold {cold:.1} s"
    );
}

// The L3b edit moves the middle block's plane points and nothing else.
#[test]
fn the_middle_block_edit_moves_only_its_brush() {
    let text = "// brush a\n{\n( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) t 0 0 0 1 1\n}\n// brush middle_block\n{\n( -64 0 0 ) ( 576 1 0 ) ( 576 0 1 ) t [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1\n}\n";
    assert_eq!(
        middle_block_moved(text),
        "// brush a\n{\n( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) t 0 0 0 1 1\n}\n// brush middle_block\n{\n( -48 0 0 ) ( 592 1 0 ) ( 592 0 1 ) t [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1\n}\n"
    );
}
