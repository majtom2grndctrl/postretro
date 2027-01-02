// Data-context descriptors: reaction & crossing descriptor types.
// See: context/lib/scripting.md

use crate::registry::EntityId;
use postretro_foundation::asks::{Ask, PressTarget};
use postretro_foundation::ir::IrNode;

/// Mod-global trigger event: a standing rule keyed by tag, declared in
/// `ModManifest.triggerEvents` (`defineTriggerEvent`) before any level exists.
/// Wire: `{ tag, event, fire, levels? }`. Binds every trigger volume carrying
/// `tag` in each level whose catalog tags match `levels` (empty = every level).
/// Rejected in a level script, which keys trigger events by volume.
/// See: context/lib/scripting.md §12 (Per-member sources).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TriggerEventDescriptor {
    pub tag: String,
    pub event: String,
    pub fire: Vec<String>,
    pub levels: Vec<String>,
}

/// Level trigger event: a trigger member's `t.on(event, fire)`, keyed by the
/// one volume whose id the member baked when `setupLevel` ran. Wire:
/// `{ trigger: <id>, event, fire }`. The id is generation-checked at install
/// and warn-skipped when stale; a sibling volume carrying the same tag is never
/// bound. Rejected in `ModManifest`, where no level exists yet.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VolumeTriggerEventDescriptor {
    pub trigger: EntityId,
    pub event: String,
    pub fire: Vec<String>,
}

/// Level-local teleporter member event; bound only to its installed entity.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TeleportEventDescriptor {
    pub teleporter: EntityId,
    pub event: String,
    pub fire: Vec<String>,
}

/// What a level seam tells reactions of. The host alone fires each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeamEvent {
    /// A player arrived by it.
    Arrive,
    /// Its players wait to cross with no loading screen.
    Waiting,
    /// That wait is over, and they cross next frame.
    Ready,
    /// That wait is over, and they stay.
    Cancelled,
}

impl SeamEvent {
    pub const ALL: [Self; 4] = [Self::Arrive, Self::Waiting, Self::Ready, Self::Cancelled];

    /// The event as scripts spell it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Arrive => "arrive",
            Self::Waiting => "waiting",
            Self::Ready => "ready",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_wire(spelling: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|event| event.name() == spelling)
    }
}

/// Level-local seam member event (`s.on("arrive", …)`); bound only to its
/// installed seam entity. Wire: `{ seam: <id>, event, fire }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SeamEventDescriptor {
    pub seam: EntityId,
    pub event: SeamEvent,
    pub fire: Vec<String>,
}

/// Level-local item-point member event (`s.on("taken", …)`); bound only to its
/// installed point. Wire: `{ itemSpawn: <id>, event, fire }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ItemEventDescriptor {
    pub item_spawn: EntityId,
    pub fire: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggerPoolDescriptor {
    pub tag: String,
    pub arm: TriggerPoolArm,
    pub levels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TriggerPoolArm {
    Count(u32),
    Percentage(f64),
}

/// Variants of a single reaction's behavior body. The `name` lives on the
/// wrapping [`NamedReaction`]; this enum captures only the descriptor shape.
#[derive(Debug, Clone, PartialEq)]
pub enum ReactionDescriptor {
    Progress(ProgressDescriptor),
    Primitive(PrimitiveDescriptor),
    /// Ordered reaction steps. Entity, group, subject-token and system steps run
    /// in order; `fire` queues a named dispatch, while `wait` parks the remaining
    /// tail and ends the current drain. Primitive failures and stale entity IDs
    /// warn without aborting later steps in the same segment.
    Sequence(Vec<SequenceStep>),
}

/// One entity, group, subject-token or system step, or a `wait`/`fire` control
/// step, in a `sequence` reaction.
#[derive(Debug, Clone, PartialEq)]
pub struct SequenceStep {
    pub id: SequenceTarget,
    pub primitive: String,
    pub args: serde_json::Value,
}

impl SequenceStep {
    /// The reaction a `fire` step dispatches.
    pub fn fired_reaction(&self) -> Option<&str> {
        self.fire_arg("event")?.as_str()
    }

    /// The transaction or player request a `fire` step asks the host for.
    pub fn fired_ask(&self) -> Option<Ask> {
        Ask::from_json(self.fire_arg("ask")?).ok()
    }

    fn fire_arg(&self, key: &str) -> Option<&serde_json::Value> {
        matches!(self.id, SequenceTarget::Fire)
            .then(|| self.args.get(key))
            .flatten()
    }
}

/// The entity kinds whose membership changes after install, so they are
/// addressed as groups resolved when a command takes effect. Wire spelling is
/// `"npc"` / `"player"` (`kind` on a primitive descriptor or sequence entry).
/// See: context/lib/scripting.md §12 (Entity addressing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupKind {
    /// Brain-driven characters that are not players, whatever their faction
    /// sentiment.
    Npc,
    /// Seat-bound player pawns; in single player, the local pawn.
    Player,
}

