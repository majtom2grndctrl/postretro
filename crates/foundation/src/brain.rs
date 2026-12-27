// Behavior-graph guard vocabulary: the fixed `@brain.*` input table plus the
// declaration-time `BindingScope` authored guards are validated against.
// See: context/lib/scripting.md §11 (IR substrate — pluggable scope abstraction)

// A behavior-graph transition guard is an IR tree over live brain facts. The
// names it may read are fixed here, in the VM-free foundation, because two
// consumers need them and neither may depend on the other: the twin descriptor
// parsers bind every authored guard at declaration time (against
// `BrainValidationScope` below), while the engine's runtime `BrainScope` reads
// entity components and therefore lives in `postretro-ai`. Both route name
// resolution through `resolve_brain_input`, so the two namespaces are one
// implementation and cannot drift.

use crate::ir::{
    BakedIr, BindError, BindingScope, BoundProgram, CURRENT_IR_VERSION, ENTITY_STATE_INPUT_PREFIX,
    IrNode, IrType, IrValue, ResolvedInput, ResolvedOutput, bind,
};

/// The fixed brain-fact input namespace, the sibling of
/// [`ENTITY_STATE_INPUT_PREFIX`]. Every name in [`BRAIN_INPUTS`] carries it, and
/// stripping it yields the field an author writes on the SDK's `brain` object
/// (`@brain.hasTarget` is authored `brain.hasTarget`).
pub const BRAIN_INPUT_PREFIX: &str = "@brain.";

/// Interim entity-state field supplying the engine's numeric faction index.
/// This is shared by descriptor materialization, simulation, AI, and snapshot
/// application while authored guards consume the durable brain facts instead.
pub const FACTION_STATE_FIELD: &str = "faction";

/// Optional per-archetype retaliation tolerance stored in entity state.
pub const ARCHETYPE_TOLERANCE_STATE_FIELD: &str = "archetype_tolerance";

