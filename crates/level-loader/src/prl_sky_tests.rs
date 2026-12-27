// A level's Sky section as the loader takes it: whole, refused, or less its damaged layers.
// See: context/lib/testing_guide.md §4

use postretro_level_format::SectionBlob;
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::sky::{
    DrivenNumber, SKIP_MIXED, SKY_VERSION, SkyHelper, SkyHelperRule, SkyImageFormat, SkyLayerKind,
    SkyTransition,
};
use postretro_level_format::surface_class::{SURFACE_CLASS_VERSION, TextureSurface};
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::LevelWorld;
use crate::prl_load_test_fixtures::write_prl_load_fixture;

const CODECS: [BlockCodec; 2] = [BlockCodec::Raw, BlockCodec::Zstd];

fn picture(format: SkyImageFormat, width: u32, height: u32) -> SkyImage {
    let bytes = (0..format.decoded_bytes(width, height))
        .map(|at| (at * 31 % 253) as u8)
        .collect();
    SkyImage {
        format,
        width,
        height,
        bytes,
    }
}

/// A colour image, its normals, and an order map.
fn pictures() -> [SkyImage; 3] {
    [
        picture(SkyImageFormat::Colour, 24, 16),
        picture(SkyImageFormat::Normal, 24, 16),
        picture(SkyImageFormat::Order, 24, 16),
    ]
}

fn stored(codec: BlockCodec) -> Vec<StoredSkyImage> {
    pictures()
        .iter()
        .map(|image| StoredSkyImage::encode(image, codec))
        .collect()
}

/// A layer on `colour`, with `normal`, hidden by `order`.
fn layer(colour: u16, normal: Option<u16>, order: Option<u16>) -> SkyLayer {
    SkyLayer {
        kind: SkyLayerKind::Horizon {
            distance: None,
            arc: 180.0,
            facing: 0.0,
        },
        speed: DrivenNumber::fixed(0.0),
        emissive: 0.0,
        colour,
        normal,
        glow_image: None,
        dither: None,
        glow: Vec::new(),
        visible: order
            .map(|order| SkyHelper {
                rule: SkyHelperRule::DrivenBy {
                    control: 0,
                    transition: SkyTransition::Cut,
                },
                span: None,
                facing: 0.0,
                orders: vec![order],
            })
            .into_iter()
            .collect(),
        skip: vec![SKIP_MIXED; skip_tiles(24, 16)],
    }
}

fn section(codec: BlockCodec) -> SkySection {
    SkySection {
        controls: vec![SkyControl {
            name: "power".to_owned(),
            start: 1.0,
        }],
        skies: vec![SkyRecord {
            name: "rooftop".to_owned(),
            anchor: [1.0, 2.0, 3.0],
            zenith: [0.1; 3],
            horizon: [0.2; 3],
            wind: 90.0,
            moon_angles: [0.0; 3],
            moon_colour: [0.1; 3],
            city_glow: [0.3; 3],
            city_glow_strength: DrivenNumber::fixed(1.0),
            layers: vec![
                layer(0, None, None),
                layer(0, Some(1), None),
                layer(0, None, Some(2)),
            ],
        }],
        images: stored(codec),
        textures: vec![SkyTexture { texture: 1, sky: 0 }],
    }
}

fn blob(id: SectionId, version: u16, data: Vec<u8>) -> SectionBlob {
    SectionBlob {
        section_id: id as u32,
        version,
        data,
    }
}

/// Loads a level of two textures, the second a sky, with `sky` as its section.
fn load(name: &str, sky: Option<Vec<u8>>) -> Result<LevelWorld, PrlLoadError> {
    let classes = SurfaceClassSection {
        textures: vec![TextureSurface::Opaque, TextureSurface::Sky],
    };
    let names = TextureNamesSection {
        names: vec!["wall".to_owned(), "sky".to_owned()],
    };
    let sections = [
        blob(
            SectionId::SurfaceClass,
            SURFACE_CLASS_VERSION,
            classes.to_bytes(),
        ),
        blob(SectionId::TextureNames, 1, names.to_bytes()),
    ];
    let sky = sky.map(|data| blob(SectionId::Sky, SKY_VERSION, data));
    let path = write_prl_load_fixture(sections.into_iter().chain(sky), name);
    let loaded = crate::prl_streaming::load_prl(path.to_str().expect("a UTF-8 temp path"));
    let _ = std::fs::remove_file(path);
    loaded
}

/// Everything `section` decodes to, checking that images arrive in order.
fn decoded(section: &SkySection) -> (DecodedSkies, BTreeMap<u16, SkyImage>) {
    let mut images = BTreeMap::new();
    let skies = decode_skies(section, |index, image| {
        assert!(
            images
                .last_key_value()
                .is_none_or(|(last, _)| *last < index)
        );
        images.insert(index, image);
    });
    (skies, images)
}

/// The colours of the layers that survived.
fn layers(skies: &DecodedSkies) -> Vec<SkyLayer> {
    skies.skies[0].layers.clone()
}

#[test]
fn a_level_hands_back_the_sky_it_stores_with_every_texel() {
    for codec in CODECS {
        let stored = section(codec);
        let world = load(&format!("sky_whole_{codec:?}"), Some(stored.to_bytes()))
            .expect("a sound sky loads");
        let read = world.sky.expect("the level has a sky");
        assert_eq!(read, stored, "{codec:?}");

        let logs = LogCapture::start();
        let (skies, images) = decoded(&read);
        assert_eq!(skies.controls, stored.controls);
        assert_eq!(skies.skies, stored.skies);
        assert_eq!(skies.textures, stored.textures);
        assert!((0..).zip(pictures()).eq(images), "{codec:?}: every texel");
        logs.assert_nothing_above(log::Level::Info);
    }
}

