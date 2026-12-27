use super::*;
use crate::coded_plane::BlockCodec;
use crate::surface_class::{SurfaceClass, SurfaceClassSection, TextureSurface};

fn image(format: SkyImageFormat, width: u32, height: u32) -> SkyImage {
    let bytes = (0..format.decoded_bytes(width, height))
        .map(|at| (at * 37 % 251) as u8)
        .collect();
    SkyImage {
        format,
        width,
        height,
        bytes,
    }
}

fn images() -> [SkyImage; 4] {
    [
        image(SkyImageFormat::Colour, 9, 8),
        image(SkyImageFormat::Normal, 3, 2),
        image(SkyImageFormat::Order, 5, 1),
        image(SkyImageFormat::Order, 1, 7),
    ]
}

// By hand: Colour needs 2 blocks and 257, one past a row; Normal and Order fit
// in the row they always hold.
#[test]
fn atlases_grow_by_the_row_and_an_image_past_the_bound_takes_no_room() {
    let row = |rows: u64, texel_bytes: u64| 2048 * 8 * rows * texel_bytes;
    let stored = |image: &SkyImage| StoredSkyImage::encode(image, BlockCodec::Zstd);
    let mut section = SkySection {
        images: images().iter().map(stored).collect(),
        ..SkySection::default()
    };
    assert_eq!(SkyAtlases::of(&section).bytes(), row(1, 4 + 2 + 1));
    assert_eq!(
        SkyAtlases::of(&section).first_blocks,
        [Some(0), Some(0), Some(0), Some(1)]
    );

    section
        .images
        .push(stored(&image(SkyImageFormat::Colour, 8, 255 * 8)));
    assert_eq!(SkyAtlases::of(&section).bytes(), row(2, 4) + row(1, 2 + 1));

    // Only a damaged table declares it: 256 MiB, which nothing decodes.
    let mut damaged = stored(&image(SkyImageFormat::Colour, 8, 8));
    (damaged.width, damaged.height) = (8192, 8192);
    let before = SkyAtlases::of(&section).bytes();
    section.images.push(damaged);
    let atlases = SkyAtlases::of(&section);
    assert_eq!((atlases.bytes(), atlases.first_blocks[5]), (before, None));
}

/// Two skies, two controls, both layer kinds and every helper.
fn section(codec: BlockCodec) -> SkySection {
    let helper = |rule, orders| SkyHelper {
        rule,
        span: Some(4000.0),
        facing: 343.0,
        orders,
    };
    let deck = SkyLayer {
        kind: SkyLayerKind::Overhead {
            height: 300.0,
            texel: 4.5,
            tilt: 20.0,
            facing: 90.0,
        },
        speed: DrivenNumber {
            control: Some(1),
            from: 8.0,
            to: 60.0,
        },
        emissive: 2.4,
        colour: 0,
        normal: Some(1),
        glow_image: Some(0),
        dither: Some(3),
        glow: vec![helper(
            SkyHelperRule::Streak {
                control: 1,
                width: 0.1,
                colour: [0.74, 0.9, 1.5],
                lights: vec![[0.5, 0.5], [0.5, 6.5]],
            },
            vec![2, 3],
        )],
        visible: vec![helper(
            SkyHelperRule::DrivenBy {
                control: 0,
                transition: SkyTransition::Stutter,
            },
            vec![2],
        )],
        skip: vec![SKIP_MIXED, SKIP_EMPTY],
    };
    let city = SkyLayer {
        kind: SkyLayerKind::Horizon {
            distance: None,
            arc: 180.0,
            facing: 0.0,
        },
        speed: DrivenNumber::fixed(-2.5),
        emissive: 0.0,
        normal: None,
        glow_image: None,
        dither: None,
        glow: vec![SkyHelper {
            rule: SkyHelperRule::Blink {
                seconds: 280.0,
                share: 0.8,
            },
            span: None,
            facing: 0.0,
            orders: vec![3],
        }],
        visible: vec![SkyHelper {
            rule: SkyHelperRule::DrivenBy {
                control: 0,
                transition: SkyTransition::Fade,
            },
            span: None,
            facing: 0.0,
            orders: Vec::new(),
        }],
        skip: vec![SKIP_SOLID, SKIP_MIXED],
        ..deck.clone()
    };
    let sky = |name: &str, layers| SkyRecord {
        name: name.to_owned(),
        anchor: [1.0, -2.0, 3.5],
        zenith: [0.01, 0.02, 0.03],
        horizon: [0.1, 0.04, 0.02],
        wind: 90.0,
        moon_angles: [-40.0, 200.0, 0.0],
        moon_colour: [0.1, 0.16, 0.17],
        city_glow: [0.62, 0.2, 0.075],
        city_glow_strength: DrivenNumber {
            control: Some(0),
            from: 0.14,
            to: 1.0,
        },
        layers,
    };
    SkySection {
        controls: vec![control("power", 1.0), control("strike", 0.0)],
        skies: vec![sky("rooftop", vec![deck, city]), sky("bare", Vec::new())],
        images: images()
            .map(|image| StoredSkyImage::encode(&image, codec))
            .into(),
        textures: vec![worn(2, 0), worn(7, 1)],
    }
}

