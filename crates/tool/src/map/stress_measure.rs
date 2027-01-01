//! Cold `find` and `show` time on a stress fixture of about 67,000
//! brushes, tiled from `stress-env-volumes.map` into a temp folder and never
//! committed; then cold `set` on one entity, `set --all` on a thousand, and
//! `merge-brushes`, each on a fresh copy, and `merge` of two sides, against
//! that read baseline.
//! Reported, not gated: it decides whether a persisted index is next.
//!
//! Run from the workspace root:
//!
//! ```text
//! nice cargo build -p postretro-cli --release -j 6
//! nice cargo test -p postretro-cli --release -j 6 --bin postretro -- \
//!     map::stress_measure --ignored --nocapture --test-threads=1
//! ```
//!
//! Each figure is the median of five fresh processes. A child process of
//! this test binary splits one run into parse, index and query; the built
//! `postretro` binary beside it, when present, gives the end-to-end time;
//! the edits are timed only end to end, and need it.
//!
//! See: context/lib/testing_guide.md

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::map::document::Document;
use crate::map::index::Index;
use crate::map::select::{self, term};
use crate::map::three_way::tests::bench::renumbered;
use crate::map::view::ObjectId;

const SOURCE: &str = "content/dev/maps/stress-env-volumes.map";
/// Ten times the largest reference level.
const TARGET_BRUSHES: usize = 67_000;
const RUNS: usize = 5;
const CHILD_MAP: &str = "POSTRETRO_STRESS_MAP";
const CHILD_VERB: &str = "POSTRETRO_STRESS_VERB";
const CHILD_TERM: &str = "POSTRETRO_STRESS_TERM";
const PHASES: &str = "STRESS-PHASES";

/// One entity of the source map: its key lines and its brushes' face lines.
struct Entity {
    keys: Vec<String>,
    brushes: Vec<Vec<String>>,
}

fn entities(text: &str) -> Vec<Entity> {
    let mut found = Vec::new();
    let mut depth = 0;
    let mut current: Option<Entity> = None;
    for line in text.lines().map(str::trim) {
        match line {
            "{" => {
                depth += 1;
                if depth == 1 {
                    current = Some(Entity {
                        keys: Vec::new(),
                        brushes: Vec::new(),
                    });
                } else if let Some(entity) = current.as_mut() {
                    entity.brushes.push(Vec::new());
                }
            }
            "}" => {
                depth -= 1;
                if depth == 0 {
                    found.extend(current.take());
                }
            }
            _ if line.starts_with("//") || line.is_empty() => {}
            _ => {
                let entity = current.as_mut().expect("a line inside an entity");
                if depth == 1 {
                    entity.keys.push(line.to_string());
                } else {
                    entity
                        .brushes
                        .last_mut()
                        .expect("a brush")
                        .push(line.to_string());
                }
            }
        }
    }
    found
}

