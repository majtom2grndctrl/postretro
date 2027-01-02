// Addressing wire validation shared by the QuickJS and Luau reaction
// converters — group `kind`, subject-token `target` and system steps — so both
// runtimes reject the same malformed entry with the same diagnostic.
// See: context/lib/scripting.md §12 (Entity addressing), §10.4 (System Reactions)

use postretro_entities::GroupKind;
use postretro_entities::data_descriptors::SequenceTarget;

/// An authored optional string field (`kind`, `target`), lowered from either
/// VM before validation.
#[derive(Debug, Clone)]
pub enum AuthoredText {
    /// The key is absent, `null`, `undefined` or `nil`.
    Absent,
    Text(String),
    /// Any non-string value, named by its VM type for the diagnostic.
    NonString(String),
}

/// Validate one descriptor's `kind` against the fields beside it. `site` names
/// the entry inside the reaction (`"primitive"`, `"sequence step 2"`). An entry
/// carrying both an id (or a sentinel target) and a `kind` is rejected: the two
/// address different things, and a silent winner would hide the author's
/// mistake. Errors name the reaction so the skip warning points at it.
pub fn validate_authored_group_kind(
    reaction: &str,
    site: &str,
    kind: AuthoredText,
    has_id: bool,
    has_target: bool,
) -> Result<Option<GroupKind>, String> {
    let kind = match kind {
        AuthoredText::Absent => return Ok(None),
        AuthoredText::Text(spelling) => GroupKind::from_wire(&spelling).ok_or_else(|| {
            format!(
                "reaction `{reaction}` {site}: `kind` must be \"npc\" or \"player\", got \"{spelling}\""
            )
        })?,
        AuthoredText::NonString(type_name) => {
            return Err(format!(
                "reaction `{reaction}` {site}: `kind` must be \"npc\" or \"player\", got a {type_name}"
            ));
        }
    };
    if has_id {
        return Err(format!(
            "reaction `{reaction}` {site}: an entry cannot carry both `id` and `kind`"
        ));
    }
    if has_target {
        return Err(format!(
            "reaction `{reaction}` {site}: an entry cannot carry both `target` and `kind`"
        ));
    }
    Ok(Some(kind))
}

/// The projectile-trap member verbs. A trap is addressed only by member id.
pub fn is_trap_primitive(primitive: &str) -> bool {
    matches!(primitive, "fireTrap" | "startTrap" | "stopTrap")
}

