// Behavior-statechart transition ordering, queued rows and turn gates.
// See: context/lib/entity_model.md §7c

use postretro_entities::EntityId;
use postretro_entities::components::brain::BrainComponent;
use postretro_foundation::{BehaviorGraphEnvelope, IrValue, eval_value};

use super::availability::{activity_available, initial_descent_available};
use crate::brain_programs::{BoundLayer, BrainEntityPrograms, RowLead};
use crate::brain_scope::{BrainScope, ScopeRelativeValues};
use crate::clip_clock;

/// Test wrapper over [`select_transitions`]: whether the pass entered an
/// activity, with the brain's acquired target standing in for the target
/// compute selects this tick.
#[cfg(test)]
pub(crate) fn select_transition_path(
    bound: &BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &mut BrainComponent,
) -> bool {
    let target = brain.acquired_target;
    select_transitions(bound, scope, brain, target).transitioned
}

/// What one transition pass did: whether it entered an activity, and the
/// attack the active path's first waiting queued row asks a turn for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TransitionPass {
    pub(crate) transitioned: bool,
    /// The attack index of the first queued row, in path and row order, whose
    /// `when`, range and cooldown pass while its turn is not yet held. Only a
    /// level the pass left standing requests: a row winning at the
    /// candidate's own level leaves the rest it waited in.
    pub(crate) queued: Option<u16>,
}

/// Evaluate each active envelope outer-to-inner. At a level, `"*"` rows run
/// before the active activity's own rows. A winning edge seats its target and
/// complete initial descent immediately, then ends this pass so an entered
/// node cannot evaluate its own row until the following tick. A level whose
/// active activity is unavailable, with no enabled row, reseats the root's
/// initial descent and queues nothing, unless an enabled row only waits out a
/// flinch.
///
/// The pass also reports the queued request the standing path makes. Compute
/// hands that request to arbitration: the row walk is the one place that
/// already knows the path, its rows and their guards, so the request and the
/// row gate read one evaluation and never disagree. While a flinch plays, a
/// row into an attack waits; one entered would draw over it and attack at
/// once. `target` is the target
/// selected this tick, against which a hold's release row reads its turn.
pub(crate) fn select_transitions(
    bound: &BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &mut BrainComponent,
    target: Option<EntityId>,
) -> TransitionPass {
    let mut queued = None;
    let flinch = brain.clip_clock.flinch.is_some().then(|| FlinchGate {
        live_mark: crate::attack_turns::path_mark(brain),
    });
    let mut envelope_index = 0;
    for depth in 0..brain.active_depth() {
        let Some(activity_index) = brain.active_activity_index(depth) else {
            return TransitionPass::default();
        };
        let Some(envelope) = brain.envelope_at_depth(depth) else {
            return TransitionPass::default();
        };
        let Some(bound_envelope) = bound.envelope(envelope_index) else {
            return TransitionPass::default();
        };
        let Some((current_name, current)) = envelope.activities.iter().nth(activity_index) else {
            return TransitionPass::default();
        };
        let Some(bound_activity) = bound_envelope.activities.get(activity_index) else {
            return TransitionPass::default();
        };
        scope.repoint_scope_relative(ScopeRelativeValues {
            time_in_activity_ms: brain.activity_timer(depth).unwrap_or(0.0),
            attacks_fired_in_activity: brain.activity_attack_count(depth).unwrap_or(0),
            attacks_held_in_activity: brain.activity_held_count(depth).unwrap_or(0),
            activity_roll: brain.activity_roll(depth).unwrap_or(0.0),
            damage_in_activity: brain.damage_in_activity(depth).unwrap_or(0.0),
        });

        let wildcard = envelope
            .transitions
            .get("*")
            .map(Vec::as_slice)
            .unwrap_or_default();
        let local = envelope
            .transitions
            .get(current_name)
            .map(Vec::as_slice)
            .unwrap_or_default();
        // A `"*"` row into the pose the enemy already holds is skipped like a
        // row to the current activity; the level's own rows between a rest
        // and its holds still pass. A release row also waits out the pose's
        // drawn release time and its turn on the current target, a queued
        // row its attack's turn, and a release's own rows its moment. Neither
        // a release row's waits nor a moment holds an unavailable activity.
        // An attack or mark around a staggered activity does nothing until the
        // enemy leaves, so losing it turns no one out.
        let inert = brain.stagger_depth().is_some_and(|stagger| depth < stagger);
        let unavailable = !inert && !activity_available(bound, current);
        let wildcard_rows = RowSelection {
            bound,
            leaving_unavailable: unavailable,
            envelope,
            current_name,
            current_pose: current.pose.as_deref(),
            release_due: brain.hold_release_due(depth),
            moment_resolved: brain.clip_clock.release_resolved,
            flinch,
            turns: TurnGate {
                brain: &*brain,
                target,
            },
        };
        let local_rows = RowSelection {
            current_pose: None,
            ..wildcard_rows
        };
        // A flinch over a release or recover closes the activity's own rows
        // (its `ms` no longer holds it, and it never reaches its recover):
        // once the reaction plays out, the flinch route is taken instead. The
        // level's `"*"` rows, like every ancestor's, still leave at once.
        let flinching = current.flinch_to.is_some() && flinch.is_some();
        let mut level_queued = None;
        let mut attack_waits = false;
        if let Some(target) = first_enabled_target(
            wildcard,
            (&bound_envelope.wildcard, &bound_envelope.wildcard_leads),
            wildcard_rows,
            scope,
            &mut level_queued,
            &mut attack_waits,
        )
        .or_else(|| {
            if flinching && !unavailable {
                current
                    .flinch_to
                    .as_deref()
                    .filter(|_| clip_clock::flinch_due(&brain.clip_clock))
            } else {
                first_enabled_target(
                    local,
                    (&bound_activity.rows, &bound_activity.leads),
                    local_rows,
                    scope,
                    &mut level_queued,
                    &mut attack_waits,
                )
            }
        }) && let Some(target_index) = envelope.activities.keys().position(|name| name == target)
        {
            return TransitionPass {
                transitioned: brain.enter_activity_at(depth, target_index),
                queued,
            };
        }
        if unavailable && !attack_waits {
            return TransitionPass {
                transitioned: brain.reseat_to_initial(),
                queued: None,
            };
        }
        queued = queued.or(level_queued);

        // AC18 makes this unambiguous: a composite has at most one stateful
        // layer, while any number of selectors remain orthogonal/stateless.
        let Some(child) = bound_activity.layers.iter().find_map(|layer| match layer {
            BoundLayer::Graph(index) => Some(*index),
            BoundLayer::Selector(_) => None,
        }) else {
            return TransitionPass {
                transitioned: false,
                queued,
            };
        };
        envelope_index = child;
    }
    TransitionPass {
        transitioned: false,
        queued,
    }
}

