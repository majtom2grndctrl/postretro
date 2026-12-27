// Small skies as an author writes them, and the section a level build makes of each.
// See: context/lib/testing_guide.md

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::sky::SkySection;
use postretro_sky::{SKY_DOCUMENT_VERSION, SkyDocument, SkyImageFiles, SkyWarning, assemble};
use serde_json::{Value, json};

/// The controls of [`every_rule`], in the order its section lists them.
pub const POWER: usize = 0;
pub const CLOUDS: usize = 1;
pub const STRIKE: usize = 2;
pub const TOWER: usize = 3;

/// An order map's texel outside the effect.
pub const CLEAR: [u8; 4] = [0; 4];

/// A sky's script and PNGs. A test changes them, then builds the level's
/// section with the level build's own code.
#[derive(Clone)]
pub struct Authored {
    /// One sky of the document a mod's sky module gives.
    pub sky: Value,
    pngs: BTreeMap<String, Vec<u8>>,
    /// Where the faces that wear it are centred.
    pub anchor: [f32; 3],
}

impl Authored {
    fn new(sky: Value) -> Self {
        Self {
            sky,
            pngs: BTreeMap::new(),
            anchor: [3.0, 40.0, -7.0],
        }
    }

    /// Paints `textures/{name}.png`, over any that was there.
    pub fn paint(&mut self, name: &str, size: [u32; 2], texel: impl Fn(u32, u32) -> [u8; 4]) {
        let [width, height] = size;
        let painted = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba(texel(x, y)));
        let mut png = io::Cursor::new(Vec::new());
        painted
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("a PNG in memory");
        self.pngs.insert(name.to_owned(), png.into_inner());
    }

    /// Leaves no `textures/{name}.png`.
    pub fn erase(&mut self, name: &str) {
        self.pngs.remove(name);
    }

    /// The layer at `at`, the farthest at 0.
    pub fn layer(&mut self, at: usize) -> &mut Value {
        &mut self.sky["layers"][at]
    }

    /// Leaves the layer at `at` alone in the sky.
    pub fn keep_only(&mut self, at: usize) {
        self.sky["layers"] = json!([self.sky["layers"][at]]);
    }

    /// The section a level build stores, read back from its bytes, and what the
    /// build warns of.
    pub fn built_warning(&self, codec: BlockCodec) -> (SkySection, Vec<SkyWarning>) {
        let document = json!({ "version": SKY_DOCUMENT_VERSION, "skies": [self.sky] });
        let document = SkyDocument::from_json(&document.to_string()).expect("a sound envelope");
        let (skies, mut warnings) = document.check(|_| true);
        let baked = assemble(&skies, self, codec);
        warnings.extend(baked.warnings);
        let mut section = baked.section;
        section.skies[0].anchor = self.anchor;
        let read = SkySection::from_bytes(section.to_bytes());
        (read.expect("what a build writes reads back"), warnings)
    }

    /// [`Self::built_warning`], for a sky the build has nothing to say of.
    pub fn built_with(&self, codec: BlockCodec) -> SkySection {
        let (section, warnings) = self.built_warning(codec);
        assert_eq!(warnings, [], "the fixture is sound");
        section
    }

    /// [`Self::built_with`] the codec a level build takes unasked.
    pub fn level(&self) -> SkySection {
        self.built_with(BlockCodec::Zstd)
    }
}

/// The section a level build makes of a mod's own skies: `document` is what its
/// sky module gives, and `textures` holds its PNGs.
pub fn shipped(document: &str, textures: &Path) -> SkySection {
    struct Textures<'a>(&'a Path);
    impl SkyImageFiles for Textures<'_> {
        fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
            match std::fs::read(self.0.join(format!("{name}.png"))) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                read => read.map(Some),
            }
        }
    }
    let document = SkyDocument::from_json(document).expect("a sound envelope");
    let (skies, warnings) = document.check(|_| true);
    assert_eq!(warnings, []);
    let section = assemble(&skies, &Textures(textures), BlockCodec::Zstd).section;
    SkySection::from_bytes(section.to_bytes()).expect("what a build writes reads back")
}

impl SkyImageFiles for Authored {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        Ok(self.pngs.get(name).cloned())
    }
}