fn control(name: &str, start: f32) -> SkyControl {
    SkyControl {
        name: name.to_owned(),
        start,
    }
}

const fn worn(texture: u32, sky: u16) -> SkyTexture {
    SkyTexture { texture, sky }
}

fn refusal(section: &SkySection) -> String {
    SkySection::from_bytes(section.to_bytes())
        .expect_err("the loader must refuse this section")
        .to_string()
}

#[test]
fn a_sky_section_and_its_images_round_trip_under_both_codecs() {
    for codec in [BlockCodec::Zstd, BlockCodec::Raw] {
        let original = section(codec);
        let bytes = original.to_bytes();
        assert_eq!(bytes.len(), original.byte_len());
        let read = SkySection::from_bytes(bytes).unwrap();
        assert_eq!(read, original);
        for (stored, painted) in read.images.iter().zip(images()) {
            assert_eq!(stored.decode().unwrap(), painted);
        }
    }
}

#[test]
fn a_sky_section_lays_out_the_wire_format_little_endian() {
    let mut small = SkySection {
        controls: vec![control("p", 0.5)],
        skies: vec![SkyRecord {
            name: "s".to_owned(),
            anchor: [0.0; 3],
            zenith: [0.0; 3],
            horizon: [0.0; 3],
            wind: 1.0,
            moon_angles: [0.0; 3],
            moon_colour: [0.0; 3],
            city_glow: [0.0; 3],
            city_glow_strength: DrivenNumber::fixed(1.0),
            layers: Vec::new(),
        }],
        images: vec![StoredSkyImage::encode(
            &SkyImage {
                format: SkyImageFormat::Order,
                width: 2,
                height: 1,
                bytes: vec![7, 255],
            },
            BlockCodec::Raw,
        )],
        textures: vec![worn(3, 0)],
    };
    let one = 1.0f32.to_le_bytes();
    let mut expected = vec![2, 0, 1, 1, b'p'];
    expected.extend(0.5f32.to_le_bytes());
    expected.extend([1, 0, 1, b's']);
    expected.extend([0; 9 * 4]);
    expected.extend(one);
    expected.extend([0; 9 * 4]);
    expected.push(255);
    expected.extend(one);
    expected.extend(one);
    let layers_at = expected.len();
    expected.push(0);
    expected.extend([1, 0, 2, 2, 0, 1, 0, 0, 0, 0, 0, 2, 0, 0, 0, 7, 255]);
    expected.extend([1, 0, 0, 0, 3, 0, 0, 0, 0, 0]);
    assert_eq!(small.to_bytes(), expected);

    small.images[0] = StoredSkyImage::encode(&image(SkyImageFormat::Colour, 1, 1), BlockCodec::Raw);
    small.skies[0].layers = vec![SkyLayer {
        kind: SkyLayerKind::Horizon {
            distance: None,
            arc: 1.0,
            facing: 1.0,
        },
        speed: DrivenNumber::fixed(1.0),
        emissive: 0.0,
        colour: 0,
        normal: None,
        glow_image: None,
        dither: None,
        glow: vec![SkyHelper {
            rule: SkyHelperRule::DrivenBy {
                control: 0,
                transition: SkyTransition::Fade,
            },
            span: None,
            facing: 1.0,
            orders: Vec::new(),
        }],
        visible: Vec::new(),
        skip: vec![2],
    }];
    let mut layer = vec![1, 1, 0, 0, 0, 0];
    layer.extend(one);
    layer.extend(one);
    layer.push(255);
    layer.extend(one);
    layer.extend(one);
    layer.extend([0; 4]);
    layer.extend([0, 0, 255, 255, 255, 255, 255, 255]);
    layer.extend([1, 0, 0, 1, 0, 0, 0, 0]);
    layer.extend(one);
    layer.push(0);
    layer.extend([0, 1, 0, 0, 0, 2]);
    assert_eq!(
        small.to_bytes()[layers_at..layers_at + layer.len()],
        layer[..]
    );
}

