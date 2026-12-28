// Tests: the slots and address of a sprite sidecar, which collections a build
// bakes, and when it bakes one again.

use std::path::PathBuf;

use log::Level;
use postretro_level_format::prm::PrmReadError;
use postretro_level_format::sprite_collection::find_sprite_collection;
use postretro_test_log_capture::LogCapture;

use super::*;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A mod's and the engine's texture roots, and the folder sidecars go to.
struct Fixture {
    root: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    fn mod_textures(&self) -> PathBuf {
        self.root.path().join("mod/textures")
    }

    fn engine_textures(&self) -> PathBuf {
        self.root.path().join("core/textures")
    }

    fn cache(&self) -> PathBuf {
        self.root.path().join("baked/materials")
    }

    /// Writes one solid frame at `file` under the mod's textures.
    fn mod_frame(&self, file: &str, size: (u32, u32), color: [u8; 4]) {
        write_frame(&self.mod_textures().join(file), size, color);
    }

    fn engine_frame(&self, file: &str, size: (u32, u32), color: [u8; 4]) {
        write_frame(&self.engine_textures().join(file), size, color);
    }

    fn mod_collection(&self, name: &str) -> SpriteCollection {
        find_sprite_collection(&[self.mod_textures()], name).expect("the fixture has the folder")
    }

    /// The bake of the mod's collection `name`.
    fn bake(&self, name: &str) -> Option<([u8; 32], bool)> {
        bake_sprite_collection(&self.mod_collection(name), &self.cache())
    }

    fn bake_roots(&self) -> (TextureUnits, StageTextureBytes) {
        let mut bytes = StageTextureBytes::new();
        let units = bake_sprite_roots(
            &self.mod_textures(),
            &self.engine_textures(),
            &self.cache(),
            &mut bytes,
        );
        (units, bytes)
    }

    fn sidecar_path(&self, key: &[u8; 32]) -> PathBuf {
        self.cache()
            .join(format!("{}.prm", cache_filename_for_key(key)))
    }

    fn sidecar(&self, key: &[u8; 32]) -> (PrmHeader, [Result<PrmSlot, PrmReadError>; 4]) {
        let bytes = std::fs::read(self.sidecar_path(key)).expect("the key names a sidecar");
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        (header.expect("the sidecar parses"), slots)
    }
}

fn write_frame(path: &Path, (width, height): (u32, u32), color: [u8; 4]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(width, height, image::Rgba(color))
        .save_with_format(path, image::ImageFormat::Png)
        .unwrap();
}

#[test]
fn a_bake_writes_every_slot_layer_major_at_the_address_the_runtime_reads() {
    let fixture = Fixture::new();
    for (file, color) in [
        ("smoke/smoke_00.png", RED),
        ("smoke/smoke_01.png", BLUE),
        ("smoke/smoke_00_spec.png", [32, 0, 0, 255]),
        ("smoke/smoke_01_spec.png", [224, 0, 0, 255]),
        // Companions match their frame whatever the letter case.
        ("smoke/Smoke_00_Normal.png", [128, 128, 255, 255]),
        ("smoke/smoke_01_normal.png", [255, 128, 128, 255]),
    ] {
        fixture.mod_frame(file, (4, 4), color);
    }

    let (key, served) = fixture.bake("smoke").expect("a valid collection bakes");
    assert!(!served);
    assert_eq!(key, fixture.mod_collection("smoke").filename_key());

    let (header, slots) = fixture.sidecar(&key);
    assert_eq!(header.stage_version, STAGE_VERSION);
    assert_eq!(header.bundle_hash, key);
    assert_eq!(header.layer_count, 2);
    assert_eq!(
        header.slot_mask,
        PrmSlots::DIFFUSE | PrmSlots::SPECULAR | PrmSlots::NORMAL
    );

    let diffuse = slots[0].as_ref().expect("diffuse slot parses");
    assert_eq!(diffuse.format, PrmFormat::Rgba8UnormSrgb);
    assert_eq!(
        (diffuse.width, diffuse.height, diffuse.level_count),
        (4, 4, 3)
    );
    // Each layer is a complete 4x4, 2x2, 1x1 chain of its own, so a solid
    // frame keeps its colour at every level.
    let per_layer_bytes = 4 * 4 * 4 + 2 * 2 * 4 + 4;
    assert_eq!(diffuse.payload.len(), per_layer_bytes * 2);
    for (layer, color) in [RED, BLUE].iter().enumerate() {
        for pixel in diffuse.payload[layer * per_layer_bytes..(layer + 1) * per_layer_bytes]
            .as_chunks::<4>()
            .0
        {
            assert_eq!(pixel, color, "layer {layer} lost its frame identity");
        }
    }

    let specular = slots[1].as_ref().expect("specular slot parses");
    assert_eq!(specular.format, PrmFormat::R8Unorm);
    assert_eq!(
        (specular.width, specular.height, specular.level_count),
        (4, 4, 3)
    );
    assert_eq!(specular.payload.len(), (16 + 4 + 1) * 2);

    let normal = slots[2].as_ref().expect("normal slot parses");
    assert_eq!(normal.format, PrmFormat::Bc5RgUnorm);
    assert_eq!((normal.width, normal.height, normal.level_count), (4, 4, 1));
    assert_eq!(normal.payload.len(), 16 * 2, "one BC5 block per layer");
    assert!(slots[3].is_err(), "emissive is absent from sprite bundles");
}

