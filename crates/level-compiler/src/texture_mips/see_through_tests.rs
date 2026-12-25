// See-through mip tests: held coverage, weighted colour, the sink under holes,
// and the sidecar each class bakes.
// See: context/lib/build_pipeline.md §Baked texture mips

use std::path::Path;

use postretro_level_format::prm::{PrmFile, STAGE_VERSION, cache_filename_for_key};
use postretro_level_format::surface_class::SurfaceClass;

use super::super::{
    StageTextureBytes, TextureIndex, bake_materials_into, build_diffuse_chain,
    build_srgb_to_linear_lut, probe_test_metrics,
};
use super::*;

const RED: [u8; 3] = [220, 20, 20];
const GREEN: [u8; 3] = [20, 220, 20];

fn image(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| texel(x, y))
        .collect()
}

/// Every level of a chain of `channels` bytes a texel: its size and texels.
fn mips(chain: &[u8], channels: usize, width: u32, height: u32) -> Vec<(u32, u32, &[u8])> {
    let mut rest = chain;
    let levels = (0..expected_level_count(width as u16, height as u16))
        .map(|level| {
            let (w, h) = ((width >> level).max(1), (height >> level).max(1));
            let (texels, tail) = rest.split_at((w * h) as usize * channels);
            rest = tail;
            (w, h, texels)
        })
        .collect();
    assert!(rest.is_empty(), "the chain holds exactly its levels");
    levels
}

fn passing(texels: &[u8]) -> usize {
    texels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| t[3] > 127)
        .count()
}

/// A repeatable value in 0..=255 with no pattern to it.
fn noise(x: u32, y: u32) -> u8 {
    let mixed =
        (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77)).wrapping_mul(0xC2B2_AE3D);
    (mixed >> 24) as u8
}

