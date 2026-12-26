// Which of the host's reloads this client's own inputs have ended.
// See: context/lib/networking.md §Combat authority

//! A cut outranks the record from the press until the host answers the input. An accept
//! settles it by the tick the input was applied on: a reload of that weapon begun
//! before it is over. A refusal, and anything else that leaves the input with no answer
//! to come, gives the record back.

use std::collections::VecDeque;

use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::ActivationToken;
use postretro_net::wire::WireActivationToken;

use crate::client_weapon::ActivationRecords;
use crate::netcode::{ClientAccepts, PendingSwitchDeclaration};

/// Ticks a cut waits for an answer that may never come: a start the host dropped at its
/// intake gets none. Far past what the host's lanes hold an input for.
const MAX_WAIT_TICKS: f64 = 900.0;

/// The input that ended a reload, by the name the host answers it under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CutBy {
    /// A switch, by its declaration.
    Switch(u32),
    /// A start whose shot cancels a shell.
    Start(ActivationToken),
}

/// What the host has answered of this client's inputs, and what it still owes.
#[derive(Clone, Copy)]
pub(crate) struct HostAnswers<'a> {
    pub(crate) accepts: &'a ClientAccepts,
    pub(crate) switches: &'a VecDeque<PendingSwitchDeclaration>,
    pub(crate) starts: &'a ActivationRecords,
}

impl HostAnswers<'_> {
    /// The tick the host applied the input on, once it says so.
    fn accepted_on(&self, by: CutBy) -> Option<u32> {
        match by {
            CutBy::Switch(id) => Some(self.accepts.switch(id)?.host_tick),
            CutBy::Start(token) => {
                let token = WireActivationToken {
                    start_tick: token.start_tick,
                    lane: token.lane as u8,
                };
                Some(self.accepts.activation(token)?.host_tick)
            }
        }
    }

    fn owes(&self, by: CutBy) -> bool {
        match by {
            CutBy::Switch(id) => self.switches.iter().any(|it| it.declaration_id == id),
            CutBy::Start(token) => self.starts.awaits_answer(token),
        }
    }
}

#[derive(Clone, Debug)]
struct PendingCut {
    weapon: EntityId,
    by: CutBy,
    since: f64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ReloadCuts {
    pending: Vec<PendingCut>,
    /// The tick of the newest accepted cut of each weapon.
    settled: Vec<(EntityId, u32)>,
    /// Weapons whose reload the last [`Self::resolve`] gave back.
    given_back: Vec<EntityId>,
}

impl ReloadCuts {
    /// `by`, made at `at` on the view's timeline, ends whatever reload the host runs on
    /// `weapon`.
    pub(super) fn cut(&mut self, weapon: EntityId, by: CutBy, at: f64) {
        if self.pending.iter().all(|cut| cut.by != by) {
            self.pending.push(PendingCut {
                weapon,
                by,
                since: at,
            });
        }
    }

    pub(super) fn resolve(
        &mut self,
        now: f64,
        answers: HostAnswers<'_>,
        registry: &EntityRegistry,
    ) {
        let Self {
            pending,
            settled,
            given_back,
        } = self;
        given_back.clear();
        pending.retain(|cut| {
            let Some(tick) = answers.accepted_on(cut.by) else {
                let waits = answers.owes(cut.by) && now - cut.since <= MAX_WAIT_TICKS;
                if !waits {
                    given_back.push(cut.weapon);
                }
                return waits;
            };
            match settled.iter_mut().find(|(weapon, _)| *weapon == cut.weapon) {
                Some((_, newest)) => *newest = tick.max(*newest),
                None => settled.push((cut.weapon, tick)),
            }
            false
        });
        settled.retain(|(weapon, _)| registry.exists(*weapon));
    }

    /// Whether the last [`Self::resolve`] gave the reload of `weapon` back.
    pub(super) fn gave_back(&self, weapon: EntityId) -> bool {
        self.given_back.contains(&weapon)
    }

    /// Whether a reload of `weapon` that began on host tick `start` is over here.
    pub(super) fn ended(&self, weapon: EntityId, start: u32) -> bool {
        let settled = self.settled.iter();
        self.pending.iter().any(|cut| cut.weapon == weapon)
            || settled
                .filter(|(cut, _)| *cut == weapon)
                .any(|&(_, tick)| start < tick)
    }
}

#[cfg(test)]
#[path = "cuts_tests.rs"]
mod tests;
