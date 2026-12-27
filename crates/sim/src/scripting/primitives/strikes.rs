//! Author-facing types of a melee weapon's strikes and the steps of an action.
//! See: context/lib/scripting.md §7 · context/lib/entity_model.md §Components (Weapon activations)

use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

pub(super) fn register_types(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("StrikeOptions")
        .doc("One swing of a melee weapon, or of an enemy's `strike` attack, declared with `defineStrike`. Only `arc` is required; the weapon supplies the rest. An attack's strike has no weapon, so it also needs `reach` and `damage`. Times count from the start of the swing, in whole milliseconds at an attack speed of 1. Unknown keys are rejected.")
        .field("arc", "f32", "Full angle of the swing in degrees, half to each side of where the wielder faces. Above 0, at most 360. Required.")
        .field("reach?", "f32", "How far the swing hits, in metres from the wielder's body. Above 0. Defaults to the weapon's `range`.")
        .field("damage?", "f32", "Damage to each entity the swing hits. At least 0. Defaults to the weapon's `damage`.")
        .field("damageType?", "DamageType", "Damage type of the swing, a handle `defineMod({ damageTypes })` registers. Defaults to the weapon's.")
        .field("swingMs?", "u32", "Length of the swing in milliseconds, 0 to 60000. A `hit` span on the `view` clip sets it instead, to the length of the clip. Defaults to the end of `window`; with no `window`, to the length of the `view` clip, else 0.")
        .field("window?", "StrikeSpan", "When the swing hits. It hits each entity at most once, and must end within `swingMs`. A `hit` span on the `view` clip sets it instead. Defaults to the moment the swing starts.")
        .field("chain?", "StrikeSpan", "When another press starts the next strike of the action. It must not start before `window` ends. Required on every strike but the last; the last strike ignores it.")
        .field("knockback?", "KnockbackDescriptor", "Push on each entity hit, replacing the weapon's `knockback` whole. Defaults to the weapon's.")
        .field("scale?", "StrikeScale", "Multipliers for this strike, each defaulting to 1.")
        .field("view?", "ViewClipEntry", "First-person clip of the swing. An event named `hit` with an `end` on the clip sets `swingMs` and `window`. Without one those numbers time the swing, and with neither number it lasts its clip.")
        .field("body?", "BodyClipEntry", "Body state of the swing, on player pawns only.")
        .finish();
    registry
        .register_type("StrikeSpan")
        .doc("Part of a swing, in whole milliseconds from its start. Both are required, from 0 to 60000, and `endMs` must not be less than `startMs`.")
        .field("startMs", "u32", "Start of the span.")
        .field("endMs", "u32", "End of the span.")
        .finish();
    registry
        .register_type("StrikeScale")
        .doc("Multipliers for one strike, each defaulting to 1. Each is a number or a Number expression that reads only `activation.charge`.")
        .field("damage?", "NumberValue", "Damage multiplier. 0 to 64.")
        .field("range?", "NumberValue", "Reach multiplier. Above 0, at most 64.")
        .field("knockbackSpeed?", "NumberValue", "Knockback speed multiplier. 0 to 64.")
        .field("resourceCost?", "NumberValue", "Ammo, heat or cell cost multiplier. Above 0, at most 64; ammo costs round up.")
        .finish();
    registry
        .register_type("WeaponSteps")
        .doc("What an action runs: shots and waits, or strikes on a weapon whose `resolution` is `melee`. One action never holds both.")
        .alias(
            "ReadonlyArray<ActivationStepDescriptor> | ReadonlyArray<Strike>",
            "{ActivationStepDescriptor | Strike}",
        )
        .finish();
    registry
        .register_type("KnockbackDirection")
        .doc("Which way a hit pushes, relative to where the attacker faces. Only the direction counts, not the length. Each axis defaults to 0, and at least one must not be 0.")
        .field("right?", "f32", "Toward the attacker's right. Negative pushes left.")
        .field("up?", "f32", "Straight up. Negative pushes down.")
        .field("forward?", "f32", "The way the attacker faces, level with the ground. Negative pulls toward the attacker.")
        .finish();
}
