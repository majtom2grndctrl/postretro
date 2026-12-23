//! The leak test at `prl-build`'s command line: the leak-only mode writes and
//! creates nothing, classes brush textures as a build does, and takes no
//! stdin; an ordinary build warns per leaking entity and fails under
//! `--fail-on-leak`.
//! See: context/lib/build_pipeline.md §Compiler pipeline (step 6) · §Read surface

mod prl_build_support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime};

use prl_build_support::{fixture_dir, prl_build};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/leaks/{name}.map"))
}

/// Copy a fixture into `<dir>/maps/`, as a project lays maps out.
fn place(dir: &Path, name: &str) -> PathBuf {
    let maps = dir.join("maps");
    std::fs::create_dir_all(&maps).expect("a maps folder");
    let map = maps.join(format!("{name}.map"));
    std::fs::copy(fixture(name), &map).expect("the fixture copies");
    map
}

/// Bytes and modification time of every file under `root`.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder reads") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let meta = std::fs::metadata(&path).expect("metadata");
                let bytes = std::fs::read(&path).expect("a file reads");
                files.insert(path, (bytes, meta.modified().expect("a time")));
            }
        }
    }
    files
}

/// Run `command` with stdin held open and nothing written to it, so a read
/// would block; fail past a minute rather than hang.
fn run_without_stdin(mut command: Command) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("prl-build spawns");
    let _stdin = child.stdin.take();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().expect("prl-build is waited on").is_some() {
            return child.wait_with_output().expect("prl-build's output");
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("prl-build --leaks did not finish: it may be reading stdin");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn report(output: &Output) -> serde_json::Value {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is one JSON object ({error}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

/// A full build of `map`, quick settings, warnings at `warn`.
fn build(map: &Path, extra: &[&str]) -> Output {
    prl_build()
        .env("RUST_LOG", "warn")
        .arg(map)
        .arg("-o")
        .arg(map.with_extension("prl"))
        .args([
            "--no-cache",
            "--no-tui",
            "--sh-probe-spacing",
            "4",
            "--lightmap-density",
            "0.25",
        ])
        .args(extra)
        .output()
        .expect("prl-build runs")
}

fn logs(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn leak_only_run_writes_nothing_creates_nothing_and_reads_no_stdin() {
    let dir = fixture_dir("leak-only");
    let map = place(&dir, "opened");
    let cache = dir.join("absent-cache");
    let baked = dir.join("baked");
    let missing = dir.join("missing");
    let before = snapshot(&dir);

    let mut command = prl_build();
    command
        .arg(&map)
        .arg("--leaks")
        .arg("--leak-from")
        .arg("128,128,64")
        .arg("-o")
        .arg(missing.join("out.prl"))
        .arg("--cache-dir")
        .arg(&cache)
        .arg("--baked-root")
        .arg(&baked);
    let output = run_without_stdin(command);
    let records = report(&output);
    assert_eq!(records["probe"], "empty");
    let seeds = records["seeds"].as_array().expect("seeds");
    assert_eq!(seeds.len(), 2, "{records}");
    assert_eq!(seeds[0]["entity"], 2);
    assert_eq!(seeds[0]["classname"], "light");
    assert_eq!(seeds[0]["outcome"], "leaks");
    assert_eq!(seeds[1]["from"], 0);
    assert_eq!(seeds[1]["outcome"], "leaks");

    assert!(snapshot(&dir) == before, "the leak-only run changed a file");
    for folder in [&cache, &baked, &missing] {
        assert!(!folder.exists(), "{} was created", folder.display());
    }
}

/// Close the window of `map`'s leaking room, which starts at `y0` map units
/// along its east wall, with a brush wearing `fences/grate`, the first brush
/// of the map.
fn plug_window(map: &Path, y0: i32) {
    let text = std::fs::read_to_string(map)
        .expect("the fixture reads")
        .replace("\r\n", "\n");
    let y1 = y0 + 64;
    let grate = format!(
        "{{
( 256 0 0 ) ( 256 1 0 ) ( 256 0 1 ) fences/grate 0 0 0 1 1
( 272 0 0 ) ( 272 0 1 ) ( 272 1 0 ) fences/grate 0 0 0 1 1
( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) fences/grate 0 0 0 1 1
( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) fences/grate 0 0 0 1 1
( 0 0 32 ) ( 1 0 32 ) ( 0 1 32 ) fences/grate 0 0 0 1 1
( 0 0 96 ) ( 0 1 96 ) ( 1 0 96 ) fences/grate 0 0 0 1 1
}}
"
    );
    let world = "\"classname\" \"worldspawn\"\n";
    assert_eq!(text.matches(world).count(), 1);
    let plugged = text.replacen(world, &format!("{world}{grate}"), 1);
    std::fs::write(map, plugged).expect("the map writes");
}

/// Write the grate's diffuse: opaque but for one texel of `alpha`.
fn paint_grate(dir: &Path, alpha: u8) {
    let diffuse = dir.join("textures/fences/grate.png");
    std::fs::create_dir_all(diffuse.parent().unwrap()).expect("a textures folder");
    let mut image = image::RgbaImage::from_pixel(8, 8, image::Rgba([90, 90, 90, 255]));
    image.get_pixel_mut(3, 3).0[3] = alpha;
    image.save(&diffuse).expect("the diffuse writes");
}

// The leak-only mode seals and opens what a build does: a brush that fills
// the hall's window seals it in an opaque texture and leaves it open in one
// with alpha holes. Reading the textures writes nothing.
#[test]
fn leak_only_run_leaves_a_window_open_behind_a_see_through_brush() {
    let dir = fixture_dir("leak-only-fence");
    let map = place(&dir, "opened");
    plug_window(&map, 96);
    let toml = dir.join("materials.toml");
    let cache = dir.join("absent-cache");

    for (alpha, keys, expected) in [
        (255, "", "sealed"),
        (0, "", "leaks"),
        (0, "surface = \"opaque\"", "sealed"),
        (200, "surface = \"translucent\"", "leaks"),
    ] {
        paint_grate(&dir, alpha);
        std::fs::write(&toml, format!("[\"fences/grate\"]\n{keys}\n")).expect("toml writes");
        let before = snapshot(&dir);
        let mut command = prl_build();
        command
            .arg(&map)
            .arg("--leaks")
            .arg("--cache-dir")
            .arg(&cache);
        let records = report(&run_without_stdin(command));
        assert_eq!(
            records["seeds"][0]["outcome"], expected,
            "alpha {alpha}, `{keys}`: {records}"
        );
        // A leak names the brush: the first of the map's first entity.
        let named = match expected {
            "leaks" => serde_json::json!([
                {"entity": 0, "brush": 0, "texture": "fences/grate"}
            ]),
            _ => serde_json::Value::Null,
        };
        assert_eq!(records["seeds"][0]["see_through"], named, "{records}");
        assert!(snapshot(&dir) == before, "the leak-only run changed a file");
        assert!(!cache.exists(), "the leak-only run made a cache");
    }
}

#[test]
fn a_build_names_the_see_through_brush_a_leak_goes_through_and_the_gate_fails_on_it() {
    let dir = fixture_dir("build-fence");
    // The hall keeps its light, so the build has a lit room left to bake.
    let map = place(&dir, "annex-lit");
    plug_window(&map, 608);
    let warning = "Its way out crosses a see-through brush, which seals nothing: \
                   entity 0 'worldspawn' brush 0 ('fences/grate')";

    paint_grate(&dir, 0);
    let output = build(&map, &[]);
    assert!(output.status.success(), "{}", logs(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches(warning).count(), 1, "{}", logs(&output));
    let output = build(&map, &["--fail-on-leak"]);
    assert!(!output.status.success(), "{}", logs(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("through see-through entity 0 'worldspawn' brush 0 ('fences/grate')"),
        "{}",
        logs(&output)
    );

    paint_grate(&dir, 255);
    let output = build(&map, &["--fail-on-leak"]);
    assert!(output.status.success(), "{}", logs(&output));
    assert!(!logs(&output).contains("Leak:"), "{}", logs(&output));
}

// Nothing solid is left to build cells from. The author reads the leak and
// that reason, not an encoder's.
#[test]
fn a_build_of_see_through_brushes_alone_warns_of_the_leak_and_says_why_it_stops() {
    let dir = fixture_dir("build-all-fence");
    let map = place(&dir, "sealed");
    let text = std::fs::read_to_string(&map).expect("the fixture reads");
    std::fs::write(&map, text.replace(" wall ", " fences/grate ")).expect("the map writes");
    paint_grate(&dir, 0);

    let output = build(&map, &[]);
    assert!(!output.status.success(), "{}", logs(&output));
    let logs = logs(&output);
    for told in [
        "Its way out crosses a see-through brush, which seals nothing: \
         entity 0 'worldspawn' brush 1 ('fences/grate')",
        "every world brush is see-through",
    ] {
        assert!(logs.contains(told), "{told}: {logs}");
    }
    assert!(!logs.contains("cannot encode"), "{logs}");
}

#[test]
fn leak_only_run_leaves_an_over_budget_cache_of_another_map_byte_unchanged() {
    let dir = fixture_dir("leak-only-cache");
    let cache = dir.join("cache");
    let other = place(&dir, "sealed");
    let warm = prl_build()
        .arg(&other)
        .arg("-o")
        .arg(other.with_extension("prl"))
        .arg("--cache-dir")
        .arg(&cache)
        .args([
            "--no-tui",
            "--sh-probe-spacing",
            "4",
            "--lightmap-density",
            "0.25",
        ])
        .output()
        .expect("prl-build runs");
    assert!(warm.status.success(), "{}", logs(&warm));
    let held = snapshot(&cache);
    assert!(!held.is_empty(), "the other map's build filled the cache");

    let map = place(&dir, "opened");
    let mut command = prl_build();
    command
        .arg(&map)
        .arg("--leaks")
        .arg("--cache-dir")
        .arg(&cache)
        .arg("--cache-max-size")
        .arg("1");
    report(&run_without_stdin(command));
    assert!(
        snapshot(&cache) == held,
        "the leak-only run touched the cache"
    );
}

#[test]
fn a_build_warns_per_leaking_entity_and_fail_on_leak_gates_it() {
    let dir = fixture_dir("build-gate");
    let leaking = place(&dir, "annex-lit");
    let sealed = place(&dir, "annex-sealed");
    let warning = "Leak: entity 4 'light' at origin \"128 640 64\" is reachable from outside";

    let output = build(&leaking, &[]);
    assert!(output.status.success(), "{}", logs(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.matches(warning).count(),
        1,
        "the build summary names the leaking light once\n{}",
        logs(&output)
    );
    assert_eq!(
        stdout.matches("Leak:").count(),
        1,
        "only the leaking light warns\n{}",
        logs(&output)
    );

    let output = build(&sealed, &[]);
    assert!(output.status.success(), "{}", logs(&output));
    assert!(!logs(&output).contains("Leak:"), "{}", logs(&output));

    std::fs::remove_file(leaking.with_extension("prl")).expect("the first build wrote a PRL");
    let output = build(&leaking, &["--fail-on-leak"]);
    assert!(!output.status.success(), "{}", logs(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("--fail-on-leak: the outside reaches 1 point entity: entity 4 'light'"),
        "{}",
        logs(&output)
    );
    assert!(
        !leaking.with_extension("prl").exists(),
        "a failed build writes no PRL"
    );

    let output = build(&sealed, &["--fail-on-leak"]);
    assert!(output.status.success(), "{}", logs(&output));
}

#[test]
fn leak_flags_refuse_each_other_and_a_bad_point() {
    let dir = fixture_dir("leak-flags");
    let map = place(&dir, "sealed");
    for (args, message) in [
        (&["--leak-from", "1,2,3"][..], "pass --leaks with it"),
        (&["--leaks", "--fail-on-leak"][..], "pass one"),
        (
            &["--leaks", "--leak-from", "1,2"][..],
            "--leak-from must be three numbers",
        ),
        (
            &["--leaks", "--leak-from", "a,b,c"][..],
            "--leak-from must be three numbers",
        ),
    ] {
        let output = prl_build().arg(&map).args(args).output().expect("runs");
        assert!(!output.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{args:?}: {}",
            logs(&output)
        );
    }
}