#[test]
fn a_sky_section_refuses_what_the_build_never_writes_by_name() {
    type Break = fn(&mut SkySection);
    let broken: [(Break, &str); 15] = [
        (|s| s.skies[0].layers[0].skip[1] = 3, "skip value 3"),
        (|s| s.skies.clear(), "holds no sky"),
        (|s| s.skies[0].wind = f32::NAN, "wind"),
        (|s| s.skies[0].zenith[1] = -0.1, "zenith"),
        (|s| s.skies[0].layers[0].speed.control = Some(2), "speed"),
        (|s| s.skies[0].layers[1].speed.to = 1.0, "two ends"),
        (|s| s.skies[0].layers[0].emissive = 65.0, "emissive"),
        (|s| s.skies[0].layers[1].emissive = 1.0, "no glow image"),
        (|s| s.skies[0].layers[0].normal = Some(0), "reads image 0"),
        (|s| s.skies[0].layers[0].colour = 9, "reads image 9"),
        (|s| s.skies[0].layers[0].dither = Some(1), "reads image 1"),
        (|s| s.controls[1].name = "power".into(), "twice"),
        (|s| s.controls[1].start = 1.5, "start"),
        (|s| s.textures[1].texture = 2, "does not follow"),
        (|s| s.textures[1].sky = 2, "wears sky 2"),
    ];
    for (damage, named) in broken {
        let mut section = section(BlockCodec::Zstd);
        damage(&mut section);
        let error = refusal(&section);
        assert!(error.contains(named), "`{named}` is not in: {error}");
    }
}

#[test]
fn a_sky_section_refuses_another_version_trailing_bytes_and_every_cut() {
    let bytes = section(BlockCodec::Zstd).to_bytes();
    for cut in 0..bytes.len() {
        assert!(
            SkySection::from_bytes(bytes[..cut].to_vec()).is_err(),
            "cut at {cut}"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    let error = SkySection::from_bytes(trailing).unwrap_err().to_string();
    assert!(error.contains("trailing"), "{error}");
    let mut stale = bytes;
    let next = SKY_VERSION + 1;
    stale[..2].copy_from_slice(&next.to_le_bytes());
    let error = SkySection::from_bytes(stale).unwrap_err().to_string();
    assert!(error.contains(&format!("version {next}")), "{error}");
}

#[test]
fn a_sky_section_and_the_class_table_must_name_the_same_textures() {
    let section = section(BlockCodec::Raw);
    let mut classes = SurfaceClassSection::opaque(9);
    let sky = TextureSurface::with_default_rules(SurfaceClass::Sky);
    classes.textures[2] = sky;
    let error = section.validate_against_level(&classes).unwrap_err();
    assert!(error.to_string().contains("[2, 7]"), "{error}");
    classes.textures[7] = sky;
    section.validate_against_level(&classes).unwrap();
}

#[test]
fn a_damaged_image_says_why_before_anything_its_declared_size_is_allocated() {
    let whole = StoredSkyImage::encode(&image(SkyImageFormat::Colour, 64, 64), BlockCodec::Zstd);
    let cut = |by: usize| StoredSkyImage {
        stored: whole.stored[..whole.stored.len() - by].to_vec().into(),
        ..whole.clone()
    };
    let mut flipped = whole.stored.to_vec();
    let middle = flipped.len() / 2;
    flipped[middle] ^= 1;
    let damaged = [
        cut(1),
        cut(whole.stored.len()),
        StoredSkyImage {
            stored: flipped.into(),
            ..whole.clone()
        },
        StoredSkyImage {
            width: 8192,
            height: 8192,
            ..whole.clone()
        },
        StoredSkyImage {
            width: 8193,
            ..whole.clone()
        },
        StoredSkyImage {
            height: 0,
            ..whole.clone()
        },
        StoredSkyImage {
            codec: 9,
            ..whole.clone()
        },
        StoredSkyImage {
            codec: BlockCodec::Raw.as_u32(),
            ..whole.clone()
        },
    ];
    for (case, image) in damaged.iter().enumerate() {
        assert!(image.decode().is_err(), "case {case}");
    }
    assert!(whole.decode().is_ok());
}

#[test]
fn names_are_up_to_64_bytes_of_the_named_characters() {
    for name in ["a", "roof.top_2:x-Y", &"n".repeat(64)] {
        assert!(is_sky_name(name), "{name}");
    }
    for name in ["", "roof top", "café", "a/b", &"n".repeat(65)] {
        assert!(!is_sky_name(name), "{name}");
    }
}

// What a level decodes and what it makes room for read the one answer, so an
// image past the bound must count for nothing, whatever comes after it.
#[test]
fn images_are_counted_in_order_until_the_next_would_pass_the_bound() {
    let declared = |format, width, height| StoredSkyImage {
        width,
        height,
        ..StoredSkyImage::encode(&image(format, 1, 1), BlockCodec::Raw)
    };
    let colour = |width, height| declared(SkyImageFormat::Colour, width, height);
    let level = SkySection {
        images: vec![
            colour(2048, 2048),
            colour(2048, 2047),
            colour(2048, 2),
            colour(2048, 1),
            declared(SkyImageFormat::Order, 1, 1),
        ],
        ..SkySection::default()
    };
    let fits: Vec<bool> = level.images_in_bound().collect();
    assert_eq!(fits, [true, true, false, true, false]);
}