/// `true` while the enemy has a selected target this tick.
///
/// This is the sole authoritative target-presence test. Target-side facts read
/// their type's zero with no selected target; [`BRAIN_NO_TARGET_DISTANCE`] is
/// the lone exception to that convention.
pub const BRAIN_HAS_TARGET_INPUT: &str = "@brain.hasTarget";
/// Distance to the selected target, or [`BRAIN_NO_TARGET_DISTANCE`] with none.
pub const BRAIN_TARGET_DISTANCE_INPUT: &str = "@brain.targetDistance";
/// Milliseconds since the currently-evaluated activity was entered.
///
/// Nested behavior envelopes evaluate their own rows against their own clock,
/// so this slot is re-pointed by the statechart evaluator before every level.
pub const BRAIN_TIME_IN_ACTIVITY_MS_INPUT: &str = "@brain.timeInActivityMs";
/// Milliseconds remaining on the selected offense action's cooldown; `0.0`
/// with no selected action or once it has elapsed.
pub const BRAIN_ATTACK_COOLDOWN_MS_INPUT: &str = "@brain.attackCooldownMs";
/// `true` on the NPC's decide ticks, where the engine checks acquisition: 15
/// times a second while it is perceived, engaged, alwaysActive or recently
/// disturbed; every 2 s while dormant.
pub const BRAIN_ACQUISITION_DUE_INPUT: &str = "@brain.acquisitionDue";
/// The enemy's current hit points.
pub const BRAIN_HEALTH_INPUT: &str = "@brain.health";
/// The enemy's maximum hit points.
pub const BRAIN_MAX_HEALTH_INPUT: &str = "@brain.maxHealth";
/// The selected target's current hit points, or `0.0` with no target or no
/// target health component.
pub const BRAIN_TARGET_HEALTH_INPUT: &str = "@brain.targetHealth";
/// The selected target's maximum hit points, or `0.0` with no target or no
/// target health component.
pub const BRAIN_TARGET_MAX_HEALTH_INPUT: &str = "@brain.targetMaxHealth";
/// Whether the selected target's death sweep latch has fired, or `false` with
/// no target or no target health component.
pub const BRAIN_TARGET_DIED_INPUT: &str = "@brain.targetDied";
/// The enemy's XZ distance from its spawn-time home anchor. Unlike target-side
/// facts, this remains meaningful while no target is selected.
pub const BRAIN_DISTANCE_FROM_ANCHOR_INPUT: &str = "@brain.distanceFromAnchor";
/// Whether the selected target's faction differs from the evaluating enemy's,
/// or `false` with no selected target.
///
/// This is the durable authored relationship surface. The numeric faction
/// storage is intentionally an interim `@state` implementation detail.
pub const BRAIN_TARGET_HOSTILE_INPUT: &str = "@brain.targetHostile";
/// Whether the nav pathfinder can currently route from this enemy to its
/// selected target. `false` without a target or when the map has no navmesh.
///
/// This is the cached verdict from the same gated, ground-aware route query
/// (`nav::find_path_from`) chase relies on, by this enemy's own `slopes`. It
/// answers for walking the navmesh, not for a jump or a shot. It holds
/// its last verdict while the agent rides a lift, or is carried between docks
/// of a lift that rests at its stops.
pub const BRAIN_TARGET_REACHABLE_INPUT: &str = "@brain.targetReachable";
/// Successful attacks fired while the currently-evaluated activity has been
/// active.
///
/// Nested behavior envelopes evaluate their own rows against their own count,
/// so this slot is re-pointed by the statechart evaluator before every level.
/// A fire on the current tick becomes observable only after the next refresh.
pub const BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT: &str = "@brain.attacksFiredInActivity";
/// Whether the selected target is visible along the enemy's debounced
/// eye-to-target sightline, which movers at their current pose and static
/// surfaces that stop sight block. `false` with no selected target.
///
/// This is the eye's line-of-sight verdict that perception and the engine-floor
/// fire gate share; it is independent of the additional range, cooldown, and
/// facing gates. The fire gate also tests the gun's near path and whether the
/// sightline passes shots, so this can read `true` through glass while every
/// attack is held ([`BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT`]).
pub const BRAIN_TARGET_VISIBLE_INPUT: &str = "@brain.targetVisible";
/// Milliseconds since this enemy last took damage. A fresh brain that has
/// never been damaged reads [`BRAIN_NO_TARGET_DISTANCE`], then a landed hit
/// resets it to `0.0`; the AI tick monotonically ages it back to that sentinel.
pub const BRAIN_TIME_SINCE_DAMAGE_MS_INPUT: &str = "@brain.timeSinceDamageMs";
/// Milliseconds since the selected target was last visible. A fresh brain that
/// has never seen a target reads [`BRAIN_NO_TARGET_DISTANCE`]; a visible
/// target resets it to `0.0`, and later AI ticks monotonically age it back to
/// that sentinel.
pub const BRAIN_TIME_SINCE_TARGET_VISIBLE_INPUT: &str = "@brain.timeSinceTargetVisible";
/// XZ distance from this enemy to the remembered last-known target position,
/// or [`BRAIN_NO_TARGET_DISTANCE`] while the brain has no remembered position.
///
/// Like [`BRAIN_TARGET_DISTANCE_INPUT`], a bare `gt`/`ge` guard reads true
/// with no memory. Authors must pair an investigate-distance guard with a
/// recent sight fact, or with both recent damage and
/// [`BRAIN_DAMAGE_SOURCE_KNOWN_INPUT`].
pub const BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT: &str = "@brain.distanceToLastKnown";
/// Signed XZ yaw in radians from this enemy's visual forward (`+Z`) toward the
/// attacker that landed its most recent damage. `0.0` is dead ahead and the
/// two sides have opposite signs; authors gate this host-only fact on recent
/// [`BRAIN_TIME_SINCE_DAMAGE_MS_INPUT`] plus
/// [`BRAIN_DAMAGE_SOURCE_KNOWN_INPUT`] rather than treating it as history.
pub const BRAIN_DAMAGE_BEARING_INPUT: &str = "@brain.damageBearing";
/// Whether the most recent damaging hit supplied an attacker world position.
/// Authors conjoin this with [`BRAIN_TIME_SINCE_DAMAGE_MS_INPUT`] before using
/// damage recency to interpret shared last-known-position memory or bearing.
pub const BRAIN_DAMAGE_SOURCE_KNOWN_INPUT: &str = "@brain.damageSourceKnown";
/// Whether this enemy held an attack turn, for any attack, as of the previous
/// tick's arbitration.
pub const BRAIN_HAS_ATTACK_TURN_INPUT: &str = "@brain.hasAttackTurn";
/// Whether the animation the active path selects has played through: true
/// from the tick after a non-looping state's clip reaches its duration, false
/// on a looping state, and true for a state whose clip did not resolve.
/// Entity-wide, not scope-relative: every level's guards read one value.
pub const BRAIN_ANIMATION_DONE_INPUT: &str = "@brain.animationDone";
/// A per-entry roll, uniform in `[0, 1)`, drawn when the currently-evaluated
/// activity was entered and fixed until it is left.
///
/// Scope-relative like [`BRAIN_TIME_IN_ACTIVITY_MS_INPUT`]: each level reads
/// its own roll, re-pointed by the statechart evaluator before every level. The
/// draw is host-only and never crosses the wire (`networking.md`, engine
/// randomness).
pub const BRAIN_ACTIVITY_ROLL_INPUT: &str = "@brain.activityRoll";
/// Points drained from this enemy's defense layers and health since the
/// currently-evaluated activity was entered: every producer's hits, absorbed
/// plus health loss (`DrainOutcome::points_dealt`), across layers and health.
///
/// Scope-relative like [`BRAIN_TIME_IN_ACTIVITY_MS_INPUT`]: each level reads
/// its own sum, which starts at `0.0` when that level's activity is entered. A
/// hit landing before the AI pass counts toward the activity the brain holds
/// then; a hit landing after it counts toward the activity the pass entered.
pub const BRAIN_DAMAGE_IN_ACTIVITY_INPUT: &str = "@brain.damageInActivity";
/// The highest awareness meter of any candidate, 0 to 1, as the acquisition
/// check on this decide left it; 1 while the enemy has a target. Guards on a
/// decide read the value that decide's check produced.
pub const BRAIN_AWARENESS_INPUT: &str = "@brain.awareness";
/// Attacks held since the currently-evaluated activity was entered, a gun's by
/// a blocked near path, and a gun's, a swing's or a contact strike's at any
/// distance by a surface on the sightline that passes sight and stops shots,
/// such as glass: a clip moment that whiffed on either, a burst shot skipped on
/// a blocked near path, or an attack with no clip moment when it becomes held
/// (counted once per hold, and again at each activity entry while still held).
/// A launched shot, a swing that starts or a landed contact strike ends that
/// attack's hold. An eye-sight failure, a missing muzzle, a shot withheld while
/// the enemy is not aiming and an obstacle past the near distance that leaves
/// the sightline clear count nothing.
///
/// Scope-relative like [`BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT`]: nested
/// envelopes evaluate their own rows against their own count, and a hold on
/// the current tick becomes observable only after the next refresh. Host-only.
pub const BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT: &str = "@brain.attacksHeldInActivity";

