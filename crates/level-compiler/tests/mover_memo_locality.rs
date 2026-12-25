//! Local-edit locality of the mover memos through the binary: two sealed rooms, each with
//! one static light and one sliding plate. A far sealed room written ahead of every brush,
//! renumbering them and growing the grid's low edge, hits every mover direct and
//! light-probe entry (L2); a brush edit inside one room's light reach re-bakes that light's
//! entries and hits the other room's (L9); writing a light ahead of the others keeps every
//! other light's id 35, 41 and 47 entry. The pose and absent-bounce memos read the whole
//! multi-bounce field: a brush and side reorder hits every pose, an evicted id-34 volume
//! entry still serves every pose, and the far room misses every pose. A side reorder of a
//! two-brush mover moves its posed cuts and re-keys every pose. Every warm PRL equals the
//! edited map's cold PRL.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

mod mover_cache_support;
mod prl_build_support;

use std::path::Path;
use std::process::Output;

use mover_cache_support::{assert_logged, box_brush, light, mover_with, waypoint};
use prl_build_support::{
    BuildDir, REACH_VERIFY_ENV, assert_shared_baked_root_only_read, cache_entry_payload, copy_dir,
    link_dev_textures, prl_build, shared_baked_root,
};

/// Room B's offset along x from room A, in map units.
const ROOM_B: i32 = 1024;

/// What an edit changes in the base map.
#[derive(Clone, Copy, Default)]
struct Edit {
    /// A third sealed room written ahead of every other brush, west of room
    /// A and outside both lights' reach.
    far_room_ahead: bool,
    /// A crate on room A's floor, inside its light's reach.
    crate_in_a: bool,
    /// A third light written ahead of both rooms' lights, in room B's far
    /// corner, reaching neither mover nor room A.
    light_ahead: bool,
    /// Room B's brushes written ahead of room A's, and every room brush's
    /// sides in reverse: a renumbering that moves no geometry.
    reordered: bool,
    /// Each plate carries a knob: a second brush sunk into the middle of
    /// its top, so the top's posed side is the plate's top less the knob.
    knobbed: bool,
    /// Every mover brush's sides in reverse: a re-save that moves no
    /// geometry.
    mover_sides_reversed: bool,
}

/// A sealed 512 u room at x offset `ox`: floor, ceiling and four walls.
fn room(ox: i32) -> Vec<String> {
    vec![
        box_brush([ox - 272, -272, -16], [ox + 272, 272, 0], 1),
        box_brush([ox - 272, -272, 256], [ox + 272, 272, 272], 1),
        box_brush([ox - 272, -272, 0], [ox - 256, 272, 256], 1),
        box_brush([ox + 256, -272, 0], [ox + 272, 272, 256], 1),
        box_brush([ox - 256, -272, 0], [ox + 256, -256, 256], 1),
        box_brush([ox - 256, 256, 0], [ox + 256, 272, 256], 1),
    ]
}

/// The far room's offset along x: its east wall ends 480 u west of room A's
/// west wall, past light A's reach. It shares every y and z plane with the
/// two rooms, so no split plane of its own crosses a face they own.
const FAR_ROOM: i32 = -1024;

/// The plate's centre height, between the world lattice's probe planes, as
/// in the mover cache fixture.
const PLATE_Z: i32 = 112;

fn plate(name: &str, ox: i32, edit: Edit) -> Vec<String> {
    let mut brushes = vec![box_brush(
        [ox - 64, -64, PLATE_Z - 8],
        [ox + 64, 64, PLATE_Z + 8],
        1,
    )];
    if edit.knobbed {
        brushes.push(box_brush(
            [ox - 16, -16, PLATE_Z],
            [ox + 16, 16, PLATE_Z + 16],
            1,
        ));
    }
    if edit.mover_sides_reversed {
        brushes = brushes.iter().map(|brush| sides_reversed(brush)).collect();
    }
    vec![
        mover_with(name, &format!("{name}_a"), "", brushes.join("\n")),
        waypoint(&format!("{name}_a"), &format!("{name}_b"), [ox, 0, PLATE_Z]),
        waypoint(&format!("{name}_b"), "", [ox, 192, PLATE_Z]),
    ]
}

