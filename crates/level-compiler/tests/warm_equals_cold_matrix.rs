//! The warm-equals-cold acceptance matrix (W1–W13, L3, L6) through the binary, over one
//! fixture family (`warm_matrix_support`): each case builds the base map cold into a cache,
//! then its edit warm over a copy of that cache and cold with `--no-cache`, and asserts the
//! two PRLs are byte-identical. Chains (W5, W6, W13) build each step warm over the cache
//! the step before left. Row-specific assertions sit beside each case.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

mod prl_build_support;
mod warm_matrix_support;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use prl_build_support::fixture_dir;
use warm_matrix_support::props::slopes;
use warm_matrix_support::{
    Brush, Built, Cache, Light, ROOM_B, Scene, WALL, assert_costs_no_more_than_a_no_op, build,
    copied, seeded, warm_equals_cold,
};

/// The base map built into a cache, once per test process.
fn base() -> &'static Path {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let state = fixture_dir("warm-matrix-base");
        build(&Scene::default(), Cache::Warm(&state), &[]);
        state
    })
}

/// `edit` of the base map, warm over a copy of the base cache, against
/// cold. The warm build.
fn edited(case: &str, edit: impl FnOnce(&mut Scene)) -> Built {
    let mut scene = Scene::default();
    edit(&mut scene);
    assert_ne!(scene, Scene::default(), "{case}: the edit changes the map");
    let state = copied(base());
    warm_equals_cold(case, &scene, state.path(), Some(base()))
}

/// One named step of a chain.
type Step<'a> = (&'a str, &'a dyn Fn(&mut Scene));

