use super::*;
use crate::SkyFigures;
use crate::fixtures::{check, control, driven_by, horizon, overhead, sky, with};
use crate::png_fixtures::{Files, order, rgba};
use postretro_level_format::sky::{SKIP_EMPTY, SKIP_MIXED, SKIP_SOLID};
use serde_json::{Value, json};

/// 16 by 8 paint: opaque on the left, clear on the right.
fn half() -> Vec<u8> {
    rgba(16, 8, |x, _| [x as u8, 1, 2, if x < 8 { 255 } else { 0 }])
}

fn files() -> Files {
    Files::default()
        .with("skies/clouds", half())
        .with("skies/clouds_n", rgba(16, 8, |_, _| [128, 128, 255, 255]))
        .with("skies/city", half())
        .with(
            "skies/city_e",
            rgba(16, 8, |x, _| [u8::from(x == 15), 0, 0, 255]),
        )
        .with("o", order(16, 8, |x, y| [u8::from((x, y) != (3, 2)), 255]))
        .with("clear", order(4, 4, |_, _| [0, 0]))
}

fn bake_with(files: &Files, skies: Value) -> Assembled {
    let (skies, warnings) = check(skies);
    assert_eq!(warnings, [], "the fixture's values are sound");
    assemble(&skies, files, BlockCodec::Zstd)
}

fn bake(skies: Value) -> Assembled {
    bake_with(&files(), skies)
}

fn streak(orders: Value) -> Value {
    json!({ "bind": "streak", "control": control("strike", 0.0), "order": orders, "width": 0.1 })
}

fn hidden_by(name: &str, order: &str) -> Value {
    with(driven_by(control(name, 1.0)), "order", json!(order))
}

fn speed_by(name: &str) -> Value {
    json!({ "bind": "drivenNumber", "control": control(name, 1.0), "from": 1, "to": 3 })
}

#[test]
fn a_sky_bakes_to_a_section_that_reads_back_equal() {
    let deck = with(overhead(), "glow", streak(json!(["o", "clear"])));
    let deck = with(with(deck, "speed", speed_by("storm")), "dither", json!("o"));
    let city = with(horizon(), "visible", hidden_by("tower", "o"));
    let city = with(with(city, "arc", json!(180)), "speed", json!(5));
    let baked = bake(json!([sky("rooftop", json!([deck, city]))]));
    assert_eq!(baked.warnings, []);
    let section = &baked.section;
    let read = SkySection::from_bytes(section.to_bytes()).unwrap();
    assert_eq!(&read, section);

    let names: Vec<_> = section.controls.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["storm", "strike", "tower"]);
    let [deck, city] = section.skies[0].layers.as_slice() else {
        panic!("two layers");
    };
    assert_eq!((deck.speed.from, deck.speed.to), (1.0, 3.0));
    // Wind toward 90 crosses a layer facing 0 from its right to its left.
    assert_eq!(city.speed, DrivenNumber::fixed(-5.0));
    assert!(deck.normal.is_some() && deck.glow_image.is_none());
    assert!(city.normal.is_none() && city.glow_image.is_some());
    assert_eq!((deck.emissive, city.emissive), (0.0, 1.0));
    assert_eq!(deck.dither, Some(deck.glow[0].orders[0]), "one image, once");
    assert_eq!(city.dither, None);
    let SkyHelperRule::Streak { lights, .. } = &deck.glow[0].rule else {
        panic!("a streak");
    };
    assert_eq!(lights[0], [3.5, 2.5], "the darkest texel's middle");

    // Every texel comes back as painted.
    let paint = section.images[usize::from(deck.colour)].decode().unwrap();
    assert_eq!(paint.texel(9, 4), [9, 1, 2, 0]);
    let clear = section.images[usize::from(deck.glow[0].orders[1])].decode();
    assert_eq!(clear.unwrap().bytes, [255; 16]);
}

#[test]
fn a_skip_map_takes_only_what_the_image_alone_settles() {
    let ring = |property: &str, helper: Value| with(horizon(), property, helper);
    let bare = |mut layer: Value| {
        // `clouds` has no glow image.
        layer["image"] = json!("skies/clouds");
        layer
    };
    let whole = driven_by(control("tower", 1.0));
    let layers = json!([
        horizon(),
        bare(horizon()),
        ring("visible", hidden_by("tower", "o")),
        ring("visible", hidden_by("tower", "clear")),
        ring("visible", whole),
        bare(ring("glow", streak(json!(["clear", "o"])))),
        with(overhead(), "visible", hidden_by("tower", "o")),
        with(overhead(), "glow", streak(json!(["o"]))),
    ]);
    let baked = bake(json!([sky("s", layers)]));
    let maps: Vec<_> = baked.section.skies[0]
        .layers
        .iter()
        .map(|l| l.skip.clone())
        .collect();
    let (empty, mixed, solid) = (SKIP_EMPTY, SKIP_MIXED, SKIP_SOLID);
    assert_eq!(
        maps,
        [
            [solid, mixed], // the right half glows at one texel
            [solid, empty],
            [mixed, mixed], // the order map can take its texels
            [solid, mixed], // all of it is outside the effect
            [mixed, mixed], // no map: every texel goes together
            [solid, mixed], // a streak runs over the clear half
            [solid, empty], // fixed in the sky, so not on the image
            [solid, empty],
        ]
    );
    let figures = SkyFigures::of(&baked.section, 0);
    assert_eq!((figures.layers, figures.controls), (8, 2));
    assert_eq!(
        (figures.tiles, figures.empty_tiles, figures.solid_tiles),
        (16, 3, 6)
    );
}

