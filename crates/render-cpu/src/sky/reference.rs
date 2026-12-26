// The CPU form of the sky shader, and a sky's colour in a direction for the light bake.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

//! Written to be read against `shaders/sky.wgsl`: the same steps on the same
//! bytes, so a readback can hold the shader to it. No GPU is needed.

use glam::{Mat2, UVec2, Vec2, Vec3, Vec3Swizzles, Vec4Swizzles};
use postretro_level_format::sky::{SkyHelperRule, SkyImageFormat};

use super::description::{LevelSky, Transition};
use super::drawn::DrawnControls;
use super::frame::{
    BLINK, CUT, FADE, GOES_ROUND, HelperRecord, LayerRecord, PLAIN_GLOW, SOFT, STREAK, STREAK_LIVE,
    STUTTER, SkyFrame, SkyView, THIN_ENDS,
};
use super::images::{BLOCK, NO_IMAGE, PackedImages};
use super::light::{self, smoothstep};
use super::motion::{SLIDE_PARTS, SkyMotion};
use super::plan::PackedSky;
use super::skip;
use super::texel::{self, LAST, OUTSIDE};

/// Bands the backdrop steps through between the horizon and its zenith.
const BANDS: f32 = 11.0;
/// Steps a pixel's place between two texels is held to: their shares then add
/// up to exactly 1, so a solid layer hides exactly everything.
const SHARES: f32 = 256.0;
/// How far a dither's first cells run ahead of its last, as a share of the way
/// from clear to solid. Fixed: the tile says which cells go first, and no more.
const FRAY: f32 = 0.62;
/// The share of its width over which a drifting horizon layer thins out toward
/// each end.
const END_SHARE: f32 = 0.1;

/// The way from the eye to a point on the sky's face, and how it changes over
/// one pixel right and one down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub way: Vec3,
    pub right: Vec3,
    pub down: Vec3,
}

/// Where a pixel meets a layer's image, how many texels it spans, and how much
/// of the layer the fade leaves.
struct Meeting {
    at: Vec2,
    spans: Vec2,
    fade: f32,
}

/// One texel: its share of colour, glow included, and how much it hides.
#[derive(Clone, Copy)]
struct Lit {
    colour: Vec3,
    hides: f32,
}

/// The share of its image under one cell: paint and slope weighed by how much
/// each texel hides, so clear ones lend no colour.
#[derive(Clone, Copy, Default)]
struct Painted {
    paint: Vec3,
    slope: Vec2,
    glow: Vec3,
    hides: f32,
}

const NOTHING: Lit = Lit {
    colour: Vec3::ZERO,
    hides: 0.0,
};

/// The colour a sky pixel gets.
pub fn shade(images: &PackedImages, skip: &[u32], frame: &SkyFrame, ray: &Ray) -> Vec3 {
    let sky = Shader {
        images,
        skip,
        frame,
    };
    sky.shade(ray)
}

/// The sky's colour looking along `direction` from its anchor, as the level
/// opens and with every streak dark. For baked light: it takes no pixel, so
/// texel edges stay hard.
pub fn colour_in_direction(
    images: &PackedImages,
    packed: &PackedSky,
    level: &LevelSky,
    sky: usize,
    direction: Vec3,
) -> Vec3 {
    let plan = &packed.plans[sky];
    let mut controls = level.start_values();
    for helper in plan.layers.iter().flat_map(|layer| &layer.helpers) {
        if let SkyHelperRule::Streak { control, .. } = helper.rule {
            controls[usize::from(control)] = 0.0;
        }
    }
    let controls = DrawnControls::standing_at(controls);
    let view = SkyView {
        eye: plan.sky.anchor.into(),
        seconds: 0.0,
        controls: &controls,
        skipping: true,
    };
    let frame = SkyFrame::pack(plan, sky, &SkyMotion::default(), &view);
    let ray = Ray {
        way: direction,
        right: Vec3::ZERO,
        down: Vec3::ZERO,
    };
    shade(images, &packed.skip, &frame, &ray)
}

struct Shader<'a> {
    images: &'a PackedImages,
    skip: &'a [u32],
    frame: &'a SkyFrame,
}

