// Scripting primitives composition root.
// See: context/lib/scripting.md
//
// Per-domain primitive registration lives in sibling modules (`entity`,
// `light`, `store`, `world`); this file owns shared types and the `register_all`
// entry point that the engine and tests converge on.

pub(crate) mod entity;
mod life_states;
pub mod light;
pub(crate) mod manifest;
pub mod store;
pub(crate) mod world;

use postretro_entities::ctx::ScriptCtx;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

/// Register the shared types referenced by day-one primitive signatures. These
/// feed the typedef generator (see: context/lib/scripting.md §7).
pub(crate) fn register_shared_types(registry: &mut PrimitiveRegistry) {
    registry.register_type("EntityId").brand("number").finish();
    registry
        .register_type("StateValue")
        .generic_brand("T", "T")
        .finish();
    registry
        .register_type("Vec3")
        .field("x", "f32", "")
        .field("y", "f32", "")
        .field("z", "f32", "")
        .finish();
    registry
        .register_type("EulerDegrees")
        .field("pitch", "f32", "")
        .field("yaw", "f32", "")
        .field("roll", "f32", "")
        .finish();
    registry
        .register_type("Transform")
        .field("position", "Vec3", "")
        .field("rotation", "EulerDegrees", "")
        .field("scale", "Vec3", "")
        .finish();
    registry
        .register_enum("ComponentKind")
        .variant("transform", "")
        .variant("light", "")
        .variant("billboard_emitter", "")
        .variant("sprite_visual", "")
        .variant("fog_volume", "")
        .finish();
    registry
        .register_tagged_union("ComponentValue")
        .flat()
        .variant("transform", "Transform", "")
        .variant("light", "LightComponent", "")
        .variant("billboard_emitter", "BillboardEmitterComponent", "")
        .variant("sprite_visual", "SpriteVisual", "")
        .variant("fog_volume", "FogVolumeComponent", "")
        .finish();
    registry
        .register_type("LightDescriptor")
        .doc("Authored dynamic-light preset attached to `EntityTypeDescriptor.components.light`. Field names are snake_case on the script surface. Descriptor-spawned lights are runtime-only and do not participate in baked indirect lighting.")
        .field("color", "[f32; 3]", "Linear RGB light color multiplier. Components are conventionally in [0, 1], though HDR values above 1 are accepted.")
        .field("intensity", "f32", "Unitless brightness multiplier. Must be finite and ≥ 0; 0 produces no light.")
        .field(
            "range",
            "f32",
            "Falloff range in metres. Must be finite and ≥ 0; 0 gives the light no spatial reach.",
        )
        .field(
            "is_dynamic",
            "bool",
            "Authoring hint retained in the descriptor. Descriptor-spawned lights are currently always materialized as dynamic because they cannot contribute to baked lighting.",
        )
        .finish();
    registry
        .register_enum("InterruptPolicy")
        .doc("How a fade *into* an animation state takes over when another fade is already in flight. Absent in a descriptor defaults to `\"smooth\"`.")
        .variant(
            "smooth",
            "Capture the in-flight blended pose once and blend the new fade from it — no discontinuity.",
        )
        .variant(
            "snap",
            "Blend the new fade from the interrupted state's clip; the in-flight blend drops — a deliberate, fade-window-bounded pop.",
        )
        .finish();
    registry
        .register_type("AnimationStateDescriptor")
        .doc("One declared animation state: a named clip plus loop and crossfade policy. `clip` is resolved against the model's clip metadata at level load.")
        .field("clip", "String", "Clip name this state plays. Must be non-empty; resolved against the model's clips at level load.")
        .field("loop?", "bool", "Whether the clip loops. Optional; defaults to false.")
        .field("crossfadeMs?", "f32", "Crossfade duration into this state, in milliseconds. Optional; must be finite and >= 0. Defaults to 150 ms.")
        .field("travelSpeed?", "f32", "Per-state locomotion travel-speed override, in ground units per animated second. Optional; must be finite and > 0. When present it replaces this clip's load-derived travel speed; omit to use the derived value. V1 consumes this calibration for engine-selected player locomotion and for the AI alert-mapped locomotion state and its `_left`, `_right` and `_backward` variants; player `crouch_idle` and jump states play at the authored rate and ignore it.")
        .field("interrupt?", "InterruptPolicy", "How a fade into this state takes over an in-flight fade. Optional; defaults to \"smooth\".")
        .field("maxPlaybackRate?", "f32", "Upper bound of the enemy stride rule's playback rate for this state. Optional; must be finite and >= 1.5, the engine default. Raises only this state's cap; the 0.5 floor is unchanged. Production content should keep the default: legs flail past 1.5x.")
        .field("scaleWithSpeed?", "bool", "Whether the enemy stride rule may scale this state's playback rate. Optional; defaults to true. `false` plays the state at `playbackRate` however its activity moves, so an airborne clip keeps its hit time while the enemy steers.")
        .field("playbackRate?", "f32", "Fixed playback speed for an enemy state the stride rule does not scale: one outside the rate-scaled set, or one with `scaleWithSpeed: false`. Optional; must be finite and > 0; defaults to 1. Not bounded by the stride clamp. Clip moments such as `hit` land at clip time divided by this rate. A stride-scaled state ignores it.")
        .finish();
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
            "Optional per-weapon table fitted to this model's rig, one entry per weapon: `{ item, attachments }` (props mounted on sockets) or `{ item, muzzleSocket }` (exactly one). A player mounts its active weapon's entry; its sockets replace `attachments` on the same sockets, and return to `attachments` when the weapon leaves. An NPC mounts the entry of every weapon its attacks name, entries winning over `attachments`; two attack weapons may share a socket only with one model, or the load fails. Mounts draw on every peer, composed from the descriptors. On the host an NPC's shots start at the fired weapon's mounted bake `muzzle` socket, or at the entry's `muzzleSocket`, and the gun's near path from that point gates the shot; a player's fire origin ignores mounts, and hit tests ignore them. A weapon built into the body uses `{ item, muzzleSocket }`. Declaring the table makes a missing entry (a loadout weapon, or an attack weapon) warn at load; omit it for a character with no mounted weapon. Each weapon appears at most once. A hot-reload edit applies at the next level load.",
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
        .finish();
    registry
        .register_type("MountDescriptor")
        .doc("One entry of `MeshDescriptor.mounts`: either the props a character mounts for one weapon, each baked for this character's rig (`postretro solve-weapon-mount`), or the body socket a built-in weapon's NPC shots leave from. Unknown keys are rejected.")
        .field("item", "WeaponEntityDescriptor", "The weapon this entry mounts for: the value `defineEntity` returned for a descriptor declaring a weapon block, as in `components.inventory.loadout`. The SDK lowers it to the weapon's canonical name.")
        .field("attachments?", "MeshAttachments", "Socket-name → content-relative prop-model map, mounted while a player wields this weapon, or always on an NPC whose attacks name it. Must be non-empty; each model path uses forward slashes and stays inside the content root. Exactly one of `attachments` and `muzzleSocket` is required; naming both or neither rejects load.")
        .field("muzzleSocket?", "String", "A socket on the character's own body model that this weapon's shots leave from, for a weapon built into the body. The entry mounts nothing. Must be a non-empty socket name. Exactly one of `attachments` and `muzzleSocket` is required; naming both or neither rejects load.")
        .finish();
    registry
        .register_type("LocomotionDescriptor")
        .doc("Authored per-archetype locomotion calibration attached to `MeshDescriptor.locomotion`. Sibling to the per-state `travelSpeed` override.")
        .field(
            "speedScale?",
            "bool",
            "Whether the engine rate-scales engine-selected player locomotion and the brain graph's locomotion state, with its `_left`, `_right` and `_backward` variants. Other animation states are never rate-scaled. Optional; defaults to true. Set false to play the authored cadence unscaled.",
        )
        .finish();
    registry
        .register_type("EntityTypeDescriptor")
        .doc("Entity archetype registered through `ModManifest.entities`. `defineEntity()` is a typed identity helper for constructing this object. The descriptor is engine-global and survives level unloads.")
        .field("canonicalName?", "String", "Stable archetype name used by map classname routing and inventory loadout references. Required for direct map placement and for weapon descriptors named by `components.inventory.loadout`; omit only for archetypes that are never addressed by name.")
        .field("ghost?", "bool", "Whether entities of this archetype can ghost: draw as a translucent ghost in the other room copy while inside an armed ghost link. Optional; defaults to false for every descriptor, a player's included. A link only narrows what descriptors opt in. Each peer reads it from its own descriptors; it never affects simulation.")
        .field(
            "components?",
            "EntityTypeComponents",
            "Optional component presets. Direct map placement materializes light, emitter, movement, mesh, health, and touchable presets; `player_spawn` also composes its inventory loadout into separate wieldable instances.",
        )
        .finish();
    registry
        .register_type("BillboardEmitterComponent")
        .doc("Engine-managed particle emitter. It creates camera-facing sprite particles; prefer the SDK `emitter()` builder or presets such as `smokeEmitter()` so their defaults and validation are applied.")
        .field("rate", "f32", "How many particles start each second. Must be a finite number ≥ 0; use 0 to stop the steady stream. A `burst` is separate.")
        .field("burst", "Option<u32>", "Optional one-time particle count. The engine emits it once when this component is materialized, then clears it; null means no one-off puff.")
        .field("spread", "f32", "How widely directions vary around `velocity`, in radians. Must be finite and ≥ 0; 0 keeps the exact direction.")
        .field("lifetime", "f32", "How long every particle remains alive, in seconds. Must be finite and greater than 0; 0.5 means half a second.")
        .field("velocity", "Vec3", "Starting particle movement in metres per second. Its x, y, and z values set direction and speed before `spread`; y is up.")
        .field("buoyancy", "f32", "How gravity affects particles: -1 falls at normal gravity, 0 floats, positive values rise, and values below -1 fall faster. Must be finite.")
        .field("drag", "f32", "How quickly particle movement slows, in 1/seconds. Must be finite and ≥ 0; 0 keeps speed except for gravity.")
        .field("size_over_lifetime", "Vec<f32>", "One or more finite size multipliers, sampled evenly from particle birth to death. For example, [0.2, 1] grows over time.")
        .field("opacity_over_lifetime", "Vec<f32>", "One or more finite opacity multipliers, sampled evenly from particle birth to death. For example, [1, 0] fades out.")
        .field("color", "Vec3", "RGB tint multiplied into every particle. [1, 1, 1] keeps the sprite's normal color; values above 1 are available for intentionally bright HDR tints.")
        .field("sprite", "String", "Non-empty sprite or material identifier for the particle image, such as `smoke` or `spark`.")
        .field("spin_rate", "f32", "Billboard rotation speed in radians per second. 0 does not rotate; positive and negative values turn opposite ways.")
        .field("spin_animation", "Option<SpinAnimation>", "Optional change to `spin_rate` over time. null keeps the chosen spin rate constant.")
        .finish();
    registry
        .register_type("SpinAnimation")
        .doc("A timed change to a billboard emitter's rotation speed. The engine samples the supplied curve evenly during the duration.")
        .field(
            "duration",
            "f32",
            "How long the rotation-speed change lasts, in seconds. Must be finite and greater than 0.",
        )
        .field(
            "rate_curve",
            "Vec<f32>",
            "One or more rotation speeds in radians per second, sampled evenly from the start to the end of `duration`. Positive and negative values turn opposite ways.",
        )
        .finish();
    registry
        .register_type("SpriteVisual")
        .doc("Per-frame visual state of a sprite as a `sprite_visual` component. Authored by projectile presentation and consumed by the billboard render integration.")
        .field("collection", "String", "Derived sprite collection id resolved by the billboard renderer. It identifies one asset reference plus its draw contract, not a texture path.")
        .field("size", "f32", "Billboard size multiplier for this frame.")
        .field("opacity", "f32", "Billboard opacity for this frame, in [0, 1].")
        .field("rotation", "f32", "Billboard rotation in radians for this frame.")
        .field("tint", "[f32; 3]", "RGB tint applied to the sprite. CPU-side only at this stage; the GPU sprite instance layout has no color channel yet.")
        .finish();
    registry
        .register_type("FogAnimation")
        .doc("Animation curves attached to a fog volume by the `setFogAnimation` reaction primitive. Four independent channels share `periodMs` / `phase` / `playCount`: `density` modulates volumetric density, `saturation` modulates SH-irradiance saturation, `minBrightness` modulates the scatter brightness floor, and `lightRange` scales how far lights reach inside the fog. At least one curve must be present when `playCount` is finite — otherwise the animation has nothing to settle to. `phase` is normalized into `[0, 1)`. `playCount = null` loops forever; finite counts have the bridge write back each channel's final keyframe as static state on completion. There is no `startActive` flag — fog has no GPU descriptor for the curve, so absence (`null`) is the only inactive state.")
        .field("periodMs", "f32", "Total period of the loop, in milliseconds.")
        .field(
            "phase",
            "Option<f32>",
            "Starting phase in [0.0, 1.0). Values outside this range are normalized via rem_euclid.",
        )
        .field(
            "playCount",
            "Option<u32>",
            "Total full periods to play; null loops forever.",
        )
        .field(
            "density",
            "Option<Vec<f32>>",
            "Per-sample density curve. null leaves the static density unchanged.",
        )
        .field(
            "saturation",
            "Option<Vec<f32>>",
            "Per-sample saturation curve. null leaves the static saturation unchanged.",
        )
        .field(
            "minBrightness",
            "Option<Vec<f32>>",
            "Per-sample animation curve for the `min_brightness` channel (scatter brightness floor). null leaves the static min_brightness unchanged. Each sample clamped to `[0, +∞)`; empty curve is rejected.",
        )
        .field(
            "lightRange",
            "Option<Vec<f32>>",
            "Per-sample animation curve for the `light_range` channel (scales how far lights reach inside this fog). null leaves the static light_range unchanged. Each sample must be strictly positive and finite; non-positive or non-finite samples clamp to `0.001`; empty curve is rejected.",
        )
        .finish();
    registry
        .register_type("FogVolumeComponent")
        .doc("Script-facing fog-volume component shape. Carried by `FogVolume` ECS entities; the AABB is baked at level load and lives in the FogVolumeBridge side-table — it is not exposed here because it is not runtime-settable.")
        .field("density", "f32", "Volumetric fog density inside the AABB.")
        .field("glow", "f32", "How much the fog lights up near light sources. 0 = stays dark even under bright lights, 1 = picks up full light color. Raise for misty glow, lower for thick opaque smoke.")
        .field("edgeSoftness", "f32", "Edge softness in world units: 0 = hard cutoff at the brush face, larger = wider linear ramp inward from each face.")
        .field("falloff", "f32", "Radial falloff exponent. Consulted by the radial (`fog_lamp`, `fog_tube`) and ellipsoid (axis-aligned `fog_volume`) shader paths; stored but ignored by the plane-sweep (non-axis-aligned `fog_volume`) path.")
        .field("tint", "[f32; 3]", "Per-volume RGB scatter multiplier. Default `[1.0, 1.0, 1.0]`.")
        .field("saturation", "f32", "Saturation of transmitted SH irradiance: 0 = greyscale, 1 = natural, >1 = boosted. Default 1.0.")
        .field("minBrightness", "f32", "Floor on per-volume scatter brightness. Clamped to `[0, +∞)`. Default 0.0.")
        .field("lightRange", "f32", "Scales how far lights reach inside this fog. 1.0 = same range as open air, 2.0 = double range, 0.5 = half range. Strictly positive; clamps to 0.001. Default 1.0.")
        .field("animation", "Option<FogAnimation>", "Optional animation carrying any combination of density, saturation, minBrightness, and lightRange curves. null holds the static state.")
        .finish();
    registry
        .register_type("FogVolumeEntity")
        .doc("Fog-volume snapshot that `getMapEntities(\"fog\")` wraps into a `FogVolumeHandle`.")
        .field("id", "EntityId", "")
        .field(
            "position",
            "Vec3",
            "Volume center at query time (AABB midpoint, baked at level load).",
        )
        .field(
            "tags",
            "Vec<String>",
            "The entity's tags at query time. Empty array if untagged.",
        )
        .field(
            "component",
            "FogVolumeComponent",
            "Full fog-volume component snapshot at query time.",
        )
        .finish();
    registry
        .register_type("EmissiveAnimation")
        .doc("Brightness animation installed on an emissive volume by the `setEmissiveAnimation` reaction primitive, or by an `EmissiveVolumeHandle`'s `pulse` / `fade` / `flicker`. Samples are brightness in `[0, 1]` across the volume's authored `emissive_min`..`emissive_max`; out-of-range samples clamp. `periodMs` must be finite and > 0 and the curve non-empty, or the install is skipped with a warning and the prior state stands. `playCount = null` loops forever; a finite count settles on the last sample, which becomes the held `brightness`. Re-installing the running curve keeps its start time; any other install, including one after a `setEmissiveBrightness` cleared the curve, starts from its first sample. A `null` clear in the same drain also makes the next install a new run, and a re-install on a finite run's last frame restarts it.")
        .field("periodMs", "f32", "Total period of the loop, in milliseconds.")
        .field(
            "playCount",
            "Option<u32>",
            "Total full periods to play; null loops forever. 0 reads 1, with a warning.",
        )
        .field(
            "brightness",
            "Vec<f32>",
            "Brightness samples in `[0, 1]`, evenly spaced over one period and linearly interpolated.",
        )
        .finish();
    registry
        .register_type("EmissiveVolumeComponent")
        .doc("Script-facing emissive-volume snapshot. A member face glows at its texture strength × (min + brightness × (max − min)) × color. The map owns `min` and `max`; scripts own `brightness` and `color` through `setEmissiveBrightness`, `setEmissiveColor` and `setEmissiveAnimation`.")
        .field("min", "f32", "Authored glow multiplier at brightness 0 (`emissive_min`). Read-only: no primitive writes it.")
        .field("max", "f32", "Authored glow multiplier at brightness 1 and with no script (`emissive_max`), at least `min`. Read-only: no primitive writes it.")
        .field("brightness", "f32", "Scripted position in the authored range, `[0, 1]`; 1 with no script. While an animation runs, its current sample.")
        .field("color", "[f32; 3]", "Scripted linear tint, channels in `[0, 1]`; the authored `emissive_color` until a script writes one.")
        .finish();
    registry
        .register_type("EmissiveVolumeEntity")
        .doc("Emissive-volume snapshot that `getMapEntities(\"emissive\")` wraps into an `EmissiveVolumeHandle`.")
        .field("id", "EntityId", "")
        .field(
            "position",
            "Vec3",
            "Centre of the volume's brush bounds, baked at compile time.",
        )
        .field(
            "tags",
            "Vec<String>",
            "The entity's tags at query time. Empty array if untagged.",
        )
        .field(
            "component",
            "EmissiveVolumeComponent",
            "Emissive-volume snapshot at query time.",
        )
        .finish();
    life_states::register_types(registry);
    registry
        .register_type("EntityTypeComponents")
        .doc("Component presets carried by `EntityTypeDescriptor.components`. Each key is optional and independent; present values are validated when the mod manifest loads.")
        .field("light?", "Option<LightDescriptor>", "Dynamic-light preset materialized on each spawned instance.")
        .field("emitter?", "Option<BillboardEmitterComponent>", "Billboard-particle emitter preset materialized on each spawned instance.")
        .field("movement?", "Option<PlayerMovementDescriptor>", "Player movement, collision capsule, and first-person view-feel preset.")
        .field("lifeStates?", "Option<DescriptorLifeStates>", "Author-named life states. Players use capability profiles and may define rejoin policy. Brain-bearing NPCs use body profiles.")
        .field("inventory?", "Option<InventoryDescriptor>", "Pawn-owned ordered wieldable loadout. Input cursor and dwell state are never stored here.")
        .field("weapon?", "Option<WeaponDescriptor>", "Weapon tuning preset. Weapon archetypes are instantiated as wieldable entities when named by `components.inventory.loadout`.")
        .field("touchable?", "Option<TouchableDescriptor>", "Host-authoritative touch interaction tuning. Its presence makes a descriptor directly map-placeable and permits its weapon component to attach to that world instance.")
        .field("mesh?", "Option<MeshDescriptor>", "Mesh preset: model handle plus an optional per-state animation map. A descriptor carrying this is directly map-placeable by canonicalName.")
        .field("health?", "Option<HealthDescriptor>", "Hit points plus an optional hitscan hitbox. A descriptor carrying this is directly map-placeable by canonicalName.")
        .field("faction?", "Option<String>", "Optional named faction declared in `ModManifest.factions`. The manifest resolves the name to engine-owned interim index storage; guards must use `brain.targetHostile`, never this numeric state.")
        .field("tolerance?", "Option<f32>", "Optional finite retaliation tolerance for this brain-bearing archetype. Candidate guards read only the resolved `candidate.tolerance` relationship fact, never engine-owned state storage.")
        .field("behavior?", "Option<BehaviorGraphDescriptor>", "Authored hierarchical enemy behavior statechart: recursive envelopes hold named activities and source-keyed guarded rows; composites own orthogonal layers. It materializes a brain plus a navigation agent at spawn.")
        .finish();
    registry
        .register_type("InventoryDescriptor")
        .doc("Ordered weapon descriptor references composed beside a player pawn at spawn. The SDK lowers them to canonical wieldable archetype names before the manifest crosses FFI. The ten-slot engine capacity truncates longer authored lists.")
        .field("loadout?", "Vec<WeaponEntityDescriptor>", "Ordered references returned by `defineEntity` for descriptors declaring a weapon block. Omission is an empty loadout.")
        .finish();
    registry
        .register_enum("ActivationTrigger")
        .variant("press", "Start once per fresh press. A charged action executes on explicit release; holding at full charge does not fire.")
        .variant("hold", "Start again while held after the previous execution and shared recovery finish. Cannot combine with charge.")
        .finish();
    registry
        .register_enum("TouchMode")
        .variant("auto", "Take automatically when the touch policy accepts an overlap entry.")
        .variant("press", "Require an explicit use press while overlapping before touch policy can take the item.")
        .finish();
    registry
        .register_enum("ResolutionMode")
        .variant(
            "hitscan",
            "Resolve instantly against the world collision ray: static geometry and movers at their current pose.",
        )
        .variant(
            "projectile",
            "Launch a straight-line projectile that resolves contact on a later simulation pass. Without `splash`, contact applies one direct hit; with `splash`, contact anchors radial damage and applies no separate direct hit.",
        )
        .finish();
    registry
        .register_type("ProjectileDescriptor")
        .doc("Settings for a projectile that travels in a straight line and hits later. This block is required when the weapon's `resolution` is `projectile`; it controls the projectile itself, not map placement.")
        .field("speed", "f32", "How fast the projectile travels, in metres per second. For example, `40` travels about 40 metres in one second. Use a finite number greater than 0.")
        .field("radius", "f32", "How wide the projectile's hit area is, in metres, measured outward from its flight path. `0` is allowed for a point-sized path; larger values are easier to hit with. Use a finite number of 0 or greater.")
        .field("lifetimeMs", "f32", "The longest time the projectile may exist, in milliseconds. For example, `2000` means two seconds. Use a finite number greater than 0; the weapon's `range` can end the flight sooner.")
        .field("visual", "ProjectileVisual", "What players see while the projectile flies and resolves: one required body, an optional cosmetic trail, an optional travel light, and an optional impact-flash light. These settings do not change damage or hit detection.")
        .field("ghost?", "bool", "Whether this projectile can ghost through an armed ghost link, whoever fired it, a monster included. Optional; defaults to false. Presentation only: it changes no damage or hit detection.")
        .finish();
    registry
        .register_type("KnockbackDescriptor")
        .doc("Direct-hit velocity change independent of damage. Omit the block for no direct knockback.")
        .field("speed", "f32", "Added speed in metres/sec. Must be finite in 0..=1000; 0 disables push.")
        .field("upwardBias?", "f32", "Blend hit travel direction toward world up before normalization. Defaults to 0; finite in 0..=1. A zero or cancelled direction falls back to up.")
        .finish();
    registry
        .register_type("SplashKnockbackDescriptor")
        .doc("Radial push using the blast radius and occlusion, independently of damage and selfDamage.")
        .field("speed", "f32", "Added speed at the blast center in metres/sec. Must be finite in 0..=1000.")
        .field("upwardBias?", "f32", "Blend outward direction toward world up before normalization. Defaults to 0; finite in 0..=1. A coincident or cancelled direction falls back to up.")
        .field("minFraction?", "f32", "Fraction of push speed at the blast edge, with linear falloff. Defaults to 0; finite in 0..=1. Independent of damage minFraction.")
        .field("selfScale?", "f32", "Owner-only push multiplier. Defaults to 1; finite in 0..=10. Set 0 to disable self push, independently of selfDamage.")
        .finish();
    registry
        .register_type("KnockbackResponse")
        .doc("Player or enemy response to hit impulses. All fields are optional; omission uses the defaults.")
        .field("scale?", "f32", "Received impulse multiplier. Defaults to 1; finite in 0..=10. Set 0 for immunity.")
        .field("groundDrag?", "f32", "Grounded decay rate in inverse seconds. Each tick multiplies protected impulse by max(0, 1 - groundDrag * dt). Defaults to 8; finite in 0..=1000.")
        .field("airDrag?", "f32", "Airborne decay rate in inverse seconds, using the same rule as groundDrag. Defaults to 0; finite in 0..=1000. Gravity still acts normally.")
        .field("control?", "f32", "Fraction of normal steering while knockback remains. Defaults to 1; finite in 0..=1. Abilities remain available.")
        .finish();
    registry
        .register_type("SplashDescriptor")
        .doc("Radial damage applied at a projectile impact point. The block is a peer of `projectile`, but current engine behavior accepts it only on projectile weapons.")
        .field("radius", "f32", "Blast radius in metres. Must be finite and greater than 0.")
        .field("minFraction?", "f32", "Fraction of base damage at the outer edge. Must be finite and in 0..=1; defaults to 0.")
        .field("selfDamage?", "bool", "Whether the firing pawn can be damaged by its own blast. Defaults to true; does not suppress knockback.")
        .field("knockback?", "SplashKnockbackDescriptor", "Optional radial push independent of damage. Omit for no blast push.")
        .finish();
    registry
        .register_type("ProjectileVisual")
        .doc("The visible parts of a flying projectile. A body is required; optional trail particles, a travelling light, and a contact flash are cosmetic presentation.")
        .field("body", "ProjectileBodyVisual", "The main thing players see: choose either a camera-facing `sprite` or a rigid 3D `model` by setting its `kind`.")
        .field("trail?", "ProjectileTrailVisual", "Optional small sprite particles that follow the projectile, such as smoke or sparks. Leave it out when the projectile should have no trail.")
        .field("light?", "ProjectileLight", "Optional dynamic point light that travels with the body. It affects nearby surfaces only; it never changes damage or hit detection.")
        .field("impactLight?", "ProjectileImpactLight", "Optional stationary point light at a resolved impact. It fades locally and never changes damage or hit detection.")
        .finish();
    registry
        .register_type("ProjectileLight")
        .doc("A dynamic point light that travels with the projectile body. It lights nearby surfaces only, casts no entity shadows, and never changes damage or hit detection.")
        .field("color", "[f32; 3]", "The light's colour as exactly three finite numbers `[r, g, b]`, in linear space with each channel in `[0, 1]`. It is multiplied by `intensity` to produce the radiance cast on nearby surfaces.")
        .field("intensity", "f32", "Linear multiplier on `color` that sets how bright the cast light is. Use a finite number of 0 or greater. Under the default `Linear` falloff, the near-field radiance on a surface is roughly `colorChannel * intensity` (bounded), and a surface blooms once that result exceeds the bloom threshold of 1.0 — so keep `intensity` at about 1.0 or below for a bright glow that does not bloom.")
        .field("falloffRange", "f32", "The distance in metres over which the light attenuates to zero. Use a finite number greater than 0.")
        .field("falloffModel?", "FalloffKind", "How the light attenuates with distance. Optional; defaults to `Linear`. `Linear` — bounded attenuation in `[0, 1]`, the default and least likely to bloom. `InverseDistance` — `1/d` falloff. `InverseSquared` — physically-accurate `1/d²` falloff; unbounded near the source so it blooms easily, use with care on fast or close projectiles.")
        .finish();
    registry
        .register_type("ProjectileImpactLight")
        .doc("A transient point light spawned at a projectile impact. It always fades over `fadeMs`, casts no entity shadows, and never changes damage or hit detection.")
        .field("color", "[f32; 3]", "The flash colour as exactly three finite numbers `[r, g, b]`, in linear space with each channel in `[0, 1]`. It is multiplied by `intensity` to produce the radiance cast on nearby surfaces.")
        .field("intensity", "f32", "Linear multiplier on `color` that sets how bright the flash is. Use a finite number of 0 or greater. A surface blooms once the resulting near-field radiance exceeds the bloom threshold of 1.0, so keep `intensity` at about 1.0 or below for a bright flash that does not bloom.")
        .field("radius", "f32", "The starting distance in metres over which the flash attenuates to zero. Use a finite number greater than 0.")
        .field("peakRadius?", "f32", "Optional final distance in metres over which the flash attenuates to zero. When present it must be at least `radius`, and the reached distance expands from `radius` to `peakRadius` while the flash fades. Omit to hold `radius` for the whole flash.")
        .field("fadeMs", "f32", "How long the flash fades in milliseconds. Use a finite number greater than 0.")
        .finish();
    registry
        .register_type("ProjectileSpriteBodyVisual")
        .doc("The settings used when `body.kind` is `sprite`. A sprite is a flat image that always turns to face the camera.")
        .field("sprite", "String", "The image to draw, as a non-empty path relative to the mod's content textures, such as `projectiles/plasma_blue_orb.png`. Use forward slashes and do not use `..` to go up folders.")
        .field("size?", "f32", "The sprite's width and height in metres. The default is `0.35`. Use a finite number greater than 0.")
        .field("opacity?", "f32", "How transparent the sprite is: `1` is fully visible and `0` is invisible. The default is `1`. Any finite number is accepted.")
        .field("rotation?", "f32", "How far to turn the flat sprite, in radians. `0` leaves it upright; about `1.57` is a quarter turn. The default is `0`; use a finite number.")
        .field("tint?", "[f32; 3]", "A color multiplier written as exactly three numbers: `[red, green, blue]`. `[1, 1, 1]` means white/no tint and is the default. Each number must be finite. This value is stored today but the billboard renderer does not yet apply sprite tint visibly.")
        .field("emissive?", "f32", "Additive self-lit strength for this sprite. `0` keeps the normal scene-lit appearance; values around `2` to `4` make a full-bright HDR bolt that can bloom. Use a finite number of 0 or greater.")
        .field("frameDurationMs?", "f32", "How long to hold each numbered sprite frame, in milliseconds. Leave it out to keep frame zero static, even when `sprite` names a multi-frame collection. Use a finite number greater than 0.")
        .finish();
    registry
        .register_type("ProjectileModelBodyVisual")
        .doc("The settings used when `body.kind` is `model`. The model is a rigid 3D object: it does not play an animation while flying.")
        .field("model", "String", "The glTF model to draw, as a non-empty path relative to the mod's content, such as `models/projectiles/rocket.gltf`. Use forward slashes and do not use `..` to go up folders. Author the front of the model along local `+Z`; the engine turns that front toward the firing aim.")
        .finish();
    registry
        .register_tagged_union("ProjectileBodyVisual")
        .flat()
        .doc("Required projectile body. Set `kind` to exactly one of the two values below; that choice decides which other keys are allowed.")
        .variant(
            "sprite",
            "ProjectileSpriteBodyVisual",
            "A flat image that always faces the camera. Use this for an orb, bolt, or other simple effect.",
        )
        .variant(
            "model",
            "ProjectileModelBodyVisual",
            "A rigid 3D glTF model that turns to face the direction fired. Use this for a rocket or other shaped projectile.",
        )
        .finish();
    registry
        .register_type("ProjectileTrailVisual")
        .doc("Optional sprite-particle trail that follows a projectile, such as smoke or sparks. It is visual only: changing it never changes the projectile's damage or collision.")
        .field("sprite", "String", "The image used for every trail particle, as a non-empty path relative to the mod's content textures, such as `smoke_puff/smoke_puff_00.png`. Use forward slashes and do not use `..` to go up folders.")
        .field("rate?", "f32", "How many new particles to make every second. For example, `30` makes about 30 particles per second. The default is `30`; use `0` to stop the continuous trail. Use a finite number of 0 or greater.")
        .field("lifetime?", "f32", "How long each trail particle stays on screen, in seconds. For example, `0.4` is just under half a second. The default is `0.4`; use a finite number greater than 0.")
        .field("burst?", "Option<u32>", "An optional one-time number of particles to make when the projectile appears. Use a whole number of 0 or greater, such as `8` for an opening puff. Leave it out when you do not want that one-off burst.")
        .field("spread?", "f32", "How much to randomize each particle's starting direction around `velocity`, measured in radians. `0` keeps the exact direction. The default is `0`; use a finite number of 0 or greater.")
        .field("velocity?", "[f32; 3]", "The particle's starting movement as exactly three numbers: `[x, y, z]` metres per second. `x` moves right/left, `y` moves up/down, and `z` moves forward/back in world space. For example, `[0, 0.2, 0]` starts each puff moving upward. A single number is not accepted. The default is `[0, 0, 0]`; all three numbers must be finite.")
        .field("buoyancy?", "f32", "How gravity affects trail particles: `-1` falls normally, `0` floats, positive values rise, and values below `-1` fall faster. The default is `0`; use a finite number.")
        .field("drag?", "f32", "How quickly each particle slows down, in 1/seconds. `0` keeps its starting speed except for gravity; larger numbers make it slow sooner. The default is `0`; use a finite number of 0 or greater.")
        .field("sizeOverLifetime?", "Vec<f32>", "One or more size values in an array, sampled evenly from particle birth to death. For example, `[1, 0]` shrinks a particle to nothing. A single number is not accepted. The default is `[0.2, 0.12, 0]`; every value must be finite.")
        .field("opacityOverLifetime?", "Vec<f32>", "One or more transparency values in an array, sampled evenly from particle birth to death. For example, `[1, 0]` fades from fully visible to invisible. A single number is not accepted. The default is `[0.8, 0.45, 0]`; every value must be finite.")
        .field("color?", "[f32; 3]", "A color multiplier written as exactly three numbers: `[red, green, blue]`. `[1, 1, 1]` means white/no tint and is the default. A single number is not accepted; each number must be finite. This value is stored today but the billboard renderer does not yet apply particle tint visibly.")
        .field("spinRate?", "f32", "How quickly each flat particle turns, in radians per second. `0` means no turning; positive and negative values turn in opposite directions. The default is `0`; use a finite number.")
        .field("spinAnimation?", "ProjectileTrailSpinAnimation", "Optional instructions for changing `spinRate` over time. Leave it out to keep a constant rotation speed.")
        .finish();
    registry
        .register_type("ProjectileTrailSpinAnimation")
        .doc("A timed change to the rotation speed of each trail particle. The engine moves evenly through the numbers in `rateCurve` over `duration`.")
        .field("duration", "f32", "How long the rotation-speed change lasts, in seconds. For example, `0.5` changes it over half a second. Use a finite number greater than 0.")
        .field("rateCurve", "Vec<f32>", "One or more rotation speeds in an array, in radians per second. The first number is the starting speed and the last is the ending speed; for example, `[0, 8]` speeds up. A single number is not accepted. Positive and negative values turn in opposite directions.")
        .finish();
    registry
        .register_enum("ReloadStyle")
        .variant("magazine", "Reload the whole magazine in one step.")
        .variant("perShell", "Reload one shell per step.")
        .finish();
    registry
        .register_type("AmmoResource")
        .doc("Finite-ammunition tuning for a weapon. Defines the authored magazine, starting reserve balance, shot cost, and reload timing contract.")
        .field("type", "String", "Ammo resource identifier. Must be non-empty ASCII, at most 64 bytes, and use only [A-Za-z0-9_.:-].")
        .field("magazine", "u32", "Magazine capacity. Range: 1..=4,294,967,295.")
        .field("costPerShot?", "u32", "Units consumed per shot. Range: 1..=4,294,967,295; defaults to 1.")
        .field("reserve", "u32", "Starting reserve balance credited at spawn. Range: 0..=4,294,967,295.")
        .field("reloadMs?", "u32", "Duration of one reload step in milliseconds: the whole reload for `magazine`, one shell for `perShell`. Range: 1..=4,294,967,295; defaults to 1000.")
        .field("reloadStyle?", "ReloadStyle", "Reload behavior. `magazine` reloads the whole magazine in one step; `perShell` reloads one shell per step. Defaults to `magazine`.")
        .finish();
    registry
        .register_enum("OverheatBehavior")
        .variant("lockout", "Refuse fire until heat cools all the way to 0.")
        .finish();
    registry
        .register_type("HeatResource")
        .doc("Heat tuning for a weapon. Each shot adds heat and heat cools over time. The shot that reaches `overheatAt` still fires, then the weapon overheats: pulls are refused silently until heat cools to exactly 0. The lockout lasts `overheatAt / coolPerSecond` seconds. Heat and shared activation recovery must both permit each new execution. Heat has no reserve, no pickups and no reload. Every copy of the weapon cools every tick, held or holstered, so switching away to cool a gun works.")
        .field("heatPerShot", "f32", "Heat added by each shot. Must be finite, > 0 and <= `overheatAt`.")
        .field("overheatAt", "f32", "Heat at which the weapon overheats; also the most heat it can hold. Must be finite and > 0.")
        .field("coolPerSecond", "f32", "Heat removed per second once cooling applies. Must be finite and > 0.")
        .field("coolDelayMs?", "f32", "Milliseconds after the last shot before cooling starts. An overheated weapon ignores this delay and cools at once. Must be finite and >= 0; defaults to 0.")
        .field("overheatBehavior?", "OverheatBehavior", "What overheating does. Defaults to `lockout`, the only value.")
        .finish();
    registry
        .register_type("CellResource")
        .doc("Cell tuning for a weapon: a charge each shot drains and that regenerates over time. The weapon spawns full. A shot needs at least `costPerShot` charge; below that a pull dry-fires, exactly as an empty magazine does. A cell has no reserve, no pickups and no reload. Every copy of the weapon regenerates every tick, held or holstered.")
        .field("capacity", "f32", "Most charge the cell holds, and its charge at spawn. Must be finite and > 0.")
        .field("costPerShot", "f32", "Charge drained by each shot. Must be finite, > 0 and <= `capacity`.")
        .field("regenPerSecond", "f32", "Charge restored per second once regeneration applies. Must be finite and >= 0; 0 makes a battery that never recharges.")
        .field("regenDelayMs?", "f32", "Milliseconds after the last shot before regeneration starts. Must be finite and >= 0; defaults to 0.")
        .finish();
    registry
        .register_tagged_union("WeaponResource")
        .flat()
        .doc("Optional resource model for a weapon. Set `kind` to one of the values below; that choice decides which other keys are allowed. Omit the weapon resource to preserve unlimited-fire behavior. Heat and charge are unitless numbers on a scale you choose; rates are per second and delays are milliseconds.")
        .variant("ammo", "AmmoResource", "Finite magazine-and-reserve ammunition.")
        .variant("heat", "HeatResource", "Heat that builds per shot, dissipates over time, and locks the weapon out when it overheats.")
        .variant("cell", "CellResource", "A regenerating charge each shot drains.")
        .finish();
    registry
        .register_type("PlacementOffset")
        .doc("First-person weapon position in metres from screen center. `right`, `up`, and `forward` map to camera-space +X, +Y, and -Z respectively. Omitted fields default to 0 within an authored placement; omitting the containing placement leaves that resolution tier absent.")
        .field("right?", "f32", "Metres right from screen center, mapped to camera-space +X. Defaults to 0; use a finite number.")
        .field("up?", "f32", "Metres up from screen center, mapped to camera-space +Y. Defaults to 0; use a finite number.")
        .field("forward?", "f32", "Metres forward toward the aim, mapped to camera-space -Z. Defaults to 0; use a finite number.")
        .finish();
    registry
        .register_type("PlacementRotation")
        .doc("First-person weapon orientation in degrees about the camera origin. Omitted fields default to zero rotation.")
        .field("yaw?", "f32", "Yaw in degrees around camera up. Defaults to 0; use a finite number.")
        .field("pitch?", "f32", "Pitch in degrees around camera right. Defaults to 0; use a finite number.")
        .field("roll?", "f32", "Roll in degrees around camera forward. Defaults to 0; use a finite number.")
        .finish();
    registry
        .register_type("WeaponPlacementDescriptor")
        .doc("Authored first-person weapon placement. Position is in metres from screen center and rotation is in degrees. Resolution uses whole-value fallback: per-instance (future) > per-weapon > character (future) > mod `defaultWeaponPlacement` > legacy BASE_OFFSET with zero rotation. v1 supplies no character or per-instance placement.")
        .field("positionFromCenter?", "PlacementOffset", "Optional camera-relative position in metres: right/up/forward map to +X/+Y/-Z. Omit fields for 0.")
        .field("rotation?", "PlacementRotation", "Optional camera-relative rotation in degrees. Omit fields for zero rotation.")
        .finish();
    registry
        .register_type("ActivationCharge")
        .doc("Optional charge timing, valid only with trigger `press`. Release before minMs cancels without firing or spending; full charge does not auto-fire.")
        .field("minMs", "f32", "Minimum held duration in milliseconds. Finite and >= 0; must be <= fullMs.")
        .field("fullMs", "f32", "Held duration giving normalized charge 1. Finite milliseconds in (0, 60000]; charge grows linearly from zero elapsed time.")
        .field("interruptedBy?", "ChargeInterrupts", "Optional map of what may cut the charge short before its shot fires. Omitted sources interrupt it.")
        .finish();
    registry
        .register_type("ChargeInterrupts")
        .doc("What may cancel a charge that is still charging, keyed by interrupt source. Every key is optional and defaults to true; unknown keys reject content. Only `vault` exists today; more sources (taking damage, NPC interactions) will join this map. Once the charged shot fires, normal rules apply.")
        .field("vault?", "bool", "Whether a climb with `movement.vault.allowFire` off cancels the charge. Defaults to true. False keeps it charging through the climb; a release made during the climb fires on the first tick after it, unless the trigger is pressed again first. Death, switching and dropping still cancel it.")
        .finish();
    registry
        .register_type("ActivationSounds")
        .doc("Action-specific fire and impact sound keys, at most 256 UTF-8 bytes each. Each authored field overrides its weapon default; omission inherits that default. Uses the originating action for delayed impacts.")
        .field("fire?", "String", "Override the weapon fire sound for every accepted shot. A sound key under the mod sounds/ tree, without its extension.")
        .field("impact?", "String", "Override the weapon impact sound. Existing per-shot/per-tick contact aggregation applies.")
        .finish();
    registry
        .register_type("ActivationEmits")
        .doc("Optional named reactions dispatched alongside built-in activate/impact events. Aliases must be non-empty, at most 256 UTF-8 bytes, and differ from the built-in address.")
        .field("activate?", "String", "Additional activate reaction name, fired once per accepted shot; cannot equal `activate`.")
        .field("impact?", "String", "Additional impact reaction name with the originating action's provenance; cannot equal `impact`.")
        .finish();
    registry
        .register_type("ShotScaleDescriptor")
        .doc("Raw independent shot multipliers, defaulting to 1. Numeric IR may read only the read-only `charge` input; use activation.shot() to lower fluent NumberRef values. Invalid literals reject content; invalid evaluated or final scaled values cancel execution and warn once per descriptor/field.")
        .field("damage?", "NumberOrIr", "Direct or splash damage multiplier, applied once. Finite range: [0, 64]; defaults to 1.")
        .field("range?", "NumberOrIr", "Hitscan distance or projectile travel cap multiplier. Finite range: (0, 64]; defaults to 1.")
        .field("projectileSpeed?", "NumberOrIr", "Projectile travel-speed multiplier. Finite range: (0, 64]; defaults to 1.")
        .field("projectileRadius?", "NumberOrIr", "Projectile swept collision-radius multiplier. Finite range: (0, 64]; defaults to 1.")
        .field("projectileSize?", "NumberOrIr", "Projectile visual-size multiplier, independent of collision and splash radius. Finite range: (0, 64]; defaults to 1.")
        .field("knockbackSpeed?", "NumberOrIr", "Direct and splash knockback-speed multiplier. Finite range: [0, 64]; defaults to 1.")
        .field("resourceCost?", "NumberOrIr", "Ammo, heat, or cell cost multiplier per shot. Finite range: (0, 64]; defaults to 1. Positive scaled ammo cost rounds up; heat/cell retain fractional cost.")
        .finish();
    registry
        .register_type("ActivationShotStep")
        .doc("One ordinary authored shot attempt. It samples current aim and freezes resolved tuning; there is no burst opcode.")
        .field("scale?", "ShotScaleDescriptor", "Independent multipliers for this shot, defaulting to 1. Use activation.shot() for fluent refs.")
        .finish();
    registry
        .register_type("ActivationWaitStep")
        .doc("Wait before the following shot, advanced by fixed simulation ticks.")
        .field("durationMs", "f32", "Finite wait in milliseconds in (0, 60000], rounded up to whole fixed ticks with a one-tick minimum. Total quantized waits cannot exceed 60 seconds.")
        .finish();
    registry
        .register_tagged_union("ActivationStepDescriptor")
        .flat()
        .doc("Closed action step with kind `shot` or `wait`. At most 64 steps and 16 shots; first and last must be shots, with a positive wait between shots.")
        .variant("shot", "ActivationShotStep", "One ordinary shot, with optional independent scale values.")
        .variant("wait", "ActivationWaitStep", "A positive fixed-tick delay in milliseconds.")
        .finish();
    registry
        .register_type("WeaponActivationDescriptor")
        .doc("Bounded primary or secondary action data. At most 64 steps and 16 shots; first/last steps are shots and every pair of shots has a positive wait. One execution owns the weapon; actions share resources and recovery. No callback or runtime repetition is retained.")
        .field("trigger", "ActivationTrigger", "Press starts once per fresh edge; hold restarts after execution and recovery while held. Charge requires press.")
        .field("recoveryMs", "f32", "Shared start-gate recovery after each accepted shot, in finite milliseconds [0, 60000]. Zero is allowed; remaining recovery survives completion/cancellation.")
        .field("steps", "Vec<ActivationStepDescriptor>", "Closed shot/wait program: at most 64 steps, 16 shots, first and last shots, positive waits between shots, and at most 60 seconds of quantized waits.")
        .field("charge?", "ActivationCharge", "Optional charge timing for press only. minMs may be 0 and must be <= fullMs; fullMs is positive and <= 60000.")
        .field("sounds?", "ActivationSounds", "Optional per-action fire/impact overrides of weapon defaults.")
        .field("emits?", "ActivationEmits", "Optional named reactions added alongside built-in activate/impact events.")
        .finish();
    registry
        .register_type("WeaponDescriptor")
        .doc("Authored weapon component preset. Descriptor-owned tuning data; maps do not override these params. Spawn-time player equip materializes a separate wieldable instance entity from this descriptor.")
        .field("knockback?", "KnockbackDescriptor", "Optional direct-hit push. Applies per hitscan pellet or projectile entity contact, independently of damage. Composes with splash.knockback when both are authored.")
        .field("damage", "f32", "Base weapon damage. Hitscan shells apply it per pellet; direct projectiles apply it on contact; splash applies it at the blast center before distance falloff. Must be finite and ≥ 0.")
        .field("damageType?", "DamageType", "Optional damage type this weapon deals, a handle `defineMod({ damageTypes })` registers. Omit to deal the mod's `defaultDamageType`. Applies to every direct hit and splash.")
        .field("pelletCount?", "u32", "Pellets resolved per hitscan shell. Range: 1..=32; defaults to 1. Projectile weapons require exactly 1.")
        .field("spreadDegrees?", "f32", "Uniform-cone half-angle in degrees for each shell's pellets. Range: 0..=45; defaults to 0 (exact aim axis).")
        .field("bloomPerShotDegrees?", "f32", "Hitscan-only sustained-fire bloom added after each resolved hitscan shell, in degrees. Range: 0..=45; defaults to 0.")
        .field("bloomMaxDegrees?", "f32", "Maximum hitscan-only sustained-fire bloom above base spread, in degrees. Range: 0..=45; defaults to 0.")
        .field("bloomDecayDegreesPerSecond?", "f32", "Rate at which hitscan-only sustained-fire bloom decays after its delay, in degrees per second. Must be finite and >= 0; defaults to 0.")
        .field("bloomDecayDelayMs?", "f32", "Idle delay before hitscan-only sustained-fire bloom begins to decay, in milliseconds. Must be finite and >= 0; defaults to 0.")
        .field("movementSpreadDegrees?", "f32", "Maximum movement-derived hitscan spread at authored run speed, in degrees. Range: 0..=45; defaults to 0.")
        .field("spreadVerticalBias?", "f32", "Upward tilt applied to the hitscan spread cone axis. Range: 0..=1; defaults to 0 (no tilt).")
        .field("range", "f32", "Maximum hitscan distance in metres, or the second travel cap for a projectile. Must be finite and > 0.")
        .field("primary", "WeaponActivationDescriptor", "Required primary action. Press/hold trigger, recovery, and bounded shot/wait steps; use activation.shot() and activation.wait().")
        .field("secondary?", "WeaponSecondary", "Optional alternate-fire action using the same weapon tuning, resource storage, and recovery, or an alt-fire route from `attackMode.cycle()` or `attackMode.select(mode)` that changes the weapon's mode instead. Secondary wins simultaneous fresh starts; both wait until the current execution finishes. A route acts only on a weapon listing two or more modes; a `select` route names a listed mode.")
        .field("resolution", "ResolutionMode", "Shot resolution mode. `projectile` requires the descriptor-owned `projectile` block.")
        .field("projectile?", "ProjectileDescriptor", "Required exactly when `resolution` is `projectile`; omit for hitscan. Projectile tuning is descriptor-owned and never an FGD KVP.")
        .field("splash?", "SplashDescriptor", "Optional radial damage applied at projectile impact. It is a peer of `projectile`, not projectile travel tuning, and must be omitted for hitscan weapons; `radius` must be finite and greater than 0.")
        .field("creditSource?", "String", "Optional combat attribution source id for this weapon. Must be non-empty ASCII, at most 64 bytes, and use only [A-Za-z0-9_.:-]. Omit to use the resolved canonical weapon name at spawn.")
        .field("viewmodel?", "String", "Optional content-relative model rendered as this weapon's first-person viewmodel. Must be non-empty, use forward slashes, and contain neither an absolute path nor parent traversal.")
        .field("sounds?", "WeaponSounds", "Optional sound keys for this weapon's events, played whoever wields it. Each key names a sound under the mod's `sounds/` directory without its extension (`sfx/pistol_fire`). Presentation only; resolved fire/impact keys accompany observer cues, while weapon tuning excludes sound keys.")
        .field("placement?", "WeaponPlacementDescriptor", "Optional per-weapon first-person placement. Position uses metres from screen center (right/up/forward map to +X/+Y/-Z) and rotation uses degrees. Whole-value resolution is per-instance (future) > this field > character (future) > mod `defaultWeaponPlacement` > legacy BASE_OFFSET with zero rotation. v1 supplies no character or per-instance placement. It never changes a third-person weapon mount (`mesh.mounts`).")
        .field("muzzleOffset?", "[f32; 3]", "Optional model-local [x, y, z] offset in metres in the viewmodel's own frame. Omit it to spawn projectiles at the camera eye; when set, it moves the projectile spawn to the barrel while still converging on the crosshair. Author values come from the viewmodel rigid `muzzle` socket read.")
        .field("resource?", "WeaponResource", "Optional weapon resource tuning. Omit to preserve unlimited-fire behavior.")
        .field("lowerMs?", "u32", "Lowering duration in milliseconds. Optional; defaults to 0, which repoints within the same tick.")
        .field("raiseMs?", "u32", "Raising duration in milliseconds. Optional; defaults to 0.")
        .field("blockDuringReload?", "bool", "Optional override of the mod-global switching rule. When present, it determines whether this weapon must finish reload activity before a switch can begin.")
        .field("modes?", "Vec<AttackMode>", "Optional attack modes this weapon offers, handles from `defineAttackMode`, in index order: `select_attack_mode_1` reaches the first. At most 10, each listed once. A mode overrides the weapon's lanes, reach, damage type and projectile; every other field stays weapon-wide. Empty or omitted, the weapon has no modes.")
        .field("defaultMode?", "AttackMode", "Optional mode a fresh instance starts in, a handle `modes` lists. Defaults to the first listed mode.")
        .field("modeSwitchMs?", "u32", "Optional hold on new starts after a selection changes this weapon's mode, in whole milliseconds, beside recovery. Range: 0..=60000; defaults to 0.")
        .finish();
    registry
        .register_type("WeaponSecondary")
        .doc("A weapon's or attack mode's alt-fire: an activation, or a route from `attackMode.cycle()` or `attackMode.select(mode)`.")
        .alias(
            "WeaponActivationDescriptor | AttackModeRoute",
            "WeaponActivationDescriptor | AttackModeRoute",
        )
        .finish();
    registry
        .register_type("WeaponSounds")
        .doc("Sound keys for a weapon's events. Every field is optional; an absent one plays nothing. Unknown keys are rejected. Fire, dry fire, overheat and reload play at the firing pawn; impact plays once per shot per tick, at the contact nearest the listener. An unknown sound key warns once when the level installs.")
        .field("fire?", "String", "Played on `activate`.")
        .field("dryFire?", "String", "Played on `dry_fire`.")
        .field("impact?", "String", "Played on `impact`, hitscan and projectile alike.")
        .field("reloadStart?", "String", "Played on `reload_started`.")
        .field("reloadShell?", "String", "Played on `reload_shell_loaded`, per shell of a per-shell reload.")
        .field("reloadComplete?", "String", "Played on `reload_completed`.")
        .field("overheat?", "String", "Played on `overheat`, once when a heat weapon's shot overheats it. Pulls during the lockout are silent.")
        .field("modeSelect?", "String", "Played for the wielding player only, at its pawn, once per selection that changes this weapon's attack mode.")
        .finish();
    registry
        .register_type("TouchableDescriptor")
        .doc("Host-authoritative touch interaction preset for a world-placeable descriptor. Maps choose the placement; this descriptor owns mode and radius tuning.")
        .field("mode?", "TouchMode", "Touch activation mode. Optional; defaults to `auto`.")
        .field("radius?", "f32", "Touch sphere radius in world units. Optional; defaults to 40. Must be finite and > 0.")
        .finish();
    registry
        .register_type("HitboxDescriptor")
        .doc("One world-aligned direct-impact AABB. Hitscan rays and swept projectiles share this target query; projectile radius expands the tested shape. `halfExtents` is the box half-size on each axis; `offset` shifts the box center: a descriptor with `behavior` measures it from the feet; anything else from the entity's transform position, which for a `movement` pawn is its capsule centre.")
        .field("halfExtents", "[f32; 3]", "Box half-size on each axis, in metres. Each element must be finite and > 0.")
        .field("offset?", "[f32; 3]", "Center offset, in metres: from the feet for a descriptor with `behavior`, else from the entity's transform position (a `movement` pawn's capsule centre). Each element must be finite. Optional; defaults to [0, 0, 0].")
        .finish();
    registry
        .register_type("HealthDescriptor")
        .doc("Authored health component preset attached to `EntityTypeDescriptor.components.health`. `max` is the entity's hit-point ceiling. The optional `hitbox` supplies a world-aligned AABB to the shared hitscan/projectile target query; a zone-bearing skinned model can supply target shapes without it. Materializes into a Health component with `current == max` at spawn.")
        .field("max", "f32", "Maximum hit points. Must be finite and >= 1.0; `current` initializes to this value at spawn.")
        .field("hitbox?", "HitboxDescriptor", "Optional direct-impact AABB. Present participates in the shared hitscan/projectile query; absent requires usable model hit zones for targetability.")
        .field("zoneMultipliers?", "ZoneMultipliers", "Per-skeletal-zone damage multipliers, tag → factor (e.g. `{ head: 1.5 }`). A shot on a tagged zone scales the weapon's payload by this factor; an absent zone or unlisted tag applies 1.0. Each factor must be finite and >= 0. Optional; defaults to empty.")
        .field("layers?", "Vec<DefenseLayerEntry>", "Defense layers in drain order. Every hit drains them before health, scaled per damage type; an empty layer is skipped. Each kind may appear once. Optional; defaults to none.")
        .field("resist?", "DefenseResistMap", "Health's own resistance per damage type, keyed by the type's name: scales that type on health only (the body; entity-wide on an unlayered entity). Each value is a literal in [0, 64] or a Number expression, clamped there. A missing type is ×1. Optional.")
        .finish();
    registry
        .register_type("DefenseLayerEntry")
        .doc("One defense layer on a descriptor: the registered layer kind it instances, its capacity and recharge, and its own resistances. Each parameter is a literal or a Number expression over global store values, the entity's own per-entity state and, on the player entity only, its seat's per-owner store values; results clamp into the literal ranges. A layer recharges at `rechargeRate` once `rechargeDelayMs` has passed since the entity's last hit.")
        .field("layer", "DefenseLayer", "The layer kind, a handle `defineMod({ defenseLayers })` registers.")
        .field("capacity", "NumberValue", "Maximum value, in points. A literal must be in [0, 1e6]. Lowering it clamps the current value; raising it never fills the layer.")
        .field("rechargeDelayMs?", "NumberValue", "Milliseconds after the entity's last hit before recharge starts. A literal must be in [0, 60000]. Defaults to 3000.")
        .field("rechargeRate?", "NumberValue", "Recharge rate in points per second. A literal must be in [0, 1e6]. Defaults to 0, which never recharges: armor.")
        .field("resist?", "DefenseResistMap", "This layer's resistance per damage type, keyed by the type's name: scales that type on this layer only. Each value is a literal in [0, 64] or a Number expression, clamped there. A missing type is ×1.")
        .finish();
    registry
        .register_enum("MotionVerb")
        .doc("What a behavior activity does with the enemy's movement. Closed vocabulary: the engine owns steering; the activity picks the mode.")
        .variant(
            "chaseTarget",
            "Steer toward the selected target's combat slot.",
        )
        .variant(
            "moveToAnchor",
            "Steer toward the enemy's spawn anchor, then stand on arrival.",
        )
        .variant(
            "moveToLastKnown",
            "Steer toward the last known target position, then stand on arrival.",
        )
        .variant(
            "patrol",
            "Follow the graph's anchor-relative patrol points in order.",
        )
        .variant("hold", "Clear the navigation destination and stand still.")
        .variant(
            "freeze",
            "Touch neither destination nor steering — terminal presentation.",
        )
        .variant(
            "strafe",
            "Engaged: circle the target at standoff in one direction as a continuous orbit, reversing when the way ahead is unreachable, occupied or out of sight. Faces the target by default. Takes no parameters.",
        )
        .variant(
            "reposition",
            "Engaged: claim a combat slot at least one slot spacing from the slot held at entry, within the activity's `reposition` bounds, and hold on arrival or when none qualifies. Never backs straight off. Faces the target by default.",
        )
        .variant(
            "leap",
            "Engaged: fix a landing spot on entry (or on the first tick with a target), the attack's standoff short of where the target stands then, and travel there to arrive by the activity's own clip moment, pacing each tick by the path and time left, never faster than the activity's `speed`; then stand. Never re-aims, so a target that moves off the spot is missed. A leaf's own motion beside an attack with `at`; not a selector's.",
        )
        .finish();
    registry
        .register_enum("FacingPolicy")
        .doc("Which heading an enemy faces while an activity is active.")
        .variant("target", "Turn toward the selected target.")
        .variant(
            "travel",
            "Turn toward the direction of travel; hold the heading while stopped.",
        )
        .finish();
    registry
        .register_type("RepositionParams")
        .doc("Bounds a `reposition` activity fixes at entry, so its goal never chases itself.")
        // `RepositionArc` is the typedef-only name for the runtime `[f32; 2]`.
        .field("arc?", "RepositionArc", "`[min, max]` degrees around the target, measured from the bearing from the target to the enemy at entry: 0 is straight back toward its start, 90 lateral, 180 the far side. Either side qualifies. Must lie within 0 to 180 with min <= max and contain a multiple of 45, since the ring steps in 45° slots. Defaults to `[0, 180]`.")
        .field("minTravel?", "f32", "Metres the slot must lie from the enemy's position at entry. Must be finite and >= 0. Defaults to one slot spacing, the distance between neighboring ring slots at standoff.")
        .finish();
    registry
        .register_type("ActionVerb")
        .doc("What a behavior activity does besides moving. Omit the key for an activity with no action.")
        .field("attack", "Attack", "The attack handle, from `defineAttack`, that this activity fires. The behavior has every attack its actions, marks and rows reference, unless its `attacks` list says otherwise.")
        .field("at?", "String", "Names a clip event, matching `[A-Za-z_][A-Za-z0-9_]*`. The attack fires on the tick the activity's clip reaches it, once per entry, instead of on entry. Only an activity's own action may carry it; a selector row's rejects at load. It implies the attack's turn mark, as `attackTurn` would.")
        .finish();
    registry
        .register_type("AttackParams")
        .doc("An enemy attack's engine fields, declared with `defineAttack`. A contact attack supplies all three inline combat stats and may name a `damageType` handle. A weapon attack takes the weapon's `defineEntity` value as `weapon`, never its name, and must omit those stats; its effective combat stats resolve later from that descriptor. Its optional `mode`, an attack-mode handle the weapon lists, is the mode it fires; omitted, the weapon's default mode. Positioning fields are valid on either shape. A contact attack's optional `queueRange` (finite, at least `maxRange`, default `maxRange`) is how far out a row into it waits in line and requests its turn; `maxRange` stays how far it hits, and its combat slot (`engagementRadius`, `standoffDistance`) still defaults from `maxRange`. Optional `sound` is a sound key played at the enemy when the attack fires; a weapon attack also plays the weapon's own sounds. Optional `draws` lists the attack tokens the attack draws, each a token handle (cost 1) or the token's `with({ cost })` (`melee.with(...)` in TypeScript, `melee:with(...)` in Luau); omitted, it draws `defaultToken`, and `[]` opts out of the attack budget. At most 8 tokens, each drawn once.")
        .alias(
            "{ weapon?: never; mode?: never; damage: number; damageType?: DamageType; maxRange: number; queueRange?: number; cooldownMs: number; engagementRadius?: number; standoffDistance?: number; sound?: string; draws?: (AttackToken | AttackTokenRef)[] } | { weapon: WeaponEntityDescriptor; mode?: AttackMode; damage?: never; damageType?: never; maxRange?: never; queueRange?: never; cooldownMs?: never; engagementRadius?: number; standoffDistance?: number; sound?: string; draws?: (AttackToken | AttackTokenRef)[] }",
            "{ weapon: never?, mode: never?, damage: number, damageType: DamageType?, maxRange: number, queueRange: number?, cooldownMs: number, engagementRadius: number?, standoffDistance: number?, sound: string?, draws: {AttackToken | AttackTokenRef}? } | { weapon: WeaponEntityDescriptor, mode: AttackMode?, damage: never?, damageType: never?, maxRange: never?, queueRange: never?, cooldownMs: never?, engagementRadius: number?, standoffDistance: number?, sound: string?, draws: {AttackToken | AttackTokenRef}? }",
        )
        .finish();
    registry
        .register_enum("PatrolMode")
        .doc("How a patrol route continues when it reaches an endpoint.")
        .variant("loop", "Wrap from the final point back to the first.")
        .variant("pingPong", "Reverse direction at each endpoint.")
        .finish();
    registry
        .register_type("PatrolDescriptor")
        .doc("Anchor-relative XZ positions followed by `patrol` motion states.")
        // `PatrolPoint` is the typedef-only name for the runtime `[f32; 2]`.
        // It preserves exact tuple arity in Luau without changing the existing
        // array-like SDK spelling of unrelated fixed arrays.
        .field("points", "Vec<PatrolPoint>", "Anchor-relative `[x, z]` positions in metres. A graph that selects `patrol` must declare at least one finite point.")
        .field("mode", "PatrolMode", "Endpoint behavior for the route.")
        .finish();
    registry
        .register_type("GuardedRow")
        .doc("One source-keyed adjacency row: a destination activity plus the guard that selects it. Rows are evaluated in declaration order; the first true row wins.")
        .field("to", "BehaviorRowTarget", "Destination: an activity name declared in the same envelope, a stance handle from `defineStance` (takes the pose: its rest), or an attack handle from `defineAttack` (strikes: legal only from the rest of the attack's `beginningStance`, and waits in line for its turn, range and cooldown). A string never names an activity lowering generates for a stance or attack.")
        .field("when?", "IrNode", "Guard expression, built with the `runtime` builders over `brain.*` inputs and `state(\"name\")` leaves. Must produce a boolean; validated at parse. Omitted, the row is always enabled.")
        .finish();
    registry
        .register_type("BehaviorSelectorRow")
        .doc("One selector row. In a `move` layer it supplies `when` and `motion`; in an `offense` layer it supplies `when` and `action`.")
        .field("when?", "IrNode", "Optional boolean guard. `action:` leaf sugar lowers to one unconditional offense row; authored selector rows supply a guard.")
        .field("motion?", "MotionVerb", "Motion selected when this row wins in a `move` layer.")
        .field("action?", "ActionVerb", "Action selected when this row wins in an `offense` layer: fires the attack of the attack handle it carries.")
        .finish();
    registry
        .register_type("BehaviorActivities")
        .doc("Activities declared by one behavior envelope, keyed by author-chosen name.")
        .alias(
            "{ readonly [activity: string]: BehaviorActivityDescriptor }",
            "{ [string]: BehaviorActivityDescriptor }",
        )
        .finish();
    registry
        .register_type("BehaviorTransitions")
        .doc("Source-keyed adjacency rows. The `\"*\"` key applies while the enclosing composite is active.")
        .alias(
            "{ readonly [source: string]: ReadonlyArray<GuardedRow> }",
            "{ [string]: {GuardedRow} }",
        )
        .finish();
    registry
        .register_type("BehaviorLayerDescriptor")
        .doc("A layer is either a selector list or a nested behavior envelope.")
        .alias(
            "ReadonlyArray<BehaviorSelectorRow | MotionVerb> | BehaviorGraphEnvelope",
            "{BehaviorSelectorRow | MotionVerb} | BehaviorGraphEnvelope",
        )
        .finish();
    registry
        .register_type("BehaviorLayers")
        .doc("Orthogonal layers owned by a composite activity. A move selector is statically required to end in its MotionVerb fallback.")
        .alias(
            "{ readonly move?: readonly [...BehaviorSelectorRow[], MotionVerb]; readonly offense?: ReadonlyArray<BehaviorSelectorRow> | BehaviorGraphEnvelope; readonly [layer: string]: BehaviorLayerDescriptor | undefined }",
            "{ [string]: BehaviorLayerDescriptor }",
        )
        .finish();
    registry
        .register_type("BehaviorActivityDescriptor")
        .doc("A behavior activity. A leaf supplies a required animation plus optional `motion`/`action` sugar; a composite supplies `layers` and may carry a locomotion animation.")
        .field("animation?", "String", "Leaf animation (required when no layers) or optional composite locomotion animation. Mesh names resolve at spawn.")
        .field("motion?", "MotionVerb", "Leaf sugar for a single-entry `move` layer.")
        .field("action?", "ActionVerb", "Leaf sugar for a single-entry `offense` layer firing an attack handle.")
        .field("onEnter?", "String", "Optional named event fired when a leaf activity is entered.")
        .field("sound?", "String", "Optional sound key played at the enemy when a leaf activity is entered, whether or not it authors `onEnter`.")
        .field("facing?", "FacingPolicy", "Which heading the enemy faces while this activity is active, covering the motion its own `move` layer supplies. Omitted, the motion's default applies: `strafe` and `reposition` face the target, and other verbs keep their usual rule.")
        .field("reposition?", "RepositionParams", "Bounds for this activity's own `reposition` motion. Valid only when `motion` is `\"reposition\"`; a `move` selector's `reposition` uses the defaults.")
        .field("attackTurn?", "Attack", "Marks this activity for one of the behavior's attacks, by its handle: one attack turn is held while any activity marked for that attack is on the active path, so a windup, commit and recover chain holds one turn. Checked at load: a mark for an attack an explicit `attacks` list leaves out, a mark nested inside a mark for another attack, or an action under a mark that fires another attack rejects.")
        .field("speed?", "f32", "Multiplier on the archetype's `moveSpeed` while this is the innermost active activity that sets one: an inner activity's `speed` overrides an outer one's, and one without inherits its nearest ancestor's. Omitted everywhere, it is 1. Scales the enemy's own steered travel only; knockback is unaffected. Must be finite and > 0.")
        .field("layers?", "BehaviorLayers", "Composite-only orthogonal layers.")
        .finish();
    registry
        .register_type("BehaviorGraphEnvelope")
        .doc("Recursive behavior graph envelope used by the root brain and nested graph layers. It carries no graph-wide gameplay fields.")
        .field("initial", "BehaviorInitial", "Initial activity: a name in this envelope's `activities` map, or a stance handle to start in its rest.")
        .field("activities", "BehaviorActivities", "Declared same-level activities. Must be non-empty.")
        .field("transitions", "BehaviorTransitions", "Source-keyed ordered adjacency rows; `\"*\"` is the enclosing scope-all key.")
        .finish();
    registry
        .register_type("RetaliationDescriptor")
        .doc("Scalar tuning for the engine-owned retaliation preference. It exposes no authored ranking expression: the engine applies its fixed threshold, score, and retention rule.")
        .field("windowMs?", "f32", "Optional recent-damage window in milliseconds. Must be finite and >= 0; zero or a duration shorter than one AI tick explicitly disables retaliation accrual. Defaults to 1500.")
        .field("damageWeight?", "f32", "Optional finite non-negative multiplier for accumulated damage in the engine retaliation score. Defaults to 1.")
        .field("recencyWeight?", "f32", "Optional finite non-negative per-millisecond age penalty in the engine retaliation score. Defaults to 0.001.")
        .finish();
    registry
        .register_type("AwarenessDescriptor")
        .doc("How fast an NPC without a target notices each candidate: one meter per candidate, for the nearest eight.")
        .field("fillMs?", "f32", "Optional milliseconds, default 1000; finite and >= 0. The meter fills over this while the NPC sees the candidate on consecutive checks and they pass its candidacy; a first sighting gains nothing. 0 acts as one check.")
        .field("drainMs?", "f32", "Optional milliseconds, default 2000; finite and >= 0. The meter drains over this while the candidate is out of sight or fails its candidacy. 0 empties it on the first check that misses them.")
        .finish();
    registry
        .register_type("BehaviorGraphDescriptor")
        .doc("Authored hierarchical behavior statechart attached to `EntityTypeDescriptor.components.behavior`. The root is a recursive envelope plus root-only candidate, patrol, attack, speed, and combat-slot policy.")
        .field("initial", "BehaviorInitial", "Root initial activity, or a stance handle to start in its rest. It is also forced when the aggro gate closes.")
        .field("activities", "BehaviorActivities", "Root activities, keyed by author-chosen name. Must be non-empty.")
        .field("transitions", "BehaviorTransitions", "Root source-keyed ordered adjacency rows. `\"*\"` applies at root scope.")
        .field("candidateFilter?", "IrNode", "Optional boolean eligibility predicate evaluated per candidate the engine offers during acquisition. It can only narrow that offer set; it does not rank candidates or drop a retained target.")
        .field("retaliation?", "RetaliationDescriptor", "Optional scalar tuning for the engine-owned retaliation preference. The block cannot author ranking logic; omitted values use compatibility defaults and the default tolerance keeps the term inert.")
        .field("patrol?", "PatrolDescriptor", "Optional anchor-relative patrol route. Required with at least one point when any root or nested layer selects `\"patrol\"` motion.")
        .field("attacks?", "BehaviorAttacks", "Optional list of attack handles from `defineAttack`. Omitted, the behavior has the attacks its actions, marks and rows reference; present, the list is exhaustive: a row to an unlisted attack is dropped with a log, and an action or mark naming one rejects load.")
        .field("knockback?", "KnockbackResponse", "Optional enemy impulse response. Omit for default scale 1, groundDrag 8, airDrag 0, control 1.")
        .field("moveSpeed", "f32", "Graph navigation movement speed in metres/sec, seeding the navigation agent for `chaseTarget`, `moveToAnchor`, `moveToLastKnown`, and `patrol`. Must be finite and > 0.")
        .field("engagementRadius?", "f32", "Default radius of the ring of combat slots the engine spreads engaged agents around their target, in metres. Must be finite and > 0 when present. Attack-firing states use the named attack's `standoffDistance` when present, otherwise that action's resolved engagement radius; non-attack states use this value or the engine default.")
        .field("alwaysActive?", "boolean", "Optional; default false. True keeps this archetype's NPCs out of the dormant tier: they keep full-rate AI whether or not a player can perceive them, so an unseen escort, race or scripted walker reaches its triggers on time. Costs full rate for those NPCs only. A placed NPC's `always_active` map key (0 or 1) overrides it; NPCs a spawner releases take this value. A reload moves live NPCs placed without the key.")
        .field("tacticalRange?", "f32", "Optional metres, default 100; finite and > 0. An engaged NPC whose target is farther than this (horizontal distance) heads straight for it under `chaseTarget`, `strafe` and `reposition` instead of claiming a combat slot, and claims slots again once the target is 10 m inside. A value below the archetype's largest attack standoff plus 10 m is raised to that, with a warning at load and on each reload.")
        .field("awareness?", "AwarenessDescriptor", "Optional. How fast an NPC notices each candidate: awareness fills over `fillMs` (default 1000) while it sees them and they pass its candidacy, drains over `drainMs` (default 2000) otherwise, and full awareness targets them. Each ≥ 0. Checked at the NPC's decide rate, about every 67 ms in view; shorter differences are not distinguishable.")
        .finish();
    registry
        .register_type("PlayerMovementDescriptor")
        .doc("Authored player-movement preset. `capsule`, `ground`, `air`, and `fall` are required. `dash`, `crouch`, `slide`, and `viewFeel` are opt-in features; `forgiveness` has engine defaults when omitted. Distances use metres and time uses seconds unless a key is suffixed `Ms`.")
        .field("capsule", "CapsuleParams", "Required collision capsule and camera attachment geometry, in metres.")
        .field("ground", "GroundParams", "Required on-ground speed, acceleration, stepping, and slope limits.")
        .field("air", "AirParams", "Required jump and mid-air steering parameters.")
        .field("fall", "FallParams", "Required terminal falling-speed limit.")
        .field("knockback?", "KnockbackResponse", "Optional player impulse response. Omit for default scale 1, groundDrag 8, airDrag 0, control 1.")
        .field(
            "dash?",
            "DashParams",
            "Optional dash tuning. When omitted, dash is disabled. When present, all of its fields are required.",
        )
        .field(
            "forgiveness?",
            "ForgivenessParams",
            "Optional input-forgiveness tuning (coyote time + jump buffer). When the whole object is omitted, the documented engine defaults apply (~100ms each). When present, each field is itself optional and falls back to its engine default; 0 disables that grace.",
        )
        .field(
            "crouch?",
            "CrouchParams",
            "Optional crouch tuning. When omitted, crouch is disabled. When present, all of its fields are required.",
        )
        .field(
            "slide?",
            "SlideParams",
            "Optional slide tuning. When omitted, slide is disabled. Slide requires crouch. When present, all of its fields are required.",
        )
        .field(
            "swim?",
            "SwimParams",
            "Optional swim tuning. When omitted, the player cannot swim and walks fluid floors. When present, every field but `fluidJumpVelocity` is required; a block that fails validation is dropped with a warning naming `movement.swim.<field>`, and the player wades. Never overridable by a map.",
        )
        .field(
            "vault?",
            "VaultParams",
            "Optional vault (mantle) tuning. When omitted, the player never vaults. When present, `maxHeight`, `swimMaxHeight` and `durationMs` are required; a block that fails validation is dropped with a warning naming `movement.vault.<field>`, and the player cannot vault. Never overridable by a map.",
        )
        .field(
            "viewFeel?",
            "ViewFeelParams",
            "Optional first-person view-feel tuning (head bob, strafe tilt, ambient sway, state-transition impulse, sustained state poses). A render-only camera effect. When omitted, view feel is disabled. When present, each motion is independently optional.",
        )
        .field(
            "sounds?",
            "MovementSounds",
            "Optional sound keys for the local pawn's landing and jumping, played at the pawn. Presentation only; never replicated.",
        )
        .field(
            "stuckStopEnabled?",
            "bool",
            "Optional. Stuck-stop deadzone enable flag. When true (default), the slide loop zeroes horizontal velocity and rolls back XZ position when contradictory wall normals (≥60° apart) are seen within the same tick AND net horizontal displacement is below `stuckStopThreshold`. Suppresses orbital jitter in interior corners. Default true.",
        )
        .field(
            "stuckStopThreshold?",
            "f32",
            "Optional. Horizontal-displacement threshold in metres that gates the deadzone. Must be finite and ≥ 0. Default 1.0e-3.",
        )
        .finish();
    registry
        .register_type("MovementSounds")
        .doc("Sound keys for player-movement events. Every field is optional; an absent one plays nothing. Unknown keys are rejected.")
        .field("land?", "String", "Played on `landed`.")
        .field("jump?", "String", "Played on `jumped`.")
        .finish();
    registry
        .register_type("CapsuleParams")
        .doc("Player collision capsule. `halfHeight` is the cylinder half-height; total capsule height is `2 * (halfHeight + radius)`. `eyeHeight` is the camera attachment point measured upward from the capsule center.")
        .field("radius", "f32", "Capsule radius in metres. Must be finite and > 0.")
        .field("halfHeight", "f32", "Cylinder half-height in metres, excluding the rounded caps. Must be finite and > 0.")
        .field("eyeHeight", "f32", "Camera attachment point measured upward from the capsule center in metres. Must be finite and lie in (0, halfHeight + radius].")
        .finish();
    registry
        .register_type("GroundParams")
        .doc("On-ground locomotion parameters. `maxSlope` is in degrees on the wire and converted to a cosine at materialization.")
        .field("speed", "SpeedParams", "Horizontal walk, run, and crouch target speeds in metres/sec.")
        .field("accel", "f32", "Ground acceleration rate per second: how quickly the player reaches speed and changes direction. Each second adds up to `accel` times the speed target. While walking, running or crouching it turns velocity but never lifts ground speed past the speed target. Must be finite and ≥ 0.")
        .field("stepHeight", "f32", "Maximum automatic step-up height in metres. Must be finite and ≥ 0; 0 disables stepping.")
        .field("maxSlope", "f32", "Steepest walkable surface angle in degrees. Must be finite and lie in [0, 90].")
        .field("friction?", "f32", "Ground friction rate per second, applied each tick the player walks, runs or crouches on ground (not while sliding or dashing), before acceleration: how quickly the player stops, and how fast speed banked above the target (a dash or slide exit) bleeds away. With `accel` below `friction`, ground speed settles at `accel / friction` of the target instead of reaching it; knockback `control` scales `accel` the same way while a shove lasts. Grounded wind drift settles at push / friction, and grows to terminal velocity at 0. At 60 or more (the tick rate) every tick stops ground motion dead. Defaults to 8. Must be finite and ≥ 0.")
        .field("stopSpeed?", "f32", "Speed in metres/sec below which friction, with no movement input, brakes as if moving at this speed, so a stop ends at exactly zero instead of creeping. 0 leaves pure exponential decay. Defaults to 2.5. Must be finite and ≥ 0.")
        .finish();
    registry
        .register_type("SpeedParams")
        .doc("Walk, run, and crouch ground speeds in metres/sec. The movement tick uses `run` while sprint is held, `crouch` while crouched, and `walk` otherwise, applied omnidirectionally. All required and must be finite and ≥ 0.")
        .field("walk", "f32", "Steady-state horizontal speed in metres/sec when not sprinting. Must be finite and ≥ 0.")
        .field("run", "f32", "Steady-state horizontal speed in metres/sec while sprint is held. Must be finite and ≥ 0.")
        .field("crouch", "f32", "Steady-state horizontal speed in metres/sec while crouched. Must be finite and ≥ 0.")
        .finish();
    registry
        .register_type("AirParams")
        .doc("Mid-air control parameters. `forwardSteer` blends forward steering authority between 0 (pure strafe-only Quake air control) and 1 (full forward authority). `jumpCeiling` is required when `jumps > 0`.")
        .field("forwardSteer", "f32", "Forward steering authority in [0, 1].")
        .field("accel", "f32", "Air acceleration in metres/sec². Must be finite and ≥ 0.")
        .field("maxControlSpeed", "f32", "Horizontal speed cap in metres/sec that air acceleration can push toward. Must be finite and ≥ 0.")
        .field("bunnyHop", "bool", "Permit chained jumps on landing without releasing the jump input.")
        .field("jumps", "u32", "Additional jumps allowed in air after the initial ground jump. 0 disables air jumps.")
        .field("jumpVelocity", "f32", "Upward velocity in metres/sec applied by a ground jump. Must be finite and ≥ 0.")
        .field("jumpCeiling", "f32", "Air-jump activation threshold in metres/sec: an air jump may fire only while current vertical velocity is ≤ this value, after which velocity is set to `jumpVelocity`. Required when `jumps > 0`; 0 is conventional when air jumps are disabled.")
        .finish();
    registry
        .register_type("FallParams")
        .doc("Falling parameters.")
        .field(
            "terminalVelocity",
            "f32",
            "Maximum downward fall speed magnitude in metres/sec. Must be finite and > 0.",
        )
        .finish();
    registry
        .register_type("DashParams")
        .doc("Dash tuning. Optional on `PlayerMovementDescriptor` — when omitted, dash is disabled. When present, all fields are required and validated.")
        .field("boostSpeed", "NumberOrIr", "Impulse magnitude applied on dash in metres/sec. A literal must be finite > 0. Accepts a runtime expression, evaluated at dash entry.")
        .field("momentumRetention", "NumberOrIr", "Fraction of pre-dash momentum folded into the dash, unitless in [0, 1]. Accepts a runtime expression, evaluated at dash entry.")
        .field("steerControl", "NumberOrIr", "In-dash steering authority, unitless in [0, 1]. Accepts a runtime expression, evaluated per tick during the dash.")
        .field("dashDrag", "NumberOrIr", "Decay rate of the dash impulse in metres/sec². A literal must be finite and ≥ 0. Accepts a runtime expression, evaluated per tick during the dash.")
        .field("cooldownMs", "NumberOrIr", "Cooldown between dashes in milliseconds. A literal must be finite and ≥ 0. Accepts a runtime expression, evaluated at dash entry.")
        .field("airDashes", "u32", "Number of air dashes allowed before landing.")
        .field("preserveVertical", "BoolOrIr", "Whether the dash preserves the pre-dash vertical velocity. Accepts a runtime expression, evaluated at dash entry.")
        .finish();
    registry
        .register_type("CrouchParams")
        .doc("Crouch tuning. Optional on `PlayerMovementDescriptor` — when omitted, crouch is disabled. When present, all fields are required and validated.")
        .field("halfHeight", "f32", "Crouched capsule half-height in metres. Must be finite > 0.")
        .field("eyeHeight", "f32", "Crouched camera attachment point measured upward from the capsule center in metres. Must lie in (0, crouched halfHeight + radius].")
        .field("transitionRate", "f32", "Rate the capsule interpolates between standing and crouched extents, per-sec. Must be finite > 0.")
        .finish();
    registry
        .register_type("SlideParams")
        .doc("Slide tuning. Optional on `PlayerMovementDescriptor` — when omitted, slide is disabled. Slide requires crouch. When present, all fields are required and validated.")
        .field("minSpeed", "f32", "Horizontal entry-speed gate in metres/sec. Must be finite and > 0.")
        .field("slideDrag", "f32", "Linear decay rate of the slide boost in metres/sec². Must be finite and ≥ 0; 0 permits a frictionless slide.")
        .field("slopeAssist", "f32", "Unitless downhill-assist scale. Must be finite and ≥ 0.")
        .field("steerRate", "f32", "Maximum in-slide steering rate in degrees/sec. Must be finite and ≥ 0.")
        .field("entryBoost", "f32", "Horizontal entry-speed kick in metres/sec. Must be finite and ≥ 0.")
        .field("minDurationMs", "f32", "Minimum duration before ordinary exits may apply, in milliseconds. Must be finite and ≥ 0.")
        .finish();
    registry
        .register_type("SwimParams")
        .doc("Swim tuning. Optional on `PlayerMovementDescriptor` — when omitted, the player cannot swim. When present, every field but `fluidJumpVelocity` is required and all are validated; a missing or bad field drops the whole block with a warning naming `movement.swim.<field>`, and the rest of the descriptor loads, so the player wades.")
        .field("speed", "f32", "Target swim speed in metres/sec. Must be finite and ≥ 0.")
        .field("accel", "f32", "Acceleration toward the swim wish velocity in metres/sec². Must be finite and ≥ 0.")
        .field("sinkSpeed", "f32", "Drift along gravity with no vertical input in metres/sec, at the default level gravity (−20.32 m/s²); scales with the gravity where the swimmer is. Must be finite and ≥ 0.")
        .field("enterDepth", "f32", "Immersion fraction (0 dry, 1 fully under) at which swimming starts. Must be finite, greater than 0, and at most 1.")
        .field("exitDepth", "f32", "Immersion fraction below which swimming ends. Must be finite, greater than 0, and less than `enterDepth`.")
        .field("fluidJumpVelocity?", "f32", "Upward velocity in metres/sec a jump out of the fluid sets, ending the swim. The jump fires only while already swimming (not on the tick swimming starts), with the eye out of the fluid, and only when its predicted rise, under the local gravity and vertical push and with headroom above, clears `exitDepth`; otherwise jump at the surface does nothing. Optional: omit it for no fluid jump, so the player leaves water by wading out or, with a `vault` block, by mantling. Must be finite and > 0 when present.")
        .finish();
    registry
        .register_type("VaultParams")
        .doc("Vault (mantle) tuning. Optional on `PlayerMovementDescriptor` — when omitted, the player never vaults. The player climbs onto a ledge in front of them along a timed path, starting over the lip while the rise finishes, and stands on its top, keeping their horizontal speed. A missing or bad field drops the whole block with a warning naming `movement.vault.<field>`, and the rest of the descriptor loads.")
        .field("maxHeight", "f32", "Highest ledge top a vault from the ground or the air reaches, in metres above the feet. Ledges at or below the step-up height step up instead. Must be finite and more than 0.01 m above `ground.stepHeight` (the step-up limit).")
        .field("swimMaxHeight", "f32", "Highest ledge top a vault out of a fluid reaches, in metres above the fluid's surface. Must be finite and > 0.")
        .field("durationMs", "f32", "Time from the start of the vault to standing on the top, in milliseconds, rounded up to whole simulation ticks. Must be finite and > 0.")
        .field("from?", "VaultEntry", "Where a vault may start, and what starts it from each place. Optional; defaults to `{ air: \"auto\", swim: \"auto\" }`. A present `from` replaces the default whole: a place it leaves out cannot vault.")
        .field("allowFire?", "bool", "Whether the player may start firing while vaulting. Optional; defaults to false (the hands are on the ledge): firing cannot start during the climb, a burst already firing stops when it starts, and a trigger held through it fires once it ends.")
        .finish();
    registry
        .register_type("VaultEntry")
        .doc("The places a vault may start from, each naming its trigger. A place left out cannot vault.")
        .field("air?", "VaultTrigger", "In the air, walking or dashing.")
        .field("ground?", "VaultTrigger", "On the ground, walking or dashing.")
        .field("swim?", "VaultTrigger", "Swimming, with the eye out of the fluid.")
        .finish();
    registry
        .register_enum("VaultTrigger")
        .variant("auto", "Vault when moving into a ledge within reach.")
        .variant(
            "jump",
            "Vault when jump is held or buffered at a ledge within reach.",
        )
        .finish();
    registry
        .register_type("ViewFeelParams")
        .doc("First-person view-feel tuning: a render-only camera effect bundle (head bob, strafe tilt, ambient sway, state-transition impulse, sustained state poses). Optional on `PlayerMovementDescriptor` — when omitted, view feel is disabled. When present, each of `bob`/`tilt`/`sway`/`impulse`/`pose` is independently optional; an absent sub-object disables that motion. The retired `slide` and `vault` keys are rejected: author `pose.slide` and `pose.vault`.")
        .field("bob?", "BobParams", "Optional head-bob tuning. When omitted, head bob is disabled. When present, all of its fields are required except `groundedOnly`.")
        .field("tilt?", "TiltParams", "Optional strafe-tilt tuning. When omitted, strafe tilt is disabled. When present, all of its fields are required except `groundedOnly`.")
        .field("sway?", "SwayParams", "Optional ambient-sway tuning. When omitted, ambient sway is disabled. When present, all of its fields are required except `groundedOnly`.")
        .field("impulse?", "ImpulseParams", "Optional state-transition camera displacement. When present, `tension`, `max`, and `states` are required; state rows and their entry/exit displacements are sparse.")
        .field("pose?", "PoseParams", "Optional camera poses held while a movement state lasts, one row per state. Omission disables them.")
        .finish();
    registry
        .register_type("PoseParams")
        .doc("Camera poses held while a movement state lasts. Each row is optional and runs on its own timing; rows that overlap add, so a slide easing out while a vault eases in shows both. `normal` takes no row: a pose there would be a permanent offset. Presentation only: aim, the shot line and the weapon model are unchanged, so with `movement.vault.allowFire: true` the screen-centre reticle sits off the shot line by the presented pose. Scaled by view-feel accessibility settings; reduced motion removes it. Strict: an unknown key, or an entry inherited through a prototype or `__index`, is rejected at every level.")
        .field("slide?", "PoseRow", "Optional pose held while sliding, eased by rates.")
        .field("vault?", "VaultPoseRow", "Optional pose held while vaulting, weighted by the climb's progress so it reaches neutral as the pawn reaches the top.")
        .finish();
    registry
        .register_type("PoseRow")
        .doc("A pose row timed by rates. Its weight eases toward the pose at `enterRate` while the state lasts and back to neutral at `exitRate` once it ends, however it ends. Channels are optional and default to 0; both rates are required. Takes rates, not shares.")
        .field("pitch?", "f32", "Pitch offset in degrees; positive looks up. Must be finite in [-90, 90]; default 0. The rendered pitch stays within the camera's ±89° limit.")
        .field("roll?", "f32", "Roll offset in degrees. Must be finite in [-90, 90]; default 0.")
        .field("eyeDrop?", "f32", "Downward eye displacement in metres. Must be finite and ≥ 0; default 0. The drops of every row together keep at least 0.05 m of eye-to-feet clearance.")
        .field("fov?", "f32", "Horizontal field-of-view offset in degrees, added to the base FOV. Must be finite in [-90, 90]; default 0. The renderer clamps final FOV.")
        .field("enterRate", "f32", "Exponential response rate while the state lasts, in 1/sec. Must be finite in [0.1, 240]; larger values reach the pose sooner.")
        .field("exitRate", "f32", "Exponential response rate after the state ends, in 1/sec. Must be finite in [0.1, 240]; larger values return sooner.")
        .finish();
    registry
        .register_type("VaultPoseRow")
        .doc("The vault pose row, weighted by the climb's own progress through `movement.vault.durationMs`: it eases in over the first `easeIn` share, holds, and eases out over the last `easeOut` share, reaching neutral as the pawn reaches the top (with `easeOut` 0 it holds to the top, then eases back over 0.1 s). A vault that ends early (an abort, death, a correction) eases back from the last presented pose. Takes shares, not rates. Every field is optional.")
        .field("pitch?", "f32", "Pitch offset in degrees; positive looks up. Must be finite in [-90, 90]; default 0. The rendered pitch stays within the camera's ±89° limit.")
        .field("roll?", "f32", "Roll offset in degrees. Must be finite in [-90, 90]; default 0.")
        .field("eyeDrop?", "f32", "Downward eye displacement in metres. Must be finite and ≥ 0; default 0. The drops of every row together keep at least 0.05 m of eye-to-feet clearance.")
        .field("fov?", "f32", "Horizontal field-of-view offset in degrees, added to the base FOV. Must be finite in [-90, 90]; default 0. The renderer clamps final FOV.")
        .field("easeIn?", "f32", "Share of `durationMs` spent easing in. Must be finite in [0, 1]; default 0.15. 0 holds the pose from the first frame.")
        .field("easeOut?", "f32", "Share of `durationMs` spent easing back at the end. Must be finite in [0, 1]; default 0.2. `easeIn + easeOut` must be at most 1.")
        .field("ledgeFocus?", "LedgeFocus", "Optional downward pull toward the vault's landing spot. Vault row only.")
        .finish();
    registry
        .register_type("LedgeFocus")
        .doc("A downward pitch offset toward the line from the rendered eye to the vault's landing spot. It is measured against a reference taken on the pose's first frame of the vault: that frame's aim plus the row's `pitch`. While the reference looks above the line, the view pulls down by `strength` of the gap, capped at `maxPitch`; at or below the line, or with the landing spot at or above the eye, it adds nothing. Pitch only, never yaw. The offset is additive, so mouse look stays 1:1 through the climb. Both fields are required.")
        .field("strength", "f32", "Share of the gap between the reference and the ledge line. Must be finite in [0, 1].")
        .field("maxPitch", "f32", "Largest pull in degrees. Must be finite in (0, 89].")
        .finish();
    registry
        .register_type("BobParams")
        .doc("Distance-phased head-bob tuning. Vertical and lateral motion have independent cadences. All fields are required except `groundedOnly`, which defaults to true.")
        .field("verticalFrequency", "f32", "Vertical oscillation cycles per metre travelled. Must be finite and > 0; larger values produce quicker up/down steps.")
        .field("lateralFrequency", "f32", "Lateral oscillation cycles per metre travelled. Must be finite and > 0. Half of `verticalFrequency` produces the classic one side-to-side cycle per two vertical cycles.")
        .field("verticalAmplitude", "f32", "Peak vertical eye displacement in metres. Must be finite and ≥ 0; 0 disables vertical displacement.")
        .field("lateralAmplitude", "f32", "Peak side-to-side eye displacement in metres. Must be finite and ≥ 0; 0 disables lateral displacement.")
        .field("speedThreshold", "f32", "Horizontal speed in metres/sec at or below which bob outputs zero and holds both phases. Must be finite and ≥ 0; amplitude eases in over the next 1 m/s.")
        .field("groundedOnly?", "bool", "When true, airborne bob outputs zero and holds both phases. Optional; defaults to true.")
        .finish();
    registry
        .register_type("TiltParams")
        .doc("Strafe-tilt tuning. When present on `viewFeel`, all fields are required and validated except `groundedOnly`, which is optional and defaults to true.")
        .field("maxAngle", "f32", "Maximum tilt angle in degrees. Must be finite in [0, 90].")
        .field("speedReference", "f32", "Lateral speed in metres/sec at which tilt reaches `maxAngle`. Must be finite and > 0.")
        .field("tension", "f32", "Spring natural-frequency tuning in 1/sec. Must be finite and > 0; larger values track direction changes more quickly.")
        .field("groundedOnly?", "bool", "Whether tilt applies only while grounded. Optional; defaults to true.")
        .finish();
    registry
        .register_type("SwayParams")
        .doc("Ambient-sway tuning. When present on `viewFeel`, all fields are required and validated except `groundedOnly`, which is optional and defaults to false.")
        .field("amplitude", "f32", "Sway amplitude in degrees. Must be finite and ≥ 0.")
        .field("frequency", "f32", "Sway oscillation frequency in Hz. Must be finite > 0.")
        .field("speedScale", "f32", "Additional sway multiplier per metre/sec of horizontal speed. Must be finite and ≥ 0; 0 makes sway independent of movement speed.")
        .field("groundedOnly?", "bool", "Whether sway applies only while grounded. Optional; defaults to false.")
        .finish();
    registry
        .register_type("ImpulseParams")
        .doc("State-transition camera impulse tuning. One critically-damped spring is maintained per state key; `tension` is the default settle rate in 1/sec, and `max` clamps only the summed presented output.")
        .field("tension", "f32", "Default critical-spring settle rate in 1/sec. Must be finite in [0.1, 240]; larger values settle sooner without rebound.")
        .field("max", "ImpulseChannels", "Absolute per-channel ceiling on the summed presented offset. Every field must be finite in [0, 180].")
        .field("states", "ImpulseStates", "Sparse state-keyed entry/exit displacement definitions.")
        .finish();
    registry
        .register_type("ImpulseChannels")
        .doc("Signed camera displacement in degrees. Entry and exit channels must be finite in [-180, 180]; `ImpulseParams.max` uses the same shape with a [0, 180] range.")
        .field("fov", "f32", "Horizontal field-of-view displacement in degrees.")
        .field("pitch", "f32", "Camera pitch displacement in degrees.")
        .field("roll", "f32", "Camera roll displacement in degrees.")
        .finish();
    registry
        .register_type("ImpulseStates")
        .doc("Sparse impulse rows for the closed movement state vocabulary. Only JavaScript own properties and Luau direct table entries define rows. Unknown or non-string entries among those are rejected; prototype and `__index` rows are ignored.")
        .field(
            "normal?",
            "ImpulseStateParams",
            "Optional normal-state row.",
        )
        .field("dash?", "ImpulseStateParams", "Optional dash-state row.")
        .field(
            "crouch?",
            "ImpulseStateParams",
            "Optional crouch-state row.",
        )
        .field("slide?", "ImpulseStateParams", "Optional slide-state row.")
        .field("vault?", "ImpulseStateParams", "Optional vault-state row.")
        .finish();
    registry
        .register_type("ImpulseStateParams")
        .doc("Sparse transition displacement for one movement state. Entry and exit may both occur in the same rendered frame and therefore sum.")
        .field("tension?", "f32", "Optional state-specific settle rate in 1/sec. Must be finite in [0.1, 240] when present.")
        .field("enter?", "ImpulseChannels", "Optional signed displacement when this state is entered.")
        .field("exit?", "ImpulseChannels", "Optional signed displacement when this state is exited.")
        .finish();
    registry
        .register_type("ForgivenessParams")
        .doc("Input-forgiveness tuning (coyote time + jump buffering). Optional on `PlayerMovementDescriptor` — when the whole `forgiveness` object is omitted, the documented engine defaults apply. When present, each field is itself optional and falls back to its engine default; an explicit 0 disables that grace independently. Both windows are in milliseconds.")
        .field("coyoteMs?", "f32", "Coyote-time window in milliseconds: a grounded jump is permitted for this long after leaving a ledge (with no prior jump). 0 disables coyote time. Default 100.0.")
        .field("jumpBufferMs?", "f32", "Jump-buffer window in milliseconds: a jump pressed this long before landing fires on the landing tick. 0 disables jump buffering. Default 100.0.")
        .finish();
    registry
        .register_type("ModUiTree")
        .doc("A UI tree registered through `ModManifest.uiTrees` (or `LevelManifest.uiTrees`). Pairs a registry `name` with an `AnchoredTree` placement envelope and stack-presentation flags. A malformed entry is logged and skipped at load time.")
        .field("name", "String", "Registry name the render path resolves the tree by. Required.")
        .field("tree", "AnchoredTree", "The placement envelope + widget tree (the value produced by the `Tree` factory). Required.")
        .field(
            "alwaysOn?",
            "bool",
            "Whether the tree composes as a per-frame base layer (e.g. the HUD: always rendered) rather than only when explicitly pushed onto the modal stack. Optional; defaults to false.",
        )
        .field(
            "hideBelow?",
            "bool",
            "Whether pushing this tree hides lower pushed trees while retaining them for pop/back navigation. Optional; defaults to false.",
        )
        .finish();
    registry
        .register_type("ModMapEntry")
        .doc("One map listed in `ModManifest.maps`. Use `defineMapCatalog([...])` for a typed construction site; the returned array keeps this exact wire shape. The catalog is committed during mod init and is available before any level loads.")
        .field("id", "String", "Stable logical map handle used by `loadLevel(id)`, frontend `backgroundLevel`, and future references. Required; exact string match.")
        .field(
            "path",
            "String",
            "PRL path authored relative to the content root, such as `base/maps/e1m1.prl`. Required.",
        )
        .field("name", "String", "Display name shown to players in catalog-driven UI. Required.")
        .field(
            "tags?",
            "Vec<String>",
            "Authoritative classification tags for filtering plus `levels` selection on mod-global reactions, impact events, crossings, trigger events, and trigger pools. Optional; missing/null normalizes to empty.",
        )
        .field(
            "loadingTree?",
            "LoadingTreePool",
            "Loading-screen tree for this map: one UI tree registry name or an array to pick from at random. Optional; overrides `ModManifest.loading.tree` for loads of this map. Unregistered names are skipped; a malformed value warns and is treated as absent, as is an empty array.",
        )
        .finish();
    registry
        .register_type("MenuCamera")
        .doc("Static camera pose used while a mod frontend menu is presented. All fields are required when `ModManifest.frontend` is present.")
        .field(
            "position",
            "[f32; 3]",
            "World-space camera position in metres as `[x, y, z]`. Required.",
        )
        .field("yaw", "f32", "Camera yaw in radians. Required.")
        .field("pitch", "f32", "Camera pitch in radians. Required.")
        .finish();
    registry
        .register_type("Frontend")
        .doc("Mod frontend declaration. Selects the startup menu tree, optional background catalog map, and static menu camera pose. Omit `frontend` to use the engine fallback menu.")
        .field(
            "menuTree",
            "String",
            "UI tree registry name presented as the frontend menu. Required; if the name is not registered, the engine fallback frontend is shown.",
        )
        .field(
            "backgroundLevel?",
            "String",
            "Map catalog id to load behind the frontend menu. Optional; omit for no backdrop level.",
        )
        .field("camera", "MenuCamera", "Static menu camera pose. Required.")
        .finish();
    registry
        .register_type("ModLoading")
        .doc("Mod-wide loading-screen declaration supplied via `ModManifest.loading`. The engine shows the chosen tree on every level-load frame; bind a `Bar` to `loading.progress` for a progress bar.")
        .field(
            "tree",
            "LoadingTreePool",
            "Loading-screen tree: one UI tree registry name or an array; each load picks one registered name uniformly at random. A map's `loadingTree` overrides it. Unregistered names are skipped; with none left the engine `loadingScreen` tree shows. A malformed value warns and is treated as absent, as is an empty array.",
        )
        .finish();
    registry
        .register_type("SavesManifest")
        .doc("Save slots declared via `ModManifest.saves`: how many characters and runs the frontend can keep. Each count is a whole number from 1 to the engine cap of 16; a larger count is clamped to 16 with a warning, and a missing, fractional or smaller count warns and uses 1.")
        .field(
            "characterSlots",
            "u32",
            "Character save slots. A character holds its per-owner `persist: true` slots, its name and its carried gear.",
        )
        .field(
            "runSlots",
            "u32",
            "Run save slots. A run holds its character, the level and checkpoint it reached, its `persist: \"run\"` slots and faction sentiment.",
        )
        .finish();
    registry
        .register_type("ThemeTokens")
        .doc("Theme token maps supplied via `ModManifest.theme`. Three category-scoped maps: colors (linear-RGBA), fonts (registered family name), spacing (logical px). Each is optional; overrides merge per-token into the engine default.")
        .field(
            "colors?",
            "ThemeColorMap",
            "Color tokens: token name → linear-RGBA `[r, g, b, a]`. Optional.",
        )
        .field(
            "fonts?",
            "FontFamilyMap",
            "Font tokens: token name → registered family name. Optional.",
        )
        .field(
            "spacing?",
            "ThemeSpacingMap",
            "Spacing tokens: token name → logical px. Optional.",
        )
        .finish();
    manifest::register_sdk_type(registry);
}

