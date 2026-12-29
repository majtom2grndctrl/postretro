//! Author-facing types of a weapon's clips and a player's first-person arms.
//! See: context/lib/scripting.md §7 · context/lib/entity_model.md §Components (Weapon clips)

use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

/// Both views key their entries by the same actions, so the action docs are
/// written once.
const ACTIONS: [(&str, &str); 5] = [
    (
        "idle?",
        "Loops at its own rate while no other entry plays, and through a charge that names no clip of its own. It also keeps playing through an action with no entry.",
    ),
    (
        "fire?",
        "Plays from each shot at its own rate; the next shot restarts it. Every activation and attack mode shares it. A strike never plays it: a strike shows its own `view` and `body`.",
    ),
    (
        "reload?",
        "Stretches to the reload's length, so the reload ends the clip. A per-shell reload plays it once per shell.",
    ),
    ("draw?", "Stretches to this weapon's raise."),
    ("putAway?", "Stretches to this weapon's lower."),
];

pub(super) fn register_types(registry: &mut PrimitiveRegistry) {
    register_entries(registry);
    register_views(registry);
    registry
        .register_type("WeaponClips")
        .doc("Clips a weapon plays by what it is doing. The weapon's state picks the action and ends it; a clip never changes when the weapon may fire. Unknown keys are rejected.")
        .field("view?", "WeaponViewClips", "Clips of this weapon's own `viewmodel`, for the local first-person view. Requires `viewmodel`.")
        .field("body?", "WeaponBodyClips", "States of the wielder's `mesh.animations`, for its third-person body.")
        .finish();
    registry
        .register_type("ArmsDescriptor")
        .doc("A player's first-person arms: one model for every weapon it holds. Unknown keys are rejected.")
        .field("model", "String", "Content-relative arms model with its clips embedded. Must be non-empty, use forward slashes, and contain neither an absolute path nor parent traversal. An edit waits for the next level load on hot reload. Required.")
        .field("placement?", "WeaponPlacementDescriptor", "Where the arms sit before the offsets the weapon in hand takes. Position uses metres from screen center and rotation uses degrees. Omit it to put the model's origin at the eye; no weapon or mod default placement applies. An edit applies at once on hot reload.")
        .finish();
}

fn register_entries(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("ViewClipEvent")
        .doc("What the first-person view does when a clip reaches one of its events. Set `sound`, `emits` or both.")
        .field("sound?", "String", "Sound key under the mod's `sounds/` directory, without its extension. It plays as this weapon's own sounds do, for its wielder alone. In a `reload` entry it replaces the weapon's `reloadStart`, `reloadShell` and `reloadComplete` for the wielder; elsewhere it adds to the weapon's sounds.")
        .field("emits?", "String", "Name of a reaction to run on this player's machine alone, whatever audience its commands name. Only its `playSound`, `spawnParticles`, `rumble`, `flashScreen`, `vignette` and `screenShake` steps run, and particles leave from the player. Non-empty, at most 256 UTF-8 bytes.")
        .finish();
    registry
        .register_type("ViewClipEntry")
        .doc("The clip one weapon action plays in the first-person view.")
        .field("clip", "String", "Name of a clip in this weapon's own `viewmodel`. Required.")
        .field("crossfadeMs?", "f32", "Fade into this clip, in milliseconds. Finite, at least 0; 0 cuts. Omit for the default of an animation state.")
        .field("events?", "ViewClipEvents", "What the clip's events do, keyed by event name.")
        .finish();
    registry
        .register_type("BodyClipEvent")
        .doc("What the clip playing on a wielder's body does when it reaches one of its events. It takes no `emits`: those commands act on the watching player's own screen and controller.")
        .field("sound", "String", "Sound key under the mod's `sounds/` directory, without its extension. Every other machine plays it at the wielder. In a `reload` entry it replaces the weapon's `reloadStart`, `reloadShell` and `reloadComplete` where the host hears a client reload. Required.")
        .finish();
    registry
        .register_type("BodyClipEntry")
        .doc("The animation state one weapon action plays on a player's body. The state's own `clip` and `crossfadeMs` apply.")
        .field("state", "String", "Name of a state the wielder's `mesh.animations` declares, so weapons of one kind can share it. Required.")
        .field("events?", "BodyClipEvents", "What the clip's events do, keyed by event name.")
        .finish();
}

fn register_views(registry: &mut PrimitiveRegistry) {
    for (name, entry, doc) in [
        (
            "WeaponViewClips",
            "ViewClipEntry",
            "First-person clips by weapon action. An action with no entry keeps the motion layer's procedural stand-in.",
        ),
        (
            "WeaponBodyClips",
            "BodyClipEntry",
            "Body states by weapon action, played over the wielder's locomotion on player pawns only.",
        ),
    ] {
        let mut views = registry.register_type(name).doc(doc);
        for (action, action_doc) in ACTIONS {
            views = views.field(action, entry, action_doc);
        }
        views.finish();
    }
}
