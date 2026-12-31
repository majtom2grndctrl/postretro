//! Whether an activated seam may swap: once a Running frame, after its last
//! fixed tick, from the poses and doors that tick left. No tick runs before the
//! next redraw boundary, so a swap queued here carries what was asked about.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use std::time::Instant;

use postretro_entities::{EntityId, EntityRegistry, SeamEvent};
use postretro_foundation::CapsuleParams;
use postretro_level_format::seams::SeamMode;
use postretro_sim::seam_stage::pawn_capsule;
use postretro_sim::seam_system::SeamDoorEvent;

use super::arrivals::MappedArrival;
use super::queued_swap::QueuedSwap;
use super::report::CrossingNames;
use super::table::{
    Holder, Holders, Outcome, PrefetchReading, SeamReading, Side, door_outcome, takes_the_table,
};
use super::wait::{SeamWait, WaitEnd};
use super::{Prefetch, SeamScratch, Viewer};
use crate::App;
use crate::seam_crossing::body_fits_level;
use crate::session::role_state::SessionRole;

impl App {
    /// Answer the seamless seams activated since the last frame, and the one
    /// that waits. Once a Running frame, ticks or none, after them and before
    /// the frame's script drain. A client evaluates none: its host places it.
    ///
    /// What the seams tell reactions, in order, for that drain.
    #[must_use]
    pub(crate) fn evaluate_seams(&mut self, now: Instant) -> Vec<SeamDoorEvent> {
        let activated = self.seam_stage.take_activations(SeamMode::Seamless);
        let mut told = Vec::new();
        if self.session_role() == SessionRole::Client || self.seam_stage.is_inert() {
            return told;
        }
        let mut evaluating: Vec<u16> = activated
            .into_iter()
            .filter(|&seam| self.seam_leads_somewhere(seam))
            .collect();
        let waiting = self.seam_transition.waiting_seam();
        evaluating.extend(waiting);
        if evaluating.is_empty() {
            return told;
        }
        evaluating.sort_unstable();
        evaluating.dedup();
        let taker = takes_the_table(&evaluating, self.seam_transition.loaded_for(), |seam| {
            !self.viewers_inside(seam).is_empty()
        });
        if let Some(taker) = taker {
            if let Some(left) = waiting.filter(|&waiting| waiting != taker) {
                self.seam_transition.end_wait(WaitEnd::AnotherSeam, now);
                let inside = self.viewers_inside(left);
                told.push(self.door_event(left, SeamEvent::Cancelled, &inside));
            }
            evaluating = vec![taker];
        }
        for seam in evaluating {
            told.extend(self.evaluate_seam(seam, now));
        }
        told
    }

    fn evaluate_seam(&mut self, seam: u16, now: Instant) -> Option<SeamDoorEvent> {
        let reading = self.read_seam(seam);
        let transition = &mut self.seam_transition;
        let wait = transition.wait.as_mut().filter(|wait| wait.seam == seam);
        let wait_open = wait.is_some();
        let clock_expired = wait.is_some_and(|wait| wait.read(reading.prefetch, now));
        let event = match door_outcome(&reading, wait_open, clock_expired) {
            Outcome::Nothing => None,
            Outcome::Cancelled => {
                let why = match reading.inside.is_empty() {
                    true => WaitEnd::Emptied,
                    false => WaitEnd::Disarmed,
                };
                transition.end_wait(why, now);
                Some(SeamEvent::Cancelled)
            }
            Outcome::Waiting => {
                let names = self.crossing_names(seam);
                let holders = reading.holders.clone();
                let wait = SeamWait::open(seam, reading.prefetch, holders, names, now);
                self.seam_transition.open_wait(wait);
                Some(SeamEvent::Waiting)
            }
            Outcome::Hold => {
                transition.hold_wait(reading.holders, now);
                None
            }
            Outcome::Swap { ready_event } => {
                if ready_event {
                    transition.end_wait(WaitEnd::Ready, now);
                }
                transition.queued = transition
                    .prefetch
                    .as_ref()
                    .map(|&Prefetch { generation, .. }| QueuedSwap { seam, generation });
                ready_event.then_some(SeamEvent::Ready)
            }
            Outcome::Fallback => {
                if !self.another_level_is_asked_for() {
                    self.seam_transition.end_wait(WaitEnd::Fallback, now);
                    self.cross_behind_a_loading_screen(seam, &reading);
                } else if !wait_open {
                    // Should that lead nowhere, whoever stands in a touch seam
                    // sets it off again. A wait that is open asks by itself.
                    self.seam_stage.note_newly_armed(&[seam]);
                }
                None
            }
        };
        event.map(|event| self.door_event(seam, event, &reading.inside))
    }

    /// `event` of `seam`, with the players of `inside` in it.
    fn door_event(&self, index: u16, event: SeamEvent, inside: &[Viewer]) -> SeamDoorEvent {
        let pawns = self.session.iter().flat_map(|session| {
            let registry = session.scripting.script_ctx.registry.borrow();
            let pawns = inside.iter().filter_map(|viewer| viewer.pawn(&registry));
            pawns.collect::<Vec<EntityId>>()
        });
        SeamDoorEvent {
            index,
            event,
            activators: pawns.collect(),
        }
    }

