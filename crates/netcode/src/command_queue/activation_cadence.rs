// Client-domain recovery admission for remote activation starts.
// See: context/lib/networking.md §Combat authority · §Host input command queue

use crate::activation_ledger::WeaponTokens;
use crate::prediction::client_tick_le;
use postretro_entities::EntityId;
use postretro_entities::components::inventory::{QUICK_MELEE_SLOT, START_SLOT_CAPACITY};
use postretro_foundation::{ActivatedWeapon, ActivationToken};

/// 150 ms at 60 Hz: the charge rule's tolerance, applied to cadence.
pub(crate) const CADENCE_TOLERANCE_TICKS: u32 =
    postretro_combat_model::activation::CHARGE_TOLERANCE_TICKS;

/// 500 ms at 60 Hz. A start may claim a host time this far behind host now and
/// still be credited there, so a stall's backlog drains at once. Credited no
/// earlier than host now, a held trigger's backlog drained at one shot per
/// recovery, the rate new starts arrive, so the rest of the hold lagged by the
/// whole stall. A start claiming further back is refused: past this, a late
/// shot costs more than a hold that stays on time.
pub(crate) const CATCH_UP_ALLOWANCE_TICKS: u32 = 30;

/// Most executions one weapon can admit in any `window` host ticks, whatever
/// client ticks are stamped. A zero recovery imposes no spacing; playout's one
/// start per host tick bounds it instead, well inside this. A strike that
/// continues a chain waits for the chain instead of the recovery, so a melee
/// weapon's bound takes the shorter of the two at its declared speed.
pub fn window_bound(window: u32, recovery_ticks: u32) -> u32 {
    (window + CATCH_UP_ALLOWANCE_TICKS + CADENCE_TOLERANCE_TICKS) / recovery_ticks.max(1) + 1
}

/// What the client half of the rule says about a start bound to a weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CadenceVerdict {
    /// No recovery recorded for this weapon; the host's own cooldown applies.
    Unrecorded,
    /// Client spacing covers the recorded recovery.
    Eligible,
    /// The start claims a client tick inside the recorded recovery.
    Refused,
}

#[derive(Debug, Clone, Copy)]
struct Recovery {
    weapon: EntityId,
    /// Client tick at which the recovery began.
    client_tick: u32,
    /// Host tick credited to that same moment.
    credit_tick: u32,
    /// `ceil(recovery_ms / tick_ms)`, the client's predicted countdown in ticks.
    recovery_ticks: u32,
    /// Ticks from the same moment until the strike's chain opens: all that a
    /// start continuing the combo waits for.
    chain_opens: Option<u32>,
    /// Host ticks since credit on which a real command named another start
    /// slot while this recovery still owed. A holstered weapon's cooldown is
    /// frozen, so those ticks do not count toward its recovery.
    frozen_ticks: u32,
}

/// The delivered start whose execution may begin the next recovery.
#[derive(Debug, Clone, Copy)]
struct Execution {
    token: ActivationToken,
    start_slot: u8,
    /// Client tick at which execution began: the start, or the release of a charge.
    client_tick: u32,
    /// Host tick at which the host began that same execution step.
    host_tick: u32,
    /// Host tick on which the lane delivered the start.
    delivered_tick: u32,
    /// Newest client tick received when the start was delivered.
    newest_tick: u32,
    /// Chosen at the first recovery, once the bound weapon is known.
    credit_tick: Option<u32>,
    /// First release delivered to this execution: client release tick and the
    /// host tick it was delivered on. Only a charged action's shots wait on it.
    release: Option<(u32, u32)>,
    /// Whether the action charges, once the host machine admitted it.
    charges: Option<bool>,
    /// Whether any shot's recovery began, so a charge's clock sits at its release.
    fired: bool,
    /// Client tick of its last step, once it ran every one.
    last_tick: Option<u32>,
}

impl Execution {
    /// Client tick this execution's own clock has reached on `host_tick`.
    fn clock(&self, host_tick: u32) -> u32 {
        self.client_tick
            .wrapping_add(host_tick.wrapping_sub(self.host_tick))
    }
}

impl Recovery {
    /// Ticks a start waits after this recovery began. `continues`: it is the
    /// next strike of the chain this one opened.
    fn required_ticks(&self, continues: bool) -> u32 {
        self.chain_opens
            .filter(|_| continues)
            .unwrap_or(self.recovery_ticks)
    }

    /// Host ticks since credit that the weapon was the firing weapon. Negative
    /// while credit still leads host time.
    fn active_ticks(&self, host_tick: u32) -> i64 {
        host_ticks_since(host_tick, self.credit_tick) - i64::from(self.frozen_ticks)
    }

    /// Host ticks after `host_tick` before one recovery has passed since credit.
    fn owed_ticks(&self, host_tick: u32) -> u32 {
        (i64::from(self.recovery_ticks) - self.active_ticks(host_tick)).max(0) as u32
    }

    /// Host tick the client claims for a start at `start_tick`: the credit,
    /// moved by the client's own spacing since the recovery began.
    fn claimed_tick(&self, start_tick: u32) -> u32 {
        self.credit_tick
            .wrapping_add_signed(start_tick.wrapping_sub(self.client_tick) as i32)
    }
}

