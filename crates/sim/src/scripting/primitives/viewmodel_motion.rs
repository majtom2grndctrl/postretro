//! Author-facing types of the viewmodel motion profile.
//! See: context/lib/scripting.md §7 · context/lib/movement.md §1 (Viewmodel motion)

use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

const POSITION_DOC: &str = "Optional offset from the weapon's placement, in metres along the camera's axes. Omit fields for 0.";
const ROTATION_DOC: &str =
    "Optional turn about the weapon's own origin, in degrees. Omit fields for 0.";

pub(super) fn register_types(registry: &mut PrimitiveRegistry) {
    register_pose(registry);
    register_groups(registry);
    registry
        .register_type("ViewmodelMotionDescriptor")
        .doc("How the first-person weapon moves, built with `defineViewmodelMotion`. Every group is optional and resolves on its own, replacing the next tier's group whole: per-instance (future) > weapon `viewmodelMotion` > character (future) > mod `defaultViewmodelMotion` > engine. Omit a group to inherit it; set it to `false` to turn its motion off. The engine lowers the weapon on a switch, on a vault that blocks fire and beside a quick-melee swing, and leaves every other group off. Presentation only: no group changes when a weapon may fire. Unknown keys reject content at every level.")
        .field("lowered?", "ViewmodelLoweredGroup", "The fully lowered pose, reached over the switch's own lower and raise times (`lowerMs` and `raiseMs` divided by the wielder's switch speed) and over the `vault` shares on a vault that blocks fire. The engine default drops the weapon 0.5 m and pitches it -15 degrees. The model swaps while fully lowered, so the pose must take the weapon out of view.")
        .field("vault?", "ViewmodelVaultGroup", "How a vault that blocks fire times the lower. A vault with `allowFire` true never lowers the weapon. `false` keeps the weapon up through a vault; fire stays blocked.")
        .field("quickMelee?", "ViewmodelQuickMeleeGroup", "How this weapon, in hand, makes way for the quick-melee weapon drawn beside it. On in every mod: with no pose of its own it goes to `lowered`. `false` keeps the weapon where it is, as for an off-hand knife beside a pistol. Read from the weapon in hand, never from the one that swings. When the quick-melee weapon has no viewmodel, or has this weapon's own and no clip in it for the strike, this weapon moves only to a pose set here, which shows the blow in place of `fireKick`. A clip in this weapon's own viewmodel moves it alone.")
        .field("lookLag?", "ViewmodelLookLagGroup", "How far the weapon trails the player's look. Off unless a tier sets it.")
        .field("fireKick?", "ViewmodelKickGroup", "A kick per accepted shot. Off unless a tier sets it.")
        .field("landingKick?", "ViewmodelKickGroup", "A kick per landing, the same however hard it is. Off unless a tier sets it.")
        .field("reloadDip?", "ViewmodelReloadDipGroup", "A dip held through a reload. Off unless a tier sets it.")
        .field("idleDrift?", "ViewmodelIdleDriftGroup", "A slow drift while the weapon is idle. Off unless a tier sets it.")
        .finish();
}

fn register_pose(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("ViewmodelMotionOffset")
        .doc("A viewmodel offset in metres from the weapon's placement, along the camera's axes. Omitted fields default to 0.")
        .field("right?", "f32", "Metres right. Finite; defaults to 0.")
        .field("up?", "f32", "Metres up. Finite; defaults to 0.")
        .field("forward?", "f32", "Metres toward the aim. Finite; defaults to 0.")
        .finish();
    registry
        .register_type("ViewmodelMotionRotation")
        .doc("A viewmodel turn in degrees about the weapon's own origin, in the same axes as `placement.rotation`. Omitted fields default to 0.")
        .field("yaw?", "f32", "Yaw in degrees around camera up. Range: [-180, 180]; defaults to 0.")
        .field("pitch?", "f32", "Pitch in degrees around camera right; positive lifts the muzzle. Range: [-180, 180]; defaults to 0.")
        .field("roll?", "f32", "Roll in degrees around camera forward. Range: [-180, 180]; defaults to 0.")
        .finish();
    registry
        .register_type("ViewmodelMotionPose")
        .doc("A viewmodel pose as a delta from the weapon's placement.")
        .field("positionFromCenter?", "ViewmodelMotionOffset", POSITION_DOC)
        .field("rotation?", "ViewmodelMotionRotation", ROTATION_DOC)
        .finish();
}

