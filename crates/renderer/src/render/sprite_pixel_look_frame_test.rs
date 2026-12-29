// GPU proofs of the pixel look: a sprite's grid pixels keep one world size, it
// turns, streaks and fades by whole ones, and `pixelLook: false` does none of it.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.4

use glam::{Vec2, Vec3};
use postretro_foundation::ParticleBlend::{self, Additive, Cutout};
use postretro_render_cpu::smoke::{DEFAULT_PIXELS_PER_METER, SpriteInstance};

use super::Renderer;
use super::cutout_frame_test_fixtures::{Worn, install, plain};
use super::cutout_sprite_frame_test::{frame_with_sprites, register_art};
use super::fluid_reflection_frame_test_fixtures::{FRAME, View, view_from};
use super::gpu_test_harness::{NamedCase, named_cases};
use super::see_through_frame_test::glass_renderer;
use super::see_through_frame_test_fixtures::room;

const BLENDS: [ParticleBlend; 2] = [Additive, Cutout];
/// The art's texels a side.
const ART: u32 = 8;
/// Screen pixels to a grid pixel of the default density, at [`at`].
const CELL: u32 = 4;
/// Metres to a grid pixel of the default density.
const PIXEL: f32 = 1.0 / DEFAULT_PIXELS_PER_METER;
/// Art whose every texel is drawn, and art drawn in its top right quarter alone.
const SOLID: u32 = 0;
const CORNER: u32 = 1;

/// Straight ahead, as far as makes a grid pixel [`CELL`] screen pixels. The
/// frame's middle, a corner of four screen pixels, is a grid pixel's corner for
/// a sprite an even number of them across.
fn at() -> Vec3 {
    let frame_across = (FRAME / CELL) as f32 * PIXEL;
    Vec3::Z * (frame_across * 0.5 / 30.0_f32.to_radians().tan())
}

/// `x` and `y` grid pixels right and up on the screen, in metres.
fn on_screen(x: f32, y: f32) -> Vec3 {
    Vec3::new(-x, y, 0.0) * PIXEL
}

/// A sprite `across` grid pixels wide that only its own glow lights.
fn sprite(frame: u32, across: f32) -> SpriteInstance {
    SpriteInstance {
        frame,
        emissive: 1.0,
        pixel_look: true,
        ..SpriteInstance::plain(at(), across * PIXEL)
    }
}

/// How brightly each pixel of a frame draws, row by row.
#[derive(PartialEq)]
struct Drawn(Vec<f32>);

// So a failed comparison prints a line, not two frames.
impl std::fmt::Debug for Drawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let light: f32 = self.0.iter().sum();
        write!(f, "{} pixels lit, {light} in all", self.lit().len())
    }
}

impl Drawn {
    fn at(&self, x: u32, y: u32) -> f32 {
        self.0[(y * FRAME + x) as usize]
    }

    /// The screen pixels drawn at all.
    fn lit(&self) -> Vec<(u32, u32)> {
        (0..FRAME * FRAME)
            .map(|index| (index % FRAME, index / FRAME))
            .filter(|&(x, y)| self.at(x, y) > 0.05)
            .collect()
    }

    /// The grid pixels drawn, each `cell` screen pixels wide and laid from the
    /// frame's corner. Every one must draw whole, and at full strength.
    #[track_caller]
    fn cells(&self, cell: u32) -> Vec<(u32, u32)> {
        let mut drawn = Vec::new();
        for y in 0..FRAME / cell {
            for x in 0..FRAME / cell {
                let strength = self.at(x * cell, y * cell);
                for index in 0..cell * cell {
                    let pixel = (x * cell + index % cell, y * cell + index / cell);
                    let own = self.at(pixel.0, pixel.1);
                    assert!(
                        (own - strength).abs() < 0.02,
                        "one grid pixel at {x}, {y} draws both {strength} and {own}"
                    );
                }
                if strength > 0.05 {
                    assert!((strength - 1.0).abs() < 0.02, "{x}, {y} draws {strength}");
                    drawn.push((x, y));
                }
            }
        }
        drawn
    }
}

/// A black, unlit room, so a pixel holds what the sprite puts there.
struct Stage {
    renderer: Renderer,
    view: View,
}