/// `brush` with its side lines in reverse order.
fn sides_reversed(brush: &str) -> String {
    let lines: Vec<&str> = brush.lines().collect();
    let (open, sides, close) = (lines[0], &lines[1..lines.len() - 1], lines[lines.len() - 1]);
    std::iter::once(open)
        .chain(sides.iter().rev().copied())
        .chain(std::iter::once(close))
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
                .map(|b| sides_reversed(b)),
        );
    } else {
        world.extend(room(0));
        world.extend(room(ROOM_B));
    }
    if edit.crate_in_a {
        world.push(box_brush([128, -200, 0], [192, -136, 64], 1));
    }
    let mut entities = vec![
        format!("{{\n\"classname\" \"worldspawn\"\n{}\n}}", world.join("\n")),
        "{\n\"classname\" \"player_spawn\"\n\"origin\" \"-192 0 32\"\n}".to_string(),
    ];
    if edit.light_ahead {
        entities.push(light([ROOM_B + 200, -200, 200], 64, ""));
    }
    entities.extend([
        light([0, 0, 224], 288, ""),
        light([ROOM_B, 0, 224], 288, ""),
    ]);
    entities.extend(plate("plate_a", 0, edit));
    entities.extend(plate("plate_b", ROOM_B, edit));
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
    let input = maps.join("mover-memo-locality.map");
    let map_text = map(edit);
    std::fs::write(&input, &map_text).expect("write fixture map");
    let prl = dir.path().join("mover-memo-locality.prl");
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

/// The base map built into a fresh cache; the cache directory.
fn base_cache() -> tempfile::TempDir {
    base_cache_of(Edit::default())
}