#[test]
fn an_image_two_layers_and_two_skies_share_is_stored_and_counted_once() {
    let twice = json!([overhead(), overhead()]);
    let files = files();
    let baked = bake_with(&files, json!([sky("a", twice.clone()), sky("b", twice)]));
    assert_eq!(baked.section.images.len(), 2, "the paint and its normals");
    let figures = SkyFigures::of(&baked.section, 0);
    assert_eq!(figures.decoded_bytes, 16 * 8 * 4 + 16 * 8 * 2);
    assert_eq!(figures, SkyFigures::of(&baked.section, 1));
}

// Both read one number, so they change together.
#[test]
fn a_control_two_skies_use_is_stored_once_and_both_name_it() {
    let shown_by = |name: &str| with(horizon(), "visible", hidden_by(name, "o"));
    let baked = bake(json!([
        sky("a", json!([shown_by("power")])),
        sky("b", json!([shown_by("dust"), shown_by("power")])),
    ]));
    let section = &baked.section;
    let names: Vec<_> = section.controls.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["power", "dust"]);
    let named = |sky: usize| -> Vec<u8> {
        let layers = section.skies[sky].layers.iter();
        layers
            .flat_map(|layer| &layer.visible)
            .map(|helper| match &helper.rule {
                SkyHelperRule::DrivenBy { control, .. } => *control,
                rule => panic!("driven by a control: {rule:?}"),
            })
            .collect()
    };
    assert_eq!((named(0), named(1)), (vec![0], vec![1, 0]));
}

#[test]
fn a_missing_or_damaged_image_costs_its_layer_and_leaves_nothing_of_it() {
    let mut cut = half();
    cut.truncate(cut.len() - 20);
    let wide = rgba(8193, 1, |_, _| [0; 4]);
    let files = files()
        .with("cut", cut)
        .with("wide", wide)
        .with("locked", b"locked".to_vec())
        .with("skewed", half())
        .with("skewed_e", rgba(8, 8, |_, _| [0; 4]));
    let image = |name: &str| with(horizon(), "image", json!(name));
    let glow = with(
        horizon(),
        "glow",
        json!([streak(json!("o")), hidden_by("power", "gone")]),
    );
    for (layer, field, said) in [
        (image("gone"), "image", "there is no textures/gone.png"),
        (image("cut"), "image", "textures/cut.png cannot be read"),
        (image("locked"), "image", "locked"),
        (image("wide"), "image", "a side is at most 8192"),
        (image("skewed"), "image", "skewed_e.png is 8 by 8"),
        (
            with(horizon(), "dither", json!("gone")),
            "dither",
            "there is no textures/gone.png",
        ),
        (glow, "glow[1].order", "there is no textures/gone.png"),
        (
            with(horizon(), "visible", hidden_by("t", "cut")),
            "visible.order",
            "cannot be read",
        ),
    ] {
        let baked = bake_with(&files, json!([sky("s", json!([layer, overhead()]))]));
        let [warning] = baked.warnings.as_slice() else {
            panic!("{:?}", baked.warnings);
        };
        assert_eq!(warning.field.as_deref(), Some(field), "{warning}");
        assert!(warning.to_string().contains(said), "{warning}");
        assert!(warning.layer.as_deref().unwrap().starts_with("layer 1"));
        assert_eq!(baked.skies[0].dropped_layers, 1);
        assert_eq!(baked.skies[0].layers, ["layer 2 (skies/clouds)"]);
        assert_eq!(baked.section.images.len(), 2, "{said}: only the deck's");
        assert!(
            baked.section.controls.is_empty(),
            "{said}: a dropped layer's go"
        );
    }
}

#[test]
fn a_sky_takes_sixteen_layers_and_drops_the_nearest_extras() {
    let mut broken = overhead();
    broken["image"] = json!("gone");
    let mut layers = vec![overhead(); 18];
    layers.insert(3, broken);
    let baked = bake(json!([sky("s", json!(layers))]));
    assert_eq!(baked.section.skies[0].layers.len(), 16);
    assert_eq!(baked.skies[0].layers[15], "layer 17 (skies/clouds)");
    assert_eq!(baked.skies[0].dropped_layers, 3);
    assert_eq!(baked.warnings.len(), 2);
    let said = baked.warnings[1].to_string();
    assert!(
        said.contains("the nearest 2 are dropped, from layer 18"),
        "{said}"
    );
    let whole = bake(json!([sky("s", json!(vec![overhead(); 16]))]));
    assert_eq!(whole.warnings, []);
}