#[test]
fn letting_go_of_a_levels_sky_images_keeps_its_skies() {
    let stored = section(BlockCodec::Zstd);
    let mut world = load("sky_let_go", Some(stored.to_bytes())).expect("a sound sky loads");
    world.drop_sky_images();
    let kept = SkySection {
        images: Vec::new(),
        ..stored
    };
    assert_eq!(world.sky, Some(kept));
}

#[test]
fn a_sky_texture_with_no_section_refuses_the_level() {
    let error = load("sky_absent", None).unwrap_err().to_string();
    assert!(
        error.contains("1 sky texture(s) and no Sky section"),
        "{error}"
    );
}

#[test]
fn a_section_that_disagrees_with_its_level_refuses_it() {
    let sound = section(BlockCodec::Raw);
    let unmapped = SkySection {
        textures: Vec::new(),
        ..sound.clone()
    };
    let past_the_skies = SkySection {
        textures: vec![SkyTexture { texture: 1, sky: 9 }],
        ..sound.clone()
    };
    let mut bad_skip = sound.clone();
    bad_skip.skies[0].layers[0].skip[0] = 3;
    let mut cut_short = sound.to_bytes();
    cut_short.pop();
    for (what, data) in [
        ("unmapped", unmapped.to_bytes()),
        ("past_the_skies", past_the_skies.to_bytes()),
        ("bad_skip", bad_skip.to_bytes()),
        ("cut_short", cut_short),
    ] {
        match load(&format!("sky_refused_{what}"), Some(data)) {
            Err(PrlLoadError::SectionValidation { section, .. }) => {
                assert_eq!(section, "Sky", "{what}");
            }
            other => panic!("{what}: {:?}", other.map(|_| "loaded")),
        }
    }
}

#[test]
fn a_damaged_image_costs_only_the_layers_that_name_it() {
    // Damage by image, and the layers left.
    let sound = section(BlockCodec::Zstd);
    for (image, left) in [(0, vec![]), (1, vec![0, 2]), (2, vec![0, 1])] {
        let logs = LogCapture::start();
        let mut damaged = section(BlockCodec::Zstd);
        let bytes = damaged.images[image].stored.to_vec();
        let mut flipped = bytes.clone();
        *flipped.last_mut().unwrap() ^= 0x40;
        damaged.images[image].stored = flipped.into();
        let mut truncated = section(BlockCodec::Zstd);
        truncated.images[image].stored = bytes[..bytes.len() / 2].to_vec().into();

        for damaged in [damaged, truncated] {
            let read = SkySection::from_bytes(damaged.to_bytes()).expect("its records are sound");
            let (skies, images) = decoded(&read);
            let expected: Vec<_> = left
                .iter()
                .map(|&at: &usize| sound.skies[0].layers[at].clone())
                .collect();
            assert_eq!(layers(&skies), expected, "image {image}");
            assert!(!images.contains_key(&(image as u16)));
            assert_eq!(images.len(), 2);
        }
        let mentions = |text: &str| {
            logs.records()
                .iter()
                .any(|record| record.message.contains(text))
        };
        assert!(mentions("the layer is dropped"), "image {image}");
    }
}

#[test]
fn an_image_declared_larger_than_its_bytes_reach_is_never_allocated_for() {
    let mut damaged = section(BlockCodec::Zstd);
    damaged.images[1].width = 4096;
    damaged.images[1].height = 2048;
    let (skies, images) = decoded(&damaged);
    assert_eq!(layers(&skies).len(), 2, "the layers without it stand");
    assert_eq!(images.len(), 2);
}

#[test]
fn a_layer_whose_parts_disagree_in_size_is_dropped() {
    let mut odd = section(BlockCodec::Raw);
    let small = picture(SkyImageFormat::Normal, 8, 8);
    odd.images[1] = StoredSkyImage::encode(&small, BlockCodec::Raw);
    assert_eq!(layers(&decoded(&odd).0).len(), 2, "normals of another size");

    let mut odd = section(BlockCodec::Raw);
    odd.skies[0].layers[0].skip.pop();
    assert_eq!(layers(&decoded(&odd).0).len(), 2, "a short skip map");
}

#[test]
fn images_past_the_levels_budget_cost_the_layers_that_name_them() {
    // Each is 8 MiB decoded and a few hundred bytes stored.
    let flat = SkyImage {
        format: SkyImageFormat::Colour,
        width: 2048,
        height: 1024,
        bytes: vec![0; 8 << 20],
    };
    let image = StoredSkyImage::encode(&flat, BlockCodec::Zstd);
    let mut full = section(BlockCodec::Zstd);
    full.images = vec![image; 5];
    full.skies[0].layers = (0..5)
        .map(|at| SkyLayer {
            skip: vec![SKIP_MIXED; skip_tiles(2048, 1024)],
            ..layer(at, None, None)
        })
        .collect();
    let mut taken = Vec::new();
    let skies = decode_skies(&full, |index, _| taken.push(index));
    assert_eq!(taken, [0, 1, 2, 3], "32 MiB of them");
    assert_eq!(layers(&skies), full.skies[0].layers[..4]);
}
