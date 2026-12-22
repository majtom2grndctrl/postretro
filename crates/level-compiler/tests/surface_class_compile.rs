//! The class pass through the real compiler CLI: the class table by texture
//! name, a fluid-only texture's opaque entry, the Build Summary's see-through
//! lines, warm builds after a PNG or `materials.toml` edit, and what a refused
//! build and a missing or broken diffuse leave behind.
//! See: context/lib/build_pipeline.md §Compiler pipeline

mod coloured_bounce_support;

use std::path::Path;

use coloured_bounce_support::fixtures::{
    Appearance, box_brush, box_brush_sides, mover_entity, room_map, without_fluid, write_texture,
};
use coloured_bounce_support::{
    Bake, Fixture, MATERIALS_START, Run, TEXTURE_VALIDATION_START, cache_tally, corrupt_pixels,
    current_compiler, sidecars, write_png,
};
use postretro_level_compiler::texture_mips::bake_world_texture_mips;
use postretro_level_format::SectionId;
use postretro_level_format::surface_class::{
    SurfaceClass, SurfaceClassSection, SurfaceRule, TextureSurface,
};
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;

const FENCE: &str = "bounce/fence";
/// Another spelling of [`FENCE`]; both sit on one brush.
const FENCE_SPELLING: &str = "textures/bounce/fence";
const PANE: &str = "bounce/pane";
const WATER: &str = "bounce/water";

/// Every see-through line of the fixture as built with no `materials.toml`.
const FENCE_LINE: &str = "  bounce/fence: cutout, from alpha holes; shots pass, sight pass; \
                          1 static brush(es), 1 mover brush(es)";

/// A lit room with a fence brush spelled two ways, a glass pane, a mover
/// wearing the fence, and a pool of the fluid-only `bounce/water` whose top
/// spells the fence a third way.
fn map() -> String {
    let fence = box_brush_sides(
        [40, -32, 0],
        [48, 32, 64],
        [
            FENCE,
            FENCE_SPELLING,
            FENCE,
            FENCE_SPELLING,
            FENCE,
            FENCE_SPELLING,
        ],
    );
    let pane = box_brush([-48, 48, 0], [48, 56, 64], PANE);
    let room = without_fluid(room_map(Appearance::RedWall, true, false)).replacen(
        "\"classname\" \"worldspawn\"\n",
        &format!("\"classname\" \"worldspawn\"\n{fence}\n{pane}\n"),
        1,
    );
    let pool = box_brush_sides(
        [-32, -32, 0],
        [32, 32, 16],
        [WATER, WATER, WATER, WATER, WATER, "textures/bounce/FENCE"],
    );
    format!(
        "{room}{}{{\n\"classname\" \"fluid_volume\"\n\"fluid\" \"water\"\n{pool}\n}}\n",
        mover_entity(FENCE)
    )
}

/// Write `bounce/<name>`: opaque but for one texel of `alpha`.
fn paint(fixture: &Fixture, name: &str, alpha: u8) {
    write_png(&fixture.texture(name), |texel| {
        [120, 120, 120, if texel == 37 { alpha } else { 255 }]
    });
}

fn materials(fixture: &Fixture, toml: &str) {
    std::fs::write(fixture.root().join("materials.toml"), toml).unwrap();
}

/// The room with a holed fence, a partly clear pane and holed water.
fn fixture() -> Fixture {
    let mut fixture = Fixture::new(&map(), true);
    fixture.reach_verify = false;
    paint(&fixture, "fence", 0);
    paint(&fixture, "pane", 180);
    paint(&fixture, "water", 0);
    fixture
}

fn run(fixture: &Fixture, label: &str, flags: &[&str]) -> Run {
    let mut all = vec!["--jobs", "2", "--soft-shadow-samples", "4"];
    all.extend(flags);
    fixture.run(&current_compiler(), label, "info", &all)
}

fn cold(fixture: &Fixture, label: &str) -> Bake {
    run(fixture, label, &["--no-cache"]).into_bake()
}

/// Bake through the fixture's one cache and one sidecar root.
fn cached(fixture: &Fixture) -> Bake {
    let cache = fixture.root().join("cache").to_string_lossy().into_owned();
    run(fixture, "cached", &["--cache-dir", &cache]).into_bake()
}