/// One client's cadence records and the execution that may begin the next one.
///
/// Two tick domains meet here. Client ticks are the client's own stamps: start
/// ticks, release ticks, and the client tick at which a recovery began. Host
/// ticks are this client's playout clock, `ClientCommandState::host_tick`,
/// which advances once per host fixed tick the client is resolved.
///
/// A start is eligible once its client tick is at least the recovery after the
/// client tick its weapon's previous recovery began (the client half, checked
/// when the start binds a weapon), and host time since that recovery's credit,
/// less the ticks the weapon spent holstered, plus `CADENCE_TOLERANCE_TICKS`,
/// covers the recovery (the host half, which holds the start in its lane).
///
/// Each execution is credited at the client's claimed host time, clamped to
/// [host now − `CATCH_UP_ALLOWANCE_TICKS`, host now + `CADENCE_TOLERANCE_TICKS`].
/// An early start carries its lead into the next instead of earning a fresh
/// tolerance; a backlog up to the allowance old drains at once; a start claiming
/// further back is refused (`lags_allowance`). A start with no record for its
/// bound weapon claims the host tick it was delivered, less how far it trailed
/// the newest command received, at most the allowance and never before the
/// weapon's last departed recovery ended. A charged execution fires at its
/// release, so its credit moves to the release, forward only; any other
/// execution ignores releases, as the machine does.
///
/// Records are per weapon: one per start slot (`Inventory::quick_start_slot`),
/// naming the weapon whose execution began it, so an A→B→A switch finds A's own
/// record, whichever guns A and B hold or swing for quick melee. A record stands
/// only while its weapon still holds that slot in the client's inventory;
/// `release_departed` clears it once the weapon leaves (drop, hand-over,
/// despawn) and reports the host ticks its credit still owes, which the host
/// charges to that weapon's own cooldown.
///
/// Bound, per weapon (pinned by the `cannot_exceed_window_bound` tests). The
/// client half makes each claim at least one recovery past the previous credit;
/// the host half admits only once host now + tolerance reaches that point, so
/// the upper clamp never cuts it and each credit is at least one recovery after
/// the last. The first credit in a window is at least its admission minus the
/// allowance, the last at most its admission plus the tolerance. So over any W
/// host ticks one weapon admits at most `window_bound(W, R)` =
/// ⌊(W + allowance + tolerance) / R⌋ + 1 executions, whatever client ticks are
/// stamped. The constant above W / R is 1 + 39 / R: at most 2 for any recovery
/// of 39 ticks (650 ms) or more, about 5.9 at 130 ms. It is a one-time catch-up,
/// never a faster sustained rate. Holstered ticks only make the host half
/// stricter. A departed weapon keeps the chain through its cooldown: the owed
/// ticks hold its next fire to at least one recovery after its last credit, and
/// its next unrecorded credit lies no earlier than that point.
#[derive(Debug)]
pub(crate) struct ActivationCadence {
    /// Latest recovery per start slot, each naming the weapon that began it.
    recoveries: [Option<Recovery>; START_SLOT_CAPACITY],
    /// A record another weapon's recovery overwrote before `release_departed`
    /// saw its weapon leave the slot; reported there like any departure.
    displaced: Option<Recovery>,
    /// The delivered start of each of the pawn's weapons.
    executions: [Option<Execution>; ActivatedWeapon::COUNT],
}

impl Default for ActivationCadence {
    fn default() -> Self {
        Self {
            recoveries: [None; START_SLOT_CAPACITY],
            displaced: None,
            executions: [None; ActivatedWeapon::COUNT],
        }
    }
}

impl ActivationCadence {
    fn execution(&self, token: ActivationToken) -> Option<Execution> {
        self.executions[token.lane.weapon().index()].filter(|execution| execution.token == token)
    }

    fn execution_mut(&mut self, token: ActivationToken) -> Option<&mut Execution> {
        self.executions[token.lane.weapon().index()]
            .as_mut()
            .filter(|execution| execution.token == token)
    }

    /// Whether `token`'s execution is a charge that has fired nothing yet.
    pub fn is_charging(&self, token: ActivationToken) -> bool {
        self.execution(token)
            .is_some_and(|execution| execution.charges == Some(true) && !execution.fired)
    }

    fn recovery(&self, start_slot: u8) -> Option<Recovery> {
        self.recoveries
            .get(usize::from(start_slot))
            .copied()
            .flatten()
    }

    /// Whether any weapon holds a record; none means nothing can depart.
    pub fn has_records(&self) -> bool {
        self.displaced.is_some() || self.recoveries.iter().any(Option::is_some)
    }

    /// Host half of the rule for a start that would fire from `start_slot`:
    /// the record of the weapon holding that slot.
    pub fn host_time_allows(&self, start_slot: u8, host_tick: u32, continues: bool) -> bool {
        self.recovery(start_slot).is_none_or(|recovery| {
            recovery.active_ticks(host_tick) + i64::from(CADENCE_TOLERANCE_TICKS)
                >= i64::from(recovery.required_ticks(continues))
        })
    }

    /// Client half of the rule against the record `start_slot` holds, for a
    /// start at the lane front: a start this refuses would be refused once
    /// bound, so it never holds the lane on host time or a live execution.
    pub fn client_half_refuses(&self, start_slot: u8, start_tick: u32, continues: bool) -> bool {
        self.recovery(start_slot).is_some_and(|recovery| {
            self.client_spacing(recovery.weapon, start_slot, start_tick, continues)
                == CadenceVerdict::Refused
        })
    }

    /// A start that would fire from `start_slot` claims a host time more than
    /// the allowance behind host now, and was stamped more than the allowance
    /// before `newest_client_tick`, the newest command received from this client.
    /// The second clause keeps a whole stream that trails its old credit
    /// (clock drift, a lasting rise in latency) from reading as a backlog: only
    /// starts stuck behind newer input are refused.
    pub fn lags_allowance(
        &self,
        token: ActivationToken,
        start_slot: u8,
        host_tick: u32,
        newest_client_tick: u32,
    ) -> bool {
        let allowance = i64::from(CATCH_UP_ALLOWANCE_TICKS);
        self.recovery(start_slot).is_some_and(|recovery| {
            host_ticks_since(host_tick, recovery.claimed_tick(token.start_tick)) > allowance
                && i64::from(newest_client_tick.wrapping_sub(token.start_tick) as i32) > allowance
        })
    }

    /// A real command named `start_slot` on `host_tick`. Every other slot's
    /// weapon is holstered for that tick, so a recovery it still owes freezes,
    /// as its own cooldown does. Without this, a switch back would find the
    /// holstered time already counted and fire ahead of the host player. The
    /// quick-melee weapons are never put away, so their recoveries always count.
    ///
    /// `fired_before(slot)`: a start from that slot is retained and already
    /// due, so the client stamped it, wielding that weapon, before this
    /// command. This command's later switch did not holster the weapon for
    /// that start, so its recovery does not freeze; freezing it held the start
    /// behind a backlog that had already switched away.
    pub fn holster_others(
        &mut self,
        start_slot: u8,
        host_tick: u32,
        fired_before: impl Fn(u8) -> bool,
    ) {
        for (slot, entry) in self.recoveries.iter_mut().enumerate() {
            if slot != usize::from(start_slot)
                && slot < QUICK_MELEE_SLOT
                && !u8::try_from(slot).is_ok_and(&fired_before)
                && let Some(recovery) = entry.as_mut()
                && recovery.active_ticks(host_tick) < i64::from(recovery.recovery_ticks)
            {
                recovery.frozen_ticks = recovery.frozen_ticks.saturating_add(1);
            }
        }
    }

    /// Client half of the rule. Wrap-aware: a start at or before the recorded
    /// client tick never spaces past it. The record must name both the weapon
    /// and the slot: the host half is keyed by slot, so a weapon that moved slot
    /// would otherwise escape it, and falls back to the host cooldown instead.
    pub fn client_spacing(
        &self,
        weapon: EntityId,
        start_slot: u8,
        start_tick: u32,
        continues: bool,
    ) -> CadenceVerdict {
        match self
            .recovery(start_slot)
            .filter(|recovery| recovery.weapon == weapon)
        {
            None => CadenceVerdict::Unrecorded,
            Some(recovery)
                if client_tick_le(
                    recovery
                        .client_tick
                        .wrapping_add(recovery.required_ticks(continues)),
                    start_tick,
                ) =>
            {
                CadenceVerdict::Eligible
            }
            Some(_) => CadenceVerdict::Refused,
        }
    }