/// Prefix of the named Bool read `attackTurnHeld(attack)`: a turn is held for
/// that attack, as of the previous tick.
pub const ATTACK_TURN_HELD_INPUT_PREFIX: &str = "@attackTurnHeld.";
/// Prefix of the named Bool read `attackTurnFree(attack)`: a request for that
/// attack would be granted now against the previous tick's counts and
/// reservations. False with no target.
pub const ATTACK_TURN_FREE_INPUT_PREFIX: &str = "@attackTurnFree.";
/// Prefix of the named Bool read `carries(weapon)`: the NPC carries that
/// weapon.
pub const CARRIES_INPUT_PREFIX: &str = "@carries.";
/// Prefix of the named Bool read `wields(weapon)`: that weapon is wielded and
/// fully raised, or is a carried built-in.
pub const WIELDS_INPUT_PREFIX: &str = "@wields.";

/// The distance reported for [`BRAIN_TARGET_DISTANCE_INPUT`] when the enemy has
/// no selected target.
///
/// A sentinel rather than an absent value because the IR is total: every input
/// must read as some number. It sits far beyond any plausible authored range so
/// a bare `le`/`lt(targetDistance, r)` guard reads false with no target, without
/// the author having to conjoin [`BRAIN_HAS_TARGET_INPUT`].
///
/// **The `gt`/`ge` direction is the inverse, not a mirror.** With no target,
/// every `gt(targetDistance, r)` / `ge(targetDistance, r)` guard reads **true**
/// — a bare distance guard is NOT a "target is far away" test, it is also the
/// "no target" test, and an authored graph whose only exits are `gt`/`ge`
/// guards will fire them the instant the target is lost. This already shipped
/// as a real defect: the reference enemy took a two-tick stand-down (playing
/// its travel animation for one of those ticks) when its last target
/// despawned. A disengagement edge that must be robust to target loss has to
/// gate on [`BRAIN_HAS_TARGET_INPUT`] directly, or be authored as an
/// root wildcard row that stands the brain down when `hasTarget` is false.
/// Use the explicit `not` opcode for inversion. The older
/// `select(cond, false, true)` spelling remains equivalent.
pub const BRAIN_NO_TARGET_DISTANCE: f32 = 1.0e9;