fn surface(bake: &Bake, name: &str) -> TextureSurface {
    let table = SurfaceClassSection::from_bytes(bake.section(SectionId::SurfaceClass)).unwrap();
    let names = bake.names();
    assert_eq!(table.textures.len(), names.len());
    let index = names
        .iter()
        .position(|candidate| candidate == name)
        .unwrap_or_else(|| panic!("no texture `{name}` in {names:?}"));
    table.texture(index)
}

/// The Build Summary's see-through block, without its header.
fn see_through_lines(log: &str) -> Vec<&str> {
    log.lines()
        .skip_while(|line| !line.trim_start().starts_with("See-through textures:"))
        .skip(1)
        .map(|line| line.trim_end())
        .take_while(|line| line.contains(" static brush(es), "))
        .collect()
}

/// How many times the build logged `warning`. The closing tally repeats each
/// warning, indented.
fn warned(log: &str, warning: &str) -> usize {
    log.lines()
        .filter(|line| line.starts_with("[WARN") && line.contains(warning))
        .count()
}

#[test]
fn the_class_table_follows_the_texture_not_its_spelling_or_a_fluid() {
    let fixture = fixture();
    let bake = cold(&fixture, "table");

    let cutout = TextureSurface::with_default_rules(SurfaceClass::Cutout);
    for spelling in [FENCE, FENCE_SPELLING, "textures/bounce/FENCE"] {
        assert_eq!(surface(&bake, spelling), cutout, "{spelling}");
    }
    for name in [WATER, PANE, "bounce/white"] {
        assert_eq!(surface(&bake, name), TextureSurface::Opaque, "{name}");
    }

    // The holed water bakes the sidecar the mip bake alone gives it.
    let alone = fixture.root().join("alone");
    let (keys, _) = bake_world_texture_mips(
        &[WATER.to_owned()],
        &fixture.root().join("textures"),
        &alone,
    )
    .unwrap();
    let packed =
        TextureCacheKeysSection::from_bytes(bake.section(SectionId::TextureCacheKeys)).unwrap();
    let water = bake.names().iter().position(|name| name == WATER).unwrap();
    assert_eq!(packed.keys[water], keys[WATER]);
    let expected = sidecars(&alone);
    assert_eq!(expected.len(), 1);
    for (name, bytes) in &expected {
        assert!(bake.sidecars[name] == *bytes, "the water's sidecar bytes");
    }

    let lines = see_through_lines(&bake.log);
    assert_eq!(lines.len(), 1, "{}", bake.log);
    assert!(lines[0].ends_with(FENCE_LINE), "{lines:?}");
    assert_eq!(
        warned(&bake.log, "texture 'bounce/pane' is partly clear"),
        1,
        "{}",
        bake.log
    );
    assert_eq!(warned(&bake.log, "bounce/water"), 0, "{}", bake.log);
}

#[test]
fn a_warm_build_after_a_png_or_toml_edit_equals_a_cold_one() {
    let fixture = fixture();
    // (hits, misses) of the alpha memo: the fixture's brushes wear the
    // fence, the pane, and the room's red and white.
    let step = |label: &str, alphas: (usize, usize)| -> Bake {
        let warm = cached(&fixture);
        let cold = cold(&fixture, label);
        assert!(warm.sections == cold.sections, "{label}: sections differ");
        for (name, bytes) in &cold.sidecars {
            assert!(warm.sidecars.get(name) == Some(bytes), "{label}: {name}");
        }
        assert_eq!(
            see_through_lines(&warm.log),
            see_through_lines(&cold.log),
            "{label}"
        );
        assert_eq!(
            cache_tally(&warm.log).get("diffuse_alpha").copied(),
            Some(alphas),
            "{label}: {}",
            warm.log
        );
        for warning in ["is partly clear", "is ignored: the texture is opaque"] {
            assert_eq!(
                warned(&warm.log, warning),
                warned(&cold.log, warning),
                "{label}: `{warning}` repeats warm"
            );
        }
        warm
    };

    let first = step("first", (0, 4));
    assert_eq!(surface(&first, FENCE).class(), SurfaceClass::Cutout);
    let again = step("again", (4, 0));
    assert_eq!(warned(&again.log, "is partly clear"), 1, "{}", again.log);

    // A diffuse edit flips the class.
    paint(&fixture, "fence", 255);
    let filled = step("filled", (3, 1));
    assert_eq!(surface(&filled, FENCE), TextureSurface::Opaque);
    paint(&fixture, "fence", 0);
    let holed = step("holed", (4, 0));
    assert_eq!(surface(&holed, FENCE).class(), SurfaceClass::Cutout);

    // So does `materials.toml` alone, and a rule changes only the table.
    materials(&fixture, "[\"bounce/fence\"]\nsurface = \"opaque\"\n");
    let kept = step("kept", (4, 0));
    assert_eq!(surface(&kept, FENCE), TextureSurface::Opaque);
    materials(&fixture, "[\"bounce/fence\"]\nshots = \"stop\"\n");
    let plate = step("plate", (4, 0));
    assert_eq!(surface(&plate, FENCE).shots(), SurfaceRule::Stop);
    for (id, bytes) in &plate.sections {
        assert_eq!(
            holed.sections[id] == *bytes,
            *id != SectionId::SurfaceClass as u32,
            "a rule changes the class table and no other section: {id}"
        );
    }
}

