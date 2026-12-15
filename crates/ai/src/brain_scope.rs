// Runtime `BindingScope` for behavior-graph transition guards: the live brain
// namespace guards bind against at spawn and read on each decide.
// See: context/lib/scripting.md §11 (IR substrate — pluggable scope abstraction)

// The scope pairs the fixed `@brain.*` facts the engine computes each tick with
// the `@state.*` per-entity leaves impact policies write, so an authored guard
// reads both through one namespace. It lives in the AI policy crate, beside the
// AI tick, because it names entity components — `postretro-foundation`, which
// owns the name table and the declaration-time twin (`BrainValidationScope`),
// cannot.
// Both scopes resolve names through `resolve_brain_input`, so they cannot
// disagree about which names exist or what they project to.
//
// Read-only: guards consume state, they never write it. `resolve_output`
// returns `None` for every name; `write` is unreachable.

use std::cell::RefCell;

use crate::attack_turns::AttackTurnRead;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{EntityId, EntityRegistry, EntityStateComponent};
use postretro_foundation::{
    BRAIN_INPUTS, BRAIN_NO_TARGET_DISTANCE, BindingScope, BrainInputRef, IrType, IrValue,
    ResolvedInput, ResolvedOutput, resolve_brain_input,
};

/// The engine-computed facts for one enemy's guard evaluation this tick.
///
/// These are the values the AI tick already derives before evaluating a brain —
/// target selection, the decide schedule, and the brain's own timers — handed to
/// [`BrainScope::refresh`] rather than re-derived inside it. Health is not here
/// because it is read straight from the registry during refresh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BrainFacts {
    /// Selected target identity, XZ distance, and transform-snapshot position,
    /// or `None` when this enemy has no target.
    ///
    /// One binding feeds every target-side input: `@brain.hasTarget` is its
    /// presence, `@brain.targetDistance` its distance (or
    /// [`BRAIN_NO_TARGET_DISTANCE`]), and the target health facts resolve its
    /// entity. They therefore cannot disagree about whether a target exists.
    pub target: Option<(EntityId, f32, glam::Vec3)>,
    /// Milliseconds remaining on the attack cooldown.
    pub attack_cooldown_ms: f32,
    /// Milliseconds since this enemy last took damage. A fresh never-hit brain
    /// retains the shared sentinel rather than reading as a recent hit.
    pub time_since_damage_ms: f32,
    /// Milliseconds since the selected target was last visible. A fresh
    /// never-seen brain retains the shared sentinel rather than reading as a
    /// recent sighting.
    pub time_since_target_visible: f32,
    /// XZ distance from this enemy to the remembered last-known target
    /// position, or the shared sentinel while the brain has no memory.
    pub distance_to_last_known: f32,
    /// Signed XZ yaw in radians from this enemy's visual forward toward its
    /// most recent damage attacker. The damage chokepoint owns this host-only
    /// snapshot; guards gate it on recent damage plus source provenance.
    pub damage_bearing: f32,
    /// Whether the most recent damaging hit supplied a world-space source.
    /// This is false for contextless script damage even though its generic
    /// damage-recency timer still resets.
    pub damage_source_known: bool,
    /// `true` on a decide tick, where acquisition is checked; guards run only on
    /// decide ticks, so a guard always reads `true`.
    pub acquisition_due: bool,
    /// XZ distance from the enemy's current position to its spawn-time home
    /// anchor. Computed by the AI tick every tick, decide or not, independently
    /// of target selection and decide ticks.
    pub distance_from_anchor: f32,
    /// Whether the selected target's faction differs from the evaluating
    /// enemy's. `false` without a selected target, following the target-side
    /// fact convention.
    pub target_hostile: bool,
    /// Whether the selected target is routeable by the nav floor's pathfinder.
    /// `false` without a target or when the map has no navmesh.
    pub target_reachable: bool,
    /// Whether the selected target is visible through the shared, debounced
    /// enemy-to-target sightline verdict. `false` without a selected target.
    pub target_visible: bool,
    /// Successful attack fires since the root activity was entered. The
    /// statechart evaluator re-points this scope-relative snapshot to each
    /// active depth before evaluating that envelope's rows.
    pub attacks_fired_in_activity: u32,
    /// Shots the near-path test held since the root activity was entered;
    /// re-pointed per depth like the fired count.
    pub attacks_held_in_activity: u32,
    /// Whether the enemy held any attack turn as of the previous tick.
    pub has_attack_turn: bool,
    /// Whether the animation the active path selects has played through.
    /// Entity-wide: one value for every level's guards.
    pub animation_done: bool,
    /// The highest awareness meter, 0 to 1, as this decide's acquisition
    /// check left it; 1 while the enemy has a target.
    pub awareness: f32,
}

/// A resolved read handle: an index into one of the scope's two snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrainInputHandle {
    /// Index into [`BRAIN_INPUTS`] and the fixed-slot snapshot.
    Fixed(usize),
    /// Index into the interned `@state.*` snapshot.
    State(usize),
    /// Index into the bound `@defense.*` reads of the brain's own layers.
    Defense(usize),
    /// Index into the interned named attack-turn reads.
    AttackTurn(usize),
    /// Index into the interned `@status.*` reads of the brain's own statuses.
    Status(usize),
    /// Equipment guards stay closed until canonical switch snapshots are wired.
    EquipmentUnavailable,
}

/// Values whose meaning changes with the activity level currently being
/// evaluated. New scope-relative facts append one field and one registration;
/// the per-level planner remains unchanged.
#[derive(Clone, Copy)]
pub(crate) struct ScopeRelativeValues {
    pub(crate) time_in_activity_ms: f32,
    pub(crate) attacks_fired_in_activity: u32,
    pub(crate) attacks_held_in_activity: u32,
    pub(crate) activity_roll: f32,
    pub(crate) damage_in_activity: f32,
}

#[derive(Clone, Copy)]
struct ScopeRelativeSlot {
    fixed_index: usize,
    project: fn(ScopeRelativeValues) -> IrValue,
}

const fn activity_timer(values: ScopeRelativeValues) -> IrValue {
    IrValue::Number(values.time_in_activity_ms)
}

const fn attacks_fired_in_activity(values: ScopeRelativeValues) -> IrValue {
    IrValue::Number(values.attacks_fired_in_activity as f32)
}

const fn attacks_held_in_activity(values: ScopeRelativeValues) -> IrValue {
    IrValue::Number(values.attacks_held_in_activity as f32)
}

const fn activity_roll(values: ScopeRelativeValues) -> IrValue {
    IrValue::Number(values.activity_roll)
}