impl GroupKind {
    /// Parse the manifest spelling. `None` for any other value, so both VM
    /// converters reject an unknown kind with the same diagnostic.
    pub fn from_wire(spelling: &str) -> Option<Self> {
        match spelling {
            "npc" => Some(Self::Npc),
            "player" => Some(Self::Player),
            _ => None,
        }
    }

    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Npc => "npc",
            Self::Player => "player",
        }
    }
}

/// A group command target: every live entity of `kind`, filtered by `tag`
/// when present. Resolved on the draining machine each time the command takes
/// effect — never at install.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GroupTarget {
    pub kind: GroupKind,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SequenceTarget {
    Entity(EntityId),
    /// Group step: resolved against the registry when the step runs, so a
    /// step after a `wait` sees whoever exists at landing.
    Group(GroupTarget),
    Activators,
    FiredTrigger,
    /// `on.teleporter`: the teleporter that fired an authoritative relocation.
    FiredTeleporter,
    /// `on.seam`: the level seam whose event fired.
    FiredSeam,
    /// `on.itemSpawn`: the item point whose item was taken.
    FiredItemSpawn,
    /// `on.player`: the player a player event fires for.
    EventPlayer,
    /// Control step: `wait`. Enrolls the remainder of the body with the reaction
    /// scheduler and stops the drain; the scheduler lands the tail on the host,
    /// or on a client for machine-local steps. Payload-free — `durationMs` and
    /// `interruptible` ride in the step's `args`.
    Wait,
    /// Control step: `fire`. Dispatches a named reaction on the same app drain,
    /// or, from a press, asks the host for a transaction or player request.
    /// Payload-free — the `event` name or the `ask` handle rides in the step's
    /// `args`.
    Fire,
    /// System step: a system reaction (`playSound`, `setState`, …) with no
    /// entity target, doing what the same reaction does as a body. Payload-free
    /// — the primitive names it and its args ride in the step's `args`.
    System,
}

impl From<EntityId> for SequenceTarget {
    fn from(value: EntityId) -> Self {
        Self::Entity(value)
    }
}

/// Threshold reaction: counts kills against a tag and fires an event when the
/// kill ratio reaches `at`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressDescriptor {
    pub tag: String,
    pub at: f32,
    pub fire: String,
}