#[test]
fn a_bake_key_uses_the_retained_source_snapshot() {
    // Regression: the payload decoded one read while a later key scan could
    // observe different bytes for the same frame.
    let fixture = Fixture::new();
    fixture.mod_frame("smoke/smoke_00.png", (4, 4), RED);
    let collection = fixture.mod_collection("smoke");
    let sources = read_sprite_frame_sources(&collection.diffuse).expect("source snapshot reads");
    let snapshot_key = sprite_collection_key_for_sources(&sources, &[], &[]);

    fixture.mod_frame("smoke/smoke_00.png", (4, 4), BLUE);

    assert_ne!(
        snapshot_key,
        collection.filename_key(),
        "a later filesystem version must not rename the retained bake snapshot"
    );
}

#[test]
fn incomplete_or_mismatched_companions_omit_only_their_slots() {
    let fixture = Fixture::new();
    for frame in ["00", "01"] {
        fixture.mod_frame(&format!("smoke/smoke_{frame}.png"), (4, 4), RED);
        // Their geometry cannot form the diffuse array's layers.
        fixture.mod_frame(&format!("smoke/smoke_{frame}_normal.png"), (2, 4), BLUE);
    }
    // No `_01_spec` frame.
    fixture.mod_frame("smoke/smoke_00_spec.png", (4, 4), RED);

    let capture = LogCapture::start();
    let (key, _) = fixture
        .bake("smoke")
        .expect("diffuse still bakes when companions are invalid");
    capture.assert_logged_once(Level::Warn, "incomplete specular companion frames");
    capture.assert_logged_once(
        Level::Warn,
        "normal companion dimensions that do not match diffuse",
    );

    let (header, slots) = fixture.sidecar(&key);
    assert_eq!(header.slot_mask, PrmSlots::DIFFUSE);
    assert!(slots[0].is_ok());
    assert!(slots[1].is_err());
    assert!(slots[2].is_err());
}

// The GPU refuses a block-compressed texture whose sides are not whole blocks.
#[test]
fn normal_companions_that_are_not_whole_blocks_are_omitted_with_a_warning() {
    for (size, bakes) in [((2, 2), false), ((8, 6), false), ((8, 12), true)] {
        let fixture = Fixture::new();
        for frame in ["00", "01"] {
            fixture.mod_frame(&format!("sparks/sparks_{frame}.png"), size, RED);
            fixture.mod_frame(&format!("sparks/sparks_{frame}_normal.png"), size, BLUE);
        }

        let capture = LogCapture::start();
        let (key, _) = fixture.bake("sparks").expect("the diffuse bakes");
        if !bakes {
            capture.assert_logged_once(Level::Warn, "each side must be a multiple of 4");
        }

        let (header, slots) = fixture.sidecar(&key);
        assert_eq!(
            header.slot_mask.contains(PrmSlots::NORMAL),
            bakes,
            "{size:?}"
        );
        assert_eq!(slots[2].is_ok(), bakes, "{size:?}");
    }
}