const fn damage_in_activity(values: ScopeRelativeValues) -> IrValue {
    IrValue::Number(values.damage_in_activity)
}

// The evaluator only iterates registered fixed slots, so adding a
// scope-relative fact leaves its ordering algorithm unchanged and re-pointing
// stays allocation-free.
const SCOPE_RELATIVE_SLOTS: [ScopeRelativeSlot; 5] = [
    ScopeRelativeSlot {
        fixed_index: 2,
        project: activity_timer,
    },
    ScopeRelativeSlot {
        fixed_index: 13,
        project: attacks_fired_in_activity,
    },
    ScopeRelativeSlot {
        fixed_index: 22,
        project: activity_roll,
    },
    ScopeRelativeSlot {
        fixed_index: 23,
        project: damage_in_activity,
    },
    ScopeRelativeSlot {
        fixed_index: 25,
        project: attacks_held_in_activity,
    },
];

/// The live brain namespace an authored guard binds against once at spawn and
/// reads on each decide.
///
/// One instance is shared by every enemy: [`BrainScope::refresh`] repopulates
/// both snapshots for the enemy about to be evaluated (the `MovementScope`
/// precedent). The `@state.*` snapshot therefore holds the union of every field
/// name any bound guard mentions, and each refresh fills all of them from the
/// current enemy — an entity that never had a field reads it as `0.0`, matching
/// `EntityStateComponent`'s emergent-field contract.
#[derive(Debug)]
pub(crate) struct BrainScope {
    /// Slot `i` holds the value for `BRAIN_INPUTS[i]`.
    fixed: [IrValue; BRAIN_INPUTS.len()],
    /// Interned `@state.*` field names, appended at bind. Parallel to
    /// `state_values`; a name's position is its read handle for the life of
    /// every program bound against this scope.
    state_names: RefCell<Vec<String>>,
    /// The per-enemy snapshot of those fields. Grown only at bind, written by
    /// index at refresh — nothing here allocates once binding has settled.
    state_values: RefCell<Vec<f32>>,
    /// The brain entity's own layer reads, refreshed in place like state.
    defense: postretro_entities::components::defense_layers::DefenseReads,
    /// Interned `@attackTurnHeld.*` / `@attackTurnFree.*` reads, appended at
    /// bind. Parallel to `attack_turn_values`, refreshed per enemy.
    attack_turn_reads: RefCell<Vec<(String, AttackTurnRead)>>,
    attack_turn_values: RefCell<Vec<bool>>,
    /// Interned `@status.*` names, appended at bind; parallel to
    /// `status_values`, refreshed per enemy by name against the committed
    /// vocabulary, so a hot reload that reorders statuses keeps each read.
    status_names: RefCell<Vec<String>>,
    status_values: RefCell<Vec<bool>>,
    /// The enemy's selector choices this pass: recorded on a decide tick,
    /// recalled on the ticks between.
    selectors: SelectorTrack,
}

/// A selector layer of one activity: its `move` rows or its `offense` rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectorLayer {
    Move,
    Offense,
}

const DEPTHS: usize = postretro_foundation::MAX_BEHAVIOR_NESTING_DEPTH;
/// No choice recorded at this depth.
const UNSET: u16 = u16::MAX;
/// The layer was evaluated and no row matched.
const NO_ROW: u16 = u16::MAX - 1;

/// The selector rows one enemy's last decide chose, per active depth, on the
/// path it held then. Host-only and transient: the ticks between decides act
/// on these without evaluating a guard (`entity_model.md` §7c, decide ticks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SelectorChoices {
    path: [usize; DEPTHS],
    path_len: usize,
    rows: [[u16; 2]; DEPTHS],
    /// The attack a standing rest's first open queued row waited on.
    queued: Option<u16>,
    /// The AI tick of the decide that recorded these.
    tick: u64,
}

impl SelectorChoices {
    fn fresh(path: &[usize]) -> Self {
        let mut stored = [0; DEPTHS];
        let path_len = path.len().min(DEPTHS);
        stored[..path_len].copy_from_slice(&path[..path_len]);
        Self {
            path: stored,
            path_len,
            rows: [[UNSET; 2]; DEPTHS],
            queued: None,
            tick: 0,
        }
    }

    pub(crate) fn is_for(&self, path: &[usize]) -> bool {
        self.path[..self.path_len] == *path
    }

    pub(crate) fn queued(&self) -> Option<u16> {
        self.queued
    }

