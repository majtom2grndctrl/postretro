// Cross-entry checks on an author layer: a tap past a hold, the guarded
// commands, and conflicts. Each returns its findings as values, so the same
// checks run on the final layer (warned) and on the layer an override replaced
// (traced at info, only where the final layer lacks the finding).
// See: context/lib/input.md §2 · context/lib/player_options.md §6

use std::collections::HashMap;
use std::fmt::{self, Display};

use super::binding_table::{
    AuthorLayer, BindingOrigin, EffectiveTable, GUARDED, PlayerLayer, swapped_command,
};
use super::commands::Command;
use super::input_names::{DeviceClass, input_name};
use super::relevance::RelevanceFacts;
use super::types::{ActivatorKind, PhysicalInput};

/// One finding of a cross-entry check, as a value.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Finding {
    /// `tap`'s tap on `input` outlasts the hold `hold` sets there; `tap`
    /// falls back on `class`.
    TapPastHold {
        tap: Command,
        hold: Command,
        class: DeviceClass,
        input: PhysicalInput,
        tap_max: f32,
        hold_min: f32,
    },
    /// `entry`, a guarded command's own entry, leaves `guarded` unbound on
    /// `class`; the entry falls back there. They differ only under the
    /// confirm/cancel swap.
    GuardLeftUnbound {
        entry: Command,
        guarded: Command,
        class: DeviceClass,
        swap: bool,
    },
    /// `authored` holds `input`, the engine default `guarded` needs on
    /// `class`; `authored` is unbound on it.
    GuardDefaultTaken {
        authored: Command,
        guarded: Command,
        class: DeviceClass,
        input: PhysicalInput,
        swap: bool,
    },
    /// `loser` on `input` conflicts with `winner` and is unbound there.
    Collision {
        loser: Command,
        winner: Command,
        class: DeviceClass,
        input: PhysicalInput,
    },
}

/// What makes two findings the same: their kind, the commands party to them,
/// the device class, and the input.
#[derive(Debug, PartialEq)]
struct FindingKey {
    kind: FindingKind,
    commands: Vec<Command>,
    class: DeviceClass,
    input: Option<PhysicalInput>,
}

/// [`Finding`]'s variant, without its fields.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FindingKind {
    TapPastHold,
    GuardLeftUnbound,
    GuardDefaultTaken,
    Collision,
}

/// Each command listed more than once, mapped to the positions of its first
/// copy and of the copy that applies. A trace names such a command as the
/// replaced first copy, which is the one the first-copies layer holds.
pub(super) type ReplacedCopies = HashMap<Command, (usize, usize)>;

struct Named<'a> {
    command: Command,
    replaced: &'a ReplacedCopies,
}

impl Display for Named<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id = self.command.id();
        match self.replaced.get(&self.command) {
            None => write!(f, "`{id}`"),
            Some((first, by)) => write!(f, "`{id}` (entry {first}, replaced by entry {by})"),
        }
    }
}

fn swap_note(swap: bool) -> &'static str {
    if swap {
        " with the confirm/cancel swap on"
    } else {
        ""
    }
}

fn name_of(input: PhysicalInput) -> &'static str {
    input_name(input).unwrap_or("?")
}

impl Finding {
    fn key(&self) -> FindingKey {
        let (kind, mut commands, class, input) = match *self {
            Self::TapPastHold {
                tap,
                hold,
                class,
                input,
                ..
            } => (
                FindingKind::TapPastHold,
                vec![tap, hold],
                class,
                Some(input),
            ),
            Self::GuardLeftUnbound { entry, class, .. } => {
                (FindingKind::GuardLeftUnbound, vec![entry], class, None)
            }
            Self::GuardDefaultTaken {
                authored,
                guarded,
                class,
                input,
                ..
            } => (
                FindingKind::GuardDefaultTaken,
                vec![authored, guarded],
                class,
                Some(input),
            ),
            Self::Collision {
                loser,
                winner,
                class,
                input,
            } => (
                FindingKind::Collision,
                vec![loser, winner],
                class,
                Some(input),
            ),
        };
        commands.sort();
        commands.dedup();
        FindingKey {
            kind,
            commands,
            class,
            input,
        }
    }