#[test]
fn ragged_diffuse_frames_refuse_the_bake() {
    let fixture = Fixture::new();
    fixture.mod_frame("smoke/smoke_00.png", (4, 4), RED);
    fixture.mod_frame("smoke/smoke_01.png", (2, 4), RED);

    let capture = LogCapture::start();
    assert_eq!(fixture.bake("smoke"), None);
    capture.assert_logged_once(Level::Warn, "ragged diffuse frame dimensions");
}

#[test]
fn more_frames_than_the_portable_layer_cap_refuse_the_bake() {
    let fixture = Fixture::new();
    for index in 0..=PORTABLE_MAX_TEXTURE_ARRAY_LAYERS {
        fixture.mod_frame(&format!("smoke/smoke_{index:03}.png"), (1, 1), RED);
    }

    let capture = LogCapture::start();
    assert_eq!(fixture.bake("smoke"), None);
    capture.assert_logged_once(Level::Warn, "exceeding the portable array-layer limit");
}

#[test]
fn every_collection_of_both_roots_bakes_and_a_replaced_one_keeps_its_frames_apart() {
    let fixture = Fixture::new();
    fixture.mod_frame("smoke/smoke_00.png", (2, 2), RED);
    fixture.mod_frame("Gore/Drop/drop_00.png", (2, 2), RED);
    fixture.mod_frame("oil/drop/drop_00.png", (2, 2), BLUE);
    // The mod redraws one engine collection in fewer frames.
    fixture.mod_frame("impact/chip/chip_00.png", (2, 2), BLUE);
    for frame in ["00", "01"] {
        fixture.engine_frame(&format!("impact/chip/chip_{frame}.png"), (2, 2), RED);
    }
    fixture.engine_frame("impact/dust/dust_00.png", (4, 4), RED);

    let (units, bytes) = fixture.bake_roots();

    // Collections that hold the same images share one sidecar: `smoke` takes
    // `gore/drop`'s, `oil/drop` the mod's `impact/chip`'s.
    assert_eq!((units.served, units.baked), (2, 4));
    let reported: Vec<_> = bytes.summary().entries().map(|(name, _)| name).collect();
    assert_eq!(
        reported,
        [
            "engine sprite:impact/chip",
            "engine sprite:impact/dust",
            "sprite:gore/drop",
            "sprite:impact/chip",
        ]
    );

    // What the runtime resolves is what was baked.
    let roots = [fixture.mod_textures(), fixture.engine_textures()];
    for (name, layers, color) in [
        ("gore/drop", 1, RED),
        ("oil/drop", 1, BLUE),
        ("impact/chip", 1, BLUE),
        ("impact/dust", 1, RED),
    ] {
        let key = find_sprite_collection(&roots, name).unwrap().filename_key();
        let (header, slots) = fixture.sidecar(&key);
        assert_eq!(header.layer_count, layers, "{name}");
        let diffuse = slots[0].as_ref().unwrap();
        assert_eq!(diffuse.payload[..4], color, "{name}");
    }
}

#[test]
fn an_unchanged_collection_is_served_and_a_changed_or_damaged_one_bakes_again() {
    let fixture = Fixture::new();
    fixture.mod_frame("smoke/smoke_00.png", (2, 2), RED);
    let (key, _) = fixture.bake("smoke").unwrap();
    let whole = std::fs::read(fixture.sidecar_path(&key)).unwrap();

    assert_eq!(fixture.bake("smoke"), Some((key, true)));

    std::fs::write(fixture.sidecar_path(&key), &whole[..whole.len() - 1]).unwrap();
    assert_eq!(fixture.bake("smoke"), Some((key, false)));
    assert_eq!(std::fs::read(fixture.sidecar_path(&key)).unwrap(), whole);

    fixture.mod_frame("smoke/smoke_00.png", (2, 2), BLUE);
    let (changed, served) = fixture.bake("smoke").unwrap();
    assert_ne!(changed, key);
    assert!(!served);
}