    /// The AI tick of the decide that recorded these.
    pub(crate) fn tick(&self) -> u64 {
        self.tick
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectorPass {
    /// Evaluate every selector reached, and record its row.
    Decide,
    /// Read the recorded rows; a layer with none is evaluated and recorded.
    Recall,
}

#[derive(Clone, Copy, Debug)]
struct SelectorTrack {
    pass: SelectorPass,
    choices: SelectorChoices,
}

impl Default for SelectorTrack {
    fn default() -> Self {
        Self {
            pass: SelectorPass::Decide,
            choices: SelectorChoices::fresh(&[]),
        }
    }
}

impl BrainScope {
    /// Start an enemy's decide pass on `path`: selectors evaluate and record.
    pub(crate) fn begin_decide(&mut self, path: &[usize]) {
        self.selectors = SelectorTrack {
            pass: SelectorPass::Decide,
            choices: SelectorChoices::fresh(path),
        };
    }

    /// Start an enemy's acting pass: selectors answer from `recalled` when it
    /// was recorded on `path`. Returns `false`, and starts a decide pass, when
    /// the path moved since (a reseat between decides).
    pub(crate) fn begin_recall(
        &mut self,
        recalled: Option<SelectorChoices>,
        path: &[usize],
    ) -> bool {
        match recalled.filter(|choices| choices.is_for(path)) {
            Some(choices) => {
                self.selectors = SelectorTrack {
                    pass: SelectorPass::Recall,
                    choices,
                };
                true
            }
            None => {
                self.begin_decide(path);
                false
            }
        }
    }

    /// The choices this pass recorded or recalled, kept for the ticks until
    /// the next decide.
    pub(crate) fn selector_choices(&self) -> SelectorChoices {
        self.selectors.choices
    }

    /// Close a decide on AI tick `tick`: its queued attack, kept for the
    /// ticks until the next.
    pub(crate) fn record_decide(&mut self, tick: u64, queued: Option<u16>) {
        self.selectors.choices.queued = queued;
        self.selectors.choices.tick = tick;
    }

    /// On an acting pass, the row recorded for `layer` at `depth`: `Some` of
    /// the row or of none. `None` means evaluate it.
    pub(crate) fn recalled_row(&self, depth: usize, layer: SelectorLayer) -> Option<Option<usize>> {
        if self.selectors.pass != SelectorPass::Recall || depth >= DEPTHS {
            return None;
        }
        match self.selectors.choices.rows[depth][layer as usize] {
            UNSET => None,
            NO_ROW => Some(None),
            row => Some(Some(usize::from(row))),
        }
    }

    /// Record the row `layer` chose at `depth`, or none.
    pub(crate) fn record_row(&mut self, depth: usize, layer: SelectorLayer, row: Option<usize>) {
        if depth < DEPTHS {
            self.selectors.choices.rows[depth][layer as usize] = row
                .and_then(|row| u16::try_from(row).ok())
                .filter(|&row| row < NO_ROW)
                .unwrap_or(NO_ROW);
        }
    }

    /// A scope with no live values, for declaration-time and spawn-time binds.
    ///
    /// Bind consults only names and types, so guards type-check against this
    /// before any enemy is evaluated. The fixed slots are type-correct zeros
    /// derived from [`BRAIN_INPUTS`], so an accidental read before the first
    /// [`BrainScope::refresh`] is still total.
    pub(crate) fn for_validation() -> Self {
        let mut fixed = [IrValue::Number(0.0); BRAIN_INPUTS.len()];
        for (slot, (_, ir_type)) in fixed.iter_mut().zip(BRAIN_INPUTS.iter()) {
            *slot = ir_type.zero();
        }
        Self {
            fixed,
            state_names: RefCell::new(Vec::new()),
            state_values: RefCell::new(Vec::new()),
            defense: Default::default(),
            attack_turn_reads: RefCell::new(Vec::new()),
            attack_turn_values: RefCell::new(Vec::new()),
            status_names: RefCell::new(Vec::new()),
            status_values: RefCell::new(Vec::new()),
            selectors: SelectorTrack::default(),
        }
    }

    /// Repopulate both snapshots for `entity` before its guards are evaluated.
    ///
    /// Allocation-free: the fixed slots are stack scalars written into an owned
    /// array, and the `@state.*` snapshot is written by index into a `Vec` that
    /// only ever grows at bind time. Guard eval must stay zero-alloc per tick
    /// (scripting.md §11), and refresh runs inside that same window.
    pub(crate) fn refresh(
        &mut self,
        registry: &EntityRegistry,
        entity: EntityId,
        facts: BrainFacts,
    ) {
        // A brain-bearing enemy without Health is not a modelling error (a prop
        // may carry a graph), so absent health reads as zero rather than
        // skipping the refresh and leaving stale values behind.
        let health = registry.get_component::<HealthComponent>(entity).ok();
        let target_health = facts
            .target
            .and_then(|(target, _, _)| registry.get_component::<HealthComponent>(target).ok());
        // Order is BRAIN_INPUTS order — the handle is the index.
        self.fixed = [
            IrValue::Bool(facts.target.is_some()),
            IrValue::Number(
                facts
                    .target
                    .map_or(BRAIN_NO_TARGET_DISTANCE, |(_, distance, _)| distance),
            ),
            // Scope-relative: `repoint_scope_relative` re-points this slot to
            // each level before any guard there evaluates.
            IrValue::Number(0.0),
            IrValue::Number(facts.attack_cooldown_ms),
            IrValue::Bool(facts.acquisition_due),
            IrValue::Number(health.map_or(0.0, |health| health.current)),
            IrValue::Number(health.map_or(0.0, |health| health.max)),
            IrValue::Number(target_health.map_or(0.0, |health| health.current)),
            IrValue::Number(target_health.map_or(0.0, |health| health.max)),
            IrValue::Bool(target_health.is_some_and(|health| health.death_handled)),
            IrValue::Number(facts.distance_from_anchor),
            IrValue::Bool(facts.target_hostile),
            IrValue::Bool(facts.target_reachable),
            // Scope-relative: `repoint_scope_relative` re-points this slot to
            // each level before any guard there evaluates.
            IrValue::Number(facts.attacks_fired_in_activity as f32),
            IrValue::Bool(facts.target_visible),
            IrValue::Number(facts.time_since_damage_ms),
            IrValue::Number(facts.time_since_target_visible),
            IrValue::Number(facts.distance_to_last_known),
            IrValue::Number(facts.damage_bearing),
            IrValue::Bool(facts.damage_source_known),
            IrValue::Bool(facts.has_attack_turn),
            IrValue::Bool(facts.animation_done),
            // Scope-relative, like the activity timer: re-pointed per level.
            IrValue::Number(0.0),
            // Scope-relative, like the activity timer: re-pointed per level.
            IrValue::Number(0.0),
            IrValue::Number(facts.awareness),
            // Scope-relative: re-pointed per level like the fired count.
            IrValue::Number(facts.attacks_held_in_activity as f32),
        ];

        self.defense.seed(registry, Some(entity));
        {
            let names = self.status_names.borrow();
            let mut values = self.status_values.borrow_mut();
            let vocabulary = registry.defense_vocabulary();
            for (value, name) in values.iter_mut().zip(names.iter()) {
                *value = vocabulary
                    .status_index(name)
                    .and_then(|index| u16::try_from(index).ok())
                    .is_some_and(|index| registry.has_status(entity, index));
            }
        }
        let state = registry.get_component::<EntityStateComponent>(entity).ok();
        let names = self.state_names.borrow();
        let mut values = self.state_values.borrow_mut();
        for (slot, name) in values.iter_mut().zip(names.iter()) {
            *slot = state.map_or(0.0, |state| state.get(name));
        }
    }

    /// The selected target's distance as `targetDistance` reads it this tick,
    /// or `None` with no target: the value a queued row's range gate checks,
    /// so the gate and a guard on the same row never disagree.
    pub(crate) fn target_distance(&self) -> Option<f32> {
        match (self.fixed[0], self.fixed[1]) {
            (IrValue::Bool(true), IrValue::Number(distance)) => Some(distance),
            _ => None,
        }
    }

    /// Re-point all registered scope-relative inputs to one active activity's
    /// fixed-path values. This mutates only pre-existing array slots and makes
    /// no heap allocation.
    pub(crate) fn repoint_scope_relative(&mut self, values: ScopeRelativeValues) {
        for slot in SCOPE_RELATIVE_SLOTS {
            self.fixed[slot.fixed_index] = (slot.project)(values);
        }
    }

    /// Repopulate the named attack-turn reads for the enemy about to be
    /// evaluated. Writes existing slots only, so it allocates nothing.
    pub(crate) fn refresh_attack_turns(
        &mut self,
        mut read: impl FnMut(&str, AttackTurnRead) -> bool,
    ) {
        let reads = self.attack_turn_reads.get_mut();
        for (value, (attack, kind)) in self
            .attack_turn_values
            .get_mut()
            .iter_mut()
            .zip(reads.iter())
        {
            *value = read(attack, *kind);
        }
    }

    /// Intern one named attack-turn read, returning its stable snapshot index.
    fn intern_attack_turn_read(&self, attack: &str, kind: AttackTurnRead) -> usize {
        let mut reads = self.attack_turn_reads.borrow_mut();
        if let Some(index) = reads
            .iter()
            .position(|(bound, bound_kind)| bound == attack && *bound_kind == kind)
        {
            return index;
        }
        reads.push((attack.to_string(), kind));
        self.attack_turn_values.borrow_mut().push(false);
        reads.len() - 1
    }

    /// Intern one `@status.*` read, returning its stable snapshot index.
    fn intern_status_read(&self, status: &str) -> usize {
        let mut names = self.status_names.borrow_mut();
        if let Some(index) = names.iter().position(|bound| bound == status) {
            return index;
        }
        names.push(status.to_string());
        self.status_values.borrow_mut().push(false);
        names.len() - 1
    }

    /// Intern one `@state.*` field name, returning its stable snapshot index.
    ///
    /// This is the only place either snapshot grows, and it runs at bind alone —
    /// a repeated name reuses its existing slot, so the snapshot converges on
    /// the union of the names across every bound descriptor.
    fn intern_state_field(&self, name: &str) -> usize {
        let mut names = self.state_names.borrow_mut();
        if let Some(index) = names.iter().position(|bound| bound == name) {
            return index;
        }
        let index = names.len();
        names.push(name.to_string());
        self.state_values.borrow_mut().push(0.0);
        index
    }
}

impl BindingScope for BrainScope {
    type InputHandle = BrainInputHandle;
    // Read-only scope: no output is ever resolved, so this is never constructed.
    type OutputHandle = BrainInputHandle;

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<BrainInputHandle>> {
        match resolve_brain_input(name)? {
            BrainInputRef::Fixed { index, ir_type } => Some(ResolvedInput {
                handle: BrainInputHandle::Fixed(index),
                ir_type,
            }),
            BrainInputRef::State(field) => Some(ResolvedInput {
                handle: BrainInputHandle::State(self.intern_state_field(field)),
                ir_type: IrType::Number,
            }),
            BrainInputRef::Defense { layer, capacity } => Some(ResolvedInput {
                handle: BrainInputHandle::Defense(self.defense.bind(layer, capacity)),
                ir_type: IrType::Number,
            }),
            BrainInputRef::AttackTurnHeld(attack) => Some(ResolvedInput {
                handle: BrainInputHandle::AttackTurn(
                    self.intern_attack_turn_read(attack, AttackTurnRead::Held),
                ),
                ir_type: IrType::Bool,
            }),
            BrainInputRef::AttackTurnFree(attack) => Some(ResolvedInput {
                handle: BrainInputHandle::AttackTurn(
                    self.intern_attack_turn_read(attack, AttackTurnRead::Free),
                ),
                ir_type: IrType::Bool,
            }),
            BrainInputRef::Carries(_) | BrainInputRef::Wields(_) => Some(ResolvedInput {
                handle: BrainInputHandle::EquipmentUnavailable,
                ir_type: IrType::Bool,
            }),
            BrainInputRef::Status(status) => Some(ResolvedInput {
                handle: BrainInputHandle::Status(self.intern_status_read(status)),
                ir_type: IrType::Bool,
            }),
        }
    }

    fn resolve_output(&self, _name: &str) -> Option<ResolvedOutput<BrainInputHandle>> {
        // Guards are read-only. Per-entity state is written by impact policies
        // and reactions through their own scopes, never by a transition guard.
        None
    }

    fn read(&self, handle: &BrainInputHandle) -> IrValue {
        // Total: the handle came from a successful `resolve_input`, so its index
        // is in bounds and its slot holds a value of the resolved type.
        match handle {
            BrainInputHandle::Fixed(index) => self.fixed[*index],
            BrainInputHandle::State(index) => IrValue::Number(self.state_values.borrow()[*index]),
            // An entity without that layer reads 0, as an unset state does.
            BrainInputHandle::Defense(index) => {
                IrValue::Number(self.defense.get(*index).unwrap_or(0.0))
            }
            BrainInputHandle::AttackTurn(index) => {
                IrValue::Bool(self.attack_turn_values.borrow()[*index])
            }
            BrainInputHandle::Status(index) => IrValue::Bool(self.status_values.borrow()[*index]),
            BrainInputHandle::EquipmentUnavailable => IrValue::Bool(false),
        }
    }

    fn write(&mut self, _handle: &BrainInputHandle, _value: IrValue) {
        unreachable!("BrainScope is read-only; resolve_output never grants a write handle")
    }
}

#[cfg(test)]
mod tests {
    use super::super::perception::{EnemyTargetPerception, fire_gate};
    use super::*;
    use crate::alloc_probe::AllocSnapshot;
    use postretro_entities::Transform;
    use postretro_foundation::{
        BRAIN_ACQUISITION_DUE_INPUT, BRAIN_ACTIVITY_ROLL_INPUT, BRAIN_ANIMATION_DONE_INPUT,
        BRAIN_ATTACK_COOLDOWN_MS_INPUT, BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT,
        BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT, BRAIN_AWARENESS_INPUT, BRAIN_DAMAGE_BEARING_INPUT,
        BRAIN_DAMAGE_IN_ACTIVITY_INPUT, BRAIN_DAMAGE_SOURCE_KNOWN_INPUT,
        BRAIN_DISTANCE_FROM_ANCHOR_INPUT, BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT,
        BRAIN_HAS_ATTACK_TURN_INPUT, BRAIN_HAS_TARGET_INPUT, BRAIN_HEALTH_INPUT,
        BRAIN_MAX_HEALTH_INPUT, BRAIN_TARGET_DIED_INPUT, BRAIN_TARGET_DISTANCE_INPUT,
        BRAIN_TARGET_HEALTH_INPUT, BRAIN_TARGET_HOSTILE_INPUT, BRAIN_TARGET_MAX_HEALTH_INPUT,
        BRAIN_TARGET_REACHABLE_INPUT, BRAIN_TARGET_VISIBLE_INPUT, BRAIN_TIME_IN_ACTIVITY_MS_INPUT,
        BRAIN_TIME_SINCE_DAMAGE_MS_INPUT, BRAIN_TIME_SINCE_TARGET_VISIBLE_INPUT, BakedIr,
        BindError, BoundProgram, BrainValidationScope, CURRENT_IR_VERSION, IrNode, bind,
        bind_brain_guard, eval_value,
    };

    const EPSILON: f32 = 1e-6;

    fn input(name: &str) -> IrNode {
        IrNode::Input {
            name: name.to_string(),
            owner: None,
        }
    }

    fn bind_read(name: &str, scope: &BrainScope) -> BoundProgram<BrainScope> {
        bind(
            &BakedIr {
                version: CURRENT_IR_VERSION,
                output: None,
                root: input(name),
            },
            scope,
        )
        .unwrap_or_else(|error| panic!("`{name}` must bind: {error}"))
    }

    fn assert_number(value: IrValue, expected: f32) {
        match value {
            IrValue::Number(actual) => assert!(
                (actual - expected).abs() <= EPSILON,
                "expected {expected}, got {actual}"
            ),
            other => panic!("expected a number, got {other:?}"),
        }
    }

    /// A registry holding one enemy with known health and one per-entity state
    /// field, plus a second enemy with different values so per-entity refresh
    /// is observable.
    fn seeded_registry() -> (EntityRegistry, EntityId, EntityId) {
        let mut registry = EntityRegistry::new();
        let first = registry.spawn(Transform::default());
        let second = registry.spawn(Transform::default());
        for (entity, current, max, staggered, death_handled) in [
            (first, 30.0, 40.0, 1.0, false),
            (second, 12.0, 75.0, 0.0, true),
        ] {
            registry
                .set_component(
                    entity,
                    HealthComponent {
                        max,
                        current,
                        hitbox: None,
                        death_handled,
                        pending_kill_credit: None,
                        zone_multipliers: Default::default(),
                        contributor_ledger: Default::default(),
                    },
                )
                .expect("test entity is live");
            registry
                .entity_state_mut(entity)
                .expect("spawn seeds entity state")
                .set("staggered", staggered);
        }
        (registry, first, second)
    }

    fn engaged_facts(target: EntityId) -> BrainFacts {
        BrainFacts {
            target: Some((target, 7.5, glam::Vec3::ZERO)),
            attack_cooldown_ms: 400.0,
            time_since_damage_ms: 250.0,
            time_since_target_visible: 375.0,
            distance_to_last_known: 22.5,
            damage_bearing: -1.25,
            damage_source_known: true,
            acquisition_due: true,
            distance_from_anchor: 12.5,
            target_hostile: true,
            target_reachable: true,
            target_visible: true,
            attacks_fired_in_activity: 3,
            attacks_held_in_activity: 2,
            has_attack_turn: true,
            animation_done: true,
            awareness: 1.0,
        }
    }

    #[test]
    fn brain_scope_resolves_every_fixed_input_at_its_table_index() {
        let scope = BrainScope::for_validation();
        for (index, (name, ir_type)) in BRAIN_INPUTS.iter().enumerate() {
            let resolved = scope
                .resolve_input(name)
                .unwrap_or_else(|| panic!("`{name}` must resolve"));
            assert_eq!(
                resolved.handle,
                BrainInputHandle::Fixed(index),
                "`{name}` handle is its table index"
            );
            assert_eq!(
                resolved.ir_type, *ir_type,
                "`{name}` projects its declared type"
            );
        }
    }

    #[test]
    fn brain_scope_resolution_matches_the_validation_scope_on_every_name() {
        // Drift guard: the declaration-time scope in foundation decides whether
        // an authored guard is legal, and this scope decides what it reads at
        // tick time. Derive the cases from BRAIN_INPUTS so a new input is
        // covered without editing this test.
        let runtime = BrainScope::for_validation();
        let validation = BrainValidationScope;
        let state_and_unknown = [
            "@state.staggered",
            "@stateful.staggered",
            "@brain.morale",
            "staggered",
        ];
        let names = BRAIN_INPUTS
            .iter()
            .map(|(name, _)| *name)
            .chain(state_and_unknown);

        for name in names {
            let runtime_input = runtime.resolve_input(name);
            let validation_input = validation.resolve_input(name);
            assert_eq!(
                runtime_input.as_ref().map(|resolved| resolved.ir_type),
                validation_input.as_ref().map(|resolved| resolved.ir_type),
                "`{name}` must resolve identically in both scopes"
            );
            assert!(
                runtime.resolve_output(name).is_none() && validation.resolve_output(name).is_none(),
                "`{name}` must be read-only in both scopes"
            );
        }
    }

    #[test]
    fn for_validation_reads_type_correct_zeros_before_any_refresh() {
        let scope = BrainScope::for_validation();
        for (name, ir_type) in BRAIN_INPUTS {
            let program = bind_read(name, &scope);
            assert_eq!(
                eval_value(&program, &scope),
                ir_type.zero(),
                "`{name}` reads its type's zero before refresh"
            );
        }
        // A bound-but-never-refreshed state leaf is total too.
        let program = bind_read("@state.staggered", &scope);
        assert_number(eval_value(&program, &scope), 0.0);
    }

    #[test]
    fn repoint_scope_relative_projects_timer_attack_count_roll_and_damage_together() {
        let mut scope = BrainScope::for_validation();
        let timer = bind_read(BRAIN_TIME_IN_ACTIVITY_MS_INPUT, &scope);
        let attacks = bind_read(BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT, &scope);
        let held = bind_read(BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT, &scope);
        let roll = bind_read(BRAIN_ACTIVITY_ROLL_INPUT, &scope);
        let damage = bind_read(BRAIN_DAMAGE_IN_ACTIVITY_INPUT, &scope);

        scope.repoint_scope_relative(ScopeRelativeValues {
            time_in_activity_ms: 125.0,
            attacks_fired_in_activity: 3,
            attacks_held_in_activity: 2,
            activity_roll: 0.625,
            damage_in_activity: 42.5,
        });

        assert_number(eval_value(&timer, &scope), 125.0);
        assert_number(eval_value(&attacks, &scope), 3.0);
        assert_number(eval_value(&held, &scope), 2.0);
        assert_number(eval_value(&roll, &scope), 0.625);
        assert_number(eval_value(&damage, &scope), 42.5);
    }

    #[test]
    fn repointing_per_level_gives_each_level_its_own_held_count() {
        let mut scope = BrainScope::for_validation();
        let held = bind_read(BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT, &scope);
        let values = |held: u32| ScopeRelativeValues {
            time_in_activity_ms: 0.0,
            attacks_fired_in_activity: 0,
            attacks_held_in_activity: held,
            activity_roll: 0.0,
            damage_in_activity: 0.0,
        };
        for expected in [4, 1, 0] {
            scope.repoint_scope_relative(values(expected));
            assert_number(eval_value(&held, &scope), expected as f32);
        }
    }

    /// The value `refresh` must project for a given fixed input name, computed
    /// from the same facts/health `refresh` consumes.
    ///
    /// No `_` arm: driving this from `BRAIN_INPUTS` iteration (below) rather
    /// than a hand-listed, positionally-zipped array means a `BRAIN_INPUTS`
    /// entry added without a matching arm here panics at test time instead of
    /// silently dropping out of a shorter hand-written list.
    fn expected_fixed_value(
        name: &str,
        facts: BrainFacts,
        health: &HealthComponent,
        target_health: &HealthComponent,
    ) -> IrValue {
        match name {
            BRAIN_HAS_TARGET_INPUT => IrValue::Bool(facts.target.is_some()),
            BRAIN_TARGET_DISTANCE_INPUT => IrValue::Number(
                facts
                    .target
                    .map_or(BRAIN_NO_TARGET_DISTANCE, |(_, distance, _)| distance),
            ),
            BRAIN_TIME_IN_ACTIVITY_MS_INPUT => IrValue::Number(0.0),
            BRAIN_ATTACK_COOLDOWN_MS_INPUT => IrValue::Number(facts.attack_cooldown_ms),
            BRAIN_ACQUISITION_DUE_INPUT => IrValue::Bool(facts.acquisition_due),
            BRAIN_HEALTH_INPUT => IrValue::Number(health.current),
            BRAIN_MAX_HEALTH_INPUT => IrValue::Number(health.max),
            BRAIN_TARGET_HEALTH_INPUT => IrValue::Number(target_health.current),
            BRAIN_TARGET_MAX_HEALTH_INPUT => IrValue::Number(target_health.max),
            BRAIN_TARGET_DIED_INPUT => IrValue::Bool(target_health.death_handled),
            BRAIN_DISTANCE_FROM_ANCHOR_INPUT => IrValue::Number(facts.distance_from_anchor),
            BRAIN_TARGET_HOSTILE_INPUT => IrValue::Bool(facts.target_hostile),
            BRAIN_TARGET_REACHABLE_INPUT => IrValue::Bool(facts.target_reachable),
            BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT => {
                IrValue::Number(facts.attacks_fired_in_activity as f32)
            }
            BRAIN_TARGET_VISIBLE_INPUT => IrValue::Bool(facts.target_visible),
            BRAIN_TIME_SINCE_DAMAGE_MS_INPUT => IrValue::Number(facts.time_since_damage_ms),
            BRAIN_TIME_SINCE_TARGET_VISIBLE_INPUT => {
                IrValue::Number(facts.time_since_target_visible)
            }
            BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT => IrValue::Number(facts.distance_to_last_known),
            BRAIN_DAMAGE_BEARING_INPUT => IrValue::Number(facts.damage_bearing),
            BRAIN_DAMAGE_SOURCE_KNOWN_INPUT => IrValue::Bool(facts.damage_source_known),
            BRAIN_HAS_ATTACK_TURN_INPUT => IrValue::Bool(facts.has_attack_turn),
            BRAIN_ANIMATION_DONE_INPUT => IrValue::Bool(facts.animation_done),
            BRAIN_ACTIVITY_ROLL_INPUT => IrValue::Number(0.0),
            BRAIN_DAMAGE_IN_ACTIVITY_INPUT => IrValue::Number(0.0),
            BRAIN_AWARENESS_INPUT => IrValue::Number(facts.awareness),
            BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT => {
                IrValue::Number(facts.attacks_held_in_activity as f32)
            }
            other => panic!(
                "`{other}` is in BRAIN_INPUTS but `expected_fixed_value` has no case for it \
                 — add one alongside the new `refresh` slot"
            ),
        }
    }

    // A guard reads the brain entity's own layer as `state(name)` reads
    // its own state, and flips when that layer breaks.
    #[test]
    fn brain_guard_transitions_when_own_armor_breaks() {
        use postretro_entities::components::defense_layers::{
            DefenseLayer, DefenseLayersComponent,
        };
        let (mut registry, enemy, target) = seeded_registry();
        let armor = |value: f32| DefenseLayersComponent {
            descriptor: None,
            layers: vec![DefenseLayer {
                name: "armor".to_string(),
                value,
                capacity: 50.0,
                recharge_delay_ms: 0.0,
                recharge_rate: 0.0,
                resist: Vec::new(),
                refill: Default::default(),
            }],
            health_resist: Vec::new(),
            last_hit_tick: None,
        };
        registry.set_component(enemy, armor(20.0)).unwrap();
        let mut scope = BrainScope::for_validation();
        let guard = IrNode::Le {
            a: Box::new(input("@defense.armor")),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(0.0),
            }),
        };
        bind_brain_guard(&guard).expect("guard passes declaration-time validation");
        let program = bind(
            &BakedIr {
                version: CURRENT_IR_VERSION,
                output: None,
                root: guard,
            },
            &scope,
        )
        .expect("guard binds at runtime");
        let capacity = bind_read("@defense.armor.capacity", &scope);

        scope.refresh(&registry, enemy, engaged_facts(target));
        assert_eq!(eval_value(&program, &scope), IrValue::Bool(false));
        assert_number(eval_value(&capacity, &scope), 50.0);
        registry.set_component(enemy, armor(0.0)).unwrap();
        scope.refresh(&registry, enemy, engaged_facts(target));
        assert_eq!(
            eval_value(&program, &scope),
            IrValue::Bool(true),
            "broken armor"
        );
        // The other enemy carries no armor: it reads 0, as unset state does.
        scope.refresh(&registry, target, engaged_facts(enemy));
        assert_number(eval_value(&capacity, &scope), 0.0);
    }