/// Reject `spawnFromSpawner`, `fireItemSpawn`, the trap verbs, the ghost-link
/// member steps and the attack-pool verbs beside a group `kind`: a spawner is
/// addressed by `tag` or member id, and an item point, a trap, a ghost link or
/// an attack pool by member id, so the `kind` would be silently dropped.
/// Life-state verbs accept only the player group. Every other primitive passes;
/// the handler decides what a group applies to.
pub fn validate_group_kind_primitive(
    reaction: &str,
    site: &str,
    primitive: &str,
    kind: GroupKind,
) -> Result<(), String> {
    if kind == GroupKind::Npc && matches!(primitive, "setLifeState" | "respawn") {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` targets players, so it cannot carry `kind` \"npc\""
        ));
    }
    if primitive == "spawnFromSpawner" {
        return Err(format!(
            "reaction `{reaction}` {site}: `spawnFromSpawner` addresses spawners, so it cannot carry a group `kind`"
        ));
    }
    if primitive == "fireItemSpawn" {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` addresses one item point, so it cannot carry a group `kind`"
        ));
    }
    if is_trap_primitive(primitive) {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` addresses one projectile trap member, so it cannot carry a group `kind`"
        ));
    }
    if postretro_foundation::is_ghost_link_primitive(primitive) {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` addresses one ghost link member, so it cannot carry a group `kind`"
        ));
    }
    if postretro_foundation::is_attack_pool_primitive(primitive) {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` addresses one attack pool member, so it cannot carry a group `kind`"
        ));
    }
    Ok(())
}

/// A trigger-fire subject token: the entity a fire is about. Legal only before
/// any `wait`, because the fire context does not survive it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubjectToken {
    /// `on.activators`: the pawns that caused the edge.
    Activators,
    /// `on.trigger`: the volume that fired.
    FiredTrigger,
    FiredTeleporter,
    /// `on.seam`: the level seam whose event fired.
    FiredSeam,
    /// `on.itemSpawn`: the item point whose item was taken.
    FiredItemSpawn,
    /// `on.player`: the player a player event fires for.
    EventPlayer,
}

impl SubjectToken {
    /// Parse the wire spelling. `None` for anything else, the control
    /// sentinels `@wait`/`@fire` included — those are never a command target.
    pub fn from_wire(spelling: &str) -> Option<Self> {
        match spelling {
            "@activators" => Some(Self::Activators),
            "@trigger" => Some(Self::FiredTrigger),
            "@teleporter" => Some(Self::FiredTeleporter),
            "@seam" => Some(Self::FiredSeam),
            "@itemSpawn" => Some(Self::FiredItemSpawn),
            "@player" => Some(Self::EventPlayer),
            _ => None,
        }
    }

    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Activators => "@activators",
            Self::FiredTrigger => "@trigger",
            Self::FiredTeleporter => "@teleporter",
            Self::FiredSeam => "@seam",
            Self::FiredItemSpawn => "@itemSpawn",
            Self::EventPlayer => "@player",
        }
    }

    /// The token a parsed sequence target carries, if it is one.
    pub fn of_sequence_target(target: &SequenceTarget) -> Option<Self> {
        match target {
            SequenceTarget::Activators => Some(Self::Activators),
            SequenceTarget::FiredTrigger => Some(Self::FiredTrigger),
            SequenceTarget::FiredTeleporter => Some(Self::FiredTeleporter),
            SequenceTarget::FiredSeam => Some(Self::FiredSeam),
            SequenceTarget::FiredItemSpawn => Some(Self::FiredItemSpawn),
            SequenceTarget::EventPlayer => Some(Self::EventPlayer),
            _ => None,
        }
    }

    pub fn sequence_target(self) -> SequenceTarget {
        match self {
            Self::Activators => SequenceTarget::Activators,
            Self::FiredTrigger => SequenceTarget::FiredTrigger,
            Self::FiredTeleporter => SequenceTarget::FiredTeleporter,
            Self::FiredSeam => SequenceTarget::FiredSeam,
            Self::FiredItemSpawn => SequenceTarget::FiredItemSpawn,
            Self::EventPlayer => SequenceTarget::EventPlayer,
        }
    }
}

/// Validate one descriptor's subject-token `target` against the fields beside
/// it. A token verb (`on.activators.grantHealth(25)`, `on.trigger.arm()`)
/// lowers to `{ primitive, target, args }`, legal both as a reaction body and
/// directly as a sequence entry, so this one check serves both sites. Rejects
/// an unknown sentinel and a `target` beside `id`, `kind` or `tag`: each
/// addresses something else, and a silent winner would hide the mistake.
pub fn validate_authored_subject_token(
    reaction: &str,
    site: &str,
    target: AuthoredText,
    has_id: bool,
    has_kind: bool,
    has_tag: bool,
) -> Result<Option<SubjectToken>, String> {
    let token = match target {
        AuthoredText::Absent => return Ok(None),
        AuthoredText::Text(spelling) => SubjectToken::from_wire(&spelling).ok_or_else(|| {
            format!(
                "reaction `{reaction}` {site}: `target` must be \"@activators\", \"@trigger\", \"@teleporter\", \"@seam\", \"@itemSpawn\" or \"@player\", got \"{spelling}\""
            )
        })?,
        AuthoredText::NonString(type_name) => {
            return Err(format!(
                "reaction `{reaction}` {site}: `target` must be \"@activators\", \"@trigger\", \"@teleporter\", \"@seam\", \"@itemSpawn\" or \"@player\", got a {type_name}"
            ));
        }
    };
    for (present, field) in [(has_id, "id"), (has_kind, "kind"), (has_tag, "tag")] {
        if present {
            return Err(format!(
                "reaction `{reaction}` {site}: an entry cannot carry both `target` and `{field}`"
            ));
        }
    }
    Ok(Some(token))
}

/// A subject token carries only the verbs its subject supports: the fired
/// volume arms and disarms; the activators never do. Applied to every
/// subject-token entry, whichever field carries the token.
pub fn validate_subject_token_primitive(
    reaction: &str,
    site: &str,
    token: SubjectToken,
    primitive: &str,
) -> Result<(), String> {
    if is_trap_primitive(primitive) {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` addresses one projectile trap member, not `{}`",
            token.as_wire()
        ));
    }
    let arms_a_trigger = matches!(primitive, "armTrigger" | "disarmTrigger");
    let arms_a_teleporter = matches!(primitive, "armTeleporter" | "disarmTeleporter");
    let arms_a_seam = matches!(primitive, "armSeam" | "disarmSeam");
    if postretro_foundation::is_ghost_link_primitive(primitive) {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` addresses one ghost link member from `getMapEntities(\"ghostLink\")`; no subject token carries it, so it cannot take `{}`",
            token.as_wire()
        ));
    }
    if postretro_foundation::is_attack_pool_primitive(primitive) {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` addresses one attack pool member from `getMapEntities(\"attackPool\")`; no subject token carries it, so it cannot take `{}`",
            token.as_wire()
        ));
    }
    if arms_a_teleporter && token != SubjectToken::FiredTeleporter {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` takes `@teleporter` (`on.teleporter`), not `{}`",
            token.as_wire()
        ));
    }
    if arms_a_seam && token != SubjectToken::FiredSeam {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` takes `@seam` (`on.seam`), not `{}`",
            token.as_wire()
        ));
    }
    let fires_an_item_point = primitive == "fireItemSpawn";
    if fires_an_item_point && token != SubjectToken::FiredItemSpawn {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` takes `@itemSpawn` (`on.itemSpawn`), not `{}`",
            token.as_wire()
        ));
    }
    match token {
        SubjectToken::Activators | SubjectToken::EventPlayer if arms_a_trigger => Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` targets a trigger volume, so it takes `@trigger` (`on.trigger`), not `{}`",
            token.as_wire()
        )),
        SubjectToken::FiredTeleporter if !arms_a_teleporter => Err(format!(
            "reaction `{reaction}` {site}: `@teleporter` (`on.teleporter`) carries only `armTeleporter` and `disarmTeleporter`, not `{primitive}`"
        )),
        SubjectToken::FiredSeam if !arms_a_seam => Err(format!(
            "reaction `{reaction}` {site}: `@seam` (`on.seam`) carries only `armSeam` and `disarmSeam`, not `{primitive}`"
        )),
        SubjectToken::FiredItemSpawn if !fires_an_item_point => Err(format!(
            "reaction `{reaction}` {site}: `@itemSpawn` (`on.itemSpawn`) carries only `fireItemSpawn`, not `{primitive}`"
        )),
        SubjectToken::FiredTrigger if !arms_a_trigger => Err(format!(
            "reaction `{reaction}` {site}: `@trigger` (`on.trigger`) carries only `armTrigger` and `disarmTrigger`, not `{primitive}`"
        )),
        _ => Ok(()),
    }
}

/// A sequence entry with no `id`, `kind` or `target` is a system step: it
/// names a system reaction and does what that reaction does as a body.
/// `tag` would make it a raw tag-keyed command and `onComplete` a follow-up
/// no step carries, so either rejects it, as does any primitive that is not a
/// system reaction (`applyDamage` needs a target). Errors name the reaction
/// and the step.
pub fn validate_system_step(
    reaction: &str,
    site: &str,
    primitive: &str,
    has_tag: bool,
    has_on_complete: bool,
) -> Result<SequenceTarget, String> {
    use postretro_entities::reactions::system_commands::SystemReactionKind;
    if SystemReactionKind::from_primitive_name(primitive).is_none() {
        return Err(format!(
            "reaction `{reaction}` {site}: `{primitive}` has no `id`, `kind` or `target`, and is not a system reaction"
        ));
    }
    if has_tag {
        return Err(format!(
            "reaction `{reaction}` {site}: system step `{primitive}` cannot carry `tag`"
        ));
    }
    if has_on_complete {
        return Err(format!(
            "reaction `{reaction}` {site}: system step `{primitive}` cannot carry `onComplete`"
        ));
    }
    Ok(SequenceTarget::System)
}
