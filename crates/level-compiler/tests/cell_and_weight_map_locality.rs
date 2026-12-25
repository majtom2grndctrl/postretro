//! Local-edit locality of the camera-cell walk entries and the (face, light) weight-map
//! entries through the binary: two sealed rooms, each split by a wall with a doorway and lit
//! by one animated light. A crate in room A re-walks only camera cells whose walks read the
//! cells it changed and re-bakes only light A's entries (L11); a far room written ahead of
//! every brush renumbers every face and cell yet serves every old camera cell and every
//! weight-map entry (L2); room B's brushes written first with every side's plane points
//! rotated serve both too (L6). Every warm PRL equals the edited map's cold PRL.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

mod mover_cache_support;
mod prl_build_support;

use std::path::Path;
use std::process::Output;

use mover_cache_support::{box_brush, light};
use prl_build_support::{
    BuildDir, REACH_VERIFY_ENV, assert_shared_baked_root_only_read, copy_dir, link_dev_textures,
    prl_build, shared_baked_root,
};

/// Room B's offset along x from room A, in map units.
const ROOM_B: i32 = 1024;
/// The far room's offset: west of room A, past either light's reach.
const FAR_ROOM: i32 = -1024;

#[derive(Clone, Copy, Default)]
struct Edit {
    /// A third room written ahead of every other brush.
    far_room_ahead: bool,
    /// A crate on room A's floor, inside light A's reach.
    crate_in_a: bool,
    /// Room B's brushes written ahead of room A's, every side's plane
    /// points rotated.
    reordered: bool,
}

/// A sealed 512 u room at x offset `ox`, split at `ox` by a wall with a
/// 128 u doorway: floor, ceiling, four walls, two wall pieces and a lintel.
fn room(ox: i32) -> Vec<String> {
    vec![
        box_brush([ox - 272, -272, -16], [ox + 272, 272, 0], 1),
        box_brush([ox - 272, -272, 256], [ox + 272, 272, 272], 1),
        box_brush([ox - 272, -272, 0], [ox - 256, 272, 256], 1),
        box_brush([ox + 256, -272, 0], [ox + 272, 272, 256], 1),
        box_brush([ox - 256, -272, 0], [ox + 256, -256, 256], 1),
        box_brush([ox - 256, 256, 0], [ox + 256, 272, 256], 1),
        box_brush([ox - 8, -256, 0], [ox + 8, -64, 256], 1),
        box_brush([ox - 8, 64, 0], [ox + 8, 256, 256], 1),
        box_brush([ox - 8, -64, 128], [ox + 8, 64, 256], 1),
    ]
}