    // A `hasStatus(h)` guard holds while the brain entity carries any
    // instance of `h`, by name, so a reload that reorders statuses keeps it.
    #[test]
    fn brain_guard_reads_own_status_presence() {
        use postretro_entities::components::statuses::StatusApplier;
        let (mut registry, enemy, target) = seeded_registry();
        let statuses = |names: &[&str]| {
            let entries: Vec<_> = names
                .iter()
                .map(|name| serde_json::json!({ "kind": "status", "name": name, "damage": 0, "tickMs": 500 }))
                .collect();
            std::sync::Arc::new(postretro_foundation::defense::DefenseVocabulary {
                statuses: postretro_foundation::status::parse_statuses(
                    Some(&serde_json::Value::Array(entries)),
                    |_| None,
                )
                .unwrap(),
                ..Default::default()
            })
        };
        registry.set_defense_vocabulary(statuses(&["wet", "burning"]));
        let mut scope = BrainScope::for_validation();
        bind_brain_guard(&input("@status.burning")).expect("validates as a Bool read");
        let burning = bind_read("@status.burning", &scope);
        scope.refresh(&registry, enemy, engaged_facts(target));
        assert_eq!(eval_value(&burning, &scope), IrValue::Bool(false));
        registry.set_status_applications_immediate(true);
        let source = registry.intern_status_source("weapon.incendiary");
        registry.apply_status(enemy, 1, StatusApplier::Source(source), source);
        scope.refresh(&registry, enemy, engaged_facts(target));
        assert_eq!(eval_value(&burning, &scope), IrValue::Bool(true));
        registry.set_defense_vocabulary(statuses(&["burning", "wet"]));
        scope.refresh(&registry, enemy, engaged_facts(target));
        assert_eq!(
            eval_value(&burning, &scope),
            IrValue::Bool(true),
            "kept by name across a reorder"
        );
        scope.refresh(&registry, target, engaged_facts(enemy));
        assert_eq!(eval_value(&burning, &scope), IrValue::Bool(false));
    }