impl Stage {
    fn new() -> Option<Self> {
        const BLACK: Worn = plain(|_, _| [0, 0, 0, 255]);
        let mut renderer = glass_renderer()?;
        renderer.set_ambient_floor(0.0);
        let view = view_from(Vec3::ZERO, at());
        install(&mut renderer, &room(0), &[BLACK], None, &[]);
        let half = ART / 2;
        let arts = [(0, ART), (half, half)].map(|(left, bottom)| {
            image::RgbaImage::from_fn(ART, ART, |x, y| {
                let drawn = x >= left && y < bottom;
                image::Rgba([255, 255, 255, if drawn { 255 } else { 0 }])
            })
        });
        register_art(&mut renderer, view, arts);
        Some(Self { renderer, view })
    }

    fn draw(&mut self, blend: ParticleBlend, sprite: SpriteInstance) -> Drawn {
        let (scene, _) = frame_with_sprites(&mut self.renderer, self.view, blend, &[sprite]);
        Drawn(scene.texels.iter().map(|texel| texel.x).collect())
    }
}

/// Every case, on one stage: a case changes only the sprite it draws and how
/// many pixels a metre holds.
#[test]
fn pixel_look_keeps_a_sprite_on_its_grid() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let cases: [NamedCase<Stage>; 6] = named_cases![
        pixel_look_sprite_gains_whole_grid_pixels_of_one_size_as_it_grows,
        sprite_off_the_grid_scales_and_turns_smoothly_and_only_a_cutout_one_loses_pixels,
        pixel_look_sprite_turns_by_sixteenths_and_moves_freely,
        stretched_sprite_trails_its_travel_at_stepped_angles_and_ignores_its_own_turn,
        fading_pixel_look_sprite_only_loses_whole_pixels_and_keeps_the_rest_at_full_strength,
        sprite_too_far_to_show_its_grid_dims_where_additive_and_thins_where_cutout,
    ];
    for (name, case) in cases {
        eprintln!("case: {name}");
        stage
            .renderer
            .set_sprite_pixels_per_meter(DEFAULT_PIXELS_PER_METER);
        case(&mut stage);
    }
    stage.renderer.release_level_resources();
}

fn pixel_look_sprite_gains_whole_grid_pixels_of_one_size_as_it_grows(stage: &mut Stage) {
    for blend in BLENDS {
        for across in [4, 8, 10, 12] {
            let whole = stage.draw(blend, sprite(SOLID, across as f32));
            assert_eq!(whole.cells(CELL).len(), across * across, "{blend:?}");
            // With half of them gone the ones left stand apart, and are as large.
            let holed = SpriteInstance {
                opacity: 0.5,
                ..sprite(SOLID, across as f32)
            };
            let left = stage.draw(blend, holed).cells(CELL).len();
            let share = left as f32 / (across * across) as f32;
            assert!(
                (share - 0.5).abs() < 0.13,
                "{blend:?} {across} across: {share}"
            );
        }
        // Growth steps: it holds until the sprite nears the next whole pixel.
        assert_eq!(
            stage.draw(blend, sprite(SOLID, 8.4)),
            stage.draw(blend, sprite(SOLID, 8.0)),
            "{blend:?}"
        );

        // Twice the pixels to a metre: as large a sprite, of pixels half as wide.
        let holed = SpriteInstance {
            opacity: 0.5,
            ..sprite(SOLID, 8.0)
        };
        stage
            .renderer
            .set_sprite_pixels_per_meter(2.0 * DEFAULT_PIXELS_PER_METER);
        let whole = stage.draw(blend, sprite(SOLID, 8.0)).cells(CELL / 2).len();
        let left = stage.draw(blend, holed).cells(CELL / 2).len();
        stage
            .renderer
            .set_sprite_pixels_per_meter(DEFAULT_PIXELS_PER_METER);
        assert_eq!(whole, 16 * 16, "{blend:?}");
        assert!((112..=144).contains(&left), "{blend:?}: {left} of 256");
    }
}