impl Shader<'_> {
    /// Nearest layer first, each behind what is left uncovered: the same sum
    /// as painting from the farthest, and it can stop at a solid layer.
    fn shade(&self, ray: &Ray) -> Vec3 {
        let mut colour = Vec3::ZERO;
        let mut uncovered = 1.0;
        for index in (0..self.frame.counts[0] as usize).rev() {
            let layer = &self.frame.layers[index];
            let Some(meeting) = meet(layer, ray) else {
                continue;
            };
            let blended = self.blend(layer, &meeting);
            colour += blended.colour * (uncovered * meeting.fade);
            uncovered *= 1.0 - blended.hides * meeting.fade;
            if self.skipping() && uncovered <= 0.0 {
                return colour;
            }
        }
        colour + self.backdrop(ray.way) * uncovered
    }

    fn skipping(&self) -> bool {
        self.frame.counts[1] != 0
    }

    fn backdrop(&self, way: Vec3) -> Vec3 {
        let steep = way.y / way.xz().length().max(1.0e-6);
        let band = ((steep * 0.815).clamp(-0.1, 1.6) * BANDS).floor() / BANDS;
        let up = smoothstep(-0.05, 0.6, band);
        self.frame.horizon.xyz().lerp(self.frame.zenith.xyz(), up)
    }

    /// The texels round a pixel, each decided whole and then blended: a state
    /// must never be read from between two texels.
    fn blend(&self, layer: &LayerRecord, meeting: &Meeting) -> Lit {
        let held = |at: f32, spans: f32| texel::reconstruct(at, spans) - 0.5;
        let corner = Vec2::new(
            held(meeting.at.x, meeting.spans.x),
            held(meeting.at.y, meeting.spans.y),
        );
        let first = corner.floor();
        let share = ((corner - first) * SHARES).floor() / SHARES;
        let mut blended = NOTHING;
        for step in 0..4 {
            let side = Vec2::new((step & 1) as f32, (step >> 1) as f32);
            let weight = (1.0 - side + (2.0 * side - 1.0) * share).element_product();
            if weight <= 0.0 {
                continue;
            }
            let lit = self.texel(layer, first + side);
            blended.colour += lit.colour * weight;
            blended.hides += lit.hides * weight;
        }
        blended
    }

    /// One cell: the texels its pattern has slid under it, blended by how much
    /// of each lies there, then lit once. The cell itself never moves.
    fn texel(&self, layer: &LayerRecord, cell: Vec2) -> Lit {
        let [width, height, ..] = layer.size;
        let [column, row] = [cell.x as i32, cell.y as i32];
        // Clear above a horizon image and beside one that is no ring.
        if layer.is_horizon()
            && (row < 0 || (!layer.has(GOES_ROUND) && (column < 0 || column >= width as i32)))
        {
            return NOTHING;
        }
        let [right, down, part_right, part_down] = layer.slide;
        let part = Vec2::new(part_right as f32, part_down as f32) / SLIDE_PARTS as f32;
        let mut under = Painted::default();
        for step in 0..4 {
            let back = [step & 1, step >> 1];
            let side = Vec2::new(back[0] as f32, back[1] as f32);
            let weight = (1.0 - side + (2.0 * side - 1.0) * part).element_product();
            if weight <= 0.0 {
                continue;
            }
            let x = texel::wrapped(column - right - back[0], width as i32);
            let y = if layer.is_horizon() {
                // Below the image, its bottom row goes on down.
                row.min(height as i32 - 1)
            } else {
                texel::wrapped(row - down - back[1], height as i32)
            };
            self.add_painted(layer, cell, [x as u32, y as u32], weight, &mut under);
        }
        let mut lit = Lit {
            colour: under.glow,
            hides: under.hides,
        };
        // Still in the sky, so they act on what the cell shows.
        if !layer.is_horizon() {
            self.switch(layer, cell, [0, 0], &mut lit);
        }
        let left = left_at_end(layer, column);
        lit.colour *= left;
        lit.hides = self.frayed(layer, [column, row], lit.hides * left);
        if lit.hides <= 0.0 {
            return Lit { hides: 0.0, ..lit };
        }
        let light = if layer.first[1] == NO_IMAGE {
            layer.flat.xyz()
        } else {
            light::on_texel(layer, cell, under.slope / under.hides)
        };
        Lit {
            colour: under.paint / under.hides * light * lit.hides + lit.colour,
            hides: lit.hides,
        }
    }

    /// What a cell hides once its place in the dither, still in the sky, has
    /// thinned it. Clear stays clear and solid stays solid.
    fn frayed(&self, layer: &LayerRecord, [column, row]: [i32; 2], hides: f32) -> f32 {
        let [first, width, height, _] = layer.dither;
        if first == NO_IMAGE || hides <= 0.0 || hides >= 1.0 {
            return hides;
        }
        // The cells either side of a ring's seam are one.
        let column = if layer.is_horizon() {
            texel::wrapped(column, layer.size[0] as i32)
        } else {
            column
        };
        let at = [
            texel::wrapped(column, width as i32) as u32,
            texel::wrapped(row, height as i32) as u32,
        ];
        let order = self.images.fetch(SkyImageFormat::Order, first, width, at)[0];
        let early = 1.0 - texel::place(order.min(LAST));
        (hides * (1.0 + FRAY) - early * FRAY).clamp(0.0, 1.0)
    }

    /// Adds `weight` of the image texel at `at`. A horizon layer's helpers lie
    /// on its image, so each of its texels is switched before it is blended.
    fn add_painted(
        &self,
        layer: &LayerRecord,
        cell: Vec2,
        at: [u32; 2],
        weight: f32,
        under: &mut Painted,
    ) {
        let [width, _, tiles, _] = layer.size;
        let class = if self.skipping() {
            let tile = layer.first[3] + at[1] / BLOCK * tiles + at[0] / BLOCK;
            skip::class_at(self.skip, tile)
        } else {
            skip::MIXED
        };
        // An overhead streak is fixed in the sky, so it can cross clear image.
        if class == skip::EMPTY && !layer.lights_streak() {
            return;
        }
        let fetch = |format, first| self.images.fetch(format, first, width, at);
        let paint = fetch(SkyImageFormat::Colour, layer.first[0]);
        let mut lit = Lit {
            colour: self.painted_glow(layer, at),
            hides: f32::from(paint[3]) / 255.0,
        };
        if layer.is_horizon() {
            self.switch_glow(layer, cell, at, &mut lit);
            if class != skip::SOLID {
                self.switch_shown(layer, cell, at, &mut lit);
            }
        }
        under.glow += lit.colour * weight;
        let covers = lit.hides * weight;
        if covers <= 0.0 {
            return;
        }
        under.hides += covers;
        under.paint += linear(paint) * covers;
        if layer.first[1] != NO_IMAGE {
            let normal = fetch(SkyImageFormat::Normal, layer.first[1]);
            let part = |byte: u8| f32::from(byte) / 255.0 * 2.0 - 1.0;
            under.slope += Vec2::new(part(normal[0]), part(normal[1])) * covers;
        }
    }

    fn painted_glow(&self, layer: &LayerRecord, at: [u32; 2]) -> Vec3 {
        if layer.first[2] != NO_IMAGE {
            let (first, width) = (layer.first[2], layer.size[0]);
            let painted = self.images.fetch(SkyImageFormat::Colour, first, width, at);
            linear(painted) * layer.flat.w
        } else if layer.has(PLAIN_GLOW) && layer.has(STREAK_LIVE) {
            Vec3::ONE
        } else {
            Vec3::ZERO
        }
    }

    fn switch(&self, layer: &LayerRecord, cell: Vec2, at: [u32; 2], lit: &mut Lit) {
        self.switch_glow(layer, cell, at, lit);
        self.switch_shown(layer, cell, at, lit);
    }

    /// The helpers on `glow`. `lit.colour` holds glow alone.
    fn switch_glow(&self, layer: &LayerRecord, cell: Vec2, at: [u32; 2], lit: &mut Lit) {
        let [first, glows, ..] = layer.helpers;
        for index in first..first + glows {
            // Most of a glow image is dark, and asks its helpers nothing.
            if lit.colour.max_element() <= 0.0 {
                break;
            }
            let helper = &self.frame.helpers[index as usize];
            let order = self.order(layer, helper, cell, at);
            lit.colour *= helper.colour.xyz() * helper_keeps(helper, order);
        }
    }

    /// The helpers on `visible`, which take a texel's glow with it.
    fn switch_shown(&self, layer: &LayerRecord, cell: Vec2, at: [u32; 2], lit: &mut Lit) {
        let [first, glows, shows, _] = layer.helpers;
        for index in first + glows..first + glows + shows {
            let helper = &self.frame.helpers[index as usize];
            let order = self.order(layer, helper, cell, at);
            let left = if layer.has(SOFT) && matches!(helper.map[3], FADE | CUT) {
                let gone = if order == OUTSIDE {
                    0.0
                } else {
                    texel::progress(helper.shift.w, texel::place(order)).clamp(0.0, 1.0)
                };
                lit.hides = (lit.hides - gone).max(0.0);
                1.0 - gone
            } else {
                let kept = helper_keeps(helper, order);
                lit.hides *= kept;
                kept
            };
            lit.colour *= left;
        }
    }

    /// The painted value of the map texel under the middle of a layer's texel.
    fn order(
        &self,
        layer: &LayerRecord,
        helper: &HelperRecord,
        cell: Vec2,
        [x, y]: [u32; 2],
    ) -> u8 {
        let [first, width, height, rule] = helper.map;
        if first == NO_IMAGE {
            return LAST;
        }
        let at = if layer.is_horizon() {
            // On the image, and in whole numbers, as the bake's skip map reads
            // it: a class must never rest on a texel this does not read.
            let under = |at: u32, map: u32, image: u32| (2 * at + 1) * map / (2 * image);
            [
                under(x, width, layer.size[0]),
                under(y, height, layer.size[1]),
            ]
        } else {
            // Still in the sky, whatever drifts beneath.
            let turn = Mat2::from_cols(helper.turn.xy(), helper.turn.zw());
            let at = (turn * (cell + 0.5) + helper.shift.xy()).floor();
            let size = UVec2::new(width, height).as_vec2();
            if at.cmplt(Vec2::ZERO).any() || at.cmpge(size).any() {
                // Beyond its map a texel goes last, and a streak never comes.
                return if rule == STREAK { OUTSIDE } else { LAST };
            }
            at.as_uvec2().to_array()
        };
        self.images.fetch(SkyImageFormat::Order, first, width, at)[0]
    }
}