/// What one level's row walk needs about the activity active there.
#[derive(Clone, Copy)]
struct RowSelection<'e> {
    bound: &'e BrainEntityPrograms,
    leaving_unavailable: bool,
    envelope: &'e BehaviorGraphEnvelope,
    current_name: &'e str,
    /// Skip rows into this pose: set for the `"*"` rows only.
    current_pose: Option<&'e str>,
    /// The current activity has lasted its drawn release time.
    release_due: bool,
    /// The current release's moment resolved, or its clip played one pass,
    /// on an earlier evaluation: its `afterMoment` rows may pass.
    moment_resolved: bool,
    /// Set while a flinch plays: a row into an attack waits it out.
    flinch: Option<FlinchGate>,
    turns: TurnGate<'e>,
}

/// What a flinch reads of the path the rows leave.
#[derive(Clone, Copy)]
struct FlinchGate {
    /// The attack marked on the active path.
    live_mark: Option<u16>,
}

impl RowSelection<'_> {
    /// A row the walk passes over without evaluating its guard: one whose
    /// target's initial descent or queued attack is unavailable, one to the
    /// current activity, one into the pose being skipped, a hold's release
    /// row before its time or without its turn on the current target, or a
    /// release's own row before its moment. Those last two gates do not
    /// apply while leaving an unavailable activity.
    fn skips(&self, row: &postretro_foundation::GuardedRow) -> bool {
        if !self
            .envelope
            .activities
            .get(&row.to)
            .is_some_and(|activity| initial_descent_available(self.bound, activity))
            || row
                .queue
                .as_deref()
                .is_some_and(|name| !self.bound.attack_available(name))
        {
            return true;
        }
        if row.to == self.current_name {
            return true;
        }
        if !self.leaving_unavailable
            && row.release_after.is_some()
            && !(self.release_due && self.turns.release_held(self.envelope, &row.to))
        {
            return true;
        }
        if !self.leaving_unavailable && row.after_moment && !self.moment_resolved {
            return true;
        }
        self.current_pose.is_some_and(|pose| {
            self.envelope
                .activities
                .get(&row.to)
                .is_some_and(|target| target.pose.as_deref() == Some(pose))
        })
    }
}

/// The engine's turn gates on a level's rows, a queued row's (`queue`) and a
/// hold's release row's (`releaseAfter`), read from the brain as this tick's
/// evaluation sees it: its turns as the previous tick's arbitration left them
/// (what `attackTurnHeld` reads), its cooldowns already ticked for this tick,
/// the target distance guards read, and the target selected now.
#[derive(Clone, Copy)]
struct TurnGate<'e> {
    brain: &'e BrainComponent,
    target: Option<EntityId>,
}

/// Where a queued row stands before its `when` is read.
enum QueueState {
    /// Out of range or cooling down: the row neither passes nor requests.
    Closed,
    /// Open, no turn granted to its request: on its `when` the row requests
    /// that turn. A turn a burst carried in from the strike, under no mark on
    /// the path naming it, reads so too: no request is made while it holds,
    /// and it ends with the burst.
    Waiting(u16),
    /// Open with its turn granted on the previous tick, held under the path's
    /// own mark for that attack, or no queue at all: the row passes on its
    /// `when`.
    Open,
}