    fn read_seam(&mut self, seam: u16) -> SeamReading {
        let mut reading = SeamReading {
            inside: self.viewers_inside(seam),
            armed: self.registry_says(|registry| self.seam_stage.armed(registry, seam)),
            prefetch: PrefetchReading::Loading,
            holders: Holders::new(),
        };
        // Nothing past the first row is asked of a seam it answers.
        if reading.inside.is_empty() || !reading.armed {
            return reading;
        }
        if self.registry_says(|registry| self.seam_stage.holds_an_npc(registry, seam)) {
            reading.holders.insert(Holder::Npc);
        }
        if self.seam_transition.has_failed(seam) || !self.running_window_at(seam) {
            reading.prefetch = PrefetchReading::Failed;
            return reading;
        }
        let mut scratch = std::mem::take(&mut self.seam_transition.scratch);
        self.add_what_the_held_level_holds_on(seam, &mut scratch, &mut reading.holders);
        self.seam_transition.scratch = scratch;
        let unready = [Holder::NotReady, Holder::ScriptVm, Holder::BlockedArrival];
        if !unready
            .iter()
            .any(|holder| reading.holders.contains(holder))
        {
            reading.prefetch = PrefetchReading::Ready;
        }
        reading
    }

    /// What keeps the players in `seam` from the level loaded for it, as they
    /// stand and as that level spawns.
    fn add_what_the_held_level_holds_on(
        &mut self,
        seam: u16,
        scratch: &mut SeamScratch,
        holders: &mut Holders,
    ) {
        let SeamScratch { arrivals, doors } = scratch;
        let loaded = self.seam_transition.loaded_for() == Some(seam);
        if !loaded || !self.map_arrivals(seam, arrivals) {
            holders.insert(Holder::NotReady);
            return;
        }
        let arrivals = arrivals.mapped();
        // Of these arrivals: another set's answer says nothing of them.
        let key = self.settle_key(seam, arrivals);
        let driven = self.held_level_is_driven_to(&key);
        // Lights were predicted for no one who only walked up to the seam, and
        // the answer counts the rows those change. While it waits, they are
        // predicted on every frame.
        if driven && self.seam_transition.waiting_seam() != Some(seam) {
            self.predict_held_promotions(arrivals);
        }
        if !driven || !self.held_level_has_settled() {
            holders.insert(Holder::NotReady);
        } else if !self.held_script_vm_is_built() {
            holders.insert(Holder::ScriptVm);
        }
        let told = self.read_live_doors(doors);
        for arrival in arrivals.iter().filter(|arrival| arrival.inside_seam) {
            let viewer = arrival.viewer;
            if viewer == Viewer::Local && !self.arrival_fits(arrival) {
                holders.insert(Holder::BlockedArrival);
            }
            let sight = told
                .then(|| self.seam_sight(seam, arrival, doors))
                .flatten();
            // What cannot be told is not blind, on either side.
            let eyes = [Side::Running, Side::Held]
                .into_iter()
                .filter(|&side| sight.is_none_or(|sight| !sight.is_blind_in(side)))
                .map(|side| Holder::Eye { viewer, side });
            holders.extend(eyes);
        }
    }

    /// Whether the host's body fits where `arrival` maps it, in the capsule the
    /// swap would spawn it with. A guest's is tested when they get there.
    fn arrival_fits(&self, arrival: &MappedArrival) -> bool {
        let (Some(bundle), Some(level)) = (self.level_loads.held_bundle(), self.held_level())
        else {
            return false;
        };
        let capsule: Option<CapsuleParams> = arrival
            .crouched
            .clone()
            .or_else(|| self.bundle_first_capsule(level));
        let collision = bundle.collision.at_spawn_state();
        capsule.is_some_and(|capsule| body_fits_level(&collision, arrival.body, &capsule))
    }

    /// Every player whose capsule is in `seam`, dead or alive, in viewer order.
    pub(super) fn viewers_inside(&self, seam: u16) -> Vec<Viewer> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let registry = session.scripting.script_ctx.registry.borrow();
        let local = registry.local_player_pawn();
        let host = local.map(|pawn| (Viewer::Local, pawn));
        let seats = session.seat_table.as_ref().map(|seats| seats.seats());
        let guests = seats.into_iter().flatten().filter_map(|seat| {
            let pawn = registry.pawn_for_seat(seat)?;
            (Some(pawn) != local).then_some((Viewer::Remote(seat), pawn))
        });
        let mut inside: Vec<Viewer> = host
            .into_iter()
            .chain(guests)
            .filter(|&(_, pawn)| {
                let capsule = pawn_capsule(&registry, pawn);
                capsule.is_some_and(|capsule| self.seam_stage.contains(seam, capsule))
            })
            .map(|(viewer, _)| viewer)
            .collect();
        inside.sort_unstable();
        inside
    }

    /// `asks` of the running level's entities; false with none.
    fn registry_says(&self, asks: impl FnOnce(&EntityRegistry) -> bool) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|session| asks(&session.scripting.script_ctx.registry.borrow()))
    }

    /// Whether the running level compiled a window at `seam`. Without one nothing
    /// is ever loaded ahead of it.
    fn running_window_at(&self, seam: u16) -> bool {
        let windows = self
            .level
            .as_ref()
            .and_then(|level| level.seam_windows.as_ref());
        windows.is_some_and(|windows| windows.record_for(usize::from(seam)).is_some())
    }

    pub(super) fn crossing_names(&self, seam: u16) -> CrossingNames {
        let record = self.seam_stage.record(seam);
        let (seam, to) = record
            .map(|record| (record.name.clone(), record.target.clone()))
            .unwrap_or_default();
        CrossingNames {
            seam,
            from: self.running_level_identity(),
            to,
        }
    }
}