/// How much of a texel a helper leaves, for every rule but the thinning of
/// soft alpha.
pub fn helper_keeps(helper: &HelperRecord, order: u8) -> f32 {
    let [amount, value] = [helper.shift.z, helper.shift.w];
    let place = texel::place(order);
    match helper.map[3] {
        STREAK => {
            let on = order != OUTSIDE && texel::streaked(value, place, amount);
            f32::from(u8::from(on))
        }
        _ if order == OUTSIDE => 1.0,
        BLINK => f32::from(u8::from(texel::blinks_on(value, place, amount))),
        STUTTER => texel::driven(texel::progress(value, place), Transition::Stutter),
        FADE => texel::driven(texel::progress(value, place), Transition::Fade),
        _ => texel::driven(texel::progress(value, place), Transition::Cut),
    }
}

fn meet(layer: &LayerRecord, ray: &Ray) -> Option<Meeting> {
    if layer.is_horizon() {
        meet_horizon(layer, ray)
    } else {
        meet_sheet(layer, ray)
    }
}

/// How much of a drifting horizon layer is left in `column`. Its image slides
/// past ends that stay put, and would be cut off there.
fn left_at_end(layer: &LayerRecord, column: i32) -> f32 {
    if !layer.has(THIN_ENDS) {
        return 1.0;
    }
    let width = layer.size[0] as f32;
    let along = (column as f32 + 0.5) / width;
    smoothstep(0.0, END_SHARE, along.min(1.0 - along))
}

