//! Author-facing descriptor type registration.
//! See: context/lib/scripting.md §2 and §7.

use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

pub(super) fn register_entitytypedescriptor(registry: &mut PrimitiveRegistry) {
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
}

pub(super) fn register_entitytypecomponents(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("EntityCommonComponents")
        .doc("The component presets any descriptor may carry, whatever it is. Each key is optional and independent; present values are validated when the mod manifest loads.")
        .field("light?", "Option<LightDescriptor>", "Dynamic-light preset materialized on each spawned instance.")
        .field("emitter?", "Option<EmitterDescriptor>", "Emitter preset materialized on each spawned instance: the effect it throws, and a scale over its rates.")
        .field("lifeStates?", "Option<DescriptorLifeStates>", "Author-named life states. Players use capability profiles and may define rejoin policy. Brain-bearing NPCs use body profiles.")
        .field("inventory?", "Option<InventoryDescriptor>", "Pawn-owned ordered wieldable loadout. Input cursor and dwell state are never stored here.")
        .field("weapon?", "Option<WeaponDescriptor>", "Weapon tuning preset. Weapon archetypes are instantiated as wieldable entities when named by `components.inventory.loadout`.")
        .field("weaponSpeed?", "Option<WeaponSpeedDescriptor>", "How fast this player or NPC switches, reloads and swings whatever weapon it wields. Valid only beside `movement` or `behavior`; omit for the weapon's authored durations.")
        .field("arms?", "Option<ArmsDescriptor>", "First-person arms this player shows while the weapon in hand has a grip socket. Valid only beside `movement`.")
        .field("touchable?", "Option<TouchableDescriptor>", "Host-authoritative touch interaction tuning. Its presence makes a descriptor directly map-placeable and permits its weapon component to attach to that world instance.")
        .field("mesh?", "Option<MeshDescriptor>", "Mesh preset: model handle plus an optional per-state animation map. A descriptor carrying this is directly map-placeable by canonicalName.")
        .field("health?", "Option<HealthDescriptor>", "Hit points plus an optional hitscan hitbox. A descriptor carrying this is directly map-placeable by canonicalName.")
        .field("faction?", "Option<String>", "Optional faction name: one `ModManifest.factions` declares, or a reserved one (`@postretro.player`, `@postretro.default-enemy`). Written at spawn for any descriptor, brain or not; unset means unaligned, except a descriptor with `behavior`, which defaults to the default-enemy faction. Refused on a player descriptor, whose pawn always carries the player faction. The manifest resolves the name to engine-owned interim index storage; guards must use `brain.targetHostile`, never this numeric state.")
        .field("tolerance?", "Option<f32>", "Optional finite retaliation tolerance for this brain-bearing archetype. Candidate guards read only the resolved `candidate.tolerance` relationship fact, never engine-owned state storage.")
        .field("equipment?", "Vec<EquipmentEntry>", "Named equipment choices for brain-bearing NPCs. Weights default to one, zero is explicit-only, and a missing placement key draws once from the behavior seed. Without behavior this block warns and drops. Sets need no separate mod registration.")
        .finish();
    registry
        .register_type("PlayerBodyComponents")
        .doc("The rest of a descriptor without `behavior`: a player class when it carries `movement`, otherwise a weapon, prop or other plain entity.")
        .field("behavior?", "Nil", "Absent. With `behavior` the descriptor is an NPC, and `movement` takes an NPC's fields.")
        .field("movement?", "Option<PlayerMovementDescriptor>", "Player movement, collision capsule, and first-person view-feel preset.")
        .finish();
    registry
        .register_type("NpcBodyComponents")
        .doc("The rest of a descriptor with `behavior`, which makes it an NPC.")
        .field("behavior", "BehaviorGraphDescriptor", "Authored hierarchical enemy behavior statechart: recursive envelopes hold named activities and source-keyed guarded rows; composites own orthogonal layers. It materializes a brain plus a navigation agent at spawn.")
        .field("movement?", "Option<NpcMovementDescriptor>", "How the NPC's body moves: `slopes`, `knockback` and `spacingRadius`, each optional.")
        .finish();
    // The checkers tell the two apart by `behavior`'s absence. Luau's handles
    // that poorly inside an intersection, so its twin takes either `movement`
    // and leaves the telling to the loader.
    registry
        .register_type("EntityTypeComponents")
        .doc("Component presets carried by `EntityTypeDescriptor.components`. A descriptor with `behavior` is an NPC everywhere: its `movement`, `lifeStates`, faction and equipment are an NPC's.")
        .alias(
            "EntityCommonComponents & (PlayerBodyComponents | NpcBodyComponents)",
            "EntityCommonComponents & { behavior: BehaviorGraphDescriptor?, movement: (PlayerMovementDescriptor | NpcMovementDescriptor)? }",
        )
        .finish();
}

pub(super) fn register_weaponspeeddescriptor(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("WeaponSpeedDescriptor")
        .doc("Multipliers on a wielder's weapon timings, authored on the player or NPC and applied to every weapon it holds. A duration is the weapon's authored one divided by the multiplier, so 1.25 is 25% faster. Each entry is a literal in [0.1, 10] or a Number expression over global store values, the entity's own per-entity state and, on the player entity only, its seat's per-owner store values; results clamp into that range. An omitted entry is 1.")
        .field("switch?", "NumberValue", "Weapon switch speed: scales the weapon's `lowerMs` and `raiseMs` alike, and the clip of an NPC's `wield` activity when that clip times the swap. Defaults to 1.")
        .field("reload?", "NumberValue", "Reload speed: scales the weapon's `reloadMs`. Defaults to 1. An NPC never reloads, so authoring it beside `behavior` without `movement` warns once per load.")
        .field("attack?", "NumberValue", "Attack speed of a melee weapon: scales a strike's `swingMs`, `window` and `chain`, and the recovery after it. A strike keeps the speed it started at. Defaults to 1. A weapon that shoots ignores it.")
        .finish();
}