pub fn control(name: &str, start: f32) -> Value {
    json!({ "kind": "skyControl", "name": name, "start": start })
}

/// `drivenBy(control, { transition })`, painted in `order` where it names one.
pub fn driven(control: Value, transition: &str, order: Option<&str>) -> Value {
    let mut helper = json!({ "bind": "drivenBy", "control": control, "transition": transition });
    if let Some(order) = order {
        helper["order"] = json!(order);
    }
    helper
}

fn night(strength: &Value, layers: &Value) -> Value {
    json!({
        "name": "night",
        "zenith": [0.01, 0.02, 0.03],
        "horizon": [0.10, 0.04, 0.02],
        "wind": 25,
        "moon": { "angles": [-40, 200, 0], "color": [0.10, 0.16, 0.17] },
        "cityGlow": { "color": [0.62, 0.20, 0.075], "strength": strength },
        "layers": layers,
    })
}

/// One ring, 32 by 16: clear over painted ground, one glowing texel in the
/// clear, and an order map painted on columns 8 to 15 alone.
pub fn skyline() -> Authored {
    let size = [32, 16];
    let mut sky = Authored::new(night(
        &json!(1),
        &json!([{
            "kind": "horizon",
            "image": "ring",
            "distance": 50,
            "visible": driven(control("tower", 1.0), "cut", Some("fall")),
        }]),
    ));
    sky.paint("ring", size, |_, y| {
        [90, 80, 70, if y < 8 { 0 } else { 255 }]
    });
    sky.paint("ring_e", size, |x, y| {
        [200 * u8::from((x, y) == (20, 3)), 0, 0, 255]
    });
    sky.paint("fall", size, |x, y| {
        if (8..16).contains(&x) {
            painted(y * 16)
        } else {
            CLEAR
        }
    });
    sky
}

/// An order map's texel, painted `place`.
pub fn painted(place: u32) -> [u8; 4] {
    let shade = place as u8;
    [shade, shade, shade, 255]
}

/// Six layers that between them take every path through the shader: clear
/// image with glow, a leaning sheet facing `leans`, a level one with a streak,
/// an arc that drifts, a ring with every glow rule, and an arc that eases away.
pub fn every_rule(leans: f32) -> Authored {
    let [power, clouds, tower] = ["power", "clouds", "tower"].map(|name| control(name, 1.0));
    let mut opening = driven(clouds, "cut", Some("opening"));
    opening["span"] = json!(1600);
    opening["facing"] = json!(63);
    let strength = json!({ "bind": "drivenNumber", "control": power, "from": 0.14, "to": 1 });
    let mut sky = Authored::new(night(
        &strength,
        &json!([
            { "kind": "overhead", "image": "stars", "height": 900, "texel": 30 },
            {
                "kind": "overhead", "image": "puff", "height": 400, "texel": 14,
                "tilt": 38, "facing": leans, "speed": 9, "visible": opening,
                "dither": "speck",
            },
            {
                "kind": "overhead", "image": "puff", "height": 200, "texel": 12, "speed": 5,
                "glow": {
                    "bind": "streak", "control": control("strike", 0.0), "order": "bolt",
                    "width": 0.2, "color": [0.74, 0.9, 1],
                },
                "visible": opening,
            },
            {
                "kind": "horizon", "image": "puff", "arc": 180, "facing": 210, "speed": 30,
                "dither": "speck",
            },
            {
                "kind": "horizon", "image": "city", "distance": 120, "emissive": 2.4,
                "glow": [
                    driven(power, "stutter", Some("blackout")),
                    { "bind": "blink", "seconds": 40, "order": "life" },
                ],
                "visible": driven(tower.clone(), "cut", Some("fall")),
            },
            {
                "kind": "horizon", "image": "puff", "distance": 80, "arc": 90, "facing": 17,
                "visible": driven(tower, "fade", Some("rise")),
            },
        ]),
    ));
    paint_clouds(&mut sky);
    paint_city(&mut sky);
    sky
}