#[test]
fn a_sky_past_sixteen_controls_is_dropped_and_a_later_one_still_fits() {
    let driven = |names: std::ops::Range<usize>| -> Value {
        let layer = |at| {
            with(
                overhead(),
                "visible",
                driven_by(control(&format!("c{at}"), 1.0)),
            )
        };
        names.map(layer).collect()
    };
    let skies = json!([
        sky("a", driven(0..9)),
        sky("b", driven(8..17)),
        sky("c", driven(2..16))
    ]);
    let baked = bake(skies);
    let kept: Vec<_> = baked
        .section
        .skies
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(kept, ["a", "c"]);
    assert_eq!(baked.section.controls.len(), 16);
    assert_eq!(baked.warnings.len(), 1);
    let said = baked.warnings[0].to_string();
    assert!(
        said.starts_with("sky 'b': ") && said.contains("16 controls"),
        "{said}"
    );
}

#[test]
fn a_sky_past_the_image_bound_is_dropped_before_its_image_is_decoded() {
    // 24 MiB decoded each, a few KiB stored.
    let large = |tone: u8| rgba(3072, 2048, move |_, _| [tone, 0, 0, 255]);
    let mut torn = large(3);
    torn.truncate(200);
    let files = files().with("first", large(1)).with("torn", torn);
    let of = |name: &str| json!([with(horizon(), "image", json!(name)), horizon()]);
    let baked = bake_with(
        &files,
        json!([
            sky("a", of("first")),
            sky("b", of("torn")),
            sky("c", json!([horizon()]))
        ]),
    );
    let kept: Vec<_> = baked
        .section
        .skies
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(
        kept,
        ["a", "c"],
        "the torn image's size alone drops its sky"
    );
    assert_eq!(baked.warnings.len(), 1);
    assert!(baked.warnings[0].to_string().contains("33554432"));
    assert_eq!(baked.section.images.len(), 3);
}

#[test]
fn two_starts_for_one_control_warn_once_and_the_first_stands() {
    let layer = |start| with(overhead(), "visible", driven_by(control("power", start)));
    let baked = bake(json!([
        sky("a", json!([layer(1.0), layer(0.5)])),
        sky("b", json!([layer(0.5)])),
    ]));
    assert_eq!(baked.section.controls.len(), 1);
    assert_eq!(baked.section.controls[0].start, 1.0);
    assert_eq!(baked.warnings.len(), 1, "{:?}", baked.warnings);
    let said = baked.warnings[0].to_string();
    assert!(
        said.contains("'power' starts at 1") && said.contains("at 0.5"),
        "{said}"
    );
}

#[test]
fn emissive_with_no_glow_image_is_ignored_with_a_warning() {
    let lit = with(horizon(), "emissive", json!(2.4));
    let dark = with(overhead(), "emissive", json!(2.4));
    let baked = bake(json!([sky("s", json!([lit, dark]))]));
    let layers = &baked.section.skies[0].layers;
    assert_eq!((layers[0].emissive, layers[1].emissive), (2.4, 0.0));
    assert_eq!(baked.warnings.len(), 1);
    let said = baked.warnings[0].to_string();
    assert!(
        said.contains("layer 2") && said.contains("no skies/clouds_e image"),
        "{said}"
    );
    assert_eq!(baked.skies[0].dropped_layers, 0);
}

/// The dev content's skyline, as the example sky names its images.
#[test]
fn the_example_skyline_is_solid_but_for_what_falls() {
    struct Dev;
    impl SkyImageFiles for Dev {
        fn read(&self, name: &str) -> std::io::Result<Option<Vec<u8>>> {
            let textures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/dev/textures");
            let file = std::path::Path::new(textures).join(format!("{name}.png"));
            if !file.is_file() {
                return Ok(None);
            }
            std::fs::read(file).map(Some)
        }
    }
    let city = with(horizon(), "image", json!("skies/near_city"));
    let city = with(city, "visible", hidden_by("tower", "skies/near_fall"));
    let (skies, _) = check(json!([sky("rooftop", json!([city]))]));
    let baked = assemble(&skies, &Dev, BlockCodec::Zstd);
    assert_eq!(baked.warnings, []);
    let skip = &baked.section.skies[0].layers[0].skip;
    assert_eq!(skip.len(), 96 * 14);
    let row = &skip[13 * 96..];
    // The falling texels are painted from column 404 to 437, above the feet.
    let falls = &skip[8 * 96 + 51..8 * 96 + 54];
    assert!(falls.iter().all(|&class| class != SKIP_SOLID));
    assert!(row.iter().filter(|&&class| class == SKIP_SOLID).count() > 64);
}