fn register_groups(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("ViewmodelVaultShares")
        .doc("The shares of a climb the weapon lowers and raises over. Each share a weapon omits comes from half the pawn's own `movement.viewFeel.pose.vault` share, never from the mod default's group. Each ramp lasts at least 0.1 s, up to half the climb.")
        .field("easeIn?", "f32", "Share of the climb the weapon lowers over. Range: [0, 0.5].")
        .field("easeOut?", "f32", "Share of the climb the weapon raises over, ending as fire returns. Range: [0, 0.5].")
        .finish();
    registry
        .register_type("ViewmodelQuickMelee")
        .doc("The pose the weapon in hand goes to while a quick-melee weapon swings, and the shares of the swing it dips and returns over. It is back up as the swing ends. With neither `positionFromCenter` nor `rotation`, it goes to the weapon's own `lowered` pose. Each ramp lasts at least 0.1 s, up to half the swing.")
        .field("positionFromCenter?", "ViewmodelMotionOffset", POSITION_DOC)
        .field("rotation?", "ViewmodelMotionRotation", ROTATION_DOC)
        .field("easeIn?", "f32", "Share of the swing the weapon dips over. Range: [0, 0.5]; defaults to 0.3.")
        .field("easeOut?", "f32", "Share of the swing the weapon returns over. Range: [0, 0.5]; defaults to 0.4.")
        .finish();
    registry
        .register_type("ViewmodelLookLag")
        .doc("How far the weapon trails the player's look, swinging about the camera.")
        .field(
            "yaw?",
            "f32",
            "Largest sideways trail in degrees. Range: [0, 90]; defaults to 0.",
        )
        .field(
            "pitch?",
            "f32",
            "Largest vertical trail in degrees. Range: [0, 90]; defaults to 0.",
        )
        .field(
            "settleRate",
            "f32",
            "How fast the weapon catches up, per second. Range: [0.1, 240]. Required.",
        )
        .finish();
    registry
        .register_type("ViewmodelKick")
        .doc("A kick that pushes the weapon toward a pose and springs back.")
        .field("positionFromCenter?", "ViewmodelMotionOffset", POSITION_DOC)
        .field("rotation?", "ViewmodelMotionRotation", ROTATION_DOC)
        .field(
            "tension",
            "f32",
            "How fast the weapon springs back, per second. Range: [0.1, 240]. Required.",
        )
        .finish();
    registry
        .register_type("ViewmodelReloadDip")
        .doc("A pose held through a reload, eased in and out by shares of the reload's length.")
        .field("positionFromCenter?", "ViewmodelMotionOffset", POSITION_DOC)
        .field("rotation?", "ViewmodelMotionRotation", ROTATION_DOC)
        .field("easeIn?", "f32", "Share of the reload the dip eases in over. Range: [0, 1]; defaults to 0.2. `easeIn` plus `easeOut` must be at most 1.")
        .field("easeOut?", "f32", "Share of the reload the dip eases out over. Range: [0, 1]; defaults to 0.2. `easeIn` plus `easeOut` must be at most 1.")
        .finish();
    registry
        .register_type("ViewmodelIdleDrift")
        .doc("A slow sway to either side of the weapon's placement, as far as the pose each way, while the weapon is idle.")
        .field("positionFromCenter?", "ViewmodelMotionOffset", POSITION_DOC)
        .field("rotation?", "ViewmodelMotionRotation", ROTATION_DOC)
        .field(
            "frequency",
            "f32",
            "Swings per second. Range: (0, 10]. Required.",
        )
        .finish();
    for (name, doc, union) in [
        (
            "ViewmodelLoweredGroup",
            "The lowered pose, or `false` to keep the weapon up. The fire lockout of a switch or a vault stays either way.",
            "ViewmodelMotionPose | false",
        ),
        (
            "ViewmodelVaultGroup",
            "The vault shares, or `false` to keep the weapon up through a vault.",
            "ViewmodelVaultShares | false",
        ),
        (
            "ViewmodelQuickMeleeGroup",
            "The quick-melee dip, or `false` to keep the weapon where it is.",
            "ViewmodelQuickMelee | false",
        ),
        (
            "ViewmodelLookLagGroup",
            "Look lag, or `false` for none.",
            "ViewmodelLookLag | false",
        ),
        (
            "ViewmodelKickGroup",
            "A fire or landing kick, or `false` for none.",
            "ViewmodelKick | false",
        ),
        (
            "ViewmodelReloadDipGroup",
            "A reload dip, or `false` for none.",
            "ViewmodelReloadDip | false",
        ),
        (
            "ViewmodelIdleDriftGroup",
            "Idle drift, or `false` for none.",
            "ViewmodelIdleDrift | false",
        ),
    ] {
        registry
            .register_type(name)
            .doc(doc)
            .alias(union, union)
            .finish();
    }
}