type AlphaPattern = (&'static str, fn(u32, u32) -> u8);

/// Alphas that tie, thin out, fill up, grade and scatter.
const PATTERNS: [AlphaPattern; 9] = [
    ("clear", |_, _| 0),
    ("solid", |_, _| 255),
    (
        "one solid texel",
        |x, y| if (x, y) == (0, 0) { 255 } else { 0 },
    ),
    (
        "one clear texel",
        |x, y| if (x, y) == (0, 0) { 0 } else { 255 },
    ),
    ("checker", |x, y| if (x ^ y) & 1 == 0 { 255 } else { 0 }),
    ("wires", |x, _| if x % 8 == 0 { 255 } else { 0 }),
    (
        "lattice",
        |x, y| if x % 8 < 3 || y % 8 < 3 { 255 } else { 0 },
    ),
    ("either side of the cut", |x, y| 127 + ((x + y) & 1) as u8),
    ("noise", noise),
];

#[test]
fn cutout_mips_hold_the_base_share_of_passing_texels_within_one() {
    let lut = build_srgb_to_linear_lut();
    for (width, height) in [
        (64, 64),
        (128, 16),
        (37, 21),
        (1, 9),
        (3, 2),
        (2, 2),
        (1, 1),
    ] {
        for (name, alpha) in PATTERNS {
            let rgba = image(width, height, |x, y| [90, 90, 90, alpha(x, y)]);
            let chain = build_cutout_chain(&rgba, width, height, &lut);
            let share = passing(&rgba) as f64 / f64::from(width * height);
            for (w, h, texels) in mips(&chain, 4, width, height) {
                let wanted = share * f64::from(w * h);
                let got = passing(texels) as f64;
                assert!(
                    (got - wanted).abs() <= 1.0,
                    "{name} {width}x{height} at {w}x{h}: {got} pass, base share {wanted}"
                );
            }
        }
    }
}

#[test]
fn cutout_mip_alpha_keeps_the_order_of_the_filtered_alpha() {
    let alphas: Vec<f32> = (0..256)
        .map(|i| f32::from(noise(i % 16, i / 16)) / 255.0)
        .collect();
    for passing_count in [0, 1, 100, 255, 256] {
        let stored = alphas_at_coverage(&alphas, 16, passing_count);
        assert_eq!(stored.iter().filter(|&&a| a > 127).count(), passing_count);
        for (i, a) in alphas.iter().enumerate() {
            for (j, b) in alphas.iter().enumerate() {
                assert!(a <= b || stored[i] >= stored[j], "{a} over {b}");
            }
        }
    }
}

#[test]
fn tied_alphas_pass_evenly_over_the_mip() {
    // A quarter of a flat mip: each quadrant, and each half of it, gets its part.
    let stored = alphas_at_coverage(&[0.25; 256], 16, 64);
    for (left, top) in [(0, 0), (8, 0), (0, 8), (8, 8)] {
        let in_quadrant = (0..64)
            .filter(|i| stored[(top + i / 8) * 16 + left + i % 8] > 127)
            .count();
        assert_eq!(in_quadrant, 16, "quadrant at {left}, {top}");
    }
}

#[test]
fn a_red_bar_on_clear_green_stays_red_at_every_mip() {
    let lut = build_srgb_to_linear_lut();
    let bar = |x: u32, _| {
        let ([r, g, b], a) = if x % 16 < 5 { (RED, 255) } else { (GREEN, 0) };
        [r, g, b, a]
    };
    let rgba = image(64, 32, bar);

    // A cutout's cleared texels are red too: a filtered sample at the bar's
    // edge reads them.
    let cutout = build_cutout_chain(&rgba, 64, 32, &lut);
    for (w, h, texels) in mips(&cutout, 4, 64, 32) {
        for [r, g, b, a] in texels.as_chunks::<4>().0 {
            let off = [r.abs_diff(RED[0]), g.abs_diff(RED[1]), b.abs_diff(RED[2])];
            assert!(
                off.iter().all(|&o| o <= 2),
                "cutout {w}x{h}: {r} {g} {b} {a}"
            );
        }
    }

    // Glass shows whatever alpha it has; clear texels keep the paint they lend
    // a highlight.
    let translucent = build_translucent_chain(&rgba, 64, 32, &lut);
    assert_eq!(
        translucent[..rgba.len()],
        rgba,
        "the base level is the source"
    );
    for (w, h, texels) in mips(&translucent, 4, 64, 32) {
        for [r, g, b, a] in texels.as_chunks::<4>().0.iter().filter(|t| t[3] > 8) {
            let off = [r.abs_diff(RED[0]), g.abs_diff(RED[1]), b.abs_diff(RED[2])];
            assert!(
                off.iter().all(|&o| o <= 2),
                "glass {w}x{h}: {r} {g} {b} {a}"
            );
        }
    }

    // The opaque chain is what the weighting is for: its bar greens.
    let opaque = build_diffuse_chain(&rgba, 64, 32, &lut);
    let last = &opaque[opaque.len() - 4..];
    assert!(last[1] > last[0], "{last:?}");
}

#[test]
fn a_solid_diffuse_bakes_alike_in_every_class() {
    let lut = build_srgb_to_linear_lut();
    let rgba = image(32, 32, |x, y| {
        [noise(x, y), noise(y, x), noise(x + 9, y), 255]
    });
    let opaque = build_diffuse_chain(&rgba, 32, 32, &lut);
    for chain in [
        build_cutout_chain(&rgba, 32, 32, &lut),
        build_translucent_chain(&rgba, 32, 32, &lut),
    ] {
        assert_eq!(chain.len(), opaque.len());
        let worst = chain.iter().zip(&opaque).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(worst <= Some(1), "off the opaque chain by {worst:?}");
    }
}

#[test]
fn glass_mip_alpha_is_the_opaque_chains() {
    let lut = build_srgb_to_linear_lut();
    let rgba = image(37, 21, |x, y| [200, 10, 90, noise(x, y)]);
    let glass = build_translucent_chain(&rgba, 37, 21, &lut);
    let opaque = build_diffuse_chain(&rgba, 37, 21, &lut);
    let alphas = |chain: &[u8]| chain.iter().skip(3).step_by(4).copied().collect::<Vec<_>>();
    assert_eq!(alphas(&glass), alphas(&opaque));
}

/// A material directory baked through the world path.
struct Bundle(tempfile::TempDir);

impl Bundle {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("textures/grates")).unwrap();
        Self(dir)
    }

    fn png(&self, stem: &str, width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 4]) {
        image::RgbaImage::from_raw(width, height, image(width, height, texel))
            .unwrap()
            .save(self.0.path().join(format!("textures/grates/{stem}.png")))
            .unwrap();
    }

    /// Bake `grates/<stem>` as `class`: its key and its sidecar.
    fn bake(&self, stem: &str, class: SurfaceClass) -> ([u8; 32], PrmFile) {
        let name = format!("grates/{stem}");
        let cache = self.0.path().join("materials");
        let bake = bake_materials_into(
            std::slice::from_ref(&name),
            &TextureIndex::of_root(&self.0.path().join("textures")),
            &|_| class,
            &cache,
            &mut StageTextureBytes::new(),
            true,
        )
        .unwrap();
        let key = bake.keys[&name];
        (key, read(&cache, &key))
    }
}