#[test]
fn materials_toml_warnings_log_once_per_build() {
    let fixture = fixture();
    materials(
        &fixture,
        "[\"bounce/fence\"]\nsurface = \"cutout\"\nglow = 1\n\
         [\"bounce/white\"]\nsight = \"pass\"\n",
    );
    let bake = cold(&fixture, "warnings");
    for warning in [
        "materials.toml:2: [\"bounce/fence\"] surface must be",
        "materials.toml:3: unknown key 'glow' in [\"bounce/fence\"]; ignored",
        "materials.toml:5: [\"bounce/white\"] sight is ignored: the texture is opaque",
    ] {
        assert_eq!(warned(&bake.log, warning), 1, "{warning}\n{}", bake.log);
    }
}

#[test]
fn a_build_an_sh_gate_refuses_has_baked_no_texture() {
    let fixture = fixture();
    // Over the mover's placed poses, 31 KB, and under both SH gates' sets.
    let refused = run(
        &fixture,
        "refused",
        &["--no-cache", "--working-set-max-size", "40000"],
    );
    assert!(!refused.succeeded(), "{}", refused.log);
    assert!(
        refused.log.contains("Error: SH "),
        "an SH gate refused: {}",
        refused.log
    );
    assert!(
        warned(&refused.log, "texture 'bounce/pane' is partly clear") == 1,
        "the class pass ran before the refusal: {}",
        refused.log
    );
    assert!(!refused.prl.exists());
    assert!(!refused.materials.exists(), "no sidecar was written");
    for start in [TEXTURE_VALIDATION_START, MATERIALS_START] {
        assert!(!refused.log.contains(start), "{}", refused.log);
    }
}

#[test]
fn a_missing_diffuse_builds_opaque_with_no_word_about_it() {
    let fixture = fixture();
    std::fs::remove_file(fixture.texture("fence")).unwrap();
    materials(&fixture, "[\"bounce/fence\"]\nsurface = \"translucent\"\n");
    let bake = cold(&fixture, "missing");
    assert_eq!(surface(&bake, FENCE), TextureSurface::Opaque);
    assert!(see_through_lines(&bake.log).is_empty(), "{}", bake.log);
    assert_eq!(warned(&bake.log, "bounce/fence"), 0, "{}", bake.log);
    let keys =
        TextureCacheKeysSection::from_bytes(bake.section(SectionId::TextureCacheKeys)).unwrap();
    let fence = bake.names().iter().position(|name| name == FENCE).unwrap();
    assert_eq!(keys.keys[fence], [0; 32], "the placeholder's key");
}

#[test]
fn a_diffuse_that_does_not_decode_fails_in_the_material_stage() {
    let fixture = fixture();
    write_texture(fixture.root(), "fence", [120, 120, 120]);
    corrupt_pixels(Path::new(&fixture.texture("fence")));
    let broken = run(&fixture, "broken", &["--no-cache"]);
    assert!(!broken.succeeded(), "{}", broken.log);
    assert!(broken.log.contains(MATERIALS_START), "{}", broken.log);
    assert!(broken.log.contains("decoding PNG"), "{}", broken.log);
}
