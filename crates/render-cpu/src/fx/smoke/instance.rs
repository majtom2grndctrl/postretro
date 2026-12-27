// One drawn sprite, and the bytes `billboard.wgsl`'s `SpriteInstance` reads it from.
// See: context/lib/rendering_pipeline.md §7.4

use std::f32::consts::TAU;

use glam::Vec3;

use crate::ghost_instance::unorm;
use crate::sh_compose::f16_bits_to_f32;
use crate::sh_volume::f32_to_f16_bits;

/// Byte stride of one packed sprite instance.
pub const SPRITE_INSTANCE_SIZE: usize = 40;

/// Each member of the WGSL `SpriteInstance` and the byte it starts at:
///
/// - `position_xy` `vec2<f32>`, `position_z` `f32`: world metres.
/// - `size` `f32`: metres across.
/// - `color_emissive` `vec2<u32>`: half floats red, green, blue, emissive.
/// - `stretch_rotation` `vec2<u32>`: half floats stretch x, y, z, then the
///   rotation as a 16-bit share of a turn.
/// - `opacity_frame` `u32`: opacity as unorm16, then the frame's array layer.
/// - `look` `u32`: scatter bias as unorm8, eight flag bits (bit 0 the pixel
///   look, the rest zero), then the noise seed as a 16-bit share of one.
///
/// Within a word the first value listed holds the low bits, as WGSL's `unpack`
/// functions read them.
pub const SPRITE_INSTANCE_MEMBERS: [(&str, usize); 7] = [
    ("position_xy", 0),
    ("position_z", 8),
    ("size", 12),
    ("color_emissive", 16),
    ("stretch_rotation", 24),
    ("opacity_frame", 32),
    ("look", 36),
];

const PIXEL_LOOK_FLAG: u32 = 1;

/// The largest finite half float.
const HALF_MAX: f32 = 65504.0;

const SIXTEEN_BITS: f32 = 65536.0;

/// Scatter bias runs from 0 to this, on fog's scale.
const SCATTER_BIAS_MAX: f32 = 100.0;

/// One sprite as the billboard pass draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteInstance {
    pub position: Vec3,
    /// Metres across.
    pub size: f32,
    /// Radians.
    pub rotation: f32,
    /// Share of the sprite drawn, 0 to 1. Packing clamps it.
    pub opacity: f32,
    /// Multiplies the art, linear; may pass 1.
    pub color: [f32; 3],
    /// Adds this much of the coloured art, whatever light reaches the sprite.
    pub emissive: f32,
    /// Array layer of the collection's art.
    pub frame: u32,
    /// The travel a streak is drawn along and trails back by, in world metres,
    /// at its own angle whatever `rotation` says; zero draws none. The top of
    /// the art leads.
    pub stretch: Vec3,
    /// How far an additive sprite's glow leans toward a light behind it, 0 to
    /// 100.
    pub scatter_bias: f32,
    /// Whether it is drawn on the world's pixel grid.
    pub pixel_look: bool,
    /// The sprite's own place in the order its pixels leave in as `opacity`
    /// falls, in `[0, 1)`.
    pub noise_seed: f32,
}

impl SpriteInstance {
    /// The art's first frame, upright, opaque and in its own colours.
    pub const fn plain(position: Vec3, size: f32) -> Self {
        Self {
            position,
            size,
            rotation: 0.0,
            opacity: 1.0,
            color: [1.0; 3],
            emissive: 0.0,
            frame: 0,
            stretch: Vec3::ZERO,
            scatter_bias: 0.0,
            pixel_look: false,
            noise_seed: 0.0,
        }
    }

    /// Pack as [`SPRITE_INSTANCE_MEMBERS`] lays it out.
    pub fn pack(&self) -> [u8; SPRITE_INSTANCE_SIZE] {
        let [red, green, blue] = self.color.map(light_half);
        let [along_x, along_y, along_z] = self.stretch.to_array().map(half);
        let turn = share16(self.rotation.rem_euclid(TAU) / TAU);
        let flags = u32::from(self.pixel_look) * PIXEL_LOOK_FLAG;
        let words = [
            self.position.x.to_bits(),
            self.position.y.to_bits(),
            self.position.z.to_bits(),
            self.size.to_bits(),
            red | (green << 16),
            blue | (light_half(self.emissive) << 16),
            along_x | (along_y << 16),
            along_z | (turn << 16),
            unorm(self.opacity, 65535.0) | (self.frame.min(0xFFFF) << 16),
            unorm(self.scatter_bias / SCATTER_BIAS_MAX, 255.0)
                | (flags << 8)
                | (share16(self.noise_seed) << 16),
        ];
        let mut bytes = [0; SPRITE_INSTANCE_SIZE];
        for (lane, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *lane = word.to_ne_bytes();
        }
        bytes
    }