/// The fixed brain input namespace, in handle order. Each entry is a
/// `(name, projected IR type)` pair, and a name's index in this table *is* the
/// runtime scope's read handle.
///
/// The order is load-bearing: the runtime scope's snapshot array is indexed by
/// it, so refresh must write the same slots in the same order. Names use the
/// camelCase idiom of the script surface (scripting.md §4) inside the
/// `@`-reserved ephemeral-dispatch-input namespace (scripting.md §5).
pub const BRAIN_INPUTS: [(&str, IrType); 26] = [
    (BRAIN_HAS_TARGET_INPUT, IrType::Bool),
    (BRAIN_TARGET_DISTANCE_INPUT, IrType::Number),
    (BRAIN_TIME_IN_ACTIVITY_MS_INPUT, IrType::Number),
    (BRAIN_ATTACK_COOLDOWN_MS_INPUT, IrType::Number),
    (BRAIN_ACQUISITION_DUE_INPUT, IrType::Bool),
    (BRAIN_HEALTH_INPUT, IrType::Number),
    (BRAIN_MAX_HEALTH_INPUT, IrType::Number),
    (BRAIN_TARGET_HEALTH_INPUT, IrType::Number),
    (BRAIN_TARGET_MAX_HEALTH_INPUT, IrType::Number),
    (BRAIN_TARGET_DIED_INPUT, IrType::Bool),
    (BRAIN_DISTANCE_FROM_ANCHOR_INPUT, IrType::Number),
    (BRAIN_TARGET_HOSTILE_INPUT, IrType::Bool),
    (BRAIN_TARGET_REACHABLE_INPUT, IrType::Bool),
    (BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT, IrType::Number),
    (BRAIN_TARGET_VISIBLE_INPUT, IrType::Bool),
    (BRAIN_TIME_SINCE_DAMAGE_MS_INPUT, IrType::Number),
    (BRAIN_TIME_SINCE_TARGET_VISIBLE_INPUT, IrType::Number),
    (BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT, IrType::Number),
    (BRAIN_DAMAGE_BEARING_INPUT, IrType::Number),
    (BRAIN_DAMAGE_SOURCE_KNOWN_INPUT, IrType::Bool),
    (BRAIN_HAS_ATTACK_TURN_INPUT, IrType::Bool),
    (BRAIN_ANIMATION_DONE_INPUT, IrType::Bool),
    (BRAIN_ACTIVITY_ROLL_INPUT, IrType::Number),
    (BRAIN_DAMAGE_IN_ACTIVITY_INPUT, IrType::Number),
    (BRAIN_AWARENESS_INPUT, IrType::Number),
    (BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT, IrType::Number),
];