    #[test]
    fn refresh_projects_engine_facts_and_health_into_the_fixed_slots() {
        let (mut registry, enemy, target) = seeded_registry();
        let target_without_health = registry.spawn(Transform::default());
        let mut scope = BrainScope::for_validation();
        // Bind before refresh: programs bind once and observe every later
        // snapshot, which is what lets one scope serve every enemy.
        let programs: Vec<_> = BRAIN_INPUTS
            .iter()
            .map(|(name, _)| bind_read(name, &scope))
            .collect();

        let facts = engaged_facts(target);
        scope.refresh(&registry, enemy, facts);
        let health = registry
            .get_component::<HealthComponent>(enemy)
            .expect("seeded enemy has health");
        let target_health = registry
            .get_component::<HealthComponent>(target)
            .expect("seeded target has health");

        // Iterating BRAIN_INPUTS itself (rather than a separate hand-listed,
        // positionally-zipped array) is what makes this loop cover a newly
        // added input automatically — the previous fixed-length `expected`
        // array silently truncated a longer BRAIN_INPUTS via `zip`.
        for (program, (name, _)) in programs.iter().zip(BRAIN_INPUTS.iter()) {
            let want = expected_fixed_value(name, facts, health, target_health);
            match want {
                IrValue::Number(number) => assert_number(eval_value(program, &scope), number),
                IrValue::Bool(_) => {
                    assert_eq!(eval_value(program, &scope), want, "`{name}`")
                }
            }
        }

        let target_health_input = bind_read(BRAIN_TARGET_HEALTH_INPUT, &scope);
        let target_max_health_input = bind_read(BRAIN_TARGET_MAX_HEALTH_INPUT, &scope);
        let target_died_input = bind_read(BRAIN_TARGET_DIED_INPUT, &scope);
        let target_hostile_input = bind_read(BRAIN_TARGET_HOSTILE_INPUT, &scope);
        let target_reachable_input = bind_read(BRAIN_TARGET_REACHABLE_INPUT, &scope);
        let target_visible_input = bind_read(BRAIN_TARGET_VISIBLE_INPUT, &scope);

        scope.refresh(
            &registry,
            enemy,
            BrainFacts {
                target: None,
                target_hostile: false,
                target_reachable: false,
                target_visible: false,
                ..facts
            },
        );
        assert_number(eval_value(&target_health_input, &scope), 0.0);
        assert_number(eval_value(&target_max_health_input, &scope), 0.0);
        assert_eq!(eval_value(&target_died_input, &scope), IrValue::Bool(false));
        assert_eq!(
            eval_value(&target_hostile_input, &scope),
            IrValue::Bool(false),
            "target hostility follows the target-side no-target convention"
        );
        assert_eq!(
            eval_value(&target_reachable_input, &scope),
            IrValue::Bool(false),
            "target reachability follows the target-side no-target convention"
        );
        assert_eq!(
            eval_value(&target_visible_input, &scope),
            IrValue::Bool(false),
            "P17: target visibility is false without a selected target, never stale"
        );

        scope.refresh(
            &registry,
            enemy,
            BrainFacts {
                target: Some((target_without_health, 7.5, glam::Vec3::ZERO)),
                ..facts
            },
        );
        assert_number(eval_value(&target_health_input, &scope), 0.0);
        assert_number(eval_value(&target_max_health_input, &scope), 0.0);
        assert_eq!(eval_value(&target_died_input, &scope), IrValue::Bool(false));
        assert_eq!(
            eval_value(&target_hostile_input, &scope),
            IrValue::Bool(true),
            "the compute pass owns faction comparison and refresh preserves its result"
        );
        assert_eq!(
            eval_value(&target_reachable_input, &scope),
            IrValue::Bool(true),
            "the compute pass owns the nav verdict and refresh preserves its cached result"
        );
        assert_eq!(
            eval_value(&target_visible_input, &scope),
            IrValue::Bool(true),
            "P4: refresh projects the shared perception verdict without re-deriving it"
        );
    }