/// `brush` with every side's three plane points rotated one place: the same
/// planes, written differently.
fn plane_points_rotated(brush: &str) -> String {
    brush
        .lines()
        .map(|line| {
            let Some(rest) = line.strip_prefix("( ") else {
                return line.to_string();
            };
            let points: Vec<&str> = rest.splitn(4, " ) ").collect();
            let [a, b, c, texture] = points[..] else {
                return line.to_string();
            };
            let c = c.trim_start_matches("( ");
            let (b, texture) = (b.trim_start_matches("( "), texture);
            format!("( {b} ) ( {c} ) ( {a} ) {texture}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn map(edit: Edit) -> String {
    let mut world = Vec::new();
    if edit.far_room_ahead {
        world.extend(room(FAR_ROOM));
    }
    if edit.reordered {
        world.extend(
            room(ROOM_B)
                .iter()
                .chain(&room(0))
                .map(|brush| plane_points_rotated(brush)),
        );
    } else {
        world.extend(room(0));
        world.extend(room(ROOM_B));
    }
    if edit.crate_in_a {
        world.push(box_brush([-200, -40, 0], [-136, 40, 64], 1));
    }
    let animated = "\"style\" \"1\"\n";
    let entities = [
        format!("{{\n\"classname\" \"worldspawn\"\n{}\n}}", world.join("\n")),
        "{\n\"classname\" \"player_spawn\"\n\"origin\" \"-128 0 32\"\n}".to_string(),
        light([-128, 0, 192], 288, animated),
        light([ROOM_B - 128, 0, 192], 288, animated),
        light([128, 0, 192], 288, ""),
        light([ROOM_B + 128, 0, 192], 288, ""),
    ];
    entities.join("\n") + "\n"
}

struct Built {
    _dir: BuildDir,
    prl: std::path::PathBuf,
    logs: String,
}

/// Build `edit`'s map: cold (`None`) or warm over `cache`.
fn build(edit: Edit, cache: Option<&Path>) -> Built {
    let dir = BuildDir::temp();
    let maps = dir.path().join("maps");
    std::fs::create_dir_all(&maps).expect("create maps directory");
    link_dev_textures(dir.path());
    let input = maps.join("cell-weight-locality.map");
    let map_text = map(edit);
    std::fs::write(&input, &map_text).expect("write fixture map");
    let prl = dir.path().join("cell-weight-locality.prl");
    let mut command = prl_build();
    command
        .env("RUST_LOG", "info")
        .arg(&input)
        .arg("-o")
        .arg(&prl)
        .args(["--no-tui", "--jobs", "6"])
        .args(["--sh-probe-spacing", "1", "--lightmap-density", "0.25"])
        .arg("--baked-root")
        .arg(shared_baked_root(&map_text));
    match cache {
        None => {
            command.arg("--no-cache");
        }
        Some(cache) => {
            command
                .env(REACH_VERIFY_ENV, "0")
                .arg("--cache-dir")
                .arg(cache);
        }
    }
    let output: Output = command.output().expect("spawn prl-build");
    assert_shared_baked_root_only_read();
    let logs = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "prl-build failed\n{logs}");
    Built {
        _dir: dir,
        prl,
        logs,
    }
}

/// The base map built into a fresh cache: the cache and the build's log.
fn base_cache() -> (tempfile::TempDir, String) {
    let cache = tempfile::tempdir().expect("cache dir");
    let built = build(Edit::default(), Some(cache.path()));
    (cache, built.logs)
}

/// Build `edit` warm over a copy of `cache` and cold; assert the PRLs are
/// byte-identical. The warm log.
fn warm_equals_cold(edit: Edit, cache: &Path) -> String {
    let copy = tempfile::tempdir().expect("cache copy");
    copy_dir(cache, copy.path());
    let warm = build(edit, Some(copy.path()));
    let cold = build(edit, None);
    let (a, b) = (
        std::fs::read(&warm.prl).expect("warm PRL"),
        std::fs::read(&cold.prl).expect("cold PRL"),
    );
    assert!(
        a == b,
        "warm equals cold: {} B against {} B, first difference at byte {:?}",
        a.len(),
        b.len(),
        a.iter().zip(&b).position(|(a, b)| a != b)
    );
    warm.logs
}

/// Every decimal number in `text`, in order.
fn numbers(text: &str) -> Vec<usize> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|word| !word.is_empty())
        .map(|word| word.parse().expect("a count"))
        .collect()
}

/// The camera-cell walk line's `(served, cameras, walked)`; on a
/// whole-section hit, which samples nothing, `None`.
fn walks(logs: &str) -> Option<(usize, usize, usize)> {
    let needle = "[cache] cell_residency_walk ";
    let Some(line) = logs.lines().find(|line| line.contains(needle)) else {
        assert!(
            logs.contains("[cache] cell_residency_set hit"),
            "a walk line or a section hit\n{logs}"
        );
        return None;
    };
    let counts = line.split(needle).nth(1).expect("counts");
    match numbers(counts.split(';').next().expect("served, walked"))[..] {
        [served, cameras, walked] => Some((served, cameras, walked)),
        ref other => panic!("served, cameras, walked: {other:?} in {line}"),
    }
}