/// Primitive-action reaction. One descriptor shape, two targeting arms (M13
/// HUD dynamics): when `tag` is `Some`, the primitive resolves the tag to
/// entities and mutates the `EntityRegistry`; when `tag` is `None`, it is a
/// **system reaction** and targets no entities. Targeting and execution surface
/// are separate: crossing-, named-event-, and level-fired system reactions
/// enqueue commands for the app-side drain; trigger `on_fire`/`on_exit` store
/// writes execute in the simulation tick. The two arms share one named-event
/// namespace; the dispatcher picks the targeting arm by `tag` presence.
///
/// `args` carries the primitive-specific payload (e.g. `{ "rate": 0.0 }` for
/// `setEmitterRate`, `{ "sound": "alarm" }` for `playSound`). Defaults to an
/// empty JSON object when the descriptor omits the field, so primitives that
/// take no args parse cleanly.
#[derive(Debug, Clone, PartialEq)]
pub struct PrimitiveDescriptor {
    pub primitive: String,
    /// Trigger-fire sentinel target. Mutually exclusive with `tag` and `kind`.
    pub target: Option<String>,
    /// Group kind. `Some` ⇒ a group command: resolution covers only that kind,
    /// filtered by `tag` when present, and runs on host / single player only.
    /// `None` ⇒ the raw kindless path: a `Some` tag scans every tagged
    /// `Transform` entity, a `None` tag is a system reaction.
    pub kind: Option<GroupKind>,
    /// Entity tag to target. With no `kind`, `None` ⇒ system-targeted (no
    /// entities); with a `kind`, an optional filter.
    pub tag: Option<String>,
    pub on_complete: Option<String>,
    pub args: serde_json::Value,
}

impl PrimitiveDescriptor {
    /// The group this descriptor addresses, when it carries a `kind`.
    pub fn group_target(&self) -> Option<GroupTarget> {
        self.kind.map(|kind| GroupTarget {
            kind,
            tag: self.tag.clone(),
        })
    }
}

/// A reaction descriptor paired with the event name it is registered under.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedReaction {
    pub name: String,
    /// The script gave no name, so `name` is the one the SDK derived from the
    /// body. Composition keeps one of each set of equal unnamed reactions.
    pub unnamed: bool,
    pub descriptor: ReactionDescriptor,
}

/// Something a player presses: a button's `onPress`, or the `onCommit` of a
/// dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PressSource {
    /// What an error calls the control.
    pub control: String,
    /// What its press fires or asks for.
    pub target: PressTarget,
}

/// Something that fires reactions with no press behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firing {
    /// What an error calls it.
    pub source: String,
    pub fires: Vec<String>,
}

/// The condition half of a state-crossing watcher. Threshold conditions fire
/// when their watched slot crosses a normalized edge. IR predicates fire on
/// false-to-true transitions. Thresholds are fractions of `max`; absent `max`
/// defaults to `1.0` for a raw-value comparison. See: context/lib/scripting.md
/// §12.
#[derive(Debug, Clone, PartialEq)]
pub enum CrossingCondition {
    /// Fires on a downward crossing: `prev >= threshold && cur < threshold`.
    Below { threshold: f32 },
    /// Fires on an upward crossing: `prev <= threshold && cur > threshold`.
    Above { threshold: f32 },
    /// Fires when a StoreScope-bound predicate transitions from false to true.
    /// The descriptor retains the raw foundation IR; scripting-core owns its
    /// scope-specialized bound program at runtime.
    Ir(IrNode),
}

/// A state-crossing watcher declared by `onStateCrossing` and carried back
/// through `setupLevel`'s manifest (scripting.md §12 (Non-Goals): no
/// side-effect FFI — cross-FFI values flow through setup-function returns).
/// After each frame's slot writes, the detector evaluates the condition and
/// dispatches every event in `fire` on the authored threshold/predicate edge;
/// optional `edge: "both"` also dispatches the mirrored transition.
///
/// `max` is the threshold registration's denominator. It defaults to `1.0`
/// (raw-value comparison) when the registration omits it; predicate watchers
/// ignore it.
#[derive(Debug, Clone, PartialEq)]
pub struct CrossingDescriptor {
    /// The slot watched by a threshold crossing. Predicate crossings have no
    /// single meaningful slot and carry `None` here.
    pub slot: Option<String>,
    pub condition: CrossingCondition,
    pub max: f32,
    /// Normalized optional edge mode. `Some("both")` fires both transitions;
    /// absence preserves the shipped authored-edge lifecycle.
    pub edge: Option<String>,
    pub fire: Vec<String>,
}
