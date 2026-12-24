//! Author-facing types of a declared material glow.
//! See: context/lib/scripting.md §7

use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

const COLOR_DOC: &str = "Linear `[r, g, b]` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged.";
const MIN_DOC: &str =
    "Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0.";
const MAX_DOC: &str =
    "Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0.";
const SAMPLES_DOC: &str =
    "The sampled shape. Written by the builder; the engine rejects a glow without it.";

pub(super) fn register_types(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("GlowLevel")
        .doc("One glow brightness and tint. Unknown keys reject content.")
        .field("strength", "f32", "Multiplies the material's `extras.emissive`: 1 is as authored, 0 is dark. Finite, at least 0. The product stops at the renderer's emissive ceiling.")
        .field("color?", "[f32; 3]", COLOR_DOC)
        .finish();
    register_plain(registry);
    register_weapon_state(registry);
}

fn register_plain(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("PulseGlow")
        .doc("A `glow.pulse` value. Build it with `glow.pulse`, which samples the shape.")
        .field("min", "f32", MIN_DOC)
        .field("max", "f32", MAX_DOC)
        .field(
            "periodMs",
            "f32",
            "Milliseconds one full rise and fall takes. Finite, above 0.",
        )
        .field("samples", "Vec<f32>", SAMPLES_DOC)
        .field("color?", "[f32; 3]", COLOR_DOC)
        .finish();
    registry
        .register_type("FlickerGlow")
        .doc("A `glow.flicker` value. Build it with `glow.flicker`, which samples the shape.")
        .field("min", "f32", MIN_DOC)
        .field("max", "f32", MAX_DOC)
        .field("rate", "f32", "Runs of the 8-step pattern per second. Finite, above 0. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`.")
        .field("samples", "Vec<f32>", SAMPLES_DOC)
        .field("color?", "[f32; 3]", COLOR_DOC)
        .finish();
    registry
        .register_type("CurveGlow")
        .doc("`glow.curve` options: authored strengths spread evenly over a period. Unknown keys reject content.")
        .field("periodMs", "f32", "Milliseconds from the first strength to the last. Finite, above 0.")
        .field("strength", "Vec<f32>", "At least one strength, each multiplying the material's `extras.emissive`: finite, at least 0. They blend linearly, first at the start of the period and last at its end, so repeat the first value at the end for a seamless loop.")
        .field("playCount?", "u32", "How many periods to play before holding the last strength. A whole number of at least 1; omit it to loop forever.")
        .field("color?", "[f32; 3]", COLOR_DOC)
        .finish();
    registry
        .register_tagged_union("Glow")
        .flat()
        .doc("What a model's glowing materials do, built with `glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`. Legal on `mesh.glow`, an animation state's `glow`, a projectile `model` body's `glow` and `weapon.glow`. Strengths multiply each material's glTF `extras.emissive`, so a model with no such material shows nothing. Presentation only: each player sees their own mod's glow, and it never changes gameplay.")
        .variant("steady", "GlowLevel", "One unchanging strength.")
        .variant("pulse", "PulseGlow", "A smooth looping swell.")
        .variant("flicker", "FlickerGlow", "An irregular looping stutter.")
        .variant("curve", "CurveGlow", "Authored strengths over a period.")
        .finish();
}

fn register_weapon_state(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("HeatGlow")
        .doc("`glow.byHeat` options. The weapon needs a `heat` resource. Unknown keys reject content.")
        .field("cold", "GlowLevel", "The glow at no heat.")
        .field("hot", "GlowLevel", "The glow once heat reaches the resource's `overheatAt`. Strength and colour blend between `cold` and this on the way.")
        .field("overheated?", "Glow", "Any `Glow`, shown in place of both levels while the overheat lock holds. Omit it to keep following heat as the weapon cools.")
        .finish();
    registry
        .register_type("ChargeGlow")
        .doc("`glow.byCharge` options. A `primary` or `secondary` of the weapon, or of one of its `modes`, needs `charge`. Unknown keys reject content.")
        .field("idle", "GlowLevel", "The glow with no charge held.")
        .field("full", "GlowLevel", "The glow at full charge. Strength and colour blend between `idle` and this as the charge grows.")
        .finish();
    registry
        .register_type("CellGlow")
        .doc("`glow.byCell` options. The weapon needs a `cell` resource. Unknown keys reject content.")
        .field("empty", "GlowLevel", "The glow with an empty cell.")
        .field("full", "GlowLevel", "The glow with a full cell. Strength and colour blend between `empty` and this as the cell fills.")
        .finish();
    registry
        .register_tagged_union("WeaponStateGlow")
        .flat()
        .doc("A glow that follows the weapon's own state, so it is legal only on `weapon.glow`.")
        .variant("byHeat", "HeatGlow", "Follows heat.")
        .variant("byCharge", "ChargeGlow", "Follows the held charge.")
        .variant("byCell", "CellGlow", "Follows the cell.")
        .finish();
    registry
        .register_type("WeaponGlow")
        .doc("What a weapon model's glowing materials do: any `Glow`, or one that follows the weapon's heat, charge or cell.")
        .alias("Glow | WeaponStateGlow", "Glow | WeaponStateGlow")
        .finish();
}