fn read(cache: &Path, key: &[u8; 32]) -> PrmFile {
    let bytes = std::fs::read(cache.join(format!("{}.prm", cache_filename_for_key(key)))).unwrap();
    let (header, slots) = PrmFile::from_bytes_partial(&bytes);
    PrmFile {
        header: header.unwrap(),
        slots: slots.map(Result::ok),
    }
}

/// The height channel of every level, beside whether the diffuse passes there.
fn heights_by_cut(file: &PrmFile) -> Vec<(u32, bool, u8)> {
    let [Some(diffuse), Some(surface), ..] = &file.slots else {
        panic!("a diffuse and a surface slot");
    };
    let (w, h) = (u32::from(surface.width), u32::from(surface.height));
    let channels = match surface.format {
        PrmFormat::Rg8Unorm => 2,
        _ => 4,
    };
    let cut = mips(&diffuse.payload, 4, w, h);
    let relief = mips(&surface.payload, channels, w, h);
    cut.iter()
        .zip(&relief)
        .enumerate()
        .flat_map(|(level, (cut, relief))| {
            let solid = cut.2.as_chunks::<4>().0.iter().map(|t| t[3] > 127);
            let stored = relief.2.chunks_exact(channels).map(|t| t[1]);
            solid
                .zip(stored)
                .map(move |(solid, stored)| (level as u32, solid, stored))
        })
        .collect()
}

#[test]
fn a_cutouts_height_map_sinks_under_its_holes_alone() {
    let bundle = Bundle::new();
    let lattice = |x: u32, y: u32| [200, 200, 200, if x % 8 < 3 || y % 8 < 3 { 255 } else { 0 }];
    // `plate` widens to four channels with a smoothness map.
    for stem in ["grate", "plate"] {
        bundle.png(stem, 32, 32, lattice);
        bundle.png(&format!("{stem}_h"), 32, 32, |_, _| [128, 128, 128, 255]);
    }
    bundle.png("plate_p", 32, 32, |_, _| [90, 90, 90, 255]);
    for (stem, format) in [
        ("grate", PrmFormat::Rg8Unorm),
        ("plate", PrmFormat::Rgba8Unorm),
    ] {
        let (_, file) = bundle.bake(stem, SurfaceClass::Cutout);
        assert_eq!(file.slots[1].as_ref().unwrap().format, format);
        for (level, solid, stored) in heights_by_cut(&file) {
            let wanted = if solid { 127 } else { 255 };
            assert_eq!(stored, wanted, "{stem} level {level}, solid {solid}");
        }
        if stem == "plate" {
            let surface = &file.slots[1].as_ref().unwrap().payload;
            assert!(
                surface
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|t| t[2] == 90 && t[3] == 255)
            );
        }
        // The same maps as glass, and forced opaque, keep the plane everywhere.
        for class in [SurfaceClass::Translucent, SurfaceClass::Opaque] {
            let (_, file) = bundle.bake(stem, class);
            assert!(
                heights_by_cut(&file)
                    .iter()
                    .all(|&(.., stored)| stored == 127)
            );
        }
    }
}

