// What a baked sprite sidecar holds at each mip.
// See: context/lib/build_pipeline.md §Baked texture mips

use postretro_level_format::prm::{PrmFile, cache_filename_for_key};
use postretro_level_format::sprite_collection::find_sprite_collection;
use postretro_level_format::sprite_mips::{sprite_diffuse_mips, sprite_level_count};

use super::build_srgb_to_linear_lut;
use super::sprites::bake_sprite_collection;

/// The shares of a level's texels a cutout covers, and of full light an
/// additive sprite adds, over a white sheet.
fn covered_and_added(texels: &[u8]) -> [f32; 2] {
    let texels = texels.as_chunks::<4>().0;
    let count = texels.len() as f32;
    let covered = texels.iter().filter(|t| t[3] >= 128).count() as f32;
    let added: f32 = texels.iter().map(|t| f32::from(t[3]) / 255.0).sum();
    [covered / count, added / count]
}

#[test]
fn baked_sprite_frames_hold_their_coverage_and_light_at_every_drawn_level() {
    const SIDE: u32 = 64;
    // A frame plain averaging would empty, and one it would fill.
    let frames = [
        image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
            image::Rgba([255, 255, 255, if (x + 2 * y) % 7 < 2 { 255 } else { 0 }])
        }),
        image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
            image::Rgba([255, 255, 255, if (x + 2 * y) % 7 < 2 { 0 } else { 255 }])
        }),
    ];
    let root = tempfile::tempdir().expect("a texture root");
    let sheet = root.path().join("chips");
    std::fs::create_dir_all(&sheet).expect("the sheet's folder");
    for (index, frame) in frames.iter().enumerate() {
        frame
            .save(sheet.join(format!("chips_{index:02}.png")))
            .expect("the frame writes");
    }

    let cache = root.path().join("cache");
    let sheet = find_sprite_collection(&[root.path()], "chips").expect("the sheet is found");
    let (key, _) = bake_sprite_collection(&sheet, &cache).expect("the sheet bakes");
    let bytes = std::fs::read(cache.join(format!("{}.prm", cache_filename_for_key(&key))))
        .expect("the sidecar reads");
    let (_, [diffuse, ..]) = PrmFile::from_bytes_partial(&bytes);
    let diffuse = diffuse.expect("a diffuse slot");
    let mut rest = diffuse.payload.as_slice();
    let lut = build_srgb_to_linear_lut();
    for (index, frame) in frames.iter().enumerate() {
        let full_size = covered_and_added(frame);
        for (level, mip) in sprite_diffuse_mips(frame, SIDE, SIDE, &lut)
            .iter()
            .enumerate()
        {
            let (baked, tail) = rest.split_at(mip.rgba.len());
            rest = tail;
            assert!(baked == mip.rgba, "the runtime's own chain, level {level}");
            if level as u32 >= sprite_level_count(SIDE, SIDE) {
                continue;
            }
            for (share, full_size) in covered_and_added(baked).into_iter().zip(full_size) {
                assert!(
                    (share - full_size).abs() <= 0.04,
                    "frame {index} level {level}: {share}, not {full_size}"
                );
            }
        }
    }
    assert!(
        rest.is_empty(),
        "the sidecar holds its frames' chains alone"
    );
}