    #[test]
    fn target_visible_preserves_the_shared_fire_gate_verdict() {
        let (registry, enemy, target) = seeded_registry();
        let mut scope = BrainScope::for_validation();
        let target_visible = bind_read(BRAIN_TARGET_VISIBLE_INPUT, &scope);

        for visible in [true, false] {
            let shared_verdict = fire_gate(Some(EnemyTargetPerception {
                visible,
                enemy_eye: glam::Vec3::ZERO,
                target_aim: glam::Vec3::ZERO,
            }));
            scope.refresh(
                &registry,
                enemy,
                BrainFacts {
                    target_visible: shared_verdict,
                    ..engaged_facts(target)
                },
            );
            assert_eq!(
                eval_value(&target_visible, &scope),
                IrValue::Bool(shared_verdict),
                "P4: targetVisible must project the exact shared fire-gate verdict"
            );
        }
    }

    #[test]
    fn refresh_reports_the_no_target_sentinel_and_clears_has_target() {
        let (registry, enemy, target) = seeded_registry();
        let mut scope = BrainScope::for_validation();
        let has_target = bind_read(BRAIN_HAS_TARGET_INPUT, &scope);
        let distance = bind_read(BRAIN_TARGET_DISTANCE_INPUT, &scope);

        scope.refresh(
            &registry,
            enemy,
            BrainFacts {
                target: None,
                target_hostile: false,
                target_reachable: false,
                target_visible: false,
                ..engaged_facts(target)
            },
        );

        assert_eq!(eval_value(&has_target, &scope), IrValue::Bool(false));
        assert_number(eval_value(&distance, &scope), BRAIN_NO_TARGET_DISTANCE);
        // The sentinel makes a bare range guard read false with no target, so
        // authors need no `hasTarget` conjunction.
        let in_range = bind(
            &BakedIr {
                version: CURRENT_IR_VERSION,
                output: None,
                root: IrNode::Le {
                    a: Box::new(input(BRAIN_TARGET_DISTANCE_INPUT)),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(16.0),
                    }),
                },
            },
            &scope,
        )
        .expect("range guard binds");
        assert_eq!(eval_value(&in_range, &scope), IrValue::Bool(false));
    }

    #[test]
    fn refresh_projects_search_fallbacks_when_the_brain_has_no_memory() {
        let (registry, enemy, target) = seeded_registry();
        let mut scope = BrainScope::for_validation();
        let time_since_target_visible = bind_read(BRAIN_TIME_SINCE_TARGET_VISIBLE_INPUT, &scope);
        let distance_to_last_known = bind_read(BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT, &scope);

        scope.refresh(
            &registry,
            enemy,
            BrainFacts {
                target: None,
                target_hostile: false,
                target_reachable: false,
                target_visible: false,
                time_since_target_visible: BRAIN_NO_TARGET_DISTANCE,
                distance_to_last_known: BRAIN_NO_TARGET_DISTANCE,
                ..engaged_facts(target)
            },
        );

        assert_number(
            eval_value(&time_since_target_visible, &scope),
            BRAIN_NO_TARGET_DISTANCE,
        );
        assert_number(
            eval_value(&distance_to_last_known, &scope),
            BRAIN_NO_TARGET_DISTANCE,
        );
    }

    #[test]
    fn state_leaves_intern_once_and_refresh_per_entity_by_index() {
        let (registry, first, second) = seeded_registry();
        let mut scope = BrainScope::for_validation();

        // Two guards over the same field share one interned slot; a distinct
        // field takes the next one.
        let staggered = bind_read("@state.staggered", &scope);
        let staggered_again = bind_read("@state.staggered", &scope);
        let unwritten = bind_read("@state.morale", &scope);
        assert_eq!(scope.state_names.borrow().len(), 2, "names intern once");
        assert_eq!(
            scope.state_values.borrow().len(),
            2,
            "snapshot stays parallel"
        );

        scope.refresh(&registry, first, engaged_facts(second));
        assert_number(eval_value(&staggered, &scope), 1.0);
        assert_number(eval_value(&staggered_again, &scope), 1.0);
        // A field this entity never had reads as zero, per EntityStateComponent.
        assert_number(eval_value(&unwritten, &scope), 0.0);

        // The same bound program follows the scope to the next enemy.
        scope.refresh(&registry, second, engaged_facts(first));
        assert_number(eval_value(&staggered, &scope), 0.0);
    }

    #[test]
    fn brain_scope_rejects_unknown_and_near_miss_input_names() {
        let scope = BrainScope::for_validation();
        for name in ["@brain.morale", "@stateful.staggered", "staggered"] {
            let error = bind(
                &BakedIr {
                    version: CURRENT_IR_VERSION,
                    output: None,
                    root: input(name),
                },
                &scope,
            )
            .expect_err("unknown names must not bind");
            assert_eq!(
                error,
                BindError::UnknownInput {
                    name: name.to_string()
                }
            );
        }
    }

    #[test]
    fn refresh_and_guard_eval_perform_zero_heap_allocations() {
        // The substrate invariant (scripting.md §11): the per-tick window —
        // snapshot refresh plus guard eval — must not allocate. Binding and
        // name interning happen before the probe is armed, which is exactly
        // where they are allowed to allocate.
        let (registry, first, second) = seeded_registry();
        let mut scope = BrainScope::for_validation();
        let guard = IrNode::Select {
            cond: Box::new(input(BRAIN_TARGET_REACHABLE_INPUT)),
            a: Box::new(IrNode::Select {
                cond: Box::new(input(BRAIN_TARGET_HOSTILE_INPUT)),
                a: Box::new(IrNode::Gt {
                    a: Box::new(input(BRAIN_DISTANCE_FROM_ANCHOR_INPUT)),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(0.0),
                    }),
                }),
                b: Box::new(IrNode::Select {
                    cond: Box::new(IrNode::Ge {
                        a: Box::new(input("@state.staggered")),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(1.0),
                        }),
                    }),
                    a: Box::new(IrNode::Le {
                        a: Box::new(input(BRAIN_TARGET_DISTANCE_INPUT)),
                        b: Box::new(IrNode::Const {
                            value: IrValue::Number(16.0),
                        }),
                    }),
                    b: Box::new(IrNode::Gt {
                        a: Box::new(input(BRAIN_HEALTH_INPUT)),
                        b: Box::new(input(BRAIN_MAX_HEALTH_INPUT)),
                    }),
                }),
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Bool(false),
            }),
        };
        let program = bind(
            &BakedIr {
                version: CURRENT_IR_VERSION,
                output: None,
                root: guard,
            },
            &scope,
        )
        .expect("mixed guard binds");

        // Warm any one-time lazy state so the measured window is pure work.
        let first_facts = BrainFacts {
            acquisition_due: false,
            ..engaged_facts(second)
        };
        let second_facts = BrainFacts {
            acquisition_due: false,
            ..engaged_facts(first)
        };
        scope.refresh(&registry, first, first_facts);
        let _ = eval_value(&program, &scope);

        let snapshot = AllocSnapshot::arm();
        scope.refresh(&registry, second, second_facts);
        let value = eval_value(&program, &scope);
        let allocs = snapshot.allocs_since();

        assert!(matches!(value, IrValue::Bool(_)), "value: {value:?}");
        assert_eq!(
            allocs, 0,
            "refresh + guard eval must perform zero heap allocations"
        );
    }

    #[test]
    fn a_guard_validated_at_declaration_binds_against_the_runtime_scope() {
        // The declaration-time gate and the tick-time scope must accept the
        // same programs: whatever `bind_brain_guard` admits must bind here too.
        let guard = IrNode::Select {
            cond: Box::new(input(BRAIN_HAS_TARGET_INPUT)),
            a: Box::new(IrNode::Le {
                a: Box::new(input(BRAIN_TARGET_DISTANCE_INPUT)),
                b: Box::new(input("@state.engageRange")),
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Bool(false),
            }),
        };
        bind_brain_guard(&guard).expect("guard passes declaration-time validation");

        let scope = BrainScope::for_validation();
        let program = bind(
            &BakedIr {
                version: CURRENT_IR_VERSION,
                output: None,
                root: guard,
            },
            &scope,
        )
        .expect("the same guard binds against the runtime scope");
        assert_eq!(program.root_type, IrType::Bool);
    }
}