    /// Log a finding of the layer that applies, with what it changed.
    pub(super) fn warn(&self) {
        match *self {
            Self::TapPastHold {
                tap,
                class,
                input,
                tap_max,
                hold_min,
                ..
            } => log::warn!(
                "[Input] input block: `{}` on {} taps `{}` for up to {tap_max}s, past the \
                 {hold_min}s hold on that input; using the engine default there",
                tap.id(),
                class.manifest_key(),
                name_of(input)
            ),
            Self::GuardLeftUnbound {
                entry, class, swap, ..
            } => log::warn!(
                "[Input] input block leaves `{}` unbound on {}{}; using the engine default there",
                entry.id(),
                class.manifest_key(),
                swap_note(swap)
            ),
            Self::GuardDefaultTaken {
                authored,
                guarded,
                class,
                input,
                swap,
            } => log::warn!(
                "[Input] input block: `{}` on `{}` would leave `{}` unbound on {}{}; `{}` is \
                 unbound there",
                authored.id(),
                name_of(input),
                guarded.id(),
                class.manifest_key(),
                swap_note(swap),
                authored.id()
            ),
            Self::Collision {
                loser,
                winner,
                input,
                ..
            } => log::warn!(
                "[Input] input block: `{}` on `{}` conflicts with `{}`; `{}` is unbound there",
                loser.id(),
                name_of(input),
                winner.id(),
                loser.id()
            ),
        }
    }

    /// Log a finding of the layer the first copies form, which an override
    /// replaced: at info, naming any replaced copy party to it, and without a
    /// consequence, since nothing it describes applies.
    pub(super) fn trace(&self, replaced: &ReplacedCopies) {
        let named = |command| Named { command, replaced };
        let prefix = "[Input] input block, before its overrides:";
        match *self {
            Self::TapPastHold {
                tap,
                hold,
                class,
                input,
                tap_max,
                hold_min,
            } => log::info!(
                "{prefix} {} on {} taps `{}` for up to {tap_max}s, past the {hold_min}s hold {} \
                 sets on it",
                named(tap),
                class.manifest_key(),
                name_of(input),
                named(hold)
            ),
            Self::GuardLeftUnbound {
                entry,
                guarded,
                class,
                swap,
            } => log::info!(
                "{prefix} {} leaves `{}` with no binding on {}{}",
                named(entry),
                guarded.id(),
                class.manifest_key(),
                swap_note(swap)
            ),
            Self::GuardDefaultTaken {
                authored,
                guarded,
                class,
                input,
                swap,
            } => log::info!(
                "{prefix} {} on `{}` takes the input `{}` needs on {}{}",
                named(authored),
                name_of(input),
                guarded.id(),
                class.manifest_key(),
                swap_note(swap)
            ),
            Self::Collision {
                loser,
                winner,
                input,
                ..
            } => log::info!(
                "{prefix} {} on `{}` conflicts with {}",
                named(loser),
                name_of(input),
                named(winner)
            ),
        }
    }
}

/// Trace each base finding the final layer lacks. A finding both layers share
/// was already warned, so it is not repeated.
pub(super) fn trace_base_findings(
    base: &[Finding],
    applied: &[Finding],
    replaced: &ReplacedCopies,
) {
    let applied: Vec<FindingKey> = applied.iter().map(Finding::key).collect();
    let mut traced: Vec<FindingKey> = Vec::new();
    for finding in base {
        let key = finding.key();
        if applied.contains(&key) || traced.contains(&key) {
            continue;
        }
        finding.trace(replaced);
        traced.push(key);
    }
}

/// Run every cross-entry check on `layer`, applying their fallbacks, and
/// return what they found. `fell_back` holds the commands whose own entries
/// were diagnosed on a class, and grows with each fallback here.
pub(super) fn check_layer(
    layer: &mut AuthorLayer,
    fell_back: &mut Vec<(Command, DeviceClass)>,
) -> Vec<Finding> {
    let mut findings = diagnose_tap_past_hold(layer, fell_back);
    diagnose_guard(layer, fell_back, &mut findings);
    findings.extend(report_collisions(layer, fell_back));
    findings
}

/// A tap's max above a hold's min on the same input would let a release
/// between them fire the tap after the hold was due. The tap's command falls
/// back on that class.
fn diagnose_tap_past_hold(
    layer: &mut AuthorLayer,
    fell_back: &mut Vec<(Command, DeviceClass)>,
) -> Vec<Finding> {
    // The shortest hold per input and class, and the command that sets it.
    let mut holds: HashMap<(PhysicalInput, DeviceClass), (f32, Command)> = HashMap::new();
    for ((command, class), bindings) in &layer.defaults {
        for binding in bindings {
            if binding.activator.kind != ActivatorKind::Hold {
                continue;
            }
            let threshold = binding.activator.threshold;
            let shortest = holds
                .entry((binding.input, *class))
                .or_insert((threshold, *command));
            // Ties go to the earlier command, so the owner named does not
            // depend on map order.
            if (threshold, *command) < *shortest {
                *shortest = (threshold, *command);
            }
        }
    }
    // Each finding under the (tap command, class) it sends to the default.
    let mut found: Vec<((Command, DeviceClass), Finding)> = layer
        .defaults
        .iter()
        .flat_map(|((command, class), bindings)| {
            bindings.iter().filter_map(|binding| {
                let (hold_min, hold) = *holds.get(&(binding.input, *class))?;
                (binding.activator.kind == ActivatorKind::Tap
                    && binding.activator.threshold > hold_min)
                    .then_some((
                        (*command, *class),
                        Finding::TapPastHold {
                            tap: *command,
                            hold,
                            class: *class,
                            input: binding.input,
                            tap_max: binding.activator.threshold,
                            hold_min,
                        },
                    ))
            })
        })
        .collect();
    // Map order is arbitrary; report in a stable one.
    found.sort_by_key(|(owner, _)| *owner);
    for (owner, _) in &found {
        layer.defaults.remove(owner);
        fell_back.push(*owner);
    }
    found.into_iter().map(|(_, finding)| finding).collect()
}