/// The streak of [`every_rule`] part way through its run, on a sheet with no
/// cloud: nothing but the streak to see.
pub fn strike_over_clear_sky() -> Authored {
    let mut sky = every_rule(0.0);
    sky.keep_only(2);
    let deck = sky.layer(0);
    deck["image"] = json!("clear");
    deck["glow"]["control"]["start"] = json!(0.3);
    deck.as_object_mut().expect("a layer").remove("visible");
    sky.paint("clear", [32, 32], |_, _| CLEAR);
    sky
}

/// A glowing bank that drifts, mostly solid, with an end at bearing 10 and one at
/// 190.
pub fn drifting_ends() -> Authored {
    let mut sky = every_rule(0.0);
    sky.keep_only(3);
    sky.sky["wind"] = json!(10);
    *sky.layer(0) = json!({
        "kind": "horizon", "image": "bank", "arc": 180, "facing": 100, "speed": 30,
        "dither": "speck",
    });
    sky.paint("bank", [32, 32], |x, y| {
        [
            200,
            160 - (x * 3) as u8,
            120,
            if y < 8 { (x * 8) as u8 } else { 255 },
        ]
    });
    sky.paint("bank_e", [32, 32], |x, y| {
        [90 * u8::from((x + y) % 3 == 0), 40, 0, 255]
    });
    sky
}

/// Ramps and waves: shapes with clear, soft and solid stretches.
fn paint_clouds(sky: &mut Authored) {
    let wave = |x: u32, y: u32, size: u32| {
        let turn = std::f32::consts::TAU / size as f32;
        ((x as f32 * turn).sin() + (y as f32 * turn * 2.0).cos()) * 0.5
    };
    sky.paint("stars", [16, 16], |_, _| CLEAR);
    sky.paint("stars_e", [16, 16], |x, y| {
        [255 * u8::from((x * 5 + y * 3) % 17 == 0); 4]
    });
    sky.paint("puff", [32, 32], |x, y| {
        let alpha = ((wave(x, y, 32) + 0.4) * 400.0).clamp(0.0, 255.0) as u8;
        [210, 200, 220 - (x * 2) as u8, alpha]
    });
    sky.paint("puff_n", [32, 32], |x, y| {
        let part = |value: f32| (127.5 + value * 100.0) as u8;
        [part(wave(x, y, 32)), part(wave(y, x, 16)), 255, 255]
    });
    // At no whole step of the image it frays.
    sky.paint("speck", [7, 5], |x, y| painted((x * 5 + y * 11) % 35 * 7));
    // First off its middle, clear at its corners.
    sky.paint("opening", [24, 24], |x, y| {
        let away = (x as f32 - 9.0).hypot(y as f32 - 13.0) * 18.0;
        if away > 250.0 {
            CLEAR
        } else {
            painted(away as u32)
        }
    });
    sky.paint("bolt", [32, 32], |x, y| {
        if y.abs_diff(16) < 2 {
            painted(x * 8)
        } else {
            CLEAR
        }
    });
}

fn paint_city(sky: &mut Authored) {
    let size = [96, 24];
    sky.paint("city", size, |x, y| {
        let roof = 6 + (x / 12 * 5) % 11;
        [60, 70 + (x % 7 * 4) as u8, 74, 255 * u8::from(y >= roof)]
    });
    sky.paint("city_e", size, |x, y| {
        let lit = x % 3 == 1 && y % 4 > 1 && y > 12;
        if lit {
            [250, 200, 120, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    sky.paint("blackout", size, |x, _| painted(x / 6 * 15));
    sky.paint("life", size, |x, y| {
        if x % 4 == 1 { painted(y * 10) } else { CLEAR }
    });
    sky.paint("fall", size, |x, y| {
        if (40..58).contains(&x) {
            painted(y * 10)
        } else {
            CLEAR
        }
    });
    // Smaller than the image it lies on, at no whole step of it.
    sky.paint("rise", [15, 7], |x, y| painted(x * 8 + y * 14));
}

/// Control values of [`every_rule`] at rest, part way through each change, and
/// at the end of it.
pub const MOMENTS: [(&str, [f32; 4]); 4] = [
    ("at rest", [1.0, 1.0, 0.0, 1.0]),
    ("mid collapse", [1.0, 0.55, 0.0, 0.48]),
    ("mid blackout and strike", [0.44, 0.8, 0.35, 1.0]),
    ("all gone", [0.0, 0.0, 1.0, 0.0]),
];