impl TurnGate<'_> {
    fn state(&self, bound: &BrainEntityPrograms, attack: &str, scope: &BrainScope) -> QueueState {
        let graph = &self.brain.graph;
        let (Some(index), Some(params)) = (
            crate::attack_turns::attack_index(graph, attack),
            graph.attacks.get(attack),
        ) else {
            return QueueState::Closed;
        };
        // The attack's own cooldown, never the path's `attackCooldownMs`.
        let cooling = self
            .brain
            .attack_cooldown_remaining_ms
            .get(attack)
            .is_some_and(|remaining| *remaining > 0.0);
        // How far out the row waits in line (`queueRange`, else the reach); the
        // attack itself still hits only within its reach. A strike's is
        // measured as it sweeps, so a target overhead is out of range.
        let line = match bound.strike_attacks().get(attack) {
            Some(strike) => Some((scope.target_reach(), strike.queue_range)),
            None => params
                .queue_distance()
                .map(|range| (scope.target_distance(), range)),
        };
        let out_of_range =
            line.is_some_and(|(distance, range)| distance.is_none_or(|distance| distance > range));
        if cooling || out_of_range {
            QueueState::Closed
        } else if self.granted_last_tick(index) || self.held_under_mark(index) {
            QueueState::Open
        } else {
            QueueState::Waiting(index)
        }
    }

    /// A rest's own grant lives one evaluation, as a mark's would: its row
    /// passes on a turn granted since the brain's previous decide, whatever its target
    /// (after a switch the hold is still entered, and its mark re-requests).
    /// An older turn opens the row only under the path's own mark for its
    /// attack ([`Self::held_under_mark`]). Without that mark it was carried in
    /// by a burst outlasting the strike's recover; were it to open the row,
    /// the hold's mark would keep it across the repeat: it would never end and
    /// refresh, and waiters would starve.
    fn granted_last_tick(&self, attack: u16) -> bool {
        let turns = &self.brain.attack_turns;
        turns.held().any(|turn| {
            turn.attack == attack
                && turn
                    .granted_tick
                    .saturating_add(u64::from(turns.decide_span.max(1)))
                    >= turns.seen_tick
        })
    }

    /// The turn of `attack` is held and the active path's own mark names it:
    /// an ancestor marked for the attack the stance strikes keeps that turn
    /// across the whole stance by design (no turn time limit), and no new
    /// grant comes while it holds, so its rest's row opens on it at any age.
    fn held_under_mark(&self, attack: u16) -> bool {
        crate::attack_turns::path_mark(self.brain) == Some(attack)
            && self.brain.attack_turns.holds_attack(attack)
    }

    /// Whether the enemy holds the turn of the attack marked on `release`
    /// against the target selected now; true when `release` is unmarked. On
    /// a switch tick the hold's turn still reads held on the old target until
    /// arbitration ends it, and a release entered on it would whiff.
    fn release_held(&self, envelope: &BehaviorGraphEnvelope, release: &str) -> bool {
        let Some(attack) = envelope
            .activities
            .get(release)
            .and_then(|activity| activity.attack_turn.as_deref())
        else {
            return true;
        };
        let Some(index) = crate::attack_turns::attack_index(&self.brain.graph, attack) else {
            return false;
        };
        self.target.is_some_and(|target| {
            self.brain
                .attack_turns
                .held()
                .any(|turn| turn.attack == index && turn.target == target)
        })
    }
}

/// The first row, in order, the walk takes. A queued row whose gates and
/// `when` pass while its turn is not held is passed over, and the first such
/// row's attack is left in `queued` as this level's request. A row a flinch
/// holds is passed over as one on cooldown is, requesting nothing; one whose
/// `when` would have taken the enemy out of an unavailable activity sets
/// `attack_waits`, so the enemy waits there for it.
fn first_enabled_target<'a>(
    rows: &'a [postretro_foundation::GuardedRow],
    (programs, leads): (
        &'a [Option<postretro_foundation::BoundProgram<BrainScope>>],
        &'a [RowLead],
    ),
    selection: RowSelection<'_>,
    scope: &BrainScope,
    queued: &mut Option<u16>,
    attack_waits: &mut bool,
) -> Option<&'a str> {
    let passes = |program: &Option<postretro_foundation::BoundProgram<BrainScope>>| {
        program
            .as_ref()
            .is_some_and(|program| eval_value(program, scope) == IrValue::Bool(true))
    };
    rows.iter()
        .zip(programs.iter().zip(leads))
        .filter(|(row, _)| !selection.skips(row))
        .find(|(row, (program, lead))| {
            if selection
                .flinch
                .is_some_and(|flinch| lead.waits(flinch.live_mark))
            {
                *attack_waits |= selection.leaving_unavailable && passes(program);
                return false;
            }
            let gate = match row.queue.as_deref() {
                None => QueueState::Open,
                Some(attack) => selection.turns.state(selection.bound, attack, scope),
            };
            if matches!(gate, QueueState::Closed) {
                return false;
            }
            let enabled = passes(program);
            match gate {
                QueueState::Waiting(attack) => {
                    if enabled {
                        queued.get_or_insert(attack);
                    }
                    false
                }
                _ => enabled,
            }
        })
        .map(|(row, _)| row.to.as_str())
}