    /// A start left the retained lane on `host_tick`, when the newest command
    /// received was `newest_client_tick`. Its credit is chosen at its first
    /// recovery, against the weapon it bound.
    pub fn begin(
        &mut self,
        token: ActivationToken,
        start_slot: u8,
        host_tick: u32,
        newest_client_tick: u32,
    ) {
        self.executions[token.lane.weapon().index()] = Some(Execution {
            token,
            start_slot,
            client_tick: token.start_tick,
            host_tick,
            delivered_tick: host_tick,
            newest_tick: newest_client_tick,
            credit_tick: None,
            release: None,
            charges: None,
            fired: false,
            last_tick: None,
        });
    }

    /// The host machine admitted `token`'s execution; `charges`: its shots wait
    /// for a release.
    pub fn admitted(&mut self, token: ActivationToken, charges: bool) {
        if let Some(execution) = self.execution_mut(token) {
            execution.charges = Some(charges);
        }
    }

    /// `token`'s execution ran every step it had, the last on `host_tick`.
    pub fn ran_out(&mut self, token: ActivationToken, host_tick: u32) {
        if let Some(execution) = self.execution_mut(token) {
            execution.last_tick = Some(execution.clock(host_tick));
        }
    }

    /// Whether `token` is the latest execution of its weapon, over or not.
    pub fn is_latest(&self, token: ActivationToken) -> bool {
        self.execution(token).is_some()
    }

    /// Whether `token` claims a tick on which the pawn's other weapon was still
    /// running its execution out. No client starts one weapon over the other's
    /// burst or swing unless it cut that one itself.
    pub fn overlaps_other_weapon(
        &self,
        token: ActivationToken,
        first_cut_after: impl Fn(ActivatedWeapon, u32) -> Option<u32>,
    ) -> bool {
        let other = match token.lane.weapon() {
            ActivatedWeapon::InHand => ActivatedWeapon::Quick,
            ActivatedWeapon::Quick => ActivatedWeapon::InHand,
        };
        self.ran_out_over(other, token.start_tick, first_cut_after)
    }

    /// Whether `weapon`'s latest execution, which the host has run out, was still
    /// live for its client on client tick `tick`. The client may have cut it, which
    /// the host may only hear of after running it out. `first_cut_after(weapon,
    /// tick)`: the client's first cut on `weapon` after `tick`.
    pub fn ran_out_over(
        &self,
        weapon: ActivatedWeapon,
        tick: u32,
        first_cut_after: impl Fn(ActivatedWeapon, u32) -> Option<u32>,
    ) -> bool {
        let Some(execution) = self.executions[weapon.index()] else {
            return false;
        };
        execution
            .last_tick
            .is_some_and(|last| client_tick_le(tick, last))
            && first_cut_after(weapon, execution.client_tick)
                .is_none_or(|cut| !client_tick_le(cut, tick))
    }

    /// Client tick that `weapon`'s live execution (one of `live`, or a start
    /// delivered this host tick) has reached. A reload, use, drop or cancel the client stamped
    /// after it waits, so every shot the client fired before that input is
    /// minted first. `pending_release(token)`: a release received for it and
    /// not yet delivered.
    ///
    /// Bound: an execution's clock advances one client tick per host tick and
    /// the execution ends after its last authored step, so an input waits at
    /// most until the clock reaches its tick or the execution's remaining steps
    /// run out. A charge's shots begin at its release: until one fires it holds
    /// nothing, except that a release received, or delivered this same tick,
    /// holds inputs stamped after it until the charged shot fires.
    pub fn order_horizon(
        &self,
        weapon: ActivatedWeapon,
        live: WeaponTokens,
        host_tick: u32,
        pending_release: impl FnOnce(ActivationToken) -> Option<u32>,
    ) -> Option<u32> {
        let execution = self.executions[weapon.index()].filter(|execution| {
            live.contains(execution.token) || execution.delivered_tick == host_tick
        })?;
        if execution.charges == Some(true) && !execution.fired {
            // A release delivered this host tick fires in this tick's
            // simulation; until then the clock sits at its release tick.
            return execution
                .release
                .map(|(release_tick, _)| release_tick)
                .or_else(|| pending_release(execution.token));
        }
        Some(execution.clock(host_tick))
    }

    /// The executions whose release can no longer fire a shot: it does not
    /// charge or, defensively, its charge already fired (a charged execution
    /// fires only after its release is delivered, which already ends the
    /// release's wait). The machine reads a release only while charging, so a
    /// cancel for it never waits behind its release. An execution the machine
    /// has not yet admitted is not among them.
    pub fn spent_releases(&self) -> WeaponTokens {
        self.executions
            .iter()
            .flatten()
            .filter(|execution| {
                execution
                    .charges
                    .is_some_and(|charges| !charges || execution.fired)
            })
            .map(|execution| execution.token)
            .collect()
    }

    /// A release was delivered to `token`'s execution on `host_tick`. It moves
    /// the cadence clock only if that execution's shots began at it, which
    /// `recovery_began` learns from the host machine.
    pub fn release(&mut self, token: ActivationToken, release_tick: u32, host_tick: u32) {
        if let Some(execution) = self.execution_mut(token) {
            execution.release.get_or_insert((release_tick, host_tick));
        }
    }