/// What a brain input name resolves to, independent of where the values live.
///
/// This is the single resolution rule both the declaration-time
/// [`BrainValidationScope`] and `postretro-ai`'s runtime `BrainScope` implement
/// their `resolve_input` on top of, so the two agree on every name by
/// construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrainInputRef<'a> {
    /// A fixed engine fact: the index into [`BRAIN_INPUTS`] and its type.
    Fixed { index: usize, ir_type: IrType },
    /// A per-entity numeric state leaf; carries the field name after the
    /// [`ENTITY_STATE_INPUT_PREFIX`]. Always projects as a number.
    State(&'a str),
    /// The brain entity's own layer, `@defense.<layer>[.capacity]`. The layer
    /// name is checked against the registered vocabulary at load.
    Defense { layer: &'a str, capacity: bool },
    /// `@attackTurnHeld.<attack>`: one of the brain archetype's attacks, checked
    /// at load. Projects as a boolean.
    AttackTurnHeld(&'a str),
    /// `@attackTurnFree.<attack>`: one of the brain archetype's attacks, checked
    /// at load. Projects as a boolean.
    AttackTurnFree(&'a str),
    /// `@carries.<weapon>`: a weapon the archetype's sets list, or without
    /// sets one its attacks name, checked at load. Projects as a boolean.
    Carries(&'a str),
    /// `@wields.<weapon>`: checked at load as [`Self::Carries`] is. True only
    /// once the weapon is fully raised, or while a built-in is carried.
    Wields(&'a str),
    /// `@status.<status>`: whether the brain entity carries that registered
    /// status, checked at load. Projects as a boolean.
    Status(&'a str),
}

/// The weapon identity carried by either named equipment read.
pub fn equipment_input(name: &str) -> Option<&str> {
    name.strip_prefix(CARRIES_INPUT_PREFIX)
        .or_else(|| name.strip_prefix(WIELDS_INPUT_PREFIX))
        .filter(|weapon| !weapon.is_empty())
}

/// The attack name a named attack-turn read carries, or `None` for any other input.
pub fn attack_turn_input(name: &str) -> Option<&str> {
    name.strip_prefix(ATTACK_TURN_HELD_INPUT_PREFIX)
        .or_else(|| name.strip_prefix(ATTACK_TURN_FREE_INPUT_PREFIX))
        .filter(|attack| !attack.is_empty())
}

/// Resolve a guard input name, or `None` when it belongs to neither the fixed
/// table nor a prefixed namespace, or a named read leaves its name empty.
pub fn resolve_brain_input(name: &str) -> Option<BrainInputRef<'_>> {
    if let Some(field) = name.strip_prefix(ENTITY_STATE_INPUT_PREFIX) {
        return Some(BrainInputRef::State(field));
    }
    if let Some((layer, capacity)) = crate::defense::defense_input(name) {
        return Some(BrainInputRef::Defense { layer, capacity });
    }
    if let Some(attack) = name.strip_prefix(ATTACK_TURN_HELD_INPUT_PREFIX) {
        return (!attack.is_empty()).then_some(BrainInputRef::AttackTurnHeld(attack));
    }
    if let Some(status) = name.strip_prefix(crate::status::STATUS_INPUT_PREFIX) {
        return (!status.is_empty()).then_some(BrainInputRef::Status(status));
    }
    if let Some(attack) = name.strip_prefix(ATTACK_TURN_FREE_INPUT_PREFIX) {
        return (!attack.is_empty()).then_some(BrainInputRef::AttackTurnFree(attack));
    }
    if let Some(weapon) = name.strip_prefix(CARRIES_INPUT_PREFIX) {
        return (!weapon.is_empty()).then_some(BrainInputRef::Carries(weapon));
    }
    if let Some(weapon) = name.strip_prefix(WIELDS_INPUT_PREFIX) {
        return (!weapon.is_empty()).then_some(BrainInputRef::Wields(weapon));
    }
    let index = BRAIN_INPUTS
        .iter()
        .position(|(input_name, _)| *input_name == name)?;
    Some(BrainInputRef::Fixed {
        index,
        ir_type: BRAIN_INPUTS[index].1,
    })
}

/// The declaration-time brain namespace: resolves exactly the names the runtime
/// scope resolves, but holds no live values.
///
/// Bind consults only names and types, so an authored guard type-checks against
/// this with no entity, no registry, and no tick in hand — which is what lets
/// both script runtimes reject a bad guard at descriptor validation with the
/// authored path in the message. `read` stays total by answering with the
/// resolved type's zero.
#[derive(Clone, Copy, Debug, Default)]
pub struct BrainValidationScope;

impl BindingScope for BrainValidationScope {
    /// A validation bind never reads live state, so the resolved name's
    /// projected type is the whole handle — it is all `read` needs to answer
    /// with a type-correct zero.
    type InputHandle = IrType;
    /// Read-only scope: no output is ever resolved, so this is never
    /// constructed.
    type OutputHandle = IrType;

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<IrType>> {
        let ir_type = match resolve_brain_input(name)? {
            BrainInputRef::Fixed { ir_type, .. } => ir_type,
            BrainInputRef::State(_) | BrainInputRef::Defense { .. } => IrType::Number,
            BrainInputRef::AttackTurnHeld(_)
            | BrainInputRef::AttackTurnFree(_)
            | BrainInputRef::Status(_)
            | BrainInputRef::Carries(_)
            | BrainInputRef::Wields(_) => IrType::Bool,
        };
        Some(ResolvedInput {
            handle: ir_type,
            ir_type,
        })
    }

    fn resolve_output(&self, _name: &str) -> Option<ResolvedOutput<IrType>> {
        // Guards are read-only: they consume brain and entity state, never
        // write it. Writes to `@state.*` are the impact-policy path.
        None
    }

    fn read(&self, handle: &IrType) -> IrValue {
        handle.zero()
    }

    fn write(&mut self, _handle: &IrType, _value: IrValue) {
        unreachable!(
            "BrainValidationScope is read-only; resolve_output never grants a write handle"
        )
    }
}

/// Bind one authored transition guard at declaration time.
///
/// Wraps the node in a read-only [`BakedIr`] envelope — guards produce a value,
/// they never write an output — and binds it against [`BrainValidationScope`],
/// mirroring the dash `bind_dash_node` path. Callers own the surrounding
/// diagnostics: the returned [`BindError`] carries no authored path, and the
/// guard's root type is the caller's to check (a guard must produce a boolean,
/// but only the caller knows which state and transition index to name).
pub fn bind_brain_guard(node: &IrNode) -> Result<BoundProgram<BrainValidationScope>, BindError> {
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: node.clone(),
    };
    bind(&baked, &BrainValidationScope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::eval_value;

    fn input(name: &str) -> IrNode {
        IrNode::Input {
            name: name.to_string(),
            owner: None,
        }
    }

    #[test]
    fn validation_scope_resolves_every_fixed_input_with_its_declared_type() {
        let scope = BrainValidationScope;
        for (name, ir_type) in BRAIN_INPUTS {
            let resolved = scope
                .resolve_input(name)
                .unwrap_or_else(|| panic!("`{name}` must resolve"));
            assert_eq!(
                resolved.ir_type, ir_type,
                "`{name}` projects its declared type"
            );
        }
    }

    #[test]
    fn distance_from_anchor_appends_at_fixed_slot_ten() {
        assert_eq!(
            BRAIN_INPUTS[10],
            (BRAIN_DISTANCE_FROM_ANCHOR_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn target_hostile_appends_at_fixed_slot_eleven() {
        assert_eq!(
            BRAIN_INPUTS[11],
            (BRAIN_TARGET_HOSTILE_INPUT, IrType::Bool),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn target_reachable_appends_at_fixed_slot_twelve() {
        assert_eq!(
            BRAIN_INPUTS[12],
            (BRAIN_TARGET_REACHABLE_INPUT, IrType::Bool),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn attacks_fired_in_activity_appends_at_fixed_slot_thirteen() {
        assert_eq!(
            BRAIN_INPUTS[13],
            (BRAIN_ATTACKS_FIRED_IN_ACTIVITY_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn target_visible_appends_at_fixed_slot_fourteen() {
        assert_eq!(
            BRAIN_INPUTS[14],
            (BRAIN_TARGET_VISIBLE_INPUT, IrType::Bool),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn time_since_damage_appends_at_fixed_slot_fifteen() {
        assert_eq!(
            BRAIN_INPUTS[15],
            (BRAIN_TIME_SINCE_DAMAGE_MS_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn time_since_target_visible_appends_at_fixed_slot_sixteen() {
        assert_eq!(
            BRAIN_INPUTS[16],
            (BRAIN_TIME_SINCE_TARGET_VISIBLE_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn distance_to_last_known_appends_at_fixed_slot_seventeen() {
        assert_eq!(
            BRAIN_INPUTS[17],
            (BRAIN_DISTANCE_TO_LAST_KNOWN_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn damage_bearing_appends_at_fixed_slot_eighteen() {
        assert_eq!(
            BRAIN_INPUTS[18],
            (BRAIN_DAMAGE_BEARING_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn damage_source_known_appends_at_fixed_slot_nineteen() {
        assert_eq!(
            BRAIN_INPUTS[19],
            (BRAIN_DAMAGE_SOURCE_KNOWN_INPUT, IrType::Bool),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn has_attack_turn_appends_at_fixed_slot_twenty() {
        assert_eq!(
            BRAIN_INPUTS[20],
            (BRAIN_HAS_ATTACK_TURN_INPUT, IrType::Bool),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn animation_done_appends_at_fixed_slot_twenty_one() {
        assert_eq!(
            BRAIN_INPUTS[21],
            (BRAIN_ANIMATION_DONE_INPUT, IrType::Bool),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn activity_roll_appends_at_fixed_slot_twenty_two() {
        assert_eq!(
            BRAIN_INPUTS[22],
            (BRAIN_ACTIVITY_ROLL_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn damage_in_activity_appends_at_fixed_slot_twenty_three() {
        assert_eq!(
            BRAIN_INPUTS[23],
            (BRAIN_DAMAGE_IN_ACTIVITY_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn awareness_appends_at_fixed_slot_twenty_four() {
        assert_eq!(
            BRAIN_INPUTS[24],
            (BRAIN_AWARENESS_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn attacks_held_in_activity_appends_at_fixed_slot_twenty_five() {
        assert_eq!(
            BRAIN_INPUTS[25],
            (BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT, IrType::Number),
            "new brain facts append; they never repoint existing guard handles"
        );
    }

    #[test]
    fn validation_scope_resolves_named_attack_turn_reads_as_booleans() {
        let scope = BrainValidationScope;
        for name in ["@attackTurnHeld.slam", "@attackTurnFree.slam"] {
            let resolved = scope
                .resolve_input(name)
                .unwrap_or_else(|| panic!("`{name}` must resolve"));
            assert_eq!(resolved.ir_type, IrType::Bool, "`{name}` is a Bool read");
        }
        assert_eq!(attack_turn_input("@attackTurnFree.slam"), Some("slam"));
        for name in ["@attackTurnHeld.", "@attackTurnFree.", "@attackTurn.slam"] {
            assert!(
                scope.resolve_input(name).is_none(),
                "`{name}` names no attack"
            );
            assert_eq!(attack_turn_input(name), None);
        }
    }

    #[test]
    fn validation_scope_routes_only_the_exact_state_prefix_as_a_number() {
        let scope = BrainValidationScope;
        let resolved = scope
            .resolve_input("@state.flinched")
            .expect("`@state.` leaves resolve without declaration");
        assert_eq!(resolved.ir_type, IrType::Number);

        for name in ["@stateful.flinched", "@brain.notAnInput", "flinched"] {
            assert!(
                scope.resolve_input(name).is_none(),
                "`{name}` must not resolve"
            );
        }
    }

    #[test]
    fn validation_scope_denies_every_output() {
        let scope = BrainValidationScope;
        for (name, _) in BRAIN_INPUTS {
            assert!(
                scope.resolve_output(name).is_none(),
                "`{name}` must not resolve as a writable output"
            );
        }
        assert!(
            scope.resolve_output("@state.flinched").is_none(),
            "guards never write entity state"
        );
    }

    #[test]
    fn validation_scope_reads_type_correct_zeros() {
        let scope = BrainValidationScope;
        for (name, ir_type) in BRAIN_INPUTS {
            let program = bind_brain_guard(&input(name)).unwrap_or_else(|_| panic!("`{name}`"));
            assert_eq!(
                eval_value(&program, &scope),
                ir_type.zero(),
                "`{name}` reads its type's zero with no live values"
            );
        }
    }

    #[test]
    fn bind_brain_guard_accepts_a_mixed_brain_and_state_guard() {
        // The flinch shape: an interrupt over a per-entity field conjoined
        // with a fixed brain fact via `select` (no `and` opcode yet).
        let guard = IrNode::Select {
            cond: Box::new(IrNode::Ge {
                a: Box::new(input("@state.flinched")),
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
            b: Box::new(IrNode::Const {
                value: IrValue::Bool(false),
            }),
        };
        let program = bind_brain_guard(&guard).expect("guard binds");
        assert_eq!(program.root_type, IrType::Bool);
    }

    #[test]
    fn bind_brain_guard_rejects_an_unknown_input_name() {
        assert_eq!(
            bind_brain_guard(&input("@brain.morale")).unwrap_err(),
            BindError::UnknownInput {
                name: "@brain.morale".to_string()
            }
        );
    }

    #[test]
    fn bind_brain_guard_rejects_a_type_mismatched_operand() {
        // `hasTarget` is a boolean; feeding it to a numeric comparison is a
        // declaration-time error, not a tick-time surprise.
        let guard = IrNode::Le {
            a: Box::new(input(BRAIN_HAS_TARGET_INPUT)),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(1.0),
            }),
        };
        assert!(matches!(
            bind_brain_guard(&guard),
            Err(BindError::TypeMismatch { .. })
        ));
    }

    #[test]
    fn npc_equipment_wield_guard_prefixes_bind_only_nonempty_bool_identities() {
        for (name, reference) in [
            ("@carries.rifle", BrainInputRef::Carries("rifle")),
            ("@wields.rifle", BrainInputRef::Wields("rifle")),
        ] {
            assert_eq!(resolve_brain_input(name), Some(reference));
            assert_eq!(equipment_input(name), Some("rifle"));
            let bound = bind_brain_guard(&input(name)).unwrap();
            assert_eq!(bound.root_type, IrType::Bool);
            assert_eq!(
                eval_value(&bound, &BrainValidationScope),
                IrValue::Bool(false)
            );
        }
        for name in ["@carries.", "@wields.", "@carry.rifle", "@wield.rifle"] {
            assert_eq!(resolve_brain_input(name), None);
            assert_eq!(equipment_input(name), None);
            assert!(bind_brain_guard(&input(name)).is_err());
        }
    }
}
