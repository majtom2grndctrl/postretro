//! Owner-scoped activation settlement independent of movement-command progress.
use postretro_foundation::{
    ActivatedWeapon, ActivationId, ActivationLane, ActivationProgram, ActivationStep,
    ActivationToken, ShotId,
};
use std::collections::{HashMap, VecDeque};

const RECORD_LIMIT: usize = 64;
const RETENTION_TICKS: u32 = 120;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrdinalStatus {
    Unknown,
    Pending { deadline: u32 },
    Authorized,
    Rejected,
}

/// At most one token for each of a pawn's two weapons, such as what each runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeaponTokens([Option<ActivationToken>; ActivatedWeapon::COUNT]);

impl WeaponTokens {
    pub fn on(self, weapon: ActivatedWeapon) -> Option<ActivationToken> {
        self.0[weapon.index()]
    }

    pub fn iter(self) -> impl Iterator<Item = ActivationToken> {
        self.0.into_iter().flatten()
    }

    pub fn contains(self, token: ActivationToken) -> bool {
        self.on(token.lane.weapon()) == Some(token)
    }

    pub fn filter(self, keep: impl Fn(ActivationToken) -> bool) -> Self {
        Self(self.0.map(|token| token.filter(|&token| keep(token))))
    }
}

impl FromIterator<ActivationToken> for WeaponTokens {
    fn from_iter<I: IntoIterator<Item = ActivationToken>>(tokens: I) -> Self {
        let mut held = Self::default();
        for token in tokens {
            held.0[token.lane.weapon().index()] = Some(token);
        }
        held
    }
}

impl From<Option<ActivationToken>> for WeaponTokens {
    fn from(token: Option<ActivationToken>) -> Self {
        token.into_iter().collect()
    }
}

#[derive(Debug, Clone)]
struct LiveActivation {
    id: ActivationId,
    weapon: Option<postretro_entities::EntityId>,
    shot_count: u8,
    decided: u16,
    authorized: u16,
    deadlines: [u32; 16],
}
#[derive(Debug, Clone)]
struct TerminalActivation {
    live: LiveActivation,
    terminated_tick: u32,
}
#[derive(Debug, Default)]
struct ClientLedger {
    /// One execution for each of the pawn's weapons. What may run beside what
    /// is the pawn gate's to say, which every start passes in the machine.
    live: [Option<LiveActivation>; ActivatedWeapon::COUNT],
    terminal: VecDeque<TerminalActivation>,
    /// The newest settled start of each lane.
    settled_start: [Option<u32>; ActivationLane::COUNT],
}
impl ClientLedger {
    fn live(&self, id: ActivationId) -> Option<&LiveActivation> {
        self.live[id.token.lane.weapon().index()]
            .as_ref()
            .filter(|live| live.id == id)
    }
    fn is_settled(&self, token: ActivationToken) -> bool {
        self.settled_start[token.lane.index()]
            .is_some_and(|watermark| tick_le(token.start_tick, watermark))
    }
}
#[derive(Debug, Default)]
pub struct HostActivationLedger {
    clients: HashMap<u64, ClientLedger>,
}
impl HostActivationLedger {
    /// Check replay/concurrency admission before the weapon machine can debit a
    /// shot. Only its successful initiation subsequently creates a live record.
    pub fn can_accept(&self, client: u64, id: ActivationId, tick: u32) -> bool {
        self.clients.get(&client).is_none_or(|state| {
            state.live[id.token.lane.weapon().index()].is_none()
                && !state.terminal.iter().any(|record| {
                    record.live.id == id
                        && tick.wrapping_sub(record.terminated_tick) < RETENTION_TICKS
                })
                && !state.is_settled(id.token)
        })
    }

    /// The one instance owned by this client's current execution on `weapon`.
    /// Terminal bindings are deliberately excluded from command routing.
    pub fn live_binding(
        &self,
        client: u64,
        weapon: ActivatedWeapon,
    ) -> Option<(ActivationId, postretro_entities::EntityId)> {
        let live = self.clients.get(&client)?.live[weapon.index()].as_ref()?;
        Some((live.id, live.weapon?))
    }

    /// Every execution this client has live.
    pub fn live(&self, client: u64) -> WeaponTokens {
        self.clients
            .get(&client)
            .into_iter()
            .flat_map(|state| state.live.iter().flatten())
            .map(|live| live.id.token)
            .collect()
    }