/// Register all engine primitives and shared types. Called at engine startup,
/// before any script runtime is created.
pub fn register_all(registry: &mut PrimitiveRegistry, ctx: ScriptCtx) {
    register_shared_types(registry);
    light::register_shared_types(registry);
    light::register_light_entity_primitives(registry, ctx.clone());
    store::register_store_primitives(registry, ctx.clone());
    world::register_world_primitives(registry, ctx.clone());
    entity::register_entity_primitives(registry, ctx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_entities::registry::Transform;

    fn registry_with_day_one() -> (PrimitiveRegistry, ScriptCtx) {
        let ctx = ScriptCtx::new();
        let mut r = PrimitiveRegistry::new();
        register_all(&mut r, ctx.clone());
        (r, ctx)
    }

    #[test]
    fn register_all_installs_expected_primitives() {
        let (r, _ctx) = registry_with_day_one();
        let names: Vec<_> = r.iter().map(|p| p.name).collect();
        for expected in [
            "entityExists",
            "worldQuery",
            "worldGetGravity",
            "worldSetGravity",
            "setLightAnimation",
            "defineStore",
            "getEntityProperty",
        ] {
            assert!(names.contains(&expected), "missing primitive {expected}");
        }
        // `registerEntity` was removed; entity-type registration now flows
        // through `ModManifest.entities`.
        assert!(
            !names.contains(&"registerEntity"),
            "registerEntity primitive must be removed",
        );
        // The Live VM primitives are gone — they must NOT appear.
        for forbidden in [
            "spawnEntity",
            "despawnEntity",
            "getComponent",
            "setComponent",
            "emitEvent",
            "sendEvent",
            "registerHandler",
        ] {
            assert!(
                !names.contains(&forbidden),
                "primitive {forbidden} must be removed",
            );
        }
    }

    #[test]
    fn entity_exists_callable_from_quickjs_and_matches_registry() {
        let (r, ctx) = registry_with_day_one();
        // Seed a live entity from Rust so we have a known-valid id.
        let id = ctx.registry.borrow_mut().spawn(Transform::default());
        let raw = id.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|jsctx| {
            for p in r.iter() {
                (p.quickjs_installer)(&jsctx).unwrap();
            }
            let got_live: bool = jsctx.eval(format!("entityExists({raw})")).unwrap();
            assert!(got_live);

            let got_bogus: bool = jsctx
                .eval(format!("entityExists({})", raw.wrapping_add(1)))
                .unwrap();
            // raw+1 changes the low-16 index bits — a different, unallocated slot.
            assert!(!got_bogus);
        });
    }

    #[test]
    fn get_entity_property_returns_value_from_quickjs_when_set() {
        use std::collections::HashMap;
        let (r, ctx) = registry_with_day_one();

        let id = ctx.registry.borrow_mut().spawn(Transform::default());
        let mut kv = HashMap::new();
        kv.insert("wave".to_string(), "3".to_string());
        ctx.registry.borrow_mut().set_map_kvps(id, kv).unwrap();
        let raw = id.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|jsctx| {
            for p in r.iter() {
                (p.quickjs_installer)(&jsctx).unwrap();
            }
            let got: String = jsctx
                .eval(format!("getEntityProperty({raw}, 'wave')"))
                .unwrap();
            assert_eq!(got, "3");
        });
    }

    #[test]
    fn get_entity_property_returns_null_for_unknown_key() {
        let (r, ctx) = registry_with_day_one();
        let id = ctx.registry.borrow_mut().spawn(Transform::default());
        let raw = id.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|jsctx| {
            for p in r.iter() {
                (p.quickjs_installer)(&jsctx).unwrap();
            }
            // Entity exists but has no KVP bag — script sees `null`.
            let got: bool = jsctx
                .eval(format!("getEntityProperty({raw}, 'missing') === null"))
                .unwrap();
            assert!(got);
        });
    }

    #[test]
    fn get_entity_property_returns_null_for_entity_with_empty_kvp_bag() {
        // An entity spawned from a map placement but with an empty KVP map
        // writes no entry to the KVP side-table. `getEntityProperty` must
        // return null (not an error) for any key on such an entity — the
        // code path differs from "key absent from a non-empty bag".
        use std::collections::HashMap;
        let (r, ctx) = registry_with_day_one();

        let id = ctx.registry.borrow_mut().spawn(Transform::default());
        ctx.registry
            .borrow_mut()
            .set_map_kvps(id, HashMap::new())
            .unwrap();
        let raw = id.to_raw();

        let rt = rquickjs::Runtime::new().unwrap();
        let jsctx = rquickjs::Context::full(&rt).unwrap();
        jsctx.with(|jsctx| {
            for p in r.iter() {
                (p.quickjs_installer)(&jsctx).unwrap();
            }
            let got: bool = jsctx
                .eval(format!("getEntityProperty({raw}, 'anyKey') === null"))
                .unwrap();
            assert!(got);
        });
    }

    #[test]
    fn entity_exists_callable_from_luau_and_matches_registry() {
        let (r, ctx) = registry_with_day_one();
        let id = ctx.registry.borrow_mut().spawn(Transform::default());
        let raw = id.to_raw();

        let lua = mlua::Lua::new();
        for p in r.iter() {
            (p.luau_installer)(&lua).unwrap();
        }
        let got_live: bool = lua
            .load(format!("return entityExists({raw})"))
            .eval()
            .unwrap();
        assert!(got_live);
    }
}