/// A chain of edits, each built warm over the cache the step before left,
/// each against its cold build.
fn chain(steps: &[Step<'_>]) -> Vec<Built> {
    let state = copied(base());
    let mut scene = Scene::default();
    let mut built = Vec::new();
    for (case, edit) in steps {
        let before = copied(state.path());
        edit(&mut scene);
        built.push(warm_equals_cold(
            case,
            &scene,
            state.path(),
            Some(before.path()),
        ));
    }
    built
}

// W1: a brush moved inside one room.
#[test]
fn w1_a_brush_moved_inside_one_room() {
    let warm = edited("W1 crate moved", |scene| scene.crate_at[1] += 32);
    assert!(
        warm.costs().contains_key("Lightmap Bake"),
        "the crate's edit re-traces texels locally: {:?}",
        warm.costs()
    );
}

// W2: a brush added earlier in file order renumbers every face after it.
#[test]
fn w2_a_brush_added_earlier_in_file_order() {
    edited("W2 pillar ahead", |scene| {
        scene.ahead.push(Brush::cuboid(
            [ROOM_B + 128, 96, 0],
            [ROOM_B + 160, 128, 128],
            WALL,
        ));
    });
}

// W3 and L3: moving room A's doorway wall moves the BSP splits its planes
// lay across the room, re-cutting the floor, ceiling and side walls (brushes
// the edit never touched). The warm build equals cold; its Build Summary
// names the re-partition with the re-cut face count, names the wall's three
// edited brushes as changed and none of the re-cut ones; room B's light,
// whose reach the edit misses, re-traces nothing.
#[test]
fn w3_l3_an_edit_moving_an_upper_split_names_the_repartition() {
    let warm = edited("W3 doorway wall moved", |scene| scene.divider_x += 32);
    let costs = warm.costs();
    assert!(!costs.is_empty(), "the edit re-traces");
    for (stage, cost) in &costs {
        assert!(cost.recut_faces > 0, "{stage}: re-cut faces: {cost:?}");
        assert!(cost.recut_brushes > 0, "{stage}: {cost:?}");
        // Room A's six and room B's six come first: the wall's three
        // pieces are worldspawn brushes 12 to 14.
        let wall: Vec<String> = (12..15)
            .map(|brush| format!("entity 0 'worldspawn' brush {brush}"))
            .collect();
        assert!(
            !cost.brushes.is_empty() && cost.brushes.iter().all(|brush| wall.contains(brush)),
            "{stage}: only the doorway wall's brushes read as changed: {:?}",
            cost.brushes
        );
    }
    let summary = warm.summary_text();
    let line = summary
        .lines()
        .find(|line| line.trim_start().starts_with("re-partition: "))
        .unwrap_or_else(|| panic!("a re-partition line\n{summary}"));
    let faces = costs.values().map(|cost| cost.recut_faces).max().unwrap();
    assert!(
        line.contains(&format!(" {faces} faces re-cut (in ")),
        "the line counts the re-cut faces: {line}"
    );
    for line in summary.lines().filter(|l| l.contains("re-cut brush: ")) {
        let label = line.split("re-cut brush: ").nth(1).unwrap();
        let changed = format!("changed brush: {label}");
        assert!(
            !summary.lines().any(|line| line.trim() == changed),
            "a re-cut brush is not named changed: {label}\n{summary}"
        );
    }
    println!("{summary}");
}

// W4: an edit that grows the map's bounds (room B's east wall pushed out).
#[test]
fn w4_an_edit_growing_the_bounds() {
    edited("W4 room B lengthened", |scene| scene.room_b_east = 512);
}

// W5: a seal turned into a leak, and back.
#[test]
fn w5_a_seal_turned_into_a_leak_and_back() {
    let steps = chain(&[
        ("W5 leak", &|scene: &mut Scene| scene.leak = true),
        ("W5 sealed again", &|scene: &mut Scene| scene.leak = false),
    ]);
    assert!(
        steps[1].costs().is_empty(),
        "resealing reverts to the base: nothing re-traces: {:?}",
        steps[1].costs()
    );
}

// W6: a light added, deleted, moved, re-tinted, and dimmed to zero.
#[test]
fn w6_a_light_added_deleted_moved_retinted_and_dimmed_to_zero() {
    chain(&[
        ("W6 added", &|scene: &mut Scene| {
            scene.lights.push(Light::at([ROOM_B + 160, -160, 64], 160))
        }),
        ("W6 deleted", &|scene: &mut Scene| {
            scene.lights.remove(0);
        }),
        ("W6 moved", &|scene: &mut Scene| {
            scene.lights[0] = Light::at([ROOM_B - 32, 64, 180], 288)
        }),
        ("W6 re-tinted", &|scene: &mut Scene| {
            scene.lights[0].colour = "255 160 96"
        }),
        ("W6 dimmed to zero", &|scene: &mut Scene| {
            scene.lights[0].brightness = 0
        }),
    ]);
}

// W7: a sun light moved.
#[test]
fn w7_a_sun_moved() {
    edited("W7 sun moved", |scene| scene.sun = Some("-60 150 0"));
}

// W8: a brush edited in a linked group that has a single instance: the
// table's top raised, its one instance re-cloned.
#[test]
fn w8_a_brush_edited_in_a_single_instance_linked_group() {
    let warm = edited("W8 table top raised", |scene| {
        scene.table.content.brushes[0] = Brush::cuboid([-48, -32, 48], [48, 32, 56], WALL);
        scene.table = scene.table.clone().recloned();
    });
    for (stage, cost) in warm.costs() {
        assert!(
            cost.lights.is_empty(),
            "{stage}: no light changed: {cost:?}"
        );
    }
}

// W9: the lamp's arm lengthened in its first instance and re-cloned into
// the second, a quarter-turn instance, the way TrenchBroom's
// transform-and-reclone path writes it; the rotated instance's light is
// rewritten 0.001 u off, as its lower-precision origin rewrite moves it.
#[test]
fn w9_a_linked_group_recloned_with_a_rotated_instance() {
    edited("W9 lamp arm lengthened", |scene| {
        scene.lamp.content.brushes[1] = Brush::cuboid([-4, -4, 152], [4, 64, 160], WALL);
        scene.lamp.light_drift = 0.001;
        scene.lamp = scene.lamp.clone().recloned();
    });
}

// W10 (RW-5): room B's two coincident box tops, differently textured, then
// a pillar written ahead of every brush in room A renumbering every face.
#[test]
fn w10_coincident_faces_then_a_renumbering_edit_elsewhere() {
    edited("W10 pillar ahead in room A", |scene| {
        scene
            .ahead
            .push(Brush::cuboid([160, 100, 0], [192, 132, 128], WALL));
    });
}

// W11 (RW-6): a `_lightmap_scale` region over room A's crate, moving no
// geometry. Room B's light, whose charts the region holds none of,
// re-traces nothing; the re-traced texels are the crate's charts'.
#[test]
fn w11_a_lightmap_scale_change_on_one_brush() {
    let warm = edited("W11 crate at scale 2", |scene| {
        scene.crate_scale = Some("2")
    });
    let costs = warm.costs();
    if let Some(cost) = costs.get("Lightmap Bake") {
        assert!(cost.lights.is_empty(), "no light changed: {cost:?}");
    }
    // Room B's point light reaches none of the crate's charts: any line it
    // logs re-traces nothing.
    let room_b = format!("at origin \"{} 32 200\":", ROOM_B - 64);
    for line in warm.logged(&room_b) {
        assert!(line.contains(": re-traced 0 of"), "{line}");
    }
    let total: u64 = costs.values().map(|cost| cost.samples).sum();
    assert!(total > 0, "the crate's charts re-trace: {costs:?}");
}

// W11b: an oversize cut follows the chart pitch. A skirting board 480 u
// long under a `lightmap_scale_region` cuts in two at scale 85 and in three
// at scale 200, so the scale edit moves its cut lines: the moved pieces take
// new ids, as an id names its corners, and the warm build equals cold.
#[test]
fn w11b_a_lightmap_scale_change_that_moves_an_oversize_cut() {
    let region = |scale| ([-244, 236, -4], [244, 260, 20], scale);
    let base = Scene {
        ahead: vec![Brush::cuboid([-240, 240, 0], [240, 256, 16], WALL)],
        scale_regions: vec![region("85")],
        ..Scene::default()
    };
    let state = seeded(&base);
    let edited = Scene {
        scale_regions: vec![region("200")],
        ..base.clone()
    };
    let warm = warm_equals_cold(
        "W11b skirting at scale 200",
        &edited,
        state.path(),
        Some(state.path()),
    );
    assert!(
        !warm.logged("oversize lightmap face(s) into").is_empty(),
        "the skirting cuts:\n{}",
        warm.stderr
    );
}

// W13 (RW-12): every static light dimmed to zero, then a brush edit, then
// one light restored.
#[test]
fn w13_every_light_dimmed_then_a_brush_edit_then_one_restored() {
    chain(&[
        ("W13 every light at zero", &|scene: &mut Scene| {
            for light in &mut scene.lights {
                light.brightness = 0;
            }
            scene.lamp.light_brightness = 0;
            scene.sun_brightness = 0;
        }),
        ("W13 crate moved in the dark", &|scene: &mut Scene| {
            scene.crate_at[1] += 32
        }),
        ("W13 room A's light restored", &|scene: &mut Scene| {
            scene.lights[0].brightness = 300
        }),
    ]);
}

// L6: re-saves that change no geometry, each over the base cache: every
// room brush's plane points rotated; every world brush's sides written in
// reverse; the world brushes written in reverse order; the bench's rotated
// instance re-cloned from its first (it holds no light, and an earlier save
// wrote its plane points rotated and its sides in reverse); and the first
// three at once. None moves a BSP split: the splitter breaks score ties on
// the plane, never on brush or side order (side order alone once re-cut
// this fixture's bench, 754 new patches at 1 m probe spacing). Each equals
// cold and computes nothing fresh a no-op build does not, outside the
// exempt whole-section stages: every per-light lightmap partition, SH patch
// layer and probe-point entry hits, and nothing re-traces.
#[test]
fn l6_resaves_with_no_geometric_change_hit_every_entry() {
    let no_op = {
        let state = copied(base());
        build(&Scene::default(), Cache::Warm(state.path()), &[])
    };
    for (case, edit) in [
        (
            "L6 plane points rotated",
            &(|scene: &mut Scene| scene.rotate_plane_points = true) as &dyn Fn(&mut Scene),
        ),
        ("L6 sides reversed", &|scene: &mut Scene| {
            scene.sides_reversed = true
        }),
        ("L6 brushes reversed", &|scene: &mut Scene| {
            scene.brushes_reversed = true
        }),
        ("L6 bench re-cloned", &|scene: &mut Scene| {
            scene.bench = scene.bench.clone().recloned()
        }),
        (
            "L6 points, sides and brushes reordered",
            &|scene: &mut Scene| {
                scene.rotate_plane_points = true;
                scene.sides_reversed = true;
                scene.brushes_reversed = true;
            },
        ),
    ] {
        let warm = edited(case, edit);
        assert_costs_no_more_than_a_no_op(case, &warm, &no_op);
        // Per-light lightmap partitions: every texel served, none re-traced.
        let lightmap = warm.stage_counts()["Lightmap Bake"];
        assert!(
            lightmap.is_some_and(|(cached, fresh, _)| cached > 0 && fresh == 0),
            "{case}: every lightmap partition hits: {lightmap:?}"
        );
        // SH patch layers: none re-shades (a volume hit reads none).
        assert!(
            warm.logged("[cache] sh_patch_layer miss").is_empty(),
            "{case}: every SH patch layer hits"
        );
        let probe_points = warm.logged("[cache] probe-point stages:");
        assert!(
            !probe_points.is_empty()
                && probe_points
                    .iter()
                    .all(|line| line.ends_with(" 0 re-baked")),
            "{case}: every probe-point entry hits: {probe_points:?}"
        );
    }
}

// L6 for sloped brushes: a pyramid and a cone, whose apexes meet four and
// eight planes, and a hip roof and a turned box, whose sides are non-axial.
// Re-saves writing their sides in reverse, rotating their plane points, or
// both, change no geometry: each builds cold to the base's PRL byte for
// byte, builds warm to the same bytes, and computes nothing fresh a no-op
// build does not, outside the exempt stages.
#[test]
fn l6_resaves_of_sloped_brushes_equal_the_base_byte_for_byte() {
    let base_scene = Scene {
        ahead: slopes(),
        ..Scene::default()
    };
    let state = tempfile::tempdir().expect("build state");
    let base = build(&base_scene, Cache::Warm(state.path()), &[]);
    let base_prl = std::fs::read(&base.prl).expect("base PRL");
    let no_op = {
        let copy = copied(state.path());
        build(&base_scene, Cache::Warm(copy.path()), &[])
    };
    let sides_reversed =
        |brushes: Vec<Brush>| -> Vec<Brush> { brushes.iter().map(Brush::sides_reversed).collect() };
    let points_rotated = |brushes: Vec<Brush>| -> Vec<Brush> {
        brushes.iter().map(Brush::plane_points_rotated).collect()
    };
    for (case, ahead) in [
        ("L6 slopes, sides reversed", sides_reversed(slopes())),
        ("L6 slopes, plane points rotated", points_rotated(slopes())),
        ("L6 slopes, both", points_rotated(sides_reversed(slopes()))),
    ] {
        let scene = Scene {
            ahead,
            ..Scene::default()
        };
        let copy = copied(state.path());
        let warm = warm_equals_cold(case, &scene, copy.path(), Some(state.path()));
        assert!(
            std::fs::read(&warm.prl).expect("warm PRL") == base_prl,
            "{case}: the re-save builds to the base's bytes"
        );
        assert_costs_no_more_than_a_no_op(case, &warm, &no_op);
    }
}