/// Each animated light's `(served, baked)` weight-map entries, in light
/// order: light A, then light B. Empty on a whole-section hit.
fn weight_entries(logs: &str) -> Vec<(usize, usize)> {
    let needle = "[cache] animated_lm_weight_map_entry light ";
    logs.lines()
        .filter(|line| line.contains(needle))
        .map(|line| {
            let counts = line.rsplit(": ").next().expect("counts after the label");
            match numbers(counts)[..] {
                [served, baked] => (served, baked),
                ref other => panic!("served, baked: {other:?} in {line}"),
            }
        })
        .collect()
}

/// The base build's camera cells.
fn base_cameras(base: &str) -> usize {
    walks(base)
        .expect("the base build samples every camera cell")
        .1
}

// L11: a crate on room A's floor, inside light A's reach, re-cuts room A's
// cells. Room B's camera cells, whose walks never read room A, are served;
// some of room A's re-walk. Light A re-bakes entries; every light-B entry is
// served. The warm PRL equals the cold one.
#[test]
fn a_crate_in_one_room_rewalks_and_rebakes_only_what_reads_it() {
    let (cache, base) = base_cache();
    let cameras = base_cameras(&base);
    let logs = warm_equals_cold(
        Edit {
            crate_in_a: true,
            ..Edit::default()
        },
        cache.path(),
    );
    let (served, now, walked) = walks(&logs).expect("the crate misses the section memo");
    assert!(served > 0 && walked > 0, "{served} served, {walked} walked");
    assert!(
        served < cameras,
        "room A's cells re-walk: {served} of {cameras}"
    );
    assert_eq!(served + walked, now);
    let lights = weight_entries(&logs);
    assert_eq!(lights.len(), 2, "{lights:?}");
    assert!(lights[0].1 > 0, "light A re-bakes: {:?}", lights[0]);
    assert_eq!(
        lights[1].1, 0,
        "light B serves every entry: {:?}",
        lights[1]
    );
    assert!(lights[1].0 > 0);
}

// L2: a far sealed room written ahead of every brush renumbers every face
// and cell, but no light reaches it and no walk of rooms A or B reads it:
// every old camera cell and every weight-map entry is served. The warm PRL
// equals the cold one.
#[test]
fn a_far_room_ahead_serves_every_old_camera_cell_and_weight_map_entry() {
    let (cache, base) = base_cache();
    let cameras = base_cameras(&base);
    let logs = warm_equals_cold(
        Edit {
            far_room_ahead: true,
            ..Edit::default()
        },
        cache.path(),
    );
    let (served, now, walked) = walks(&logs).expect("the far room misses the section memo");
    assert_eq!(served, cameras, "every old camera cell serves");
    assert_eq!(walked, now - cameras, "only the far room's cells walk");
    assert_every_weight_map_entry_served(&logs);
}

// L6: room B's brushes written ahead of room A's, every side's plane points
// rotated: no geometry or BSP split moves, and every camera cell and
// weight-map entry is served. The warm PRL equals the cold one. (Reversing
// side order here moves a split at the doorway wall and re-cuts its faces,
// which L6 leaves out.)
#[test]
fn a_brush_reorder_with_rotated_plane_points_serves_every_camera_cell_and_weight_map_entry() {
    let (cache, base) = base_cache();
    let cameras = base_cameras(&base);
    let logs = warm_equals_cold(
        Edit {
            reordered: true,
            ..Edit::default()
        },
        cache.path(),
    );
    if let Some(walks) = walks(&logs) {
        assert_eq!(walks, (cameras, cameras, 0));
    }
    assert_every_weight_map_entry_served(&logs);
}

/// Every animated light's weight-map entries served, or the whole-section
/// memo hit.
fn assert_every_weight_map_entry_served(logs: &str) {
    let lights = weight_entries(logs);
    if lights.is_empty() {
        assert!(
            logs.contains("[cache] animated_lm_weight_maps hit"),
            "entry lines or a section hit\n{logs}"
        );
    }
    for (served, baked) in lights {
        assert_eq!(baked, 0, "every weight-map entry serves");
        assert!(served > 0);
    }
}