fn sprite_off_the_grid_scales_and_turns_smoothly_and_only_a_cutout_one_loses_pixels(
    stage: &mut Stage,
) {
    let smooth = |frame, across, opacity| SpriteInstance {
        opacity,
        pixel_look: false,
        ..sprite(frame, across)
    };
    // A cutout one drops as many of its art's texels at any size, so each grows.
    let shares = [4.0, 8.0, 12.0].map(|across: f32| {
        let lit = stage.draw(Cutout, smooth(SOLID, across, 0.5)).lit().len();
        lit as f32 / (across * CELL as f32).powi(2)
    });
    assert!((shares[0] - 0.5).abs() < 0.1, "{shares:?}");
    assert_eq!(shares, [shares[0]; 3]);

    // An additive one keeps every pixel and dims.
    let whole = stage.draw(Additive, smooth(SOLID, 8.0, 1.0));
    let dimmed = stage.draw(Additive, smooth(SOLID, 8.0, 0.5));
    assert_eq!(dimmed.lit(), whole.lit());
    for (x, y) in dimmed.lit() {
        assert!((dimmed.at(x, y) - 0.5 * whole.at(x, y)).abs() < 0.01);
    }

    for blend in BLENDS {
        let mut turned = |degrees: f32| {
            let turned = SpriteInstance {
                rotation: degrees.to_radians(),
                ..smooth(CORNER, 8.0, 1.0)
            };
            stage.draw(blend, turned)
        };
        let angles = [0.0, 4.0, 8.0].map(&mut turned);
        assert_ne!(angles[0], angles[1], "{blend:?}");
        assert_ne!(angles[1], angles[2], "{blend:?}");
    }
}

fn pixel_look_sprite_turns_by_sixteenths_and_moves_freely(stage: &mut Stage) {
    for blend in BLENDS {
        let mut turned = |degrees: f32| {
            let turned = SpriteInstance {
                rotation: degrees.to_radians(),
                ..sprite(CORNER, 8.0)
            };
            stage.draw(blend, turned)
        };
        let [upright, short, past, step] = [0.0, 10.0, 12.0, 22.5].map(&mut turned);
        assert_eq!(short, upright, "{blend:?}");
        assert_eq!(past, step, "{blend:?}");
        assert_ne!(step, upright, "{blend:?}");
        // A right angle lays the art's corner on the next one along, whole.
        let quarter = turned(90.0).cells(CELL);
        assert_eq!(quarter.len(), 16, "{blend:?}");
        assert!(
            quarter.iter().all(|&(x, y)| x < 8 && y < 8),
            "{blend:?}: {quarter:?}"
        );

        // A quarter of a grid pixel along, the whole sprite draws one screen
        // pixel over.
        let nudged = SpriteInstance {
            position: at() + on_screen(1.0 / CELL as f32, 0.0),
            ..sprite(CORNER, 8.0)
        };
        let nudged = stage.draw(blend, nudged);
        let moved: Vec<_> = upright.lit().iter().map(|&(x, y)| (x + 1, y)).collect();
        assert_eq!(nudged.lit(), moved, "{blend:?}");
    }
}

fn stretched_sprite_trails_its_travel_at_stepped_angles_and_ignores_its_own_turn(
    stage: &mut Stage,
) {
    // `along` grid pixels of travel, `degrees` from straight up.
    let streak = |frame, along: f32, degrees: f32| {
        let way = Vec2::from_angle((90.0 + degrees).to_radians()) * along;
        SpriteInstance {
            stretch: on_screen(way.x, way.y),
            ..sprite(frame, 4.0)
        }
    };
    for blend in BLENDS {
        // The faster, the longer; the end that leads stays where the sprite is.
        for along in [0, 2, 4, 5] {
            let cells = stage
                .draw(blend, streak(SOLID, along as f32, 0.0))
                .cells(CELL);
            assert_eq!(cells.len(), 4 * (4 + along), "{blend:?} {along}");
            let top = cells.iter().map(|&(_, y)| y).min();
            assert_eq!(top, Some(FRAME / CELL / 2 - 2), "{blend:?} {along}");
        }

        let mut flown = |degrees| stage.draw(blend, streak(SOLID, 4.0, degrees));
        let [up, short, past, step] = [0.0, 10.0, 12.0, 22.5].map(&mut flown);
        assert_eq!(short, up, "{blend:?}");
        assert_eq!(past, step, "{blend:?}");
        assert_ne!(step, up, "{blend:?}");
        let spun = SpriteInstance {
            rotation: 1.0,
            ..streak(SOLID, 4.0, 0.0)
        };
        assert_eq!(stage.draw(blend, spun), up, "{blend:?}");

        // Off the grid the angle is the travel's own.
        let smooth = |degrees| SpriteInstance {
            pixel_look: false,
            ..streak(SOLID, 4.0, degrees)
        };
        assert_ne!(
            stage.draw(blend, smooth(4.0)),
            stage.draw(blend, smooth(0.0)),
            "{blend:?}"
        );

        // Travel at the eye draws the sprite as it is.
        let plain = SpriteInstance {
            rotation: 1.0,
            ..sprite(CORNER, 8.0)
        };
        let closing = SpriteInstance {
            stretch: Vec3::NEG_Z * 0.25,
            ..plain
        };
        assert_eq!(
            stage.draw(blend, closing),
            stage.draw(blend, plain),
            "{blend:?}"
        );
    }

    // Flying right, the art's top leads to the right and its right side is below.
    let right = stage.draw(Cutout, streak(CORNER, 4.0, -90.0)).cells(CELL);
    assert_eq!(right.len(), 8);
    assert!(
        right
            .iter()
            .all(|&(x, y)| (6..10).contains(&x) && (8..10).contains(&y)),
        "{right:?}"
    );
}