fn meet_sheet(layer: &LayerRecord, ray: &Ray) -> Option<Meeting> {
    let normal = layer.plane.xyz();
    let closing = normal.dot(ray.way);
    if closing <= 0.0 || ray.way.y <= 0.0 {
        return None;
    }
    let square_on = closing / ray.way.length();
    let along = ((square_on - layer.fade.x) * layer.fade.y).clamp(0.0, 1.0);
    if along <= 0.0 {
        return None;
    }
    let onto = |way: Vec3| Vec2::new(layer.across.xyz().dot(way), layer.down.xyz().dot(way));
    let at = onto(ray.way) / closing;
    let spans = |step: Vec3| ((onto(step) - at * normal.dot(step)) / closing).abs();
    Some(Meeting {
        at: at + Vec2::new(layer.across.w, layer.down.w),
        spans: spans(ray.right) + spans(ray.down),
        fade: along * along * (3.0 - 2.0 * along),
    })
}

fn meet_horizon(layer: &LayerRecord, ray: &Ray) -> Option<Meeting> {
    let level = ray.way.xz();
    let squared = level.length_squared();
    // Straight up and down meet no ring.
    if squared <= 1.0e-9 * ray.way.length_squared() {
        return None;
    }
    let texels = layer.across.w;
    let right = level.dot(layer.across.xz());
    let toward = level.dot(layer.down.xz());
    let eye = Vec2::new(layer.across.y, layer.down.y);
    let along = eye.x * right + eye.y * toward;
    let reach = ((along * along + squared * layer.plane.x).sqrt() - along) / squared;
    let height = layer.size[1] as f32;
    let row = height - reach * ray.way.y * texels - layer.down.w;
    let climbs = |step: Vec3| {
        let turned = level.perp_dot(step.xz()) / squared;
        let rose = (step.y - ray.way.y * level.dot(step.xz()) / squared) * reach;
        Vec2::new(turned, rose).abs()
    };
    let spans = (climbs(ray.right) + climbs(ray.down)) * texels;
    if row < -0.5 * spans.y {
        return None;
    }
    let angle = (eye.x + reach * right).atan2(eye.y + reach * toward);
    Some(Meeting {
        // Below the image every row is its last.
        at: Vec2::new(angle * texels + layer.fade.z, row.min(height - 0.5)),
        spans,
        fade: 1.0,
    })
}

/// An sRGB texel's colour, linear.
fn linear(texel: &[u8]) -> Vec3 {
    let decode = |byte: u8| {
        let value = f32::from(byte) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    Vec3::new(decode(texel[0]), decode(texel[1]), decode(texel[2]))
}

#[cfg(test)]
#[path = "reference_tests.rs"]
mod tests;