/// Author defaults must leave confirm, cancel, and menu bound on each class,
/// with the player's confirm/cancel swap off and on. A guarded command its own
/// entry leaves unbound falls back to the engine default there. An engine
/// default an author binding takes — `use` on `start`, which menu needs in
/// gameplay — stays with the guarded command, and that author binding is
/// unbound on the input, as the later of two conflicting entries is. Author
/// outranks engine in a collision, so without this a mod could leave a pad
/// with no way to pause. The swap is a player option, so both states are
/// checked: `nav_cancel` on `start` shares menu's button with the swap off but
/// drives confirm with it on, and confirm and menu conflict.
fn diagnose_guard(
    layer: &mut AuthorLayer,
    fell_back: &mut Vec<(Command, DeviceClass)>,
    findings: &mut Vec<Finding>,
) {
    // Every pass that runs again removed an author entry or binding, so the
    // loop ends. A fallback or a drop can break another guarded command, which
    // the next pass sees.
    loop {
        let mut changed = false;
        for swap in [false, true] {
            changed |= diagnose_guard_once(layer, fell_back, swap, findings);
        }
        if !changed {
            break;
        }
    }
}

/// One guard pass over the validation table for one swap state. Returns
/// whether it changed the layer.
fn diagnose_guard_once(
    layer: &mut AuthorLayer,
    fell_back: &mut Vec<(Command, DeviceClass)>,
    swap: bool,
    findings: &mut Vec<Finding>,
) -> bool {
    // The table names commands after the swap; the layer stores them before.
    let stored = |command: Command, class: DeviceClass| swapped_command(command, class, swap);
    let table = validation_table(layer, swap);
    let mut changed = false;
    for (command, class) in table.guard_violations() {
        debug_assert!(GUARDED.contains(&command));
        // Named after the entry the author wrote: with the swap on, cancel's
        // entry is what leaves confirm unbound, and the reverse.
        let entry = stored(command, class);
        if layer.defaults.remove(&(entry, class)).is_some() {
            findings.push(Finding::GuardLeftUnbound {
                entry,
                guarded: command,
                class,
                swap,
            });
            fell_back.push((entry, class));
            changed = true;
            continue;
        }
        for (lost, holder) in table.suppressed() {
            let takes_guarded_default = lost.command == command
                && lost.class == class
                && lost.origin == BindingOrigin::Engine
                && holder.origin == BindingOrigin::Author;
            if !takes_guarded_default {
                continue;
            }
            let authored = stored(holder.command, holder.class);
            let Some(list) = layer.defaults.get_mut(&(authored, holder.class)) else {
                continue;
            };
            let before = list.len();
            list.retain(|binding| binding.input != holder.input);
            if list.len() != before {
                findings.push(Finding::GuardDefaultTaken {
                    authored,
                    guarded: command,
                    class,
                    input: holder.input,
                    swap,
                });
                changed = true;
            }
        }
    }
    changed
}

/// Author entries a conflict unbound (the later one in manifest order loses)
/// and diagnosed commands whose engine fallback collides. Read-only.
fn report_collisions(layer: &AuthorLayer, fell_back: &[(Command, DeviceClass)]) -> Vec<Finding> {
    let table = validation_table(layer, false);
    table
        .suppressed()
        .iter()
        .filter(|(loser, _)| {
            loser.origin == BindingOrigin::Author
                || fell_back.contains(&(loser.command, loser.class))
        })
        .map(|(loser, winner)| Finding::Collision {
            loser: loser.command,
            winner: winner.command,
            class: loser.class,
            input: loser.input,
        })
        .collect()
}

/// The table validation checks against: every data-driven command relevant,
/// so a conflict is reported whatever the registry holds. Conflicts are
/// reported with the swap off; the guard checks both states.
fn validation_table(layer: &AuthorLayer, swap: bool) -> EffectiveTable {
    EffectiveTable::build(layer, &PlayerLayer::default(), RelevanceFacts::EVERY, swap)
}
