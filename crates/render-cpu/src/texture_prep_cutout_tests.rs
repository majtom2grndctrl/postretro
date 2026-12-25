// Texture prep's cutout holes: which textures are measured, and from which bytes.
// See: context/lib/testing_guide.md

use super::*;
use postretro_level_format::prm::{PrmSlots, STAGE_VERSION};

/// The two slots of a 4x4 grate: a 2x2 hole cut to the floor between bars at
/// the plane, then two mips of bar. The surface map's other channel would
/// read as a raised texel.
fn grate_prm() -> [PrmSlot; 2] {
    let hole = |at: usize| (1..3).contains(&(at % 4)) && (1..3).contains(&(at / 4));
    let slot = |format, payload| PrmSlot {
        format,
        width: 4,
        height: 4,
        level_count: 3,
        payload,
    };
    [
        slot(
            PrmFormat::Rgba8UnormSrgb,
            (0..16 + 4 + 1)
                .flat_map(|at| [200, 200, 200, if hole(at) { 0 } else { 255 }])
                .collect(),
        ),
        slot(
            PrmFormat::Rg8Unorm,
            (0..16 + 4 + 1)
                .flat_map(|at| [9, if hole(at) { 255 } else { 127 }])
                .collect(),
        ),
    ]
}

/// Holes come from the diffuse alpha and the stored height, read at the
/// specular slot's own stride; a slot with no height, or of another size,
/// closes nothing.
#[test]
fn cutout_holes_are_measured_across_the_two_uploaded_slots() {
    let [diffuse, rg] = grate_prm();
    let holes = slot_cutout_holes(&diffuse, &rg);
    assert_eq!(holes.extent, [2, 2]);
    assert!(holes.bar_floor.abs() < 1.0e-6);
    assert!((holes.hole_floor + 1.0).abs() < 1.0e-6);
    let rgba = PrmSlot {
        format: PrmFormat::Rgba8Unorm,
        payload: rg
            .payload
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[specular, height]| [specular, height, 9, 9])
            .collect(),
        ..rg
    };
    assert_eq!(slot_cutout_holes(&diffuse, &rgba), holes);

    let no_height = PrmSlot {
        format: PrmFormat::R8Unorm,
        width: 4,
        height: 4,
        level_count: 1,
        payload: vec![9; 16],
    };
    let smaller = PrmSlot {
        format: PrmFormat::Rg8Unorm,
        width: 2,
        height: 2,
        level_count: 1,
        payload: vec![255; 8],
    };
    for other in [no_height, smaller] {
        assert_eq!(slot_cutout_holes(&diffuse, &other), CutoutHoles::NONE);
    }
}

// One sidecar under three names: only the one the level's table calls a
// cutout has holes. Low alpha cuts nothing in any other texture.
#[test]
fn prep_measures_holes_of_cutouts_alone() {
    let dir = tempfile::tempdir().unwrap();
    let key = [5u8; 32];
    let [diffuse, specular] = grate_prm();
    let expected = slot_cutout_holes(&diffuse, &specular);
    let file = PrmFile {
        header: PrmHeader {
            stage_version: STAGE_VERSION,
            slot_mask: PrmSlots::DIFFUSE | PrmSlots::SPECULAR,
            bundle_hash: [0xA5; 32],
            total_body_bytes: 0,
            layer_count: 1,
        },
        slots: [Some(diffuse), Some(specular), None, None],
    };
    std::fs::write(
        dir.path()
            .join(format!("{}.prm", cache_filename_for_key(&key))),
        file.to_bytes().expect("fixture serializes"),
    )
    .unwrap();
    let names = ["grate", "wall", "past_the_table"].map(str::to_owned);
    let materials = [
        TextureMaterial {
            cutout: true,
            ..TextureMaterial::DEFAULT
        },
        TextureMaterial::DEFAULT,
    ];
    let keys = TextureCacheKeysSection { keys: vec![key; 3] };
    let prepared = prepare_world_textures(&names, &keys, dir.path(), &materials);
    assert_ne!(expected, CutoutHoles::NONE);
    assert_eq!(
        prepared.cutout_holes,
        [expected, CutoutHoles::NONE, CutoutHoles::NONE]
    );
}