    /// Bind an admitted initiation to the instance outside this pure identity ledger.
    /// Returning false prevents replay and concurrent execution; it never replaces a live activation.
    pub fn accept(
        &mut self,
        client: u64,
        id: ActivationId,
        weapon: postretro_entities::EntityId,
        program: &ActivationProgram,
        tick: u32,
    ) -> bool {
        if !self.can_accept(client, id, tick) {
            return false;
        }
        let state = self.clients.entry(client).or_default();
        prune(state, tick);
        let lifetime = program.charge.map_or(0, |c| c.full_ticks + 3600);
        let mut live = LiveActivation {
            id,
            weapon: Some(weapon),
            shot_count: program.shot_count(),
            decided: 0,
            authorized: 0,
            deadlines: [tick.wrapping_add(lifetime + RETENTION_TICKS); 16],
        };
        if program.charge.is_none() {
            schedule(&mut live, program, tick);
        }
        state.live[id.token.lane.weapon().index()] = Some(live);
        true
    }
    pub fn execution(
        &mut self,
        client: u64,
        token: ActivationToken,
        program: &ActivationProgram,
        tick: u32,
    ) {
        if let Some(live) = self
            .clients
            .get_mut(&client)
            .and_then(|s| s.live[token.lane.weapon().index()].as_mut())
            .filter(|l| l.id.token == token)
        {
            schedule(live, program, tick);
        }
    }
    pub fn bound_weapon(
        &self,
        client: u64,
        id: ActivationId,
    ) -> Option<postretro_entities::EntityId> {
        let state = self.clients.get(&client)?;
        state.live(id).and_then(|live| live.weapon).or_else(|| {
            state
                .terminal
                .iter()
                .find(|record| record.live.id == id)
                .and_then(|record| record.live.weapon)
        })
    }
    pub fn settle_shot(&mut self, client: u64, shot: ShotId, authorized: bool) {
        if shot.ordinal >= 16 {
            return;
        }
        if let Some(live) = self
            .clients
            .get_mut(&client)
            .and_then(|s| s.live[shot.lane.weapon().index()].as_mut())
            .filter(|l| l.id == shot.activation() && shot.ordinal < l.shot_count)
        {
            let bit = 1 << shot.ordinal;
            if live.decided & bit != 0 {
                return;
            }
            live.decided |= bit;
            if authorized {
                live.authorized |= bit;
            }
        }
    }
    /// Reject unissued ordinals; previously authorized projectile shots keep their own lifetime.
    pub fn terminal(&mut self, client: u64, id: ActivationId, tick: u32) {
        let state = self.clients.entry(client).or_default();
        prune(state, tick);
        if state.terminal.iter().any(|t| t.live.id == id) {
            return;
        }
        let settled = state.is_settled(id.token);
        let live = state.live[id.token.lane.weapon().index()].take_if(|live| live.id == id);
        if live.is_none() && settled {
            return;
        }
        let live = live.unwrap_or(LiveActivation {
            id,
            weapon: None,
            shot_count: 0,
            decided: 0,
            authorized: 0,
            deadlines: [tick; 16],
        });
        if !settled {
            state.settled_start[id.token.lane.index()] = Some(id.token.start_tick);
        }
        if state.terminal.len() == RECORD_LIMIT {
            state.terminal.pop_front();
        }
        state.terminal.push_back(TerminalActivation {
            live,
            terminated_tick: tick,
        });
    }
    pub fn status(&self, client: u64, shot: ShotId, tick: u32) -> OrdinalStatus {
        let Some(state) = self.clients.get(&client) else {
            return OrdinalStatus::Unknown;
        };
        if let Some(live) = state.live(shot.activation()) {
            if shot.ordinal >= live.shot_count {
                return OrdinalStatus::Rejected;
            }
            let bit = 1 << shot.ordinal;
            return if live.authorized & bit != 0 {
                OrdinalStatus::Authorized
            } else if live.decided & bit != 0 {
                OrdinalStatus::Rejected
            } else {
                OrdinalStatus::Pending {
                    deadline: live.deadlines[usize::from(shot.ordinal)],
                }
            };
        }
        if let Some(record) = state.terminal.iter().find(|t| {
            t.live.id == shot.activation() && tick.wrapping_sub(t.terminated_tick) < RETENTION_TICKS
        }) {
            return if shot.ordinal < 16 && record.live.authorized & (1 << shot.ordinal) != 0 {
                OrdinalStatus::Authorized
            } else {
                OrdinalStatus::Rejected
            };
        }
        if state.is_settled(shot.activation().token) {
            OrdinalStatus::Rejected
        } else {
            OrdinalStatus::Unknown
        }
    }
    pub fn remove_client(&mut self, client: u64) {
        self.clients.remove(&client);
    }
    pub fn prune(&mut self, tick: u32) {
        for state in self.clients.values_mut() {
            prune(state, tick);
        }
    }
}
fn tick_le(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) <= 0
}
fn prune(state: &mut ClientLedger, tick: u32) {
    state
        .terminal
        .retain(|t| tick.wrapping_sub(t.terminated_tick) < RETENTION_TICKS);
}
fn schedule(live: &mut LiveActivation, program: &ActivationProgram, tick: u32) {
    let mut offset = 0u32;
    let mut ordinal = 0;
    for step in program.steps.iter() {
        match step {
            ActivationStep::Shot => {
                live.deadlines[ordinal] = tick.wrapping_add(offset + RETENTION_TICKS);
                ordinal += 1;
            }
            ActivationStep::Wait { ticks } => offset += ticks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_foundation::ActivationLane;
    fn id(start_tick: u32) -> ActivationId {
        ActivationId {
            pawn: 4,
            token: ActivationToken {
                start_tick,
                lane: ActivationLane::Secondary,
            },
        }
    }
    fn program() -> ActivationProgram {
        ActivationProgram::new(
            vec![
                ActivationStep::Shot,
                ActivationStep::Wait { ticks: 2 },
                ActivationStep::Shot,
            ],
            None,
            18,
        )
        .unwrap()
    }
    fn shot(id: ActivationId, ordinal: u8) -> ShotId {
        ShotId::from_parts(id.pawn, id.token.start_tick, id.token.lane, ordinal)
    }
    #[test]
    fn activation_ledger_admission_guard_tracks_only_the_actual_bound_execution() {
        let mut ledger = HostActivationLedger::default();
        let weapon = postretro_entities::EntityId::from_raw(9);
        assert!(ledger.can_accept(7, id(10), 100));
        assert!(
            ledger.live_binding(7, ActivatedWeapon::InHand).is_none(),
            "checking admission does not start execution"
        );
        assert!(ledger.accept(7, id(10), weapon, &program(), 100));
        assert_eq!(
            ledger.live_binding(7, ActivatedWeapon::InHand),
            Some((id(10), weapon))
        );
        assert!(!ledger.can_accept(7, id(11), 100));
        assert!(!ledger.accept(
            7,
            id(11),
            postretro_entities::EntityId::from_raw(10),
            &program(),
            100
        ));
        assert_eq!(
            ledger.live_binding(7, ActivatedWeapon::InHand),
            Some((id(10), weapon)),
            "refusing another request cannot repoint the live binding"
        );
        ledger.settle_shot(7, shot(id(10), 0), true);
        ledger.terminal(7, id(10), 101);
        assert!(ledger.live_binding(7, ActivatedWeapon::InHand).is_none());
        assert_eq!(ledger.bound_weapon(7, id(10)), Some(weapon));
        assert!(!ledger.can_accept(7, id(10), 101));
        assert!(ledger.can_accept(7, id(11), 101));
        assert_eq!(
            ledger.status(7, shot(id(10), 0), 101),
            OrdinalStatus::Authorized
        );
    }

    #[test]
    fn a_quick_start_runs_beside_the_hands_execution_and_each_lane_settles_alone() {
        let entity = postretro_entities::EntityId::from_raw;
        let on = |lane, start_tick| ActivationId {
            pawn: 4,
            token: ActivationToken { start_tick, lane },
        };
        let mut ledger = HostActivationLedger::default();
        let (rifle, knife) = (
            on(ActivationLane::Primary, 10),
            on(ActivationLane::Quick, 10),
        );
        assert_ne!(shot(rifle, 0), shot(knife, 0), "one tick, two shots");
        assert!(ledger.accept(7, rifle, entity(9), &program(), 100));
        assert!(
            ledger.accept(7, knife, entity(8), &program(), 100),
            "the same client tick, on the other weapon"
        );
        assert_eq!(ledger.live(7).iter().count(), 2);
        ledger.settle_shot(7, shot(knife, 0), true);
        ledger.terminal(7, rifle, 101);
        assert_eq!(
            ledger.live_binding(7, ActivatedWeapon::Quick),
            Some((knife, entity(8)))
        );
        assert_eq!(
            ledger.status(7, shot(knife, 0), 101),
            OrdinalStatus::Authorized
        );
        assert!(!ledger.can_accept(7, on(ActivationLane::Quick, 11), 101));
        ledger.terminal(7, knife, 101);
        assert!(!ledger.can_accept(7, knife, 101), "a replay");
        ledger.terminal(7, on(ActivationLane::Primary, 40), 101);
        assert!(
            ledger.can_accept(7, on(ActivationLane::Quick, 11), 101),
            "a later start settled on another lane"
        );
        assert!(!ledger.can_accept(7, on(ActivationLane::Primary, 11), 101));
    }

    #[test]
    fn activation_ledger_charge_release_schedules_actual_future_ordinals() {
        let mut ledger = HostActivationLedger::default();
        let mut charged = program();
        charged.charge = Some(postretro_foundation::ChargeTiming {
            min_ticks: 2,
            full_ticks: 60,
        });
        assert!(ledger.accept(
            7,
            id(10),
            postretro_entities::EntityId::from_raw(9),
            &charged,
            100
        ));
        assert_eq!(
            ledger.status(7, shot(id(10), 1), 101),
            OrdinalStatus::Pending { deadline: 3880 }
        );
        ledger.execution(7, id(10).token, &charged, 140);
        assert_eq!(
            ledger.status(7, shot(id(10), 0), 140),
            OrdinalStatus::Pending { deadline: 260 }
        );
        assert_eq!(
            ledger.status(7, shot(id(10), 1), 140),
            OrdinalStatus::Pending { deadline: 262 }
        );
        ledger.settle_shot(7, shot(id(10), 0), false);
        ledger.terminal(7, id(10), 140);
        assert_eq!(
            ledger.status(7, shot(id(10), 0), 140),
            OrdinalStatus::Rejected
        );
        assert_eq!(
            ledger.status(7, shot(id(10), 1), 140),
            OrdinalStatus::Rejected
        );
    }

    #[test]
    fn activation_ledger_terminal_preserves_authorized_and_rejects_future_ordinals() {
        let mut ledger = HostActivationLedger::default();
        assert!(ledger.accept(
            7,
            id(10),
            postretro_entities::EntityId::from_raw(9),
            &program(),
            100
        ));
        ledger.settle_shot(7, shot(id(10), 0), true);
        ledger.terminal(7, id(10), 101);
        assert_eq!(
            ledger.status(7, shot(id(10), 0), 101),
            OrdinalStatus::Authorized
        );
        assert_eq!(
            ledger.status(7, shot(id(10), 1), 101),
            OrdinalStatus::Rejected
        );
        assert!(!ledger.accept(
            7,
            id(10),
            postretro_entities::EntityId::from_raw(9),
            &program(),
            102
        ));
    }
    #[test]
    fn activation_ledger_watermark_survives_eviction_and_does_not_settle_live_future() {
        let mut ledger = HostActivationLedger::default();
        for start in 0..65 {
            ledger.terminal(7, id(start), 100);
        }
        assert_eq!(ledger.clients[&7].terminal.len(), 64);
        assert_eq!(
            ledger.status(7, shot(id(0), 0), 101),
            OrdinalStatus::Rejected
        );
        assert!(ledger.accept(
            7,
            id(65),
            postretro_entities::EntityId::from_raw(9),
            &program(),
            101
        ));
        assert_eq!(
            ledger.status(7, shot(id(65), 1), 101),
            OrdinalStatus::Pending { deadline: 223 }
        );
        // Settling an unknown later request cannot settle a live earlier ordinal.
        ledger.terminal(7, id(66), 102);
        assert_eq!(
            ledger.status(7, shot(id(65), 1), 102),
            OrdinalStatus::Pending { deadline: 223 }
        );
    }
    #[test]
    fn activation_ledger_duplicate_terminal_does_not_refresh_first_termination() {
        let mut ledger = HostActivationLedger::default();
        ledger.terminal(7, id(1), 0);
        ledger.terminal(7, id(1), 119);
        ledger.prune(120);
        assert!(ledger.clients[&7].terminal.is_empty());
        assert!(!ledger.accept(
            7,
            id(1),
            postretro_entities::EntityId::from_raw(9),
            &program(),
            121
        ));
    }
}