    /// The sprite packed bytes decode to, as the shader decodes them.
    pub fn unpack(bytes: &[u8; SPRITE_INSTANCE_SIZE]) -> Self {
        let (words, _) = bytes.as_chunks::<4>();
        let word = |index: usize| u32::from_ne_bytes(words[index]);
        let float = |index: usize| f32::from_bits(word(index));
        let low = |index: usize| word(index) & 0xFFFF;
        let high = |index: usize| word(index) >> 16;
        let half = |bits: u32| f16_bits_to_f32(bits as u16);
        Self {
            position: Vec3::new(float(0), float(1), float(2)),
            size: float(3),
            color: [low(4), high(4), low(5)].map(half),
            emissive: half(high(5)),
            stretch: Vec3::from([low(6), high(6), low(7)].map(half)),
            rotation: high(7) as f32 / SIXTEEN_BITS * TAU,
            opacity: low(8) as f32 / 65535.0,
            frame: high(8),
            scatter_bias: (word(9) & 0xFF) as f32 / 255.0 * SCATTER_BIAS_MAX,
            pixel_look: (word(9) >> 8) & PIXEL_LOOK_FLAG != 0,
            noise_seed: high(9) as f32 / SIXTEEN_BITS,
        }
    }
}

/// Half-float bits, finite whatever the value: a NaN packs as 0.
fn half(value: f32) -> u32 {
    let value = if value.is_nan() { 0.0 } else { value };
    u32::from(f32_to_f16_bits(value.clamp(-HALF_MAX, HALF_MAX)))
}

/// [`half`] for an amount of light, which is never negative.
fn light_half(value: f32) -> u32 {
    half(value.max(0.0))
}

/// A share in `[0, 1)` as 16 bits. A share rounded up to 1 stays just under it.
fn share16(share: f32) -> u32 {
    u32::from((share * SIXTEEN_BITS) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: SpriteInstance = SpriteInstance {
        position: Vec3::new(1.5, -2.25, 1234.5),
        size: 0.375,
        rotation: 1.25,
        opacity: 0.3,
        color: [0.25, 1000.0, 2.0],
        emissive: 12.5,
        frame: 7,
        stretch: Vec3::new(-0.5, 0.125, 2.0),
        scatter_bias: 60.0,
        pixel_look: true,
        noise_seed: 0.75,
    };

    #[test]
    fn sprite_instance_round_trips_within_lane_precision() {
        let back = SpriteInstance::unpack(&FULL.pack());
        assert!((back.rotation - FULL.rotation).abs() <= TAU / SIXTEEN_BITS + 1e-6);
        assert!((back.opacity - FULL.opacity).abs() <= 0.5 / 65535.0 + 1e-6);
        assert!((back.scatter_bias - FULL.scatter_bias).abs() <= 50.0 / 255.0 + 1e-4);
        // The rest are exact in their lanes.
        let exact = SpriteInstance {
            rotation: back.rotation,
            opacity: back.opacity,
            scatter_bias: back.scatter_bias,
            ..FULL
        };
        assert_eq!(back, exact);
    }

    #[test]
    fn sprite_instance_members_start_where_the_layout_says() {
        let bytes = FULL.pack();
        let at = |member: &str| {
            let (_, offset) = SPRITE_INSTANCE_MEMBERS
                .into_iter()
                .find(|(name, _)| *name == member)
                .expect("a named member");
            u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap())
        };
        assert_eq!(at("position_xy"), 1.5_f32.to_bits());
        assert_eq!(at("position_z"), 1234.5_f32.to_bits());
        assert_eq!(at("size"), 0.375_f32.to_bits());
        // Half floats, the first in the low bits: 0.25 and 1000, -0.5 and 0.125.
        assert_eq!(at("color_emissive"), 0x63D0_3400);
        assert_eq!(at("stretch_rotation"), 0x3000_B800);
        assert_eq!(at("opacity_frame"), (7 << 16) | 19661);
        assert_eq!(at("look"), (0xC000 << 16) | (1 << 8) | 153);
    }

    #[test]
    fn sprite_instance_packs_values_past_their_lanes_as_the_nearest_in_them() {
        let packed = SpriteInstance {
            rotation: -std::f32::consts::FRAC_PI_2,
            opacity: 1.5,
            color: [1.0e6, -1.0, f32::NAN],
            emissive: f32::INFINITY,
            frame: 70_000,
            noise_seed: 1.0,
            ..FULL
        };
        let back = SpriteInstance::unpack(&packed.pack());
        assert!((back.rotation - 1.5 * std::f32::consts::PI).abs() < 1e-3);
        assert_eq!(back.opacity, 1.0);
        assert_eq!(back.color, [HALF_MAX, 0.0, 0.0]);
        assert_eq!(back.emissive, HALF_MAX);
        assert_eq!(back.frame, 65_535);
        assert!(back.noise_seed < 1.0);
    }
}
