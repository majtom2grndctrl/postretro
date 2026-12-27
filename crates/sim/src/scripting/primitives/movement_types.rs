//! Author-facing types of the `movement` entries players and NPCs share, and of
//! an NPC's whole `movement` block.
//! See: context/lib/scripting.md §7 · context/lib/movement.md §2 (Slopes)

use postretro_scripting_core::primitives_registry::{PrimitiveRegistry, TypeBuilder};

const SLOPES_DOC: &str = "Optional. How steep a slope this character climbs, and what happens past that. Omit for full speed to 50 degrees, standing still at 69 and slipping by 70.";
const KNOCKBACK_DOC: &str =
    "Optional impulse response. Omit for default scale 1, groundDrag 8, airDrag 0, control 1.";
const SPACING_RADIUS_DOC: &str = "Optional metres; finite and > 0. How far this character's head and chest reach from its centre while it stands and moves. Teammates stop at least 0.3 m past the longer reach of the two, and a player and an NPC at least 0.3 m past the NPC's, never closer than their capsules touch. Set it for a hunched or bulky model, or a player can press into its face. Omitted, or smaller than the capsule's radius (for an NPC, the level's navigation agent's), that radius applies. It changes no hitbox, collision or path. An NPC's strike needs a `reach` long enough to touch a player that far away; one too short warns.";

/// The entries every character's `movement` takes, documented once.
pub(super) fn shared_fields(movement: TypeBuilder<'_>) -> TypeBuilder<'_> {
    movement
        .field("slopes?", "SlopesDescriptor", SLOPES_DOC)
        .field("knockback?", "KnockbackResponse", KNOCKBACK_DOC)
        .field("spacingRadius?", "f32", SPACING_RADIUS_DOC)
}

pub(super) fn register_types(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("SlopeFalloffPoint")
        .doc("One point of `slopes.falloff`. Both fields are required.")
        .field("degreesPast", "f32", "Degrees steeper than `climbAngle`. Must be finite; 0 on the first point, and more than the point before it on every later one. `climbAngle` plus the last point's `degreesPast` must be 80 or less.")
        .field("speedScale", "f32", "Share of full speed kept uphill there, in [-1, 1]; 1 on the first point. At 0 the character stands but cannot climb. Below 0 it slips downhill at that share of its walk speed (an NPC, of its `moveSpeed`). Moving across, downhill or not at all is unscaled at 0 and above.")
        .finish();
    registry
        .register_type("SlopesDescriptor")
        .doc("How steep a slope a character climbs, and what happens past that. Both fields are optional. A face no taller than the step height never slows anyone, so curbs and stairs are unaffected.")
        .field("climbAngle?", "f32", "Steepest slope climbed at full speed, in degrees from level. Must be finite and ≥ 0. Defaults to 50. Raising it moves the whole falloff, which must still end at 80 degrees or less: with the default falloff, that allows up to 60.")
        .field("falloff?", "Vec<SlopeFalloffPoint>", "What happens past `climbAngle`: at least one point, from the climb angle outward, linear between them. A surface any steeper than the last point is not floor for this character, and gravity slides it down. Defaults to `{ degreesPast: 0, speedScale: 1 }`, `{ degreesPast: 19, speedScale: 0 }`, `{ degreesPast: 20, speedScale: -0.1 }`.")
        .finish();
    let npc = registry
        .register_type("NpcMovementDescriptor")
        .doc("The `movement` block of a descriptor with `behavior`: how the NPC's body moves, while `behavior` decides what it does. Every field is optional, and an NPC without the block moves by the defaults. Any other key, a player's `capsule` or `ground` included, rejects the descriptor.");
    shared_fields(npc).finish();
}