/// A face line with each of its three points moved by `dx` on x.
fn shifted_face(line: &str, dx: f64) -> String {
    let mut out = String::new();
    let mut rest = line;
    for _ in 0..3 {
        let open = rest.find('(').expect("a point");
        let close = rest.find(')').expect("a point");
        out.push_str(&rest[..open]);
        let numbers: Vec<f64> = rest[open + 1..close]
            .split_whitespace()
            .map(|value| value.parse().expect("a coordinate"))
            .collect();
        out.push_str(&format!(
            "( {} {} {} )",
            numbers[0] + dx,
            numbers[1],
            numbers[2]
        ));
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

/// A key line moved by `dx` and, for container ids, renumbered into the
/// tile's own id range.
fn shifted_key(line: &str, dx: f64, tile: usize) -> String {
    let Some((key, value)) = line.split_once("\" \"") else {
        return line.to_string();
    };
    let value = value.trim_end_matches('"');
    match key.trim_start_matches('"') {
        "origin" => {
            let numbers: Vec<f64> = value
                .split_whitespace()
                .map(|v| v.parse().expect("a number"))
                .collect();
            format!(
                "{key}\" \"{} {} {}\"",
                numbers[0] + dx,
                numbers[1],
                numbers[2]
            )
        }
        "_tb_id" | "_tb_group" | "_tb_layer" => {
            let id: u64 = value.trim().parse().expect("an id");
            format!("{key}\" \"{}\"", id + tile as u64 * 100_000)
        }
        _ => line.to_string(),
    }
}

fn x_extent(entities: &[Entity]) -> (f64, f64) {
    let mut low = f64::MAX;
    let mut high = f64::MIN;
    for face in entities
        .iter()
        .flat_map(|entity| entity.brushes.iter().flatten())
    {
        for point in face.split('(').skip(1).take(3) {
            let x: f64 = point
                .split_whitespace()
                .next()
                .expect("x")
                .parse()
                .expect("a number");
            low = low.min(x);
            high = high.max(x);
        }
    }
    (low, high)
}

/// The source map tiled along x until it holds `TARGET_BRUSHES`: one
/// worldspawn holding every tile's world brushes, then every tile's other
/// entities. Returns the text, the brush count and the tile count.
fn tiled(source: &str) -> (String, usize, usize) {
    let entities = entities(source);
    let per_tile: usize = entities.iter().map(|entity| entity.brushes.len()).sum();
    let tiles = TARGET_BRUSHES.div_ceil(per_tile);
    let (low, high) = x_extent(&entities);
    let step = ((high - low) / 64.0).ceil() * 64.0 + 256.0;
    let mut out = String::from("// Game: Postretro\n// Format: Standard\n{\n");
    let mut brushes = 0;
    let write_brush = |out: &mut String, brush: &[String], dx: f64| {
        out.push_str("{\n");
        for face in brush {
            out.push_str(&shifted_face(face, dx));
            out.push('\n');
        }
        out.push_str("}\n");
    };
    for key in &entities[0].keys {
        out.push_str(key);
        out.push('\n');
    }
    for tile in 0..tiles {
        for brush in &entities[0].brushes {
            write_brush(&mut out, brush, tile as f64 * step);
            brushes += 1;
        }
    }
    out.push_str("}\n");
    for tile in 0..tiles {
        let dx = tile as f64 * step;
        for entity in &entities[1..] {
            out.push_str("{\n");
            for key in &entity.keys {
                out.push_str(&shifted_key(key, dx, tile));
                out.push('\n');
            }
            for brush in &entity.brushes {
                write_brush(&mut out, brush, dx);
                brushes += 1;
            }
            out.push_str("}\n");
        }
    }
    (out, brushes, tiles)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// The child half: one cold run, split into phases, printed on one line.
#[test]
#[ignore = "run by stress_measurement_cold_find_and_show"]
fn stress_child() {
    let Ok(path) = std::env::var(CHILD_MAP) else {
        return;
    };
    let verb = std::env::var(CHILD_VERB).expect("a verb");
    let term = std::env::var(CHILD_TERM).expect("a term");
    let start = Instant::now();
    let text = std::fs::read_to_string(&path).expect("the tiled map");
    let document = Document::parse(text).expect("the tiled map parses");
    let parsed = Instant::now();
    let index = Index::build(&document);
    let indexed = Instant::now();
    let words = term::words(&[term]);
    term::check(&words, std::slice::from_ref(&index)).expect("a term");
    let terms = term::terms(&index, &words);
    let objects = select::select(&index, &terms).expect("a selection").objects;
    let printed: usize = match verb.as_str() {
        "find" => objects
            .iter()
            .map(|&object| index.descriptor(object).to_string().len())
            .sum(),
        _ => {
            assert_eq!(objects.len(), 1, "show needs one object");
            let cell = std::cell::OnceCell::new();
            let sizes = || {
                cell.get_or_init(|| {
                    crate::map::query::diff::textures::TextureSizes::for_map(std::path::Path::new(
                        &path,
                    ))
                })
            };
            crate::map::query::show::show(&index, objects[0], sizes)
                .build()
                .to_json()
                .len()
        }
    };
    let queried = Instant::now();
    let ms = |from: Instant, to: Instant| (to - from).as_secs_f64() * 1000.0;
    println!(
        "{PHASES} {} {} {} {} {printed}",
        ms(start, parsed),
        ms(parsed, indexed),
        ms(indexed, queried),
        ms(start, queried)
    );
}

fn child_run(map: &Path, verb: &str, term: &str) -> [f64; 4] {
    let output = Command::new(std::env::current_exe().expect("this test binary"))
        .args([
            "--exact",
            "map::stress_measure::stress_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_MAP, map)
        .env(CHILD_VERB, verb)
        .env(CHILD_TERM, term)
        .env("RAYON_NUM_THREADS", "1")
        .output()
        .expect("the child runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        // The harness prints the test's name on the same line.
        .find_map(|line| line.split_once(PHASES).map(|(_, rest)| rest))
        .unwrap_or_else(|| {
            panic!(
                "no phases from the child: {stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
    let values: Vec<f64> = line
        .split_whitespace()
        .take(4)
        .map(|v| v.parse().expect("a time"))
        .collect();
    [values[0], values[1], values[2], values[3]]
}

/// `target/<profile>/postretro`, the nearest folder above this test binary
/// that holds one: cargo puts test binaries in `deps/` or, with a build
/// folder of its own, deeper under `build/`. A stale one fails its run,
/// which asserts exit status 0.
fn built_binary() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let name = format!("postretro{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .map(|folder| folder.join(&name))
        .find(|binary| binary.is_file())
        .ok_or_else(|| format!("no built binary above {}; build it first", exe.display()))
}

fn binary_run(binary: &Path, map: &Path, verb: &str, term: &str) -> f64 {
    let start = Instant::now();
    let output = Command::new(binary)
        .args(["map", verb])
        .arg(map)
        .args([term, "--json"])
        .env("RAYON_NUM_THREADS", "1")
        .output()
        .expect("postretro runs");
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        output.status.code(),
        Some(0),
        "{} (a stale binary? `cargo build -p postretro-cli --release` first)",
        String::from_utf8_lossy(&output.stderr)
    );
    elapsed
}

fn machine() -> String {
    let read = |args: &[&str]| {
        Command::new(args[0])
            .args(&args[1..])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .unwrap_or_default()
    };
    if cfg!(target_os = "macos") {
        format!(
            "{}, {} GB, macOS {}",
            read(&["sysctl", "-n", "machdep.cpu.brand_string"]),
            read(&["sysctl", "-n", "hw.memsize"])
                .parse::<u64>()
                .unwrap_or(0)
                >> 30,
            read(&["sw_vers", "-productVersion"])
        )
    } else {
        read(&["uname", "-srm"])
    }
}

#[test]
#[ignore = "a measurement: run with --release --ignored --nocapture --test-threads=1"]
fn stress_measurement_cold_find_and_show() {
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let source =
        std::fs::read_to_string(manifest.join("../..").join(SOURCE)).expect("the stress map");
    let (text, brushes, tiles) = tiled(&source);
    let folder = tempfile::tempdir().expect("a temp dir");
    let map = folder.path().join("stress-tiled.map");
    std::fs::write(&map, &text).expect("the tiled map writes");

    // The `show` target: the last uniquely described entity, so the query
    // walks the whole map to find it.
    let document = Document::parse(text.clone()).expect("the tiled map parses");
    let index = Index::build(&document);
    let entities = index
        .objects()
        .filter(|object| matches!(object, ObjectId::Entity(_)))
        .count();
    let target = index
        .objects()
        .filter(|object| matches!(object, ObjectId::Entity(_)))
        .map(|object| index.descriptor(object).to_string())
        .filter(|descriptor| !descriptor.contains('~') && descriptor != "worldspawn")
        .last()
        .expect("a unique entity");
    drop(index);
    let edits = edit_runs(&document);

    println!(
        "M1 stress fixture: {tiles} tiles of {SOURCE}: {brushes} brushes, {entities} entities, {} MB",
        text.len() >> 20
    );
    println!("machine: {}", machine());
    println!(
        "profile: {}",
        if cfg!(debug_assertions) {
            "debug (rerun with --release)"
        } else {
            "release"
        }
    );
    let binary = built_binary();
    for (verb, term) in [("find", "class:light".to_string()), ("show", target)] {
        let runs: Vec<[f64; 4]> = (0..RUNS).map(|_| child_run(&map, verb, &term)).collect();
        let phase = |at: usize| median(runs.iter().map(|run| run[at]).collect());
        println!(
            "{verb} {term}: parse {:.0} ms, index {:.0} ms, query {:.0} ms, in-process total {:.0} ms (median of {RUNS} fresh processes)",
            phase(0),
            phase(1),
            phase(2),
            phase(3)
        );
        if let Ok(binary) = &binary {
            let wall = median(
                (0..RUNS)
                    .map(|_| binary_run(binary, &map, verb, &term))
                    .collect(),
            );
            println!(
                "{verb} end to end: {wall:.0} ms wall (`postretro map {verb} ... --json`, median of {RUNS})"
            );
        } else {
            println!(
                "{verb} end to end: not measured: {}",
                binary.as_ref().expect_err("an error")
            );
        }
    }
    let Ok(binary) = &binary else {
        println!("edits: not measured: no built binary");
        return;
    };
    for (what, args) in edits {
        let runs: Vec<(f64, String)> = (0..RUNS).map(|_| edit_run(binary, &map, &args)).collect();
        let wall = median(runs.iter().map(|(ms, _)| *ms).collect());
        let report: serde_json::Value = serde_json::from_str(&runs[0].1).expect("one JSON report");
        // `merge-brushes` reports brush counts; the edit verbs, objects.
        let effect = match report["brushes_before"].as_u64() {
            Some(before) => format!("{before} brushes to {}", report["brushes_after"]),
            None => format!(
                "{} objects changed",
                report["changed"].as_array().map_or(0, Vec::len)
            ),
        };
        println!(
            "{what}: {wall:.0} ms wall, {effect} (`postretro map {} ... --json`, median of {RUNS} fresh copies)",
            args[0]
        );
    }
    merge_runs(binary, folder.path(), &map, far_edge(&document));
}

/// `merge` of two sides that each changed another key of the same [`BULK`]
/// spot lights, and again with every id of one side another, as a generator
/// leaves them.
fn merge_runs(binary: &Path, folder: &Path, base: &Path, far: f64) {
    let lights = format!("bounds:-1000000,-1000000,-1000000..{far},1000000,1000000");
    let bulk = |verb: &str, change: &str| {
        let words = [verb, "class:light_spot", &lights, change, "--all", "--json"];
        words.map(str::to_string)
    };
    let sides = [
        ("ours", bulk("set", "light*=1.5")),
        ("theirs", bulk("move", "0,0,8")),
    ]
    .map(|(name, words)| {
        let file = folder.join(format!("{name}.map"));
        std::fs::copy(base, &file).expect("the map copies");
        timed(binary, folder, &file, &words);
        file
    });
    let theirs = std::fs::read_to_string(&sides[1]).expect("a side");
    let numbered = folder.join("renumbered.map");
    let other = renumbered(&theirs, |id| if id == 0 { 0 } else { 90_000_000 - id });
    std::fs::write(&numbered, other).expect("a side writes");
    for (what, theirs) in [("", &sides[1]), (", one side renumbered", &numbered)] {
        let out = folder.join("merged.map");
        let words = [
            sides[0].to_string_lossy().into_owned(),
            theirs.to_string_lossy().into_owned(),
            "-o".to_string(),
            out.to_string_lossy().into_owned(),
            "--json".to_string(),
        ];
        let words = [&["merge".to_string()][..], &words].concat();
        let wall = median(
            (0..RUNS)
                .map(|_| timed(binary, folder, base, &words).0)
                .collect(),
        );
        println!("merge, {BULK} spot lights changed by each side{what}: {wall:.0} ms wall");
    }
}

/// Spot lights the bulk edit scales: a thousand, by `x` order.
const BULK: usize = 1000;

/// The edits to time, as a name and the words after `postretro map`, the
/// map left out. One `set` on the last spot light in file order with a
/// unique descriptor; one `set --all` on the first [`BULK`] spot lights by
/// `x`, through a `bounds:` box whose far side is the last one's `x`; one
/// `merge-brushes`.
fn edit_runs(document: &Document) -> Vec<(String, Vec<String>)> {
    let index = Index::build(document);
    let spots: Vec<ObjectId> = index
        .objects()
        .filter(|&object| match object {
            ObjectId::Entity(held) => {
                document.entities[index.view.entities[held].source].property("classname")
                    == Some("light_spot")
            }
            _ => false,
        })
        .collect();
    let one = spots
        .iter()
        .map(|&object| index.descriptor(object).to_string())
        .rfind(|descriptor| !descriptor.contains('~'))
        .expect("a unique spot light");
    let far = far_edge(document);
    let words = |list: &[&str]| list.iter().map(|word| word.to_string()).collect();
    vec![
        (
            format!("set {one}"),
            words(&["set", &one, "light*=1.5", "--json"]),
        ),
        (
            format!("set --all on {BULK} spot lights"),
            words(&[
                "set",
                "class:light_spot",
                &format!("bounds:-1000000,-1000000,-1000000..{far},1000000,1000000"),
                "--all",
                "light*=1.5",
                "--json",
            ]),
        ),
        (
            "merge-brushes".to_string(),
            words(&["merge-brushes", "--json"]),
        ),
    ]
}

/// The `x` of the last of the first [`BULK`] spot lights by `x`.
fn far_edge(document: &Document) -> f64 {
    let spots = document.entities.iter();
    let spots = spots.filter(|entity| entity.property("classname") == Some("light_spot"));
    let mut xs: Vec<f64> = spots
        .filter_map(|entity| {
            let origin = entity.property("origin")?;
            origin.split_whitespace().next()?.parse().ok()
        })
        .collect();
    xs.sort_by(f64::total_cmp);
    assert!(xs.len() >= BULK, "{} spot lights", xs.len());
    xs[BULK - 1]
}

/// One cold edit on a fresh copy of `map`, with a lost-write cache of its
/// own; the copy and the record go with the folder. Wall ms and stdout.
fn edit_run(binary: &Path, map: &Path, args: &[String]) -> (f64, String) {
    let folder = tempfile::tempdir().expect("a temp dir");
    let copy = folder.path().join("stress-copy.map");
    std::fs::copy(map, &copy).expect("the map copies");
    timed(binary, folder.path(), &copy, args)
}

/// One cold run over `map`, its lost-write cache in `folder`. Wall ms and
/// stdout.
fn timed(binary: &Path, folder: &Path, map: &Path, args: &[String]) -> (f64, String) {
    let start = Instant::now();
    let output = Command::new(binary)
        .args(["map", &args[0]])
        .arg(map)
        .args(&args[1..])
        .env("RAYON_NUM_THREADS", "1")
        .env("POSTRETRO_MAP_CACHE_DIR", folder.join("cache"))
        .output()
        .expect("postretro runs");
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        output.status.code(),
        Some(0),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        elapsed,
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}
