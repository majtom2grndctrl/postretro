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
    register_heat(registry);
    registry
        .register_type("ChargeGlow")
        .doc("`glow.byCharge` options. A `primary` or `secondary` of the weapon, or of one of its `modes`, needs `charge`. Unknown keys reject content.")
        .field("idle", "ChargeIdle", "The glow with no charge held: one level, or any weapon glow but `glow.byCharge`, which goes on following its own state while the charge builds on it.")
        .field("full", "GlowLevel", "The glow at full charge. As the charge grows, strength and colour blend to this from what `idle` shows at that moment.")
        .finish();
    registry
        .register_type("AmmoGlow")
        .doc("`glow.byAmmo` options. The weapon needs an `ammo` block. Unknown keys reject content.")
        .field("empty", "GlowLevel", "The glow with an empty magazine, or zero carried count for a weapon without a magazine.")
        .field("full", "GlowLevel", "The glow at a full magazine, or at the carried resource's `max` for a weapon without a magazine. Strength and colour blend between `empty` and this.")
        .finish();
    registry
        .register_tagged_union("WeaponStateGlow")
        .flat()
        .doc("A glow that follows the weapon's own state, so it is legal only on `weapon.glow`.")
        .variant("byHeat", "HeatGlow", "Follows heat.")
        .variant("byCharge", "ChargeGlow", "Follows the held charge.")
        .variant(
            "byAmmo",
            "AmmoGlow",
            "Follows the magazine, or the carried count when magazineless.",
        )
        .finish();
    registry
        .register_tagged_union("UnchargedGlow")
        .flat()
        .doc("Any weapon glow but `glow.byCharge`, which can build on one of these.")
        .variant("steady", "GlowLevel", "One unchanging strength.")
        .variant("pulse", "PulseGlow", "A smooth looping swell.")
        .variant("flicker", "FlickerGlow", "An irregular looping stutter.")
        .variant("curve", "CurveGlow", "Authored strengths over a period.")
        .variant("byHeat", "HeatGlow", "Follows heat.")
        .variant(
            "byAmmo",
            "AmmoGlow",
            "Follows the magazine, or the carried count when magazineless.",
        )
        .finish();
    registry
        .register_type("WeaponGlow")
        .doc("What a weapon model's glowing materials do: any `Glow`, or one that follows the weapon's heat, charge or ammo.")
        .alias("Glow | WeaponStateGlow", "Glow | WeaponStateGlow")
        .finish();
}

/// `overheated` and `visualHeat` exclude each other. TypeScript needs `never`
/// for that: a plain union takes any member's fields together. Luau's checker
/// refuses the legal tables against such a union, so its type permits both and
/// the loader refuses them.
fn register_heat(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("VisualHeat")
        .doc("Heat a weapon shows but does not run on: each shot adds to it, and it cools when the shots stop. It never overheats or stops a shot, and nothing else can read it. Unknown keys reject content.")
        .field("heatPerShot", "f32", "Heat each shot adds: every shot of a burst, and one for a shot of many pellets. Heat stops at `hotAt`, so a value above it reaches full in one shot. Finite, above 0.")
        .field("hotAt", "f32", "The heat that shows `hot`, and the most the weapon holds. Finite, above 0.")
        .field("coolPerSecond", "f32", "Heat lost each second while cooling, in hand or put away. Finite, above 0.")
        .field("coolDelayMs?", "f32", "Milliseconds after the last shot before cooling starts. Defaults to 0. Finite, at least 0.")
        .field("easing?", "PresentationEasing", "How the glow follows heat from `cold` to `hot`, warming and cooling alike. `easeOut` gains most of its brightness from the first shots, `easeIn` from the last. Defaults to `linear`.")
        .finish();
    registry
        .register_type("ResourceHeatGlow")
        .doc("`glow.byHeat` options for a weapon with a `heat` resource, whose heat the glow follows. Unknown keys reject content.")
        .field("cold", "GlowLevel", "The glow at no heat.")
        .field("hot", "GlowLevel", "The glow once heat reaches the resource's `overheatAt`. Strength and colour blend between `cold` and this on the way.")
        .field("overheated?", "Glow", "Any `Glow`, shown in place of both levels while the overheat lock holds. Omit it to keep following heat as the weapon cools.")
        .finish();
    registry
        .register_type("VisualHeatGlow")
        .doc("`glow.byHeat` options for a weapon without a `heat` resource, such as one that spends ammo. Unknown keys reject content.")
        .field("cold", "GlowLevel", "The glow at no heat.")
        .field("hot", "GlowLevel", "The glow once heat reaches `visualHeat.hotAt`. Strength and colour blend between `cold` and this on the way.")
        .field("visualHeat", "VisualHeat", "The heat the weapon shows as it fires.")
        .finish();
    registry
        .register_type("HeatGlow")
        .doc("`glow.byHeat` options: the weapon's `heat` resource drives the glow, or `visualHeat` does on a weapon without one. `overheated` and `visualHeat` never sit together, since visual heat never overheats.")
        .alias(
            "(ResourceHeatGlow & { visualHeat?: never }) | (VisualHeatGlow & { overheated?: never })",
            "ResourceHeatGlow & { visualHeat: VisualHeat? }",
        )
        .finish();
}
