//! Author-facing descriptor type registration.
//! See: context/lib/scripting.md §2 and §7.

use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

pub(super) fn register_meshdescriptor(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("MeshDescriptor")
        .doc("Authored mesh component preset attached to `EntityTypeDescriptor.components.mesh`. A descriptor carrying `components.mesh` is directly map-placeable via `canonicalName`. `model` is the model handle; `animations` declares the per-entity logical animation-state map (state name → clip + loop + crossfade + interrupt). When `animations` is present it must be non-empty and `defaultState` must name a declared state; omit both for a stateless mesh. Unknown keys are rejected.")
        .field("model", "String", "Model handle this entity renders. Must be non-empty.")
        .field(
            "attachments?",
            "MeshAttachments",
            "Optional socket-name → content-relative prop-model map. Both socket names and model paths must be non-empty. Attachments are presentation-only and follow their holder's authored socket.",
        )
        .field(
            "mounts?",
            "Vec<MountDescriptor>",
            "Optional rig-specific weapon/gear table. Base attachments compose with holstered carried weapons, the wielded hand, then worn gear. A player draws only its active hand map and ignores holstered. Each item appears once; a missing listed item warns when a table is declared. Muzzle origin remains weapon-table based even where gear wins a socket. Edits defer to the next level load.",
        )
        .field("shadowBiasScale?", "number", "Per-model skinned pool-shadow receiver-bias multiplier. Defaults to 1.0; must be finite and in 0.0..=4.0. Set 0.0 to disable the receiver offset for this model.")
        .field("shadowOnly?", "bool", "When true, hides this mesh from the main view: it renders only into shadow-depth passes and, at Reflection quality very high and ultra, the water mirror. Optional; defaults to false. For player descriptors this applies only to the owning local view; peer viewers render the avatar forward.")
        .field(
            "animations?",
            "MeshAnimationStates",
            "Declared animation states keyed by author-defined state name (e.g. idle/locomotion/attack/death). Optional; when present, must be non-empty and accompanied by a `defaultState` naming one of these states. Omit for a stateless mesh. On a player descriptor the engine selects locomotion by state name: `defaultState` when standing idle; `walk_forward` (or `walk`) and `walk_backward` at walking speed; `run_forward` (or `run`) and `run_backward` once speed passes the midpoint between `movement.ground.speed.walk` and `.run`, with a band either side so the clip does not flicker. Backward states play when travel points behind the aim, with the legs turned against travel, toward the aim; a missing or unresolved backward state plays its tier's forward state instead, and `run_backward` needs a run forward state beside it. Crouching, not speed, selects `crouch_idle` when still and `crouch_forward` or `crouch_backward` when moving, rate-scaled against `travelSpeed`, falling back to `.crouch`; a slide holds `crouch_idle` at its authored rate. A missing `crouch_backward` plays `crouch_forward`, a missing `crouch_idle` plays `defaultState`, and without a resolved `crouch_forward` crouching and sliding select as standing does. In the air, `jump_up` plays from a jump's takeoff until the apex or its clip ends, then `jump_loop`; a fall without a jump keeps the ground stride for about 0.15 s first. An air jump after takeoff keeps `jump_loop`; a launch without a jump (knockback, a push) falls into `jump_loop` after the delay. A landing at or below `.walk` plays `jump_down` until its clip ends, the player speeds up, or jumps again; a faster landing returns straight to the stride. Swim, vault, dash and slide never play jump states. A missing `jump_up` takes off into `jump_loop`, a missing `jump_down` lands straight into the ground states, and without a resolved `jump_loop` there is no jump sequence. `loop` defaults to false: declare `loop: true` on the repeating states (walk, run, crouch and `jump_loop`); `jump_up` and `jump_down` play once. Without `walk_forward` or `walk` the engine drives none of these. On an enemy, a launch into the air plays `jump_loop` after the same fall delay, and under target facing an activity clip `X` resolves to `X_left`, `X_right` or `X_backward` by travel direction, falling back to `X`.",
        )
        .field(
            "defaultState?",
            "String",
            "The state entered at spawn. Required exactly when `animations` is present; must name a declared state.",
        )
        .field(
            "locomotion?",
            "LocomotionDescriptor",
            "Optional locomotion calibration block. Carries the `speedScale` rate-scaling toggle; omit for the default (rate-scaled) behavior.",
        )
        .field(
            "glow?",
            "Glow",
            "Optional glow of the model's glowing materials, built with `glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`. An animation state's own `glow` replaces it while that state is current. Omit it to leave the materials as authored. Edits defer to the next level load.",
        )
        .finish();
}

pub(super) fn register_mountdescriptor(registry: &mut PrimitiveRegistry) {
    registry.register_type("MountDescriptor")
        .doc("One rig-specific weapon or gear mount. `item` is the weapon or gear the entry mounts. `attachments` is the socket-name to model map drawn while the weapon is wielded (or the gear is worn); `holstered` is the map drawn while the weapon is carried but not wielded. Each supplied map is nonempty and contains portable content-relative model paths. NPCs draw base attachments, carried holsters, the wielded hand, then worn gear (later wins a shared socket). Players draw active attachments only and ignore holstered. `muzzleSocket` names a socket on the character's own body model that this weapon's shots leave from, for a weapon built into the body; the entry mounts nothing and excludes both maps. A built-in weapon is always ready and never wielded or holstered. Gear requires attachments; its holstered map warns and is ignored. Shot origin reads the weapon table even if gear hides the gun. Unknown keys reject.")
        .alias(
            "{ item: WeaponEntityDescriptor | Gear } & ({ attachments: Record<string, string>; holstered?: Record<string, string>; muzzleSocket?: never } | { holstered: Record<string, string>; attachments?: Record<string, string>; muzzleSocket?: never } | { muzzleSocket: string; attachments?: never; holstered?: never })",
            "{ item: WeaponEntityDescriptor | Gear, attachments: { [string]: string }, holstered: { [string]: string }?, muzzleSocket: nil } | { item: WeaponEntityDescriptor | Gear, attachments: { [string]: string }?, holstered: { [string]: string }, muzzleSocket: nil } | { item: WeaponEntityDescriptor | Gear, attachments: nil, holstered: nil, muzzleSocket: string }",
        ).finish();
}

pub(super) fn register_locomotiondescriptor(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("LocomotionDescriptor")
        .doc("Authored per-archetype locomotion calibration attached to `MeshDescriptor.locomotion`. Sibling to the per-state `travelSpeed` override.")
        .field(
            "speedScale?",
            "bool",
            "Whether the engine rate-scales engine-selected player locomotion and the brain graph's locomotion state, with its `_left`, `_right` and `_backward` variants. Other animation states are never rate-scaled. Optional; defaults to true. Set false to play the authored cadence unscaled.",
        )
        .finish();
}