    /// The host machine began `token`'s recovery on `host_tick`. Authored waits
    /// run one per host tick on both peers, so the host offset since execution
    /// began is also the client offset.
    ///
    /// `charged`: the action charges, so its execution began at the client's
    /// release, not its start. Any other execution ignores a release, which the
    /// machine ignores too; moving the clock there would shift a burst's
    /// recovery by however early the release was delivered. A release stamped
    /// before the execution never moves the clock back, so it cannot shed credit.
    ///
    /// `cool_ticks`: host ticks since `weapon`'s last departed recovery ended,
    /// or the allowance when none is remembered. An unrecorded start's credit
    /// never lies before that end, so leaving and returning cannot restart the
    /// chain early.
    ///
    /// `chain_opens`: ticks until the strike's chain opens, from the same moment.
    #[allow(clippy::too_many_arguments)]
    pub fn recovery_began(
        &mut self,
        token: ActivationToken,
        weapon: EntityId,
        recovery_ticks: u32,
        chain_opens: Option<u32>,
        charged: bool,
        host_tick: u32,
        cool_ticks: u32,
    ) {
        let Some(mut execution) = self.execution(token) else {
            return;
        };
        let mut credit_tick = execution
            .credit_tick
            .unwrap_or_else(|| self.first_credit(&execution, weapon, cool_ticks));
        if charged && let Some((release_tick, release_host_tick)) = execution.release.take() {
            let span = release_tick.wrapping_sub(execution.client_tick) as i32;
            if span >= 0 {
                credit_tick = credit(credit_tick, span, release_host_tick);
                execution.client_tick = release_tick;
                execution.host_tick = release_host_tick;
            }
        }
        execution.credit_tick = Some(credit_tick);
        execution.charges = Some(charged);
        execution.fired = true;
        self.executions[token.lane.weapon().index()] = Some(execution);
        let Some(entry) = self.recoveries.get_mut(usize::from(execution.start_slot)) else {
            return;
        };
        if let Some(previous) = entry.filter(|previous| previous.weapon != weapon) {
            self.displaced = Some(previous);
        }
        let offset = host_tick.wrapping_sub(execution.host_tick);
        *entry = Some(Recovery {
            weapon,
            client_tick: execution.client_tick.wrapping_add(offset),
            credit_tick: credit_tick.wrapping_add(offset),
            recovery_ticks,
            chain_opens,
            frozen_ticks: 0,
        });
    }

    /// Credit for `execution`'s first recovery. The slot's record continues its
    /// chain only when it names the weapon the start bound; otherwise the start
    /// is unrecorded and claims its delivery tick less how far it trailed the
    /// newest command, capped by the allowance and by `cool_ticks`.
    fn first_credit(&self, execution: &Execution, weapon: EntityId, cool_ticks: u32) -> u32 {
        match self
            .recovery(execution.start_slot)
            .filter(|recovery| recovery.weapon == weapon)
        {
            Some(recovery) => credit(
                recovery.credit_tick,
                execution.client_tick.wrapping_sub(recovery.client_tick) as i32,
                execution.host_tick,
            ),
            None => {
                let trailed = (execution.newest_tick.wrapping_sub(execution.client_tick) as i32)
                    .max(0)
                    .unsigned_abs();
                execution
                    .host_tick
                    .wrapping_sub(trailed.min(CATCH_UP_ALLOWANCE_TICKS).min(cool_ticks))
            }
        }
    }

    /// Clear every record whose weapon no longer holds its slot, by `held(slot)`.
    /// Yields each departed weapon with the host ticks after `host_tick` that its
    /// credited recovery still owes; a record never outlives its weapon's holding.
    pub fn release_departed(
        &mut self,
        held: impl Fn(usize) -> Option<EntityId>,
        host_tick: u32,
    ) -> impl Iterator<Item = (EntityId, u32)> {
        let mut departed = [None; START_SLOT_CAPACITY];
        for (slot, entry) in self.recoveries.iter_mut().enumerate() {
            if entry.is_some_and(|recovery| held(slot) != Some(recovery.weapon)) {
                departed[slot] = entry.take();
            }
        }
        departed
            .into_iter()
            .chain([self.displaced.take()])
            .flatten()
            .map(move |recovery| (recovery.weapon, recovery.owed_ticks(host_tick)))
    }

    /// Every record, as when its client leaves: each weapon with the host ticks
    /// after `host_tick` its credited recovery still owes.
    pub fn retire(self, host_tick: u32) -> impl Iterator<Item = (EntityId, u32)> {
        self.recoveries
            .into_iter()
            .chain([self.displaced])
            .flatten()
            .map(move |recovery| (recovery.weapon, recovery.owed_ticks(host_tick)))
    }
}

/// Signed host ticks from `earlier` to `now`; credit may lead host time.
fn host_ticks_since(now: u32, earlier: u32) -> i64 {
    i64::from(now.wrapping_sub(earlier) as i32)
}

