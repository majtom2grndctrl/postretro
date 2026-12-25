// Small skies for the CPU rules' tests and the shader's readback against them.
// See: context/lib/testing_guide.md

use glam::Vec3;

use super::description::{
    Driven, Helper, HelperRule, Layer, LayerKind, LevelSky, OrderMap, Sky, SkyControl, SkyImage,
    SkyImageFormat, Transition,
};
use super::texel::OUTSIDE;

/// The controls of [`every_rule`], by index.
pub const POWER: u8 = 0;
pub const CLOUDS: u8 = 1;
pub const TOWER: u8 = 2;
pub const STRIKE: u8 = 3;

/// An image whose every texel `texel` gives.
pub fn image(
    format: SkyImageFormat,
    [width, height]: [u32; 2],
    texel: impl Fn(u32, u32) -> [u8; 4],
) -> SkyImage {
    let size = format.texel_bytes();
    let bytes = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| texel(x, y).into_iter().take(size))
        .collect();
    SkyImage {
        format,
        width,
        height,
        bytes,
    }
}

pub fn driven(control: u8, transition: Transition, order: Option<OrderMap>) -> Helper {
    Helper {
        rule: HelperRule::DrivenBy {
            control,
            transition,
        },
        orders: order.into_iter().collect(),
    }
}

pub fn order(image: u16) -> OrderMap {
    OrderMap {
        image,
        span: None,
        facing: 0.0,
    }
}

fn plain_layer(kind: LayerKind, colour: u16) -> Layer {
    Layer {
        kind,
        colour,
        normal: None,
        glow_image: None,
        speed: Driven::fixed(0.0),
        glow: Vec::new(),
        visible: Vec::new(),
    }
}

fn night(layers: Vec<Layer>) -> Sky {
    Sky {
        anchor: Vec3::new(3.0, 40.0, -7.0),
        zenith: Vec3::new(0.01, 0.02, 0.03),
        horizon: Vec3::new(0.10, 0.04, 0.02),
        wind: 25.0,
        moon_angles: Vec3::new(-40.0, 200.0, 0.0),
        moon: Vec3::new(0.10, 0.16, 0.17),
        city_glow: Vec3::new(0.62, 0.20, 0.075),
        city_glow_strength: Driven {
            control: Some(POWER),
            from: 0.14,
            to: 1.0,
        },
        layers,
    }
}

fn control(name: &str, start: f32) -> SkyControl {
    SkyControl {
        name: name.to_owned(),
        start,
    }
}

/// One ring, 32 by 16: clear over painted ground, one glowing texel in the
/// clear, and an order map painted on columns 8 to 15 alone.
pub fn skyline() -> LevelSky {
    let size = [32, 16];
    let ground = |_: u32, y: u32| [90, 80, 70, if y < 8 { 0 } else { 255 }];
    let mut ring = plain_layer(
        LayerKind::Horizon {
            distance: 50.0,
            arc: 360.0,
            facing: 0.0,
        },
        0,
    );
    ring.glow_image = Some(1);
    ring.visible = vec![driven(0, Transition::Cut, Some(order(2)))];
    LevelSky {
        controls: vec![control("tower", 1.0)],
        skies: vec![night(vec![ring])],
        images: vec![
            image(SkyImageFormat::Colour, size, ground),
            image(SkyImageFormat::Colour, size, |x, y| {
                [200 * u8::from((x, y) == (20, 3)), 0, 0, 255]
            }),
            image(SkyImageFormat::Order, size, |x, y| {
                let painted = (8..16).contains(&x);
                [if painted { (y * 16) as u8 } else { OUTSIDE }; 4]
            }),
        ],
        textures: Vec::new(),
    }
}