/// `base` built into a fresh cache; the cache directory.
fn base_cache_of(base: Edit) -> tempfile::TempDir {
    let cache = tempfile::tempdir().expect("cache dir");
    build(base, Some(cache.path()));
    cache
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

// L2 (mover direct and light-probe halves): a far sealed room written ahead
// of every brush renumbers every face and grows the probe grid's low edge,
// but reaches no light: every mover direct and light-probe entry hits, and
// the warm PRL equals the cold one.
#[test]
fn a_far_room_ahead_renumbering_and_growing_the_grid_hits_every_mover_light_entry() {
    let cache = base_cache();
    let logs = warm_equals_cold(
        Edit {
            far_room_ahead: true,
            ..Edit::default()
        },
        cache.path(),
    );
    assert_logged(&logs, "[cache] mover_probe_direct hit (2 light(s))");
    assert_logged(&logs, "[cache] mover_light_probes hit (2 light(s))");
    // The room adds faces to the field every pose reads: each re-bakes.
    assert_every_pose_missed(&logs);
}

/// The pose memo's miss line names every pose it probed.
fn assert_every_pose_missed(logs: &str) {
    let line = logs
        .lines()
        .find(|line| line.contains("[cache] mover_probe_bounce miss ("))
        .unwrap_or_else(|| panic!("a pose memo miss line\n{logs}"));
    let share = line
        .split("miss (")
        .nth(1)
        .and_then(|rest| rest.split(" pose(s)").next())
        .expect("a pose share");
    let (missed, probed) = share.split_once(" of ").expect("missed of probed");
    assert_eq!(missed, probed, "every pose re-bakes: {line}");
}

// L6 (pose and absent-bounce halves): room B's brushes written ahead of room
// A's and every room brush's sides reversed move no geometry, material or
// light: every pose of both plates hits, and the warm PRL equals the cold
// one.
#[test]
fn a_brush_and_side_reorder_hits_every_pose_memo() {
    let cache = base_cache();
    let logs = warm_equals_cold(
        Edit {
            reordered: true,
            ..Edit::default()
        },
        cache.path(),
    );
    assert_logged(
        &logs,
        "[cache] mover_probe_bounce hit (12 pose(s) of 2 mover(s))",
    );
}

// Posed solids: each plate is two brushes, a knob sunk into the middle of
// its top, so each pose cuts the plate's top side by the knob's planes,
// in the knob's side order. Writing every mover brush's sides in reverse
// moves those cuts, and the pose memo folds the cut pieces as they are: the
// key changes, every pose re-bakes, and the warm PRL equals the cold one. A
// reorder never serves another order's pieces.
#[test]
fn a_mover_side_reorder_that_moves_a_posed_cut_rekeys_its_poses_and_equals_cold() {
    let knobbed = Edit {
        knobbed: true,
        ..Edit::default()
    };
    let cache = base_cache_of(knobbed);
    let logs = warm_equals_cold(
        Edit {
            mover_sides_reversed: true,
            ..knobbed
        },
        cache.path(),
    );
    assert_logged(
        &logs,
        "[cache] mover_probe_bounce miss (12 of 12 pose(s) re-bake, over 2 of 2 mover(s))",
    );
}

/// Delete id 34's volume entry from `cache`: the one entry whose payload is
/// a length-prefixed id-34 section, `SH_VOLUME_VERSION` first.
fn forget_volume(cache: &Path) {
    let version = postretro_level_format::sh_volume::SH_VOLUME_VERSION.to_le_bytes();
    let volumes: Vec<_> = std::fs::read_dir(cache)
        .expect("list cache")
        .map(|entry| entry.expect("cache entry").path())
        .filter(|path| path.is_file())
        .filter(|path| {
            let bytes = std::fs::read(path).expect("read cache entry");
            let Some(payload) = cache_entry_payload(&bytes) else {
                return false;
            };
            let section = payload
                .get(..8)
                .map(|len| u64::from_le_bytes(len.try_into().expect("eight bytes")));
            section.is_some_and(|len| len.saturating_add(8) <= payload.len() as u64)
                && payload.get(8..12) == Some(&version[..])
        })
        .collect();
    assert_eq!(volumes.len(), 1, "one id-34 volume entry: {volumes:?}");
    std::fs::remove_file(&volumes[0]).expect("delete the volume entry");
}

// An unedited map over a cache that lost id 34's volume entry alone (an
// eviction) re-gathers id 34, but its pose memos key on the whole world by
// stable content, not on the volume key: every pose hits and reads back
// against the freshly gathered id 34, and the warm PRL equals the cold one.
#[test]
fn an_evicted_volume_entry_still_serves_every_pose() {
    let cache = base_cache();
    forget_volume(cache.path());
    let logs = warm_equals_cold(Edit::default(), cache.path());
    assert_logged(&logs, "[cache] sh_base_volume miss");
    assert_logged(
        &logs,
        "[cache] mover_probe_bounce hit (12 pose(s) of 2 mover(s))",
    );
}

// L9 (mover direct and light-probe halves): a crate inside room A's light
// reach re-bakes that light's direct entry and re-gates its probes; room B's
// light hits both, and the warm PRL equals the cold one.
#[test]
fn a_brush_edit_in_one_rooms_light_reach_rebakes_only_that_lights_mover_entries() {
    let cache = base_cache();
    let logs = warm_equals_cold(
        Edit {
            crate_in_a: true,
            ..Edit::default()
        },
        cache.path(),
    );
    assert_logged(
        &logs,
        "[cache] mover_probe_direct miss (1 of 2 light(s) re-bake)",
    );
    assert_logged(
        &logs,
        "[cache] mover_light_probes miss (1 of 2 light(s) re-gate)",
    );
}

// Light seed axis: a light written ahead of both rooms' lights shifts every
// later light's list position but seeds no other light: id 35 re-bakes the
// new light alone, ids 41 and 47 (where the map gives them lights) re-bake
// at most that one, and the warm PRL equals the cold one.
#[test]
fn a_light_written_ahead_keeps_every_other_lights_probe_point_entries() {
    let cache = base_cache();
    let logs = warm_equals_cold(
        Edit {
            light_ahead: true,
            ..Edit::default()
        },
        cache.path(),
    );
    assert_logged(
        &logs,
        "[cache] direct_sh_volume miss (1 of 3 light(s) re-bake)",
    );
    for stage in ["direct_sh_delta_light", "billboard_direct_scatter"] {
        let prefix = format!("[cache] {stage} ");
        for line in logs.lines().filter(|line| line.contains(&prefix)) {
            assert!(
                line.contains(&format!("{prefix}hit ("))
                    || line.contains(&format!("{prefix}miss (1 of ")),
                "{stage} keeps every other light's entry: {line}"
            );
        }
    }
}