/// The client's claimed host tick, clamped to
/// [host now − `CATCH_UP_ALLOWANCE_TICKS`, host now + `CADENCE_TOLERANCE_TICKS`].
fn credit(previous_credit: u32, client_span: i32, host_tick: u32) -> u32 {
    let claimed = previous_credit.wrapping_add_signed(client_span);
    let lead = host_ticks_since(claimed, host_tick).clamp(
        -i64::from(CATCH_UP_ALLOWANCE_TICKS),
        i64::from(CADENCE_TOLERANCE_TICKS),
    );
    host_tick.wrapping_add_signed(lead as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_foundation::ActivationLane;

    const R: u32 = 8;

    fn token(start_tick: u32) -> ActivationToken {
        ActivationToken {
            start_tick,
            lane: ActivationLane::Primary,
        }
    }
    fn weapon() -> EntityId {
        EntityId::from_raw(9)
    }
    /// Admit one single-shot execution the way playout and the host machine do.
    fn admit(cadence: &mut ActivationCadence, start_tick: u32, host_tick: u32) -> bool {
        if !cadence.host_time_allows(0, host_tick, false)
            || cadence.client_spacing(weapon(), 0, start_tick, false) == CadenceVerdict::Refused
        {
            return false;
        }
        cadence.begin(token(start_tick), 0, host_tick, start_tick);
        cadence.recovery_began(
            token(start_tick),
            weapon(),
            R,
            None,
            false,
            host_tick,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        true
    }

    /// Admissions over every window between two of them stay within
    /// `window_bound`.
    fn assert_within_window_bound(admitted: &[u32], recovery_ticks: u32, label: &str) {
        for (first, &opened) in admitted.iter().enumerate() {
            for (last, &closed) in admitted.iter().enumerate().skip(first) {
                let window = closed - opened;
                assert!(
                    (last - first + 1) as u32 <= window_bound(window, recovery_ticks),
                    "{label}, R {recovery_ticks}: {} admissions in {window} host ticks",
                    last - first + 1
                );
            }
        }
    }

    fn xorshift(seed: u64) -> impl FnMut() -> u64 {
        let mut state = seed;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        }
    }

    #[test]
    fn cadence_client_spacing_refuses_inside_recovery_and_admits_at_it() {
        let mut cadence = ActivationCadence::default();
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 100, false),
            CadenceVerdict::Unrecorded
        );
        assert!(admit(&mut cadence, 100, 0));
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 107, false),
            CadenceVerdict::Refused
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 108, false),
            CadenceVerdict::Eligible
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 99, false),
            CadenceVerdict::Refused,
            "a start before the recorded recovery never spaces past it"
        );
        assert_eq!(
            cadence.client_spacing(EntityId::from_raw(10), 0, 101, false),
            CadenceVerdict::Unrecorded,
            "another weapon keeps its own host cooldown"
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 1, 108, false),
            CadenceVerdict::Unrecorded,
            "the weapon in another slot escapes the slot-keyed host half, so it keeps its host cooldown"
        );
    }

    #[test]
    fn cadence_spent_release_names_only_an_admitted_execution_that_cannot_charge() {
        let mut cadence = ActivationCadence::default();
        assert_eq!(cadence.spent_releases(), None.into(), "no execution");
        cadence.begin(token(5), 0, 0, 5);
        assert_eq!(
            cadence.spent_releases(),
            None.into(),
            "the machine has not admitted it yet"
        );
        cadence.admitted(token(5), true);
        assert_eq!(
            cadence.spent_releases(),
            None.into(),
            "a charge that has not fired still reads its release"
        );
        // Defensive arm: a charge that fired has no release left to wait for.
        cadence.recovery_began(
            token(5),
            weapon(),
            R,
            None,
            true,
            1,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        assert_eq!(cadence.spent_releases(), Some(token(5)).into());

        let mut cadence = ActivationCadence::default();
        cadence.begin(token(7), 0, 0, 7);
        cadence.admitted(token(7), false);
        assert_eq!(
            cadence.spent_releases(),
            Some(token(7)).into(),
            "an uncharged execution ignores a release"
        );
    }

    #[test]
    fn cadence_client_spacing_is_wrap_aware() {
        let mut cadence = ActivationCadence::default();
        assert!(admit(&mut cadence, u32::MAX - 3, 0));
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 3, false),
            CadenceVerdict::Refused,
            "seven client ticks across the wrap stay inside recovery"
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 4, false),
            CadenceVerdict::Eligible
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, u32::MAX - 4, false),
            CadenceVerdict::Refused
        );
    }

    #[test]
    fn cadence_host_time_holds_a_compressed_start_until_tolerance_covers_it() {
        let mut cadence = ActivationCadence::default();
        assert!(admit(&mut cadence, 100, 50));
        // Client spacing is fine, but a burst of late starts reaches the host on
        // consecutive ticks. The first two fit inside the tolerance.
        assert!(admit(&mut cadence, 108, 51));
        assert!(!cadence.host_time_allows(0, 52, false), "credit is now 58");
        assert!(cadence.host_time_allows(0, 57, false));
        assert!(
            cadence.host_time_allows(1, 52, false),
            "another slot's start waits on nothing"
        );
    }

    #[test]
    fn cadence_backlog_within_the_allowance_drains_at_once_from_its_claims() {
        let mut cadence = ActivationCadence::default();
        assert!(admit(&mut cadence, 100, 0));
        // A stall delivers starts claiming host ticks 8, 16, 24 and 32 together
        // at host tick 30. Each is credited at its claim, so they leave at once
        // rather than one per recovery behind the stall.
        for start in [108, 116, 124, 132] {
            assert!(admit(&mut cadence, start, 30), "start {start}");
        }
        assert!(
            !admit(&mut cadence, 140, 30),
            "a claim past host now + tolerance waits"
        );
        assert!(admit(&mut cadence, 140, 31));
    }

    #[test]
    fn cadence_start_lagging_past_the_allowance_is_refused_only_behind_newer_input() {
        let mut cadence = ActivationCadence::default();
        assert!(admit(&mut cadence, 100, 0));
        let late = token(108);
        // Claims host tick 8: 30 ticks behind at host tick 38, 32 at host tick 40.
        assert!(!cadence.lags_allowance(late, 0, 38, 200));
        assert!(
            cadence.lags_allowance(late, 0, 40, 200),
            "a backlog start stuck behind newer input"
        );
        assert!(
            !cadence.lags_allowance(late, 0, 40, 110),
            "the whole stream trails its old credit: drift, not a backlog"
        );
        assert!(
            !cadence.lags_allowance(late, 1, 40, 200),
            "another slot has no claim to measure"
        );
        // Admitted anyway, it is credited no further back than the allowance:
        // host tick 10, so the drain stops at the window bound.
        assert!(admit(&mut cadence, 108, 40));
        let mut start = 116;
        while admit(&mut cadence, start, 40) {
            start += R;
        }
        assert_eq!(
            (start - 108) / R,
            window_bound(0, R),
            "admissions on host tick 40"
        );
    }

    #[test]
    fn cadence_charge_recovery_runs_from_the_client_release_tick() {
        let mut cadence = ActivationCadence::default();
        assert!(admit(&mut cadence, 100, 0));
        let charged = token(120);
        cadence.begin(charged, 0, 20, charged.start_tick);
        // The release named client tick 150 reaches the host late, at 60.
        cadence.release(charged, 150, 60);
        cadence.recovery_began(
            charged,
            weapon(),
            R,
            None,
            true,
            60,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 157, false),
            CadenceVerdict::Refused
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 158, false),
            CadenceVerdict::Eligible
        );
    }

    #[test]
    fn cadence_charge_release_stamped_before_its_start_never_rewinds_the_clock() {
        let mut cadence = ActivationCadence::default();
        assert!(admit(&mut cadence, 100, 0));
        let charged = token(108);
        // Client spacing claims host tick 8; it starts at 1 and carries that lead.
        cadence.begin(charged, 0, 1, charged.start_tick);
        cadence.release(charged, 50, 1);
        cadence.recovery_began(
            charged,
            weapon(),
            R,
            None,
            true,
            1,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 115, false),
            CadenceVerdict::Refused,
            "recovery still runs from the start, not the earlier release"
        );
        assert!(
            !cadence.host_time_allows(0, 6, false),
            "the start's lead is kept"
        );
        assert!(cadence.host_time_allows(0, 7, false));
    }

    #[test]
    fn cadence_burst_recovery_begins_at_its_last_shot() {
        let mut cadence = ActivationCadence::default();
        cadence.begin(token(100), 0, 10, 100);
        cadence.recovery_began(
            token(100),
            weapon(),
            R,
            None,
            false,
            10,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        // A release delivered mid-burst, early or stamped before the start,
        // does not move an uncharged burst's clock: the machine ignores it.
        cadence.release(token(100), 102, 11);
        cadence.recovery_began(
            token(100),
            weapon(),
            R,
            None,
            false,
            13,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        cadence.release(token(100), 40, 14);
        cadence.recovery_began(
            token(100),
            weapon(),
            R,
            None,
            false,
            16,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 113, false),
            CadenceVerdict::Refused
        );
        assert_eq!(
            cadence.client_spacing(weapon(), 0, 114, false),
            CadenceVerdict::Eligible
        );
    }

    /// Admissions per host window never exceed `window_bound`, whatever client
    /// ticks the client stamps.
    #[test]
    fn cadence_stamping_client_cannot_exceed_window_bound() {
        for recovery_ticks in [1, 4, 8, 9, 30] {
            for stamp_step in [recovery_ticks, recovery_ticks * 3, 1000] {
                let mut cadence = ActivationCadence::default();
                let mut admitted = Vec::new();
                let mut start_tick = u32::MAX - 500;
                // Several attempts per host tick, each stamped one recovery later.
                for host_tick in 0..600u32 {
                    for _ in 0..4 {
                        let host_ok = cadence.host_time_allows(0, host_tick, false);
                        if host_ok
                            && cadence.client_spacing(weapon(), 0, start_tick, false)
                                != CadenceVerdict::Refused
                        {
                            cadence.begin(token(start_tick), 0, host_tick, start_tick);
                            cadence.recovery_began(
                                token(start_tick),
                                weapon(),
                                recovery_ticks,
                                None,
                                false,
                                host_tick,
                                CATCH_UP_ALLOWANCE_TICKS,
                            );
                            admitted.push(host_tick);
                            start_tick = start_tick.wrapping_add(stamp_step);
                        }
                    }
                }
                assert_within_window_bound(
                    &admitted,
                    recovery_ticks,
                    &format!("stamp {stamp_step}"),
                );
                assert!(admitted.len() as u32 >= 600 / recovery_ticks);
            }
        }
    }

    /// The bound holds for arbitrary stamps: wrapped jumps, stamps behind the
    /// recorded recovery, and releases stamped anywhere, charged or not.
    #[test]
    fn cadence_arbitrary_stamps_and_releases_cannot_exceed_window_bound() {
        let mut next = xorshift(0x9e37_79b9_7f4a_7c15);
        for recovery_ticks in [1, 8, 30] {
            let mut cadence = ActivationCadence::default();
            let mut admitted = Vec::new();
            for host_tick in 0..2000u32 {
                for _ in 0..3 {
                    let start_tick = next() as u32;
                    if !cadence.host_time_allows(0, host_tick, false)
                        || cadence.client_spacing(weapon(), 0, start_tick, false)
                            == CadenceVerdict::Refused
                    {
                        continue;
                    }
                    let token = token(start_tick);
                    cadence.begin(token, 0, host_tick, token.start_tick);
                    let roll = next();
                    if roll & 1 == 1 {
                        cadence.release(token, (roll >> 8) as u32, host_tick);
                    }
                    cadence.recovery_began(
                        token,
                        weapon(),
                        recovery_ticks,
                        None,
                        roll & 2 == 2,
                        host_tick,
                        CATCH_UP_ALLOWANCE_TICKS,
                    );
                    admitted.push(host_tick);
                }
            }
            assert!(admitted.len() as u32 >= 2000 / (recovery_ticks + CADENCE_TOLERANCE_TICKS));
            assert_within_window_bound(&admitted, recovery_ticks, "arbitrary stamps");
        }
    }

    /// A host weapon in this model: the machine's own cooldown, which an
    /// eligible start zeroes and a fired shot restarts, as `guard_initiation`
    /// and the machine do. It counts down every host tick, never slower.
    struct HostWeapon {
        weapon: EntityId,
        slot: u8,
        recovery_ticks: u32,
        cool_at: u32,
        admitted: Vec<u32>,
    }

    impl HostWeapon {
        fn new(raw: u32, slot: u8, recovery_ticks: u32) -> Self {
            Self {
                weapon: EntityId::from_raw(raw),
                slot,
                recovery_ticks,
                cool_at: 0,
                admitted: Vec::new(),
            }
        }

        /// One stamped start through the lane, the guard, and the machine.
        fn attempt(
            &mut self,
            cadence: &mut ActivationCadence,
            start_tick: u32,
            lane: ActivationLane,
            host_tick: u32,
        ) -> Option<CadenceVerdict> {
            self.attempt_trailing(
                cadence,
                start_tick,
                lane,
                host_tick,
                start_tick,
                CATCH_UP_ALLOWANCE_TICKS,
            )
        }

        /// `attempt`, delivered when the newest command received was
        /// `newest_tick`, with `cool_ticks` since the weapon's last departed
        /// recovery ended.
        fn attempt_trailing(
            &mut self,
            cadence: &mut ActivationCadence,
            start_tick: u32,
            lane: ActivationLane,
            host_tick: u32,
            newest_tick: u32,
            cool_ticks: u32,
        ) -> Option<CadenceVerdict> {
            if !cadence.host_time_allows(self.slot, host_tick, false) {
                return None;
            }
            let verdict = cadence.client_spacing(self.weapon, self.slot, start_tick, false);
            let cooled = verdict == CadenceVerdict::Eligible || host_tick >= self.cool_at;
            if verdict == CadenceVerdict::Refused || !cooled {
                return None;
            }
            let token = ActivationToken { start_tick, lane };
            cadence.begin(token, self.slot, host_tick, newest_tick);
            cadence.recovery_began(
                token,
                self.weapon,
                self.recovery_ticks,
                None,
                false,
                host_tick,
                cool_ticks,
            );
            self.cool_at = host_tick + self.recovery_ticks;
            self.admitted.push(host_tick);
            Some(verdict)
        }

        /// The host charges a departed weapon's owed ticks to its cooldown.
        fn depart(&mut self, owed: impl IntoIterator<Item = (EntityId, u32)>, host_tick: u32) {
            for (weapon, ticks) in owed {
                if weapon == self.weapon {
                    self.cool_at = self.cool_at.max(host_tick + ticks);
                }
            }
        }

        fn assert_window_bound(&self, label: &str) {
            assert_within_window_bound(&self.admitted, self.recovery_ticks, label);
        }
    }

    /// Two weapons in two slots, each start stamped arbitrarily: every weapon
    /// keeps its own record through the switches and its own window bound.
    #[test]
    fn cadence_alternating_weapons_under_stamping_each_keep_their_own_bound() {
        let mut next = xorshift(0x2545_f491_4f6c_dd1d);
        for (recovery_a, recovery_b) in [(8, 12), (1, 30), (9, 9)] {
            let mut cadence = ActivationCadence::default();
            let mut weapons = [
                HostWeapon::new(9, 0, recovery_a),
                HostWeapon::new(10, 1, recovery_b),
            ];
            let mut unrecorded = [0; 2];
            let mut stamp = 1000u32;
            for host_tick in 0..1500u32 {
                for attempt in 0..6u32 {
                    // Alternate weapons every few attempts; stamps lead,
                    // trail, or jump arbitrarily.
                    let index = ((host_tick + attempt) / 3 % 2) as usize;
                    stamp = match next() % 4 {
                        0 => next() as u32,
                        1 => stamp.wrapping_sub(5),
                        _ => stamp.wrapping_add(weapons[index].recovery_ticks),
                    };
                    let lane = if next() & 1 == 0 {
                        ActivationLane::Primary
                    } else {
                        ActivationLane::Secondary
                    };
                    if weapons[index].attempt(&mut cadence, stamp, lane, host_tick)
                        == Some(CadenceVerdict::Unrecorded)
                    {
                        unrecorded[index] += 1;
                    }
                }
            }
            for weapon in &weapons {
                weapon.assert_window_bound("alternating");
                assert!(
                    weapon.admitted.len() as u32
                        >= 1500 / (weapon.recovery_ticks + CADENCE_TOLERANCE_TICKS) / 2,
                    "each weapon still fires: {}",
                    weapon.admitted.len()
                );
            }
            assert_eq!(
                unrecorded,
                [1, 1],
                "a switch never loses a weapon's record; only its first start is unrecorded"
            );
        }
    }

    /// The host player's cooldown freezes while its weapon is holstered. A
    /// stamping client switching A→B→A must not find that time already counted:
    /// its first A start after the switch waits for the frozen remainder, less
    /// only the tolerance every cadence path grants.
    #[test]
    fn cadence_switch_back_under_stamping_cannot_beat_the_host_players_frozen_remainder() {
        const LONG: u32 = 30;
        let mut cadence = ActivationCadence::default();
        let mut rifle = HostWeapon::new(9, 0, LONG);
        let mut stamp = 1000u32;
        assert_eq!(
            rifle.attempt(&mut cadence, stamp, ActivationLane::Primary, 0),
            Some(CadenceVerdict::Unrecorded)
        );
        // Wielded for two host ticks, then holstered while the client fires slot 1.
        let (holstered_at, back_at) = (3u32, 43u32);
        for host_tick in 1..back_at {
            cadence.holster_others(u8::from(host_tick >= holstered_at), host_tick, |_| false);
        }
        // The host player's cooldown counts wielded ticks only.
        let host_player_earliest = LONG + (back_at - holstered_at);
        let mut first = None;
        for host_tick in back_at..back_at + LONG {
            cadence.holster_others(0, host_tick, |_| false);
            stamp = stamp.wrapping_add(1000);
            if first.is_none()
                && rifle
                    .attempt(&mut cadence, stamp, ActivationLane::Primary, host_tick)
                    .is_some()
            {
                first = Some(host_tick);
            }
        }
        assert_eq!(
            first,
            Some(host_player_earliest - CADENCE_TOLERANCE_TICKS),
            "counting the holstered ticks would have admitted it on host tick {back_at}"
        );
    }

    // Regression: a backlog's commands after a weapon switch resolved while the
    // earlier weapon's start still waited in the lane. Naming the new slot, they
    // froze that weapon's recovery under its own start, which then waited until
    // its claim lagged past the allowance and was refused.
    #[test]
    fn cadence_retained_start_is_not_frozen_by_a_switch_stamped_after_it() {
        use super::super::{HostCommandQueues, neutral_sim_command};
        const CLIENT: u64 = 7;
        const LONG: u32 = 16;
        const SECOND: u32 = 2 + LONG;
        // The first start trails the newest command by the two-tick playout
        // margin when delivered. Unrecorded, it is credited that much earlier.
        const FIRST_START_LAG: u32 = 2;
        // The client fires slot 1 at ticks 2 and 18, one recovery apart, then
        // switches to slot 0 from tick 19.
        let stamped = |tick: u32| {
            let mut command =
                crate::netcode::wire_convert::sim_command_to_input(&neutral_sim_command(0.0), tick);
            command.movement.firing_slot = u8::from(tick <= SECOND);
            if tick == 2 || tick == SECOND {
                command.activation.initiation = Some(postretro_net::wire::WireActivationToken {
                    start_tick: tick,
                    lane: 0,
                });
            }
            command
        };
        let mut queues = HostCommandQueues::new();
        for tick in 0..2 {
            assert!(queues.ingest(CLIENT, &stamped(tick)));
        }
        let mut first = None;
        for tick in 2..5 {
            assert!(queues.ingest(CLIENT, &stamped(tick)));
            let resolved = queues.resolve_tick(CLIENT).unwrap();
            first = first.or(resolved.command.activation.initiation);
        }
        let first = first.expect("the first start is delivered on its own tick");
        queues.activation_recovery_began(CLIENT, first, weapon(), LONG, None, false);
        // A stall delivers the rest at once; the trim keeps only commands that
        // already name slot 0.
        for tick in 5..=40 {
            assert!(queues.ingest(CLIENT, &stamped(tick)));
        }
        let resolved: Vec<_> = (41..47)
            .map(|tick| {
                queues.ingest(CLIENT, &stamped(tick));
                queues.resolve_tick(CLIENT).unwrap()
            })
            .collect();
        assert!(
            resolved[0].client_tick > SECOND,
            "the backlog takes the trim"
        );
        assert!(resolved.iter().all(|r| r.rejected_activation.is_none()));
        let delivered = resolved
            .iter()
            .position(|r| {
                r.command
                    .activation
                    .initiation
                    .is_some_and(|token| token.start_tick == SECOND)
            })
            .expect("the slot 1 start is delivered");
        assert_eq!(resolved[delivered].command.firing_slot, 1);
        // Host time since the first start's credit covers the recovery, less the
        // tolerance, on the fifth host tick after the stall.
        assert_eq!(
            delivered,
            (LONG - CADENCE_TOLERANCE_TICKS - 1 - FIRST_START_LAG) as usize,
            "held only by host time, never by the later switch"
        );
    }

    #[test]
    fn cadence_release_clears_only_departed_weapons_and_reports_owed_credit() {
        let mut cadence = ActivationCadence::default();
        let mut rifle = HostWeapon::new(9, 0, R);
        let mut launcher = HostWeapon::new(10, 1, 30);
        assert!(
            rifle
                .attempt(&mut cadence, 100, ActivationLane::Primary, 0)
                .is_some()
        );
        // Compressed delivery credits the next start at its client spacing: 8.
        assert!(
            rifle
                .attempt(&mut cadence, 108, ActivationLane::Primary, 1)
                .is_some()
        );
        assert!(
            launcher
                .attempt(&mut cadence, 109, ActivationLane::Primary, 1)
                .is_some()
        );
        let held = |slot: usize| (slot == 1).then(|| EntityId::from_raw(10));
        let owed: Vec<_> = cadence.release_departed(held, 3).collect();
        assert_eq!(
            owed,
            vec![(rifle.weapon, 8 + R - 3)],
            "the dropped rifle owes one recovery after its credit, not after its host fire"
        );
        assert_eq!(
            cadence.client_spacing(rifle.weapon, 0, 1000, false),
            CadenceVerdict::Unrecorded,
            "a departed weapon's record can never authorize"
        );
        assert!(cadence.host_time_allows(0, 3, false));
        assert_eq!(
            cadence.client_spacing(launcher.weapon, 1, 139, false),
            CadenceVerdict::Eligible,
            "the weapon still held keeps its record"
        );
        assert_eq!(cadence.release_departed(held, 3).count(), 0);
        // A weapon handed into a slot whose record it never made displaces it.
        let other = EntityId::from_raw(11);
        cadence.begin(token(140), 1, 40, 140);
        cadence.recovery_began(
            token(140),
            other,
            R,
            None,
            false,
            40,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        let held = |slot: usize| (slot == 1).then_some(other);
        assert_eq!(
            cadence.release_departed(held, 40).collect::<Vec<_>>(),
            vec![(launcher.weapon, 0)]
        );
    }

    /// Dropping and picking a weapon back up between stamped starts cannot
    /// restart its credit: its cooldown carries what the record owed.
    #[test]
    fn cadence_drop_and_pickup_under_stamping_cannot_exceed_window_bound() {
        let mut next = xorshift(0x9e37_79b9_7f4a_7c15);
        for recovery_ticks in [1, 4, 8, 9, 30] {
            for stamp_step in [recovery_ticks, 1000] {
                let mut cadence = ActivationCadence::default();
                let mut rifle = HostWeapon::new(9, 0, recovery_ticks);
                let mut start_tick = u32::MAX - 500;
                let mut away_until = 0;
                for host_tick in 0..900u32 {
                    let held = host_tick >= away_until;
                    if held && next().is_multiple_of(5) {
                        // Drop now, pick up one to three ticks later.
                        away_until = host_tick + 1 + (next() % 3) as u32;
                    }
                    let holding = host_tick >= away_until;
                    let owed: Vec<_> = cadence
                        .release_departed(
                            |slot| (holding && slot == 0).then_some(rifle.weapon),
                            host_tick,
                        )
                        .collect();
                    rifle.depart(owed, host_tick);
                    if !holding {
                        continue;
                    }
                    for _ in 0..4 {
                        if rifle
                            .attempt(&mut cadence, start_tick, ActivationLane::Primary, host_tick)
                            .is_some()
                        {
                            start_tick = start_tick.wrapping_add(stamp_step);
                        }
                    }
                }
                rifle.assert_window_bound(&format!("drop and pickup, stamp {stamp_step}"));
                assert!(rifle.admitted.len() as u32 >= 900 / (recovery_ticks + 3) / 3);
            }
        }
    }

    // Regression: a weapon's first start, unrecorded, was credited at the host
    // tick a stall delivered it, so its backlog drained one shot per recovery
    // and the rest of the hold lagged by the stall.
    #[test]
    fn cadence_unrecorded_start_after_a_stall_credits_back_by_its_lag() {
        let mut cadence = ActivationCadence::default();
        // A hold's first start at client tick 100 reaches the host at host tick
        // 30, when commands through 132 have arrived.
        cadence.begin(token(100), 0, 30, 132);
        cadence.recovery_began(
            token(100),
            weapon(),
            R,
            None,
            false,
            30,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        for start in [108, 116, 124, 132] {
            assert!(
                admit(&mut cadence, start, 30),
                "start {start} drains at once"
            );
        }

        // A weapon whose departed recovery ended only 5 ticks ago claims no
        // credit before that end.
        let mut cadence = ActivationCadence::default();
        cadence.begin(token(100), 0, 30, 132);
        cadence.recovery_began(token(100), weapon(), R, None, false, 30, 5);
        assert!(admit(&mut cadence, 108, 30), "credit 25, claim 33");
        assert!(!admit(&mut cadence, 116, 30), "claim 41 waits");
    }

    #[test]
    fn cadence_record_naming_another_weapon_never_credits_the_bound_weapon() {
        let mut cadence = ActivationCadence::default();
        assert!(admit(&mut cadence, 100, 0));
        // Another weapon now holds slot 0 and fires far ahead in client ticks.
        let other = EntityId::from_raw(10);
        cadence.begin(token(200), 0, 10, 200);
        cadence.recovery_began(
            token(200),
            other,
            R,
            None,
            false,
            10,
            CATCH_UP_ALLOWANCE_TICKS,
        );
        assert!(
            cadence.host_time_allows(0, 10, false),
            "credited at its own delivery, not continuing the rifle's chain"
        );
    }

    /// Unrecorded starts credited back by how far they trailed the newest
    /// command, through drops and pickups, stay within the window bound: no
    /// credit precedes the end of the departed record's owed recovery.
    #[test]
    fn cadence_trailing_unrecorded_starts_through_drop_and_pickup_cannot_exceed_window_bound() {
        use super::super::departed_weapons::DepartedWeapons;
        let mut next = xorshift(0x5851_f42d_4c95_7f2d);
        for recovery_ticks in [1, 4, 8, 9, 30] {
            for stamp_step in [recovery_ticks, 1000] {
                let mut cadence = ActivationCadence::default();
                let mut departed = DepartedWeapons::default();
                let mut rifle = HostWeapon::new(9, 0, recovery_ticks);
                let mut start_tick = u32::MAX - 500;
                let mut away_until = 0;
                for host_tick in 0..900u32 {
                    departed.advance();
                    let held = host_tick >= away_until;
                    if held && next().is_multiple_of(5) {
                        away_until = host_tick + 1 + (next() % 3) as u32;
                    }
                    let holding = host_tick >= away_until;
                    let owed: Vec<_> = cadence
                        .release_departed(
                            |slot| (holding && slot == 0).then_some(rifle.weapon),
                            host_tick,
                        )
                        .collect();
                    for &(weapon, ticks) in &owed {
                        departed.depart(weapon, ticks);
                    }
                    rifle.depart(owed, host_tick);
                    if !holding {
                        continue;
                    }
                    for _ in 0..4 {
                        let newest = start_tick.wrapping_add((next() % 60) as u32);
                        let cool = departed.cool_ticks(rifle.weapon);
                        if rifle
                            .attempt_trailing(
                                &mut cadence,
                                start_tick,
                                ActivationLane::Primary,
                                host_tick,
                                newest,
                                cool,
                            )
                            .is_some()
                        {
                            start_tick = start_tick.wrapping_add(stamp_step);
                        }
                    }
                }
                rifle.assert_window_bound(&format!("trailing, stamp {stamp_step}"));
                assert!(rifle.admitted.len() as u32 >= 900 / (recovery_ticks + 3) / 3);
            }
        }
    }
}