/// Six layers that between them take every path through the shader: clear
/// image with glow, a leaning sheet facing `leans`, a level one with a streak,
/// a ring with every glow rule, an arc that eases away, and an arc that drifts.
pub fn every_rule(leans: f32) -> LevelSky {
    use SkyImageFormat::{Colour, Normal, Order};
    // Ramps and waves: shapes with clear, soft and solid stretches.
    let wave = |x: u32, y: u32, size: u32| {
        let turn = std::f32::consts::TAU / size as f32;
        ((x as f32 * turn).sin() + (y as f32 * turn * 2.0).cos()) * 0.5
    };
    let puff = move |x, y| {
        let alpha = ((wave(x, y, 32) + 0.4) * 400.0).clamp(0.0, 255.0) as u8;
        [210, 200, 220 - (x * 2) as u8, alpha]
    };
    let slopes = move |x, y| {
        let part = |value: f32| (127.5 + value * 100.0) as u8;
        [part(wave(x, y, 32)), part(wave(y, x, 16)), 0, 0]
    };
    let images = vec![
        image(Colour, [16, 16], |_, _| [0; 4]),
        image(Colour, [16, 16], |x, y| {
            [255 * u8::from((x * 5 + y * 3) % 17 == 0); 4]
        }),
        image(Colour, [32, 32], puff),
        image(Normal, [32, 32], slopes),
        // Darkest off its middle, clear at its corners.
        image(Order, [24, 24], |x, y| {
            let away = (x as f32 - 9.0).hypot(y as f32 - 13.0) * 18.0;
            [if away > 250.0 { OUTSIDE } else { away as u8 }; 4]
        }),
        image(Order, [32, 32], |x, y| {
            [if y.abs_diff(16) < 2 {
                (x * 8) as u8
            } else {
                OUTSIDE
            }; 4]
        }),
        image(Colour, [96, 24], |x, y| {
            let roof = 6 + (x / 12 * 5) % 11;
            [60, 70 + (x % 7 * 4) as u8, 74, 255 * u8::from(y >= roof)]
        }),
        image(Colour, [96, 24], |x, y| {
            let lit = x % 3 == 1 && y % 4 > 1 && y > 12;
            if lit {
                [250, 200, 120, 255]
            } else {
                [0, 0, 0, 255]
            }
        }),
        image(Order, [96, 24], |x, _| [(x / 6 * 15) as u8; 4]),
        image(Order, [96, 24], |x, y| {
            [if x % 4 == 1 { (y * 10) as u8 } else { OUTSIDE }; 4]
        }),
        image(Order, [96, 24], |x, y| {
            [if (40..58).contains(&x) {
                (y * 10) as u8
            } else {
                OUTSIDE
            }; 4]
        }),
        // A map smaller than the image it lies on.
        image(Order, [16, 8], |x, y| [(x * 8 + y * 14) as u8; 4]),
    ];
    let overhead = |height, texel, tilt, colour| {
        plain_layer(
            LayerKind::Overhead {
                height,
                texel,
                tilt,
                facing: leans,
            },
            colour,
        )
    };
    let horizon = |distance, arc, facing, colour| {
        plain_layer(
            LayerKind::Horizon {
                distance,
                arc,
                facing,
            },
            colour,
        )
    };
    let mut stars = overhead(900.0, 30.0, 0.0, 0);
    stars.glow_image = Some(1);
    let mut leaning = overhead(400.0, 14.0, 38.0, 2);
    leaning.normal = Some(3);
    leaning.speed = Driven::fixed(9.0);
    let opening = OrderMap {
        image: 4,
        span: Some(1600.0),
        facing: 63.0,
    };
    leaning.visible = vec![driven(CLOUDS, Transition::Cut, Some(opening))];
    let mut deck = overhead(200.0, 12.0, 0.0, 2);
    deck.normal = Some(3);
    deck.speed = Driven::fixed(5.0);
    deck.glow = vec![Helper {
        rule: HelperRule::Streak {
            control: STRIKE,
            width: 0.2,
            colour: Vec3::new(0.74, 0.9, 1.0),
        },
        orders: vec![order(5)],
    }];
    deck.visible = vec![driven(CLOUDS, Transition::Cut, Some(opening))];
    let mut ring = horizon(120.0, 360.0, 0.0, 6);
    ring.glow_image = Some(7);
    ring.glow = vec![
        driven(POWER, Transition::Stutter, Some(order(8))),
        Helper {
            rule: HelperRule::Blink {
                seconds: 40.0,
                share: 0.8,
            },
            orders: vec![order(9)],
        },
    ];
    ring.visible = vec![driven(TOWER, Transition::Cut, Some(order(10)))];
    let mut settling = horizon(80.0, 90.0, 17.0, 2);
    settling.normal = Some(3);
    settling.visible = vec![driven(TOWER, Transition::Fade, Some(order(11)))];
    let mut bank = horizon(0.0, 180.0, 210.0, 2);
    bank.normal = Some(3);
    bank.speed = Driven::fixed(30.0);
    LevelSky {
        controls: ["power", "clouds", "tower"]
            .map(|name| control(name, 1.0))
            .into_iter()
            .chain([control("strike", 0.0)])
            .collect(),
        skies: vec![night(vec![stars, leaning, deck, bank, ring, settling])],
        images,
        textures: Vec::new(),
    }
}

/// Control values of [`every_rule`] at rest, part way through each change, and
/// at the end of it.
pub const MOMENTS: [(&str, [f32; 4]); 4] = [
    ("at rest", [1.0, 1.0, 1.0, 0.0]),
    ("mid collapse", [1.0, 0.55, 0.48, 0.0]),
    ("mid blackout and strike", [0.44, 0.8, 1.0, 0.35]),
    ("all gone", [0.0, 0.0, 0.0, 1.0]),
];