#[test]
fn a_solid_texels_height_never_filters_in_the_sink_beside_it() {
    let bundle = Bundle::new();
    // Heights between 100 and 163, so stored between 92 and 155.
    let height = |x: u32, y: u32| 100 + noise(x, y) / 4;
    bundle.png("bars", 64, 64, |x, _| {
        [200, 200, 200, if x % 7 < 3 { 255 } else { 0 }]
    });
    bundle.png("bars_h", 64, 64, |x, y| [height(x, y), 0, 0, 255]);
    let (_, file) = bundle.bake("bars", SurfaceClass::Cutout);
    let relief = heights_by_cut(&file);
    for (texel, &(_, solid, stored)) in relief.iter().take(64 * 64).enumerate() {
        let (x, y) = (texel as u32 % 64, texel as u32 / 64);
        let wanted = if solid { 255 - height(x, y) } else { 255 };
        assert_eq!(stored, wanted, "base texel {x}, {y}");
    }
    // The filter overshoots its inputs by a little, never toward the sink.
    for &(level, solid, stored) in &relief {
        let authored = (85..=162).contains(&stored);
        assert!(
            if solid { authored } else { stored == 255 },
            "level {level}: {stored}"
        );
    }
}

#[test]
fn a_cutout_with_no_height_map_gains_none() {
    let bundle = Bundle::new();
    let holed = |x: u32, _| [200, 200, 200, if x < 4 { 0 } else { 255 }];
    bundle.png("bare", 16, 16, holed);
    let (_, bare) = bundle.bake("bare", SurfaceClass::Cutout);
    assert!(bare.slots[1].is_none());

    bundle.png("shiny", 16, 16, holed);
    bundle.png("shiny_s", 16, 16, |_, _| [80, 80, 80, 255]);
    let (_, shiny) = bundle.bake("shiny", SurfaceClass::Cutout);
    assert_eq!(shiny.slots[1].as_ref().unwrap().format, PrmFormat::R8Unorm);

    // A tint map brings a height channel, but no relief to sink.
    bundle.png("tinted", 16, 16, holed);
    bundle.png("tinted_t", 16, 16, |_, _| [40, 40, 40, 255]);
    let (_, tinted) = bundle.bake("tinted", SurfaceClass::Cutout);
    assert!(
        heights_by_cut(&tinted)
            .iter()
            .all(|&(.., stored)| stored == 127)
    );
}

#[test]
fn one_diffuse_baked_as_each_class_leaves_a_sidecar_per_class() {
    let bundle = Bundle::new();
    bundle.png("mesh", 16, 16, |x, y| {
        [200, 90, 30, if (x + y) % 4 == 0 { 0 } else { 255 }]
    });
    let classes = [
        SurfaceClass::Opaque,
        SurfaceClass::Cutout,
        SurfaceClass::Translucent,
    ];
    let baked = classes.map(|class| bundle.bake("mesh", class));
    let source = std::fs::read(bundle.0.path().join("textures/grates/mesh.png")).unwrap();
    assert_eq!(
        baked[0].0,
        *blake3::hash(&source).as_bytes(),
        "the opaque key is the PNG's hash"
    );
    assert!(baked[0].0 != baked[1].0 && baked[1].0 != baked[2].0 && baked[0].0 != baked[2].0);
    for (key, file) in &baked {
        assert_eq!(file.header.stage_version, STAGE_VERSION);
        // A later class did not write over an earlier one.
        let kept = read(&bundle.0.path().join("materials"), key);
        assert_eq!(kept.to_bytes().unwrap(), file.to_bytes().unwrap());
    }

    // A second bake of each finds its own sidecar and decodes no PNG.
    let (_, observed) = probe_test_metrics::observe(|| {
        for (class, (key, _)) in classes.into_iter().zip(&baked) {
            assert_eq!(bundle.bake("mesh", class).0, *key);
        }
    });
    assert!(observed.decode_attempts.is_empty(), "{observed:?}");
}
