// System-reaction commands: app-drained queue, reaction classes, player-routed presentation.
// See: context/lib/scripting.md §10.4, §12 (Player events)

use crate::EntityId;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use postretro_foundation::asks::{Ask, PressTarget};
use postretro_foundation::{Seat, ir::IrValue};

use super::emitter::{Emitter, EventMoment, ThrowSite};

/// A single deferred system-reaction effect. Variants carry their full args so
/// the drain seam is typed end to end.
#[derive(Debug, Clone, PartialEq)]
pub enum SystemReactionCommand {
    PlaySound {
        audience: Option<Audience>,
        sound: String,
        bus: Option<String>,
        /// Where the sound plays from, resolved from the firing source's
        /// emitter when the reaction authored `at: on.emitter`. `None` plays
        /// it unpositioned.
        at: Option<Emitter>,
    },
    Rumble {
        audience: Option<Audience>,
        strong: f32,
        weak: Option<f32>,
        duration_ms: f32,
    },
    FlashScreen {
        audience: Option<Audience>,
        color: [f32; 4],
        duration_ms: f32,
    },
    Vignette {
        audience: Option<Audience>,
        color: Option<[f32; 3]>,
        strength: f32,
        duration_ms: f32,
    },
    ScreenShake {
        audience: Option<Audience>,
        amplitude: f32,
        duration_ms: f32,
        frequency: Option<f32>,
    },
    /// Throw a declared particle effect. Each machine that runs it looks
    /// `effect` up in its own mod.
    SpawnParticles {
        audience: Option<Audience>,
        effect: String,
        at: ThrowSite,
    },
    PushTree {
        audience: Option<Audience>,
        tree: String,
        on_commit: Option<PressTarget>,
        /// A text-entry tree's field: the writable String slot that receives
        /// the entered text when the player commits. The entry edits
        /// `ui.textEntry` on both input paths; the engine seeds it from this
        /// slot when the tree opens, copies it here on commit, and clears it
        /// on commit and on cancel.
        commit_target: Option<String>,
        /// An event opened it, not the player's own press. Such a tree opens
        /// once however often its event runs, and a level seam closes it.
        by_event: bool,
    },
    LoadLevel {
        map: String,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
    },
    RestartLevel {
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
    },
    /// `returnToFrontend()`: navigation outside a session. The drain refuses
    /// it on a host and a connected client; source and origin choose only how
    /// loudly that refusal logs.
    ReturnToFrontend {
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `leaveSession()`: a connected client leaves its session. Membership
    /// only; role alone decides what it does and how it logs: a host always
    /// warns and single-player logs at debug, so `origin` is carried for
    /// symmetry with the other membership verbs, not read.
    LeaveSession {
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `endSession()`: a host ends its session and stays where it is.
    /// Membership only; role decides what it does, origin only how loudly a
    /// refusal logs.
    EndSession {
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `hostSession()`: a single-player machine at its frontend starts
    /// hosting. Machine-local; role and boot state decide whether it runs,
    /// waits or is refused, and origin only how loudly a refusal logs.
    HostSession {
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `joinSession()`: a single-player machine at its frontend joins the
    /// host `session.joinAddress` names. Machine-local, as `hostSession`.
    JoinSession {
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `continueRun(i)`: continue run slot `index` (0-based). A save verb:
    /// machine-local, run only at the frontend; the app refuses it elsewhere
    /// and on a connected client. Origin only sets how loudly a refusal logs.
    ContinueRun {
        index: usize,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `newRun(i, map)`: start a new run in slot `index` (0-based) with the
    /// selected character, at catalog map `map`. A save verb, as `continueRun`.
    NewRun {
        index: usize,
        map: String,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `deleteRun(i)`: delete run slot `index` (0-based). A save verb.
    DeleteRun {
        index: usize,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `selectCharacter(i)`: select character slot `index` (0-based). A save verb.
    SelectCharacter {
        index: usize,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `createCharacter(i)`: create a character in empty slot `index`
    /// (0-based), named from `ui.textEntry` as captured at dispatch (`name`).
    /// A save verb.
    CreateCharacter {
        index: usize,
        /// `ui.textEntry` as the body's earlier steps left it, captured at
        /// dispatch, so a later step that empties the entry cannot unname the
        /// character. `None` with no dispatch-time store view: text edits then
        /// queue in body order, and the drain reads the slot.
        name: Option<String>,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `deleteCharacter(i)`: delete character slot `index` (0-based). A save verb.
    DeleteCharacter {
        index: usize,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `checkpoint(name)`: the host or single player saves the run at
    /// checkpoint `name`, and the character. A host consequence that a
    /// connected client still lands and drains, so the app decides by role.
    Checkpoint {
        name: String,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    /// `saveRun()`: as [`Self::Checkpoint`], with the run's level and
    /// checkpoint left as they are.
    SaveRun {
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        origin: FireOrigin,
    },
    PopTree,
    /// A press's `fire` of a transaction or a player request: this machine's
    /// player asks the host for it.
    Ask(Ask),
    /// A `setState` queued for the frame-end drain. Only a queue with no
    /// [`StateWriteSink`] installed produces one; with a sink, the write lands
    /// at dispatch.
    SetState {
        slot: String,
        value: serde_json::Value,
        /// Stable identity of the firing source for once-per-source diagnostics.
        /// It is runtime queue context only, never persistent or on the wire.
        dispatch_source: String,
        /// Ephemeral values published by the firing source. They are not part
        /// of command selection or any persistent/wire format.
        dispatch_values: Vec<(String, IrValue)>,
    },
    /// Set the live sentiment from one faction toward another. Names cross
    /// this queue boundary so the app drain can resolve them against the
    /// current immutable faction registry at the frame-end write point.
    SetSentiment {
        from: String,
        to: String,
        value: f32,
    },
    /// Add a delta to the live sentiment from one faction toward another. An
    /// absent overlay pair starts from its authored baseline.
    AdjustSentiment {
        from: String,
        to: String,
        delta: f32,
    },
    /// Write the live friendly-fire row from one faction toward another, by
    /// name. The frame-end drain resolves the names and `dispatch` types.
    SetFriendlyFire {
        from: String,
        to: String,
        row: crate::data_registry::FriendlyFireRowDescriptor,
    },
    /// `setGhostAudio` from `postretro/audio`: a validated set of Ghost bus
    /// field targets. The host applies it at its next fixed tick, in call
    /// order; a connected client drops it (the bus state is the host's).
    SetGhostAudio(postretro_foundation::GhostAudioTargets),
    /// `setSkyControl` from a sky control: ramp it from its current value.
    SetSkyControl(postretro_foundation::SkyControlSet),
    /// `playSkyControl` from a sky control: run it from 0 to 1 once.
    PlaySkyControl(postretro_foundation::SkyControlPlay),
    CellWrite {
        scope: String,
        cell: String,
        value: serde_json::Value,
    },
    /// A text edit queued for the frame-end drain: the text-entry surface's
    /// keystrokes, or a reaction's edit on a queue with no [`StateWriteSink`].
    AppendText {
        slot: String,
        text: String,
    },
    BackspaceText {
        slot: String,
    },
    ClearText {
        slot: String,
    },
}

/// Audience tokens retain their existing descriptor spellings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Audience {
    #[serde(rename = "@activators")]
    Activators,
    #[serde(rename = "@trigger")]
    Trigger,
    #[serde(rename = "@player")]
    Player,
    #[serde(rename = "everyone")]
    Everyone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FireOrigin {
    EveryMachine(MachineSource),
    HostOnly(FireSubject),
    /// An event on a clip of the first-person weapon this machine draws. What
    /// it fires only presents, and only here, whomever a command names.
    ClipMark,
}

/// Why a source fires on every machine, which decides where and on which
/// clock a `wait` tail it parks lands (`scripting.md` §12, Steps after a
/// `wait`). Presentation routes the same for all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MachineSource {
    /// `levelLoad`: every machine fires it at its own install, for a level
    /// the host started, so its tails count on the host timeline.
    HostTimeline,
    /// A host decision each machine observes and fires for itself, on its own
    /// clock: a crossing over shared slots, a weapon event or observer cue.
    HostMirrored,
    /// Each machine fires for its own player: a crossing over own, owner-private
    /// or local slots, a movement event.
    OwnState,
    /// This machine's player pressed a button or committed an entry. Its tails
    /// park and land as [`Self::OwnState`]'s do.
    Press,
}

/// A fire with no stated source is a host decision observed on every machine.
impl Default for FireOrigin {
    fn default() -> Self {
        Self::EveryMachine(MachineSource::HostMirrored)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FireSubject {
    #[default]
    None,
    Trigger {
        player: Option<Seat>,
        trigger: EntityId,
        occupants: Vec<Seat>,
    },
    PlayerEvent {
        player: Option<Seat>,
    },
    Teleport {
        player: Option<Seat>,
        teleporter: EntityId,
    },
    /// A level seam's event: one arriving player's, or everyone's in the seam
    /// while they wait at its door. `None` for an unseated pawn.
    Seam {
        players: Vec<Option<Seat>>,
        seam: EntityId,
    },
    /// A take from an item point.
    ItemTaken {
        player: Option<Seat>,
        item_spawn: EntityId,
    },
    /// A `wait` landing whose subject left during the wait: what the same step
    /// routed to them before the wait presents on no machine. A sound the
    /// source plays everywhere by default (a trigger's, a teleport's) still
    /// does.
    Departed {
        sounds_everywhere: bool,
    },
}

impl FireOrigin {
    /// Named follow-ups preserve where they run but carry no scoped subject.
    pub fn follow_up(&self) -> Self {
        match self {
            Self::EveryMachine(source) => Self::EveryMachine(*source),
            Self::HostOnly(_) => Self::HostOnly(FireSubject::None),
            Self::ClipMark => Self::ClipMark,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recipients {
    Local,
    Seats(Vec<Seat>),
    Everyone,
    /// Every other machine: the host has already presented its own.
    Peers,
    Skip,
}

/// A reaction's edit to a String store slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEditCommand {
    Append(String),
    Backspace,
    Clear,
}

impl TextEditCommand {
    /// The queued form, for the frame-end drain.
    pub fn into_command(self, slot: String) -> SystemReactionCommand {
        match self {
            Self::Append(text) => SystemReactionCommand::AppendText { slot, text },
            Self::Backspace => SystemReactionCommand::BackspaceText { slot },
            Self::Clear => SystemReactionCommand::ClearText { slot },
        }
    }
}

/// Applies a reaction's store writes (`setState`, text edits) at dispatch, so
/// a body's later steps see them (body order), and reads a text slot as those
/// steps left it. The binary installs one holding
/// the session's bound `setState` IR; each machine's existing write gates apply
/// inside it. An implementor must not hold the queue it is installed on
/// strongly: the queue owns the sink.
pub trait StateWriteSink {
    fn set_state(&self, slot: &str, value: &serde_json::Value, context: &SystemCommandFireContext);
    fn edit_text(&self, slot: &str, edit: &TextEditCommand);
    /// A String slot's current value; `None` for an absent or non-String slot.
    fn read_text(&self, slot: &str) -> Option<String>;
}

/// One ordered queue includes both local work and routed presentation.
#[derive(Clone, Default)]
pub struct SystemCommandQueue {
    commands: Rc<RefCell<Vec<(Recipients, SystemReactionCommand)>>>,
    fire_context: Rc<RefCell<SystemCommandFireContext>>,
    /// When the event firing now happened, where its source knows.
    event_moment: Rc<Cell<Option<EventMoment>>>,
    warned_audiences: Rc<RefCell<HashSet<(String, &'static str)>>>,
    /// Where `setState` and text edits write at dispatch. Absent, they queue
    /// for the frame-end drain.
    state_sink: Rc<RefCell<Option<Rc<dyn StateWriteSink>>>>,
}

/// A non-owning [`SystemCommandQueue`] handle, for a holder the queue itself
/// keeps alive (its state sink).
#[derive(Clone)]
pub struct WeakSystemCommandQueue {
    commands: Weak<RefCell<Vec<(Recipients, SystemReactionCommand)>>>,
    fire_context: Weak<RefCell<SystemCommandFireContext>>,
    event_moment: Weak<Cell<Option<EventMoment>>>,
    warned_audiences: Weak<RefCell<HashSet<(String, &'static str)>>>,
    state_sink: Weak<RefCell<Option<Rc<dyn StateWriteSink>>>>,
}

impl WeakSystemCommandQueue {
    /// The queue, or `None` once every owning handle has dropped.
    pub fn upgrade(&self) -> Option<SystemCommandQueue> {
        Some(SystemCommandQueue {
            commands: self.commands.upgrade()?,
            fire_context: self.fire_context.upgrade()?,
            event_moment: self.event_moment.upgrade()?,
            warned_audiences: self.warned_audiences.upgrade()?,
            state_sink: self.state_sink.upgrade()?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemCommandFireContext {
    pub source: String,
    pub values: Vec<(String, IrValue)>,
    pub emitter: Option<Emitter>,
    pub origin: FireOrigin,
}

impl SystemCommandQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, command: SystemReactionCommand) {
        let context = self.fire_context.borrow();
        let recipients = if command.class().has_an_audience() {
            resolve_recipients(
                &context.origin,
                command.audience(),
                command.is_in_the_world(),
            )
        } else {
            Recipients::Local
        };
        if recipients == Recipients::Skip {
            let primitive = command
                .audience_primitive()
                .expect("only a command with an audience resolves to no one");
            let key = (context.source.clone(), primitive);
            if self.warned_audiences.borrow_mut().insert(key) {
                log::warn!(
                    "[Scripting] source '{}' does not publish audience for {primitive}; skipping",
                    context.source,
                );
            }
            return;
        }
        self.commands.borrow_mut().push((recipients, command));
    }

    /// Queue the peers' copy of a command this machine has already presented.
    /// It asks no fire context: a host's own systems call it, not a reaction.
    pub fn push_to_peers(&self, command: SystemReactionCommand) {
        self.commands
            .borrow_mut()
            .push((Recipients::Peers, command));
    }

    /// Queue a command for this machine and every peer. Like
    /// [`Self::push_to_peers`], it asks no fire context.
    pub fn push_to_everyone(&self, command: SystemReactionCommand) {
        self.commands
            .borrow_mut()
            .push((Recipients::Everyone, command));
    }

    /// Drain the whole queue for ordered delivery at the app boundary.
    pub fn take_ordered(&self) -> Vec<(Recipients, SystemReactionCommand)> {
        std::mem::take(&mut self.commands.borrow_mut())
    }

    /// Routed presentation, retaining relative fire order.
    pub fn take_routed(&self) -> Vec<(Recipients, SystemReactionCommand)> {
        let (local, routed): (Vec<_>, Vec<_>) = self
            .take_ordered()
            .into_iter()
            .partition(|(recipients, _)| *recipients == Recipients::Local);
        *self.commands.borrow_mut() = local;
        routed
    }

    pub fn replace_fire_context(
        &self,
        context: SystemCommandFireContext,
    ) -> SystemCommandFireContext {
        std::mem::replace(&mut *self.fire_context.borrow_mut(), context)
    }

    /// State when the event about to fire happened; the last answer returns.
    pub fn replace_event_moment(&self, moment: Option<EventMoment>) -> Option<EventMoment> {
        self.event_moment.replace(moment)
    }

    /// When the event firing now happened. `None` where its source does not
    /// know, which reads as now.
    pub fn event_moment(&self) -> Option<EventMoment> {
        self.event_moment.get()
    }

    /// Install (or clear) the dispatch-time store sink.
    pub fn set_state_sink(&self, sink: Option<Rc<dyn StateWriteSink>>) {
        *self.state_sink.borrow_mut() = sink;
    }

    /// A reaction's `setState`: written at once through the installed sink,
    /// or queued for the frame-end drain when none is installed.
    pub fn set_state(&self, slot: String, value: serde_json::Value) {
        // Cloned, not borrowed: the sink evaluates IR and writes the store,
        // which may reach this queue again.
        let context = self.fire_context.borrow().clone();
        let sink = self.state_sink.borrow().clone();
        match sink {
            Some(sink) => sink.set_state(&slot, &value, &context),
            None => self.push(SystemReactionCommand::SetState {
                slot,
                value,
                dispatch_source: context.source,
                dispatch_values: context.values,
            }),
        }
    }

    /// A reaction's text edit: written at once through the installed sink, or
    /// queued for the frame-end drain when none is installed.
    pub fn edit_text(&self, slot: String, edit: TextEditCommand) {
        let sink = self.state_sink.borrow().clone();
        match sink {
            Some(sink) => sink.edit_text(&slot, &edit),
            None => self.push(edit.into_command(slot)),
        }
    }

    /// A text slot as a reaction's earlier steps left it, read at dispatch
    /// through the installed sink. `None` with no sink, where text edits queue
    /// in body order, or for an absent or non-String slot.
    pub fn text_at_dispatch(&self, slot: &str) -> Option<String> {
        let sink = self.state_sink.borrow().clone();
        sink.and_then(|sink| sink.read_text(slot))
    }

    /// A handle that does not keep this queue alive.
    pub fn downgrade(&self) -> WeakSystemCommandQueue {
        WeakSystemCommandQueue {
            commands: Rc::downgrade(&self.commands),
            fire_context: Rc::downgrade(&self.fire_context),
            event_moment: Rc::downgrade(&self.event_moment),
            warned_audiences: Rc::downgrade(&self.warned_audiences),
            state_sink: Rc::downgrade(&self.state_sink),
        }
    }

    pub fn fire_context(&self) -> SystemCommandFireContext {
        self.fire_context.borrow().clone()
    }

    /// Whether the dispatch running now came from a weapon clip's event.
    pub fn fired_by_clip_mark(&self) -> bool {
        self.fire_context.borrow().origin == FireOrigin::ClipMark
    }

    /// Whether the dispatch running now came from this machine's player
    /// pressing a button or committing an entry.
    pub fn fired_by_press(&self) -> bool {
        self.fire_context.borrow().origin == FireOrigin::EveryMachine(MachineSource::Press)
    }

    pub fn take(&self) -> Vec<SystemReactionCommand> {
        let (local, routed): (Vec<_>, Vec<_>) = self
            .take_ordered()
            .into_iter()
            .partition(|(recipients, _)| *recipients == Recipients::Local);
        *self.commands.borrow_mut() = routed;
        local.into_iter().map(|(_, command)| command).collect()
    }
    pub fn discard_all(&self) {
        self.commands.borrow_mut().clear();
    }
    pub fn is_empty(&self) -> bool {
        self.commands.borrow().is_empty()
    }

    /// Whether a queued command will replace the active UI tree when it drains.
    pub fn will_leave_active_tree(&self) -> bool {
        self.commands
            .borrow()
            .iter()
            .any(|(_, command)| command.leaves_active_tree())
    }
}

impl std::fmt::Debug for SystemCommandQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemCommandQueue")
            .field("len", &self.commands.borrow().len())
            .finish()
    }
}

/// `in_the_world` is [`SystemReactionCommand::is_in_the_world`]: what happens
/// at a place goes to everyone by default, where a flash is one player's.
fn resolve_recipients(
    origin: &FireOrigin,
    audience: Option<Audience>,
    in_the_world: bool,
) -> Recipients {
    use Audience::*;
    use FireOrigin::*;
    match (origin, audience) {
        (ClipMark, _) => Recipients::Local,
        (EveryMachine(_), Option::None | Some(Everyone)) => Recipients::Local,
        (EveryMachine(_), Some(Activators | Audience::Trigger | Player)) => Recipients::Skip,
        (HostOnly(_), Some(Everyone)) => Recipients::Everyone,
        (
            HostOnly(
                FireSubject::Trigger { player, .. }
                | FireSubject::Teleport { player, .. }
                | FireSubject::ItemTaken { player, .. },
            ),
            Some(Activators),
        ) => Recipients::Seats(player.iter().copied().collect()),
        (HostOnly(FireSubject::Seam { players, .. }), Some(Activators)) => {
            Recipients::Seats(players.iter().copied().flatten().collect())
        }
        (HostOnly(FireSubject::Trigger { occupants, .. }), Some(Audience::Trigger)) => {
            Recipients::Seats(occupants.clone())
        }
        (
            HostOnly(
                FireSubject::Trigger { .. }
                | FireSubject::Teleport { .. }
                | FireSubject::Seam { .. }
                | FireSubject::ItemTaken { .. }
                | FireSubject::None,
            ),
            Option::None,
        ) if in_the_world => Recipients::Everyone,
        (
            HostOnly(FireSubject::Teleport { player, .. } | FireSubject::ItemTaken { player, .. }),
            Option::None,
        ) => player.map_or(Recipients::Local, |seat| Recipients::Seats(vec![seat])),
        // No machine but this one has a player with no seat.
        (HostOnly(FireSubject::Seam { players, .. }), Option::None) => {
            let seats: Option<Vec<Seat>> = players.iter().copied().collect();
            seats.map_or(Recipients::Local, Recipients::Seats)
        }
        (HostOnly(FireSubject::Trigger { player, .. }), Option::None) => {
            Recipients::Seats(player.iter().copied().collect())
        }
        (HostOnly(FireSubject::PlayerEvent { player }), Option::None | Some(Player)) => {
            player.map_or(Recipients::Local, |seat| Recipients::Seats(vec![seat]))
        }
        (HostOnly(FireSubject::Departed { sounds_everywhere }), Option::None) => {
            if in_the_world && *sounds_everywhere {
                Recipients::Everyone
            } else {
                Recipients::Seats(Vec::new())
            }
        }
        (HostOnly(FireSubject::None), Option::None) => Recipients::Local,
        (HostOnly(_), Some(Activators | Audience::Trigger | Player)) => Recipients::Skip,
    }
}

/// How a system reaction relates to the machine that drains it. A player
/// event decides from this which reactions it may fire on the host for one
/// player (`scripting.md` §12, Player events). `system_reaction_is_machine_local`
/// (`reactions/machine_local.rs`) also reads it to decide what a client lands
/// after a `wait`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemReactionClass {
    /// A one-shot effect whose audience is resolved from its fire origin and
    /// optional audience.
    Presentation,
    /// Opens a UI tree for each player in an audience, resolved as a
    /// presentation's is. Delivery to another machine is reliable.
    OpensMenu,
    /// Changes the draining machine's own UI or text state. Nothing forwards
    /// it, so on the host it would land on the host's screen.
    MachineLocal,
    /// A host decision whose effect reaches clients through replication or
    /// level control.
    HostConsequence,
    /// `setState`: a host consequence on a replicated slot, machine-local on
    /// any other.
    SlotWrite,
}

impl SystemReactionClass {
    /// Whether the fire decides whose machines run it.
    pub const fn has_an_audience(self) -> bool {
        matches!(self, Self::Presentation | Self::OpensMenu)
    }
}

/// Every system reaction primitive, by its registered name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemReactionKind {
    PlaySound,
    Rumble,
    FlashScreen,
    Vignette,
    ScreenShake,
    SpawnParticles,
    ShowDialog,
    OpenMenu,
    CloseDialog,
    LoadLevel,
    RestartLevel,
    ReturnToFrontend,
    LeaveSession,
    EndSession,
    HostSession,
    JoinSession,
    ContinueRun,
    NewRun,
    DeleteRun,
    SelectCharacter,
    CreateCharacter,
    DeleteCharacter,
    Checkpoint,
    SaveRun,
    SetState,
    SetSentiment,
    AdjustSentiment,
    SetFriendlyFire,
    SetGhostAudio,
    SetSkyControl,
    PlaySkyControl,
    CellWrite,
    AppendText,
    BackspaceText,
    ClearText,
}

impl SystemReactionKind {
    /// Every kind. No compiler exhaustiveness check covers this list; the sim
    /// test `registers_exactly_the_classified_system_reaction_kinds` keeps it
    /// in step with the registered system primitives.
    pub const ALL: &'static [SystemReactionKind] = &[
        Self::PlaySound,
        Self::Rumble,
        Self::FlashScreen,
        Self::Vignette,
        Self::ScreenShake,
        Self::SpawnParticles,
        Self::ShowDialog,
        Self::OpenMenu,
        Self::CloseDialog,
        Self::LoadLevel,
        Self::RestartLevel,
        Self::ReturnToFrontend,
        Self::LeaveSession,
        Self::EndSession,
        Self::HostSession,
        Self::JoinSession,
        Self::ContinueRun,
        Self::NewRun,
        Self::DeleteRun,
        Self::SelectCharacter,
        Self::CreateCharacter,
        Self::DeleteCharacter,
        Self::Checkpoint,
        Self::SaveRun,
        Self::SetState,
        Self::SetSentiment,
        Self::AdjustSentiment,
        Self::SetFriendlyFire,
        Self::SetGhostAudio,
        Self::SetSkyControl,
        Self::PlaySkyControl,
        Self::CellWrite,
        Self::AppendText,
        Self::BackspaceText,
        Self::ClearText,
    ];

    pub const fn primitive_name(self) -> &'static str {
        match self {
            Self::PlaySound => "playSound",
            Self::Rumble => "rumble",
            Self::FlashScreen => "flashScreen",
            Self::Vignette => "vignette",
            Self::ScreenShake => "screenShake",
            Self::SpawnParticles => "spawnParticles",
            Self::ShowDialog => "showDialog",
            Self::OpenMenu => "openMenu",
            Self::CloseDialog => "closeDialog",
            Self::LoadLevel => "loadLevel",
            Self::RestartLevel => "restartLevel",
            Self::ReturnToFrontend => "returnToFrontend",
            Self::LeaveSession => "leaveSession",
            Self::EndSession => "endSession",
            Self::HostSession => "hostSession",
            Self::JoinSession => "joinSession",
            Self::ContinueRun => "continueRun",
            Self::NewRun => "newRun",
            Self::DeleteRun => "deleteRun",
            Self::SelectCharacter => "selectCharacter",
            Self::CreateCharacter => "createCharacter",
            Self::DeleteCharacter => "deleteCharacter",
            Self::Checkpoint => "checkpoint",
            Self::SaveRun => "saveRun",
            Self::SetState => "setState",
            Self::SetSentiment => "setSentiment",
            Self::AdjustSentiment => "adjustSentiment",
            Self::SetFriendlyFire => "setFriendlyFire",
            Self::SetGhostAudio => postretro_foundation::SET_GHOST_AUDIO,
            Self::SetSkyControl => postretro_foundation::SET_SKY_CONTROL,
            Self::PlaySkyControl => postretro_foundation::PLAY_SKY_CONTROL,
            Self::CellWrite => "cellWrite",
            Self::AppendText => "appendText",
            Self::BackspaceText => "backspaceText",
            Self::ClearText => "clearText",
        }
    }

    pub fn from_primitive_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.primitive_name() == name)
    }

    pub const fn class(self) -> SystemReactionClass {
        match self {
            Self::PlaySound
            | Self::Rumble
            | Self::FlashScreen
            | Self::Vignette
            | Self::ScreenShake
            | Self::SpawnParticles => SystemReactionClass::Presentation,
            Self::ShowDialog | Self::OpenMenu => SystemReactionClass::OpensMenu,
            Self::CloseDialog
            | Self::CellWrite
            | Self::AppendText
            | Self::BackspaceText
            | Self::ClearText
            | Self::HostSession
            | Self::JoinSession
            | Self::ContinueRun
            | Self::NewRun
            | Self::DeleteRun
            | Self::SelectCharacter
            | Self::CreateCharacter
            | Self::DeleteCharacter => SystemReactionClass::MachineLocal,
            Self::LoadLevel
            | Self::RestartLevel
            | Self::ReturnToFrontend
            | Self::LeaveSession
            | Self::EndSession
            | Self::Checkpoint
            | Self::SaveRun
            | Self::SetSentiment
            | Self::AdjustSentiment
            | Self::SetFriendlyFire
            | Self::SetGhostAudio
            | Self::SetSkyControl
            | Self::PlaySkyControl => SystemReactionClass::HostConsequence,
            Self::SetState => SystemReactionClass::SlotWrite,
        }
    }
}

impl SystemReactionCommand {
    /// The primitive that queued this, where its fire has an audience. Named
    /// for diagnostics: a tree's is `showDialog`'s, which `openMenu` shares.
    pub fn audience_primitive(&self) -> Option<&'static str> {
        match self {
            Self::PushTree { .. } => Some("showDialog/openMenu"),
            Self::PlaySound { .. } => Some("playSound"),
            Self::Rumble { .. } => Some("rumble"),
            Self::FlashScreen { .. } => Some("flashScreen"),
            Self::Vignette { .. } => Some("vignette"),
            Self::ScreenShake { .. } => Some("screenShake"),
            Self::SpawnParticles { .. } => Some("spawnParticles"),
            _ => None,
        }
    }

    /// Whether this presents at a place anyone may be near, as a sound or a
    /// particle throw does, rather than on one player's own screen.
    const fn is_in_the_world(&self) -> bool {
        matches!(self, Self::PlaySound { .. } | Self::SpawnParticles { .. })
    }

    pub fn audience(&self) -> Option<Audience> {
        match self {
            Self::PlaySound { audience, .. }
            | Self::Rumble { audience, .. }
            | Self::FlashScreen { audience, .. }
            | Self::Vignette { audience, .. }
            | Self::ScreenShake { audience, .. }
            | Self::SpawnParticles { audience, .. }
            | Self::PushTree { audience, .. } => *audience,
            _ => None,
        }
    }
    pub fn clear_audience(&mut self) {
        match self {
            Self::PlaySound { audience, .. }
            | Self::Rumble { audience, .. }
            | Self::FlashScreen { audience, .. }
            | Self::Vignette { audience, .. }
            | Self::ScreenShake { audience, .. }
            | Self::SpawnParticles { audience, .. }
            | Self::PushTree { audience, .. } => *audience = None,
            _ => {}
        }
    }

    /// Whether draining this command replaces the active UI tree: a menu push or
    /// pop, or a level change or leave that takes the menu with it. Hosting,
    /// joining and ending a session leave the menu up. Exhaustive, so a new
    /// command fails to build until it is classified.
    const fn leaves_active_tree(&self) -> bool {
        match self {
            Self::PushTree { .. }
            | Self::PopTree
            | Self::LoadLevel { .. }
            | Self::RestartLevel { .. }
            | Self::ReturnToFrontend { .. }
            | Self::LeaveSession { .. }
            | Self::ContinueRun { .. }
            | Self::NewRun { .. } => true,
            Self::PlaySound { .. }
            | Self::Rumble { .. }
            | Self::FlashScreen { .. }
            | Self::Vignette { .. }
            | Self::ScreenShake { .. }
            | Self::SpawnParticles { .. }
            | Self::Ask(_)
            | Self::EndSession { .. }
            | Self::HostSession { .. }
            | Self::JoinSession { .. }
            | Self::DeleteRun { .. }
            | Self::SelectCharacter { .. }
            | Self::CreateCharacter { .. }
            | Self::DeleteCharacter { .. }
            | Self::Checkpoint { .. }
            | Self::SaveRun { .. }
            | Self::SetState { .. }
            | Self::SetSentiment { .. }
            | Self::AdjustSentiment { .. }
            | Self::SetFriendlyFire { .. }
            | Self::SetGhostAudio(..)
            | Self::SetSkyControl(..)
            | Self::PlaySkyControl(..)
            | Self::CellWrite { .. }
            | Self::AppendText { .. }
            | Self::BackspaceText { .. }
            | Self::ClearText { .. } => false,
        }
    }

    /// The class of the reaction that enqueued this command. Exhaustive, so a
    /// new command fails to build until it is classified.
    pub const fn class(&self) -> SystemReactionClass {
        match self {
            Self::PlaySound { .. }
            | Self::Rumble { .. }
            | Self::FlashScreen { .. }
            | Self::Vignette { .. }
            | Self::ScreenShake { .. }
            | Self::SpawnParticles { .. } => SystemReactionClass::Presentation,
            Self::PushTree { .. } => SystemReactionClass::OpensMenu,
            Self::PopTree
            | Self::Ask(_)
            | Self::CellWrite { .. }
            | Self::AppendText { .. }
            | Self::BackspaceText { .. }
            | Self::ClearText { .. }
            | Self::HostSession { .. }
            | Self::JoinSession { .. }
            | Self::ContinueRun { .. }
            | Self::NewRun { .. }
            | Self::DeleteRun { .. }
            | Self::SelectCharacter { .. }
            | Self::CreateCharacter { .. }
            | Self::DeleteCharacter { .. } => SystemReactionClass::MachineLocal,
            Self::LoadLevel { .. }
            | Self::RestartLevel { .. }
            | Self::ReturnToFrontend { .. }
            | Self::LeaveSession { .. }
            | Self::EndSession { .. }
            | Self::Checkpoint { .. }
            | Self::SaveRun { .. }
            | Self::SetSentiment { .. }
            | Self::AdjustSentiment { .. }
            | Self::SetFriendlyFire { .. }
            | Self::SetGhostAudio(_)
            | Self::SetSkyControl(_)
            | Self::PlaySkyControl(_) => SystemReactionClass::HostConsequence,
            Self::SetState { .. } => SystemReactionClass::SlotWrite,
        }
    }
}

#[cfg(test)]
mod kind_tests {
    use super::*;

    // Drift guard: the foundation name list the script compiler reads is
    // exactly `SystemReactionKind::ALL`, in order.
    #[test]
    fn foundation_system_reaction_names_match_every_kind() {
        let names: Vec<_> = SystemReactionKind::ALL
            .iter()
            .map(|kind| kind.primitive_name())
            .collect();
        assert_eq!(names, postretro_foundation::SYSTEM_REACTION_PRIMITIVES);
    }
}

#[cfg(test)]
mod audience_tests {
    use super::*;
    fn commands(in_the_world: bool, audience: Option<Audience>) -> Vec<SystemReactionCommand> {
        if in_the_world {
            vec![
                SystemReactionCommand::PlaySound {
                    audience,
                    sound: "beep".into(),
                    bus: None,
                    at: None,
                },
                SystemReactionCommand::SpawnParticles {
                    audience,
                    effect: "sparks".into(),
                    at: ThrowSite::Point {
                        point: glam::Vec3::ONE,
                        normal: glam::Vec3::ZERO,
                        direction: glam::Vec3::ZERO,
                    },
                },
            ]
        } else {
            vec![
                SystemReactionCommand::FlashScreen {
                    audience,
                    color: [1.0; 4],
                    duration_ms: 100.0,
                },
                SystemReactionCommand::PushTree {
                    audience,
                    tree: "shop".into(),
                    on_commit: None,
                    commit_target: None,
                    by_event: true,
                },
            ]
        }
    }

    #[test]
    fn presentation_audience_resolution_matches_every_origin_subject_row() {
        use Audience::*;
        let trigger = |player| {
            FireOrigin::HostOnly(FireSubject::Trigger {
                player,
                trigger: EntityId::from_raw(7),
                occupants: vec![Seat(0), Seat(2)],
            })
        };
        let event = |player| FireOrigin::HostOnly(FireSubject::PlayerEvent { player });
        let seam = |player: Option<Seat>| {
            FireOrigin::HostOnly(FireSubject::Seam {
                players: vec![player],
                seam: EntityId::from_raw(9),
            })
        };
        let door = |seats: &[u16]| {
            FireOrigin::HostOnly(FireSubject::Seam {
                players: seats.iter().map(|&seat| Some(Seat(seat))).collect(),
                seam: EntityId::from_raw(9),
            })
        };
        let none = FireOrigin::HostOnly(FireSubject::None);
        let departed =
            |sounds_everywhere| FireOrigin::HostOnly(FireSubject::Departed { sounds_everywhere });
        let every = FireOrigin::EveryMachine(MachineSource::HostMirrored);
        let rows = [
            (every.clone(), None, false, Recipients::Local),
            (every.clone(), Some(Everyone), true, Recipients::Local),
            (every.clone(), Some(Activators), true, Recipients::Skip),
            (every.clone(), Some(Trigger), false, Recipients::Skip),
            (every.clone(), Some(Player), false, Recipients::Skip),
            (trigger(Some(Seat(2))), None, true, Recipients::Everyone),
            (
                trigger(Some(Seat(2))),
                None,
                false,
                Recipients::Seats(vec![Seat(2)]),
            ),
            (trigger(None), None, false, Recipients::Seats(vec![])),
            (
                trigger(Some(Seat(2))),
                Some(Activators),
                true,
                Recipients::Seats(vec![Seat(2)]),
            ),
            (
                trigger(None),
                Some(Activators),
                true,
                Recipients::Seats(vec![]),
            ),
            (
                trigger(None),
                Some(Trigger),
                false,
                Recipients::Seats(vec![Seat(0), Seat(2)]),
            ),
            (trigger(None), Some(Player), false, Recipients::Skip),
            // A seam arrival routes as a teleport does: to the arriving
            // player, with an unseated pawn presenting locally.
            (seam(Some(Seat(1))), None, true, Recipients::Everyone),
            (
                seam(Some(Seat(1))),
                None,
                false,
                Recipients::Seats(vec![Seat(1)]),
            ),
            (seam(None), None, false, Recipients::Local),
            (
                seam(Some(Seat(1))),
                Some(Activators),
                false,
                Recipients::Seats(vec![Seat(1)]),
            ),
            (seam(None), Some(Trigger), false, Recipients::Skip),
            // A door's event goes to everyone in the seam, and to nobody's
            // screen once it is empty.
            (door(&[1, 2]), None, true, Recipients::Everyone),
            (
                door(&[1, 2]),
                None,
                false,
                Recipients::Seats(vec![Seat(1), Seat(2)]),
            ),
            (
                door(&[1, 2]),
                Some(Activators),
                true,
                Recipients::Seats(vec![Seat(1), Seat(2)]),
            ),
            (door(&[]), None, false, Recipients::Seats(vec![])),
            (door(&[]), None, true, Recipients::Everyone),
            (
                event(Some(Seat(3))),
                None,
                true,
                Recipients::Seats(vec![Seat(3)]),
            ),
            (
                event(Some(Seat(3))),
                Some(Player),
                false,
                Recipients::Seats(vec![Seat(3)]),
            ),
            (event(None), None, true, Recipients::Local),
            (event(None), Some(Player), false, Recipients::Local),
            (event(None), Some(Activators), false, Recipients::Skip),
            (event(None), Some(Trigger), false, Recipients::Skip),
            (none.clone(), None, true, Recipients::Everyone),
            (none.clone(), None, false, Recipients::Local),
            (none.clone(), Some(Activators), true, Recipients::Skip),
            (none.clone(), Some(Trigger), true, Recipients::Skip),
            (none.clone(), Some(Player), true, Recipients::Skip),
            (none.clone(), Some(Everyone), false, Recipients::Everyone),
            (trigger(None), Some(Everyone), false, Recipients::Everyone),
            (event(None), Some(Everyone), true, Recipients::Everyone),
            (departed(true), None, true, Recipients::Everyone),
            (departed(true), None, false, Recipients::Seats(vec![])),
            (departed(false), None, true, Recipients::Seats(vec![])),
            (departed(false), Some(Everyone), false, Recipients::Everyone),
            (departed(false), Some(Player), true, Recipients::Skip),
            (FireOrigin::ClipMark, None, true, Recipients::Local),
            (FireOrigin::ClipMark, None, false, Recipients::Local),
            (
                FireOrigin::ClipMark,
                Some(Everyone),
                true,
                Recipients::Local,
            ),
            (FireOrigin::ClipMark, Some(Player), false, Recipients::Local),
            (
                FireOrigin::ClipMark,
                Some(Activators),
                true,
                Recipients::Local,
            ),
            (
                FireOrigin::ClipMark,
                Some(Trigger),
                false,
                Recipients::Local,
            ),
        ];
        for (origin, audience, in_the_world, expected) in rows {
            for command in commands(in_the_world, audience) {
                let queue = SystemCommandQueue::new();
                queue.replace_fire_context(SystemCommandFireContext {
                    origin: origin.clone(),
                    source: "row".into(),
                    ..Default::default()
                });
                queue.push(command.clone());
                let entries = queue.take_ordered();
                if expected == Recipients::Skip {
                    assert!(entries.is_empty(), "{origin:?} {audience:?}");
                } else {
                    let expected = (expected.clone(), command);
                    assert_eq!(entries, [expected], "{origin:?} {audience:?}");
                }
            }
        }
    }

    #[test]
    fn presentation_origin_does_not_route_other_classes_and_followups_clear_subject() {
        let queue = SystemCommandQueue::new();
        let origin = FireOrigin::HostOnly(FireSubject::PlayerEvent {
            player: Some(Seat(2)),
        });
        queue.replace_fire_context(SystemCommandFireContext {
            origin: origin.clone(),
            ..Default::default()
        });
        queue.push(SystemReactionCommand::PopTree);
        assert_eq!(queue.take(), [SystemReactionCommand::PopTree]);
        assert_eq!(origin.follow_up(), FireOrigin::HostOnly(FireSubject::None));
        assert_eq!(FireOrigin::ClipMark.follow_up(), FireOrigin::ClipMark);
        for source in [
            MachineSource::HostTimeline,
            MachineSource::HostMirrored,
            MachineSource::OwnState,
            MachineSource::Press,
        ] {
            assert_eq!(
                FireOrigin::EveryMachine(source).follow_up(),
                FireOrigin::EveryMachine(source)
            );
        }
    }
}