fn fading_pixel_look_sprite_only_loses_whole_pixels_and_keeps_the_rest_at_full_strength(
    stage: &mut Stage,
) {
    const ACROSS: u32 = 12;
    for blend in BLENDS {
        let mut halves = Vec::new();
        for noise_seed in [0.0, 0.375] {
            let mut faded = |opacity| {
                let faded = SpriteInstance {
                    opacity,
                    noise_seed,
                    ..sprite(SOLID, ACROSS as f32)
                };
                stage.draw(blend, faded).cells(CELL)
            };
            let mut before = faded(1.0);
            assert_eq!(before.len() as u32, ACROSS * ACROSS, "{blend:?}");
            for opacity in [0.9, 0.7, 0.5, 0.3, 0.1, 0.0] {
                let left = faded(opacity);
                assert!(
                    left.len() < before.len() && left.iter().all(|cell| before.contains(cell)),
                    "{blend:?} at {opacity} draws a pixel it had lost"
                );
                let share = left.len() as f32 / (ACROSS * ACROSS) as f32;
                assert!((share - opacity).abs() < 0.06, "{blend:?}: {share}");
                if opacity == 0.5 {
                    // Spread evenly: each quarter of the sprite keeps about half.
                    let middle = FRAME / CELL / 2;
                    for (right, below) in [(false, false), (true, false), (false, true)] {
                        let kept = left
                            .iter()
                            .filter(|&&(x, y)| (x >= middle, y >= middle) == (right, below))
                            .count();
                        assert!((13..=23).contains(&kept), "{blend:?}: {kept} of 36");
                    }
                    halves.push(left.clone());
                }
                before = left;
            }
            assert!(before.is_empty(), "{blend:?} draws nothing at 0");
        }
        assert_ne!(
            halves[0], halves[1],
            "{blend:?}: each seed fades its own way"
        );
    }
}

// Three grid pixels to a screen pixel.
fn sprite_too_far_to_show_its_grid_dims_where_additive_and_thins_where_cutout(stage: &mut Stage) {
    stage
        .renderer
        .set_sprite_pixels_per_meter((CELL * 3) as f32 * DEFAULT_PIXELS_PER_METER);
    let mut faded = |blend, opacity| {
        let faded = SpriteInstance {
            opacity,
            ..sprite(SOLID, 8.0)
        };
        stage.draw(blend, faded)
    };
    let all = (8 * CELL * 8 * CELL) as usize;

    let half = faded(Additive, 0.5);
    let lit = half.lit();
    assert_eq!(lit.len(), all);
    assert!(lit.iter().all(|&(x, y)| (half.at(x, y) - 0.5).abs() < 0.01));

    let mut before = faded(Cutout, 1.0).cells(1);
    assert_eq!(before.len(), all);
    for opacity in [0.75, 0.5, 0.25] {
        let left = faded(Cutout, opacity).cells(1);
        let share = left.len() as f32 / all as f32;
        assert!((share - opacity).abs() < 0.1, "{share} at {opacity}");
        assert!(left.iter().all(|pixel| before.contains(pixel)));
        before = left;
    }
}
