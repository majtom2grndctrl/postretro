// The shooter's pawn as every other peer draws and hears it: the host seat, and
// clients that watch from their own links.
// See: context/lib/testing_guide.md · context/lib/networking.md §Host-side
// remote-pawn presentation

//! [`Watched`] wraps a [`Fixture`]. One [`step`](Watched::step) is one fixed tick and
//! one drawn frame on every peer:
//!
//! 1. the shooter predicts and sends, and the host simulates, records and publishes
//!    through the shipped paths, snapshots and cues included;
//! 2. the host seat ([`HostSeat`]) and each [`Watcher`] advance the pawn's weapon and
//!    body as the frame loop does, and the shooter's own machine ([`Owner`]) its view,
//!    its HUD and its own body;
//! 3. each peer logs a [`Drawn`].
//!
//! **Ticks.** Everything here is in the unit records and snapshots carry
//! ([`netcode::stamp_of_running_tick`]). [`Watched::now`] is the stamp of the last
//! tick run, so a watcher `n` behind draws `now - n`. The shooter's own command ticks
//! are another count; [`applied`](Watched::applied) turns one into its stamp.
//!
//! **Clocks.** A watcher draws at a set distance behind the host rather than at one
//! derived from its link, so a test can name the tick each frame shows, move the
//! clock, or leave it unnamed ([`Watcher::clock`]).
//!
//! The owner's body and HUD run on the client's shipped clock, off its link.
//!
//! A watcher joins whenever [`Watched::watch`] is called, mid-run too.

use super::receive_alternate::HostSession;
use super::switch_timing::weapon_actions::{reloading, resync, short_weapon};
use super::switch_timing::{
    Observer, SLOT_NAMES, SlotTimings, SwitchSetup, selecting, switch_descriptors,
};
use super::*;
use crate::weapon_actions::WeaponActions;
use postretro_entities::ScriptCtx;
use postretro_entities::components::inventory::Inventory;
use postretro_foundation::{ReloadStyle, Seat, WeaponClipAction};

use cast::Cast;
use drawn::{Drawn, Log};
use host_seat::HostSeat;
use owner::Owner;
use watcher::{Clock, Watcher};

mod cast;
mod drawn;
mod host_seat;
mod owner;
mod throws;
mod watcher;

mod bandwidth_measurement;
mod host_seat_tests;
mod hot_reload_tests;
mod late_join_tests;
mod late_news_tests;
mod lifecycle_tests;
mod lost_news_tests;
mod melee_cast;
mod observer_tests;
mod owner_body_tests;
mod owner_clock_tests;
mod owner_cut_tests;
mod owner_lifecycle_tests;
mod owner_tests;
mod quick_strike_tests;
mod shot_source_tests;
mod shot_tests;
mod stance_tests;
mod strike_tests;
mod struck_body_tests;
mod switch_tests;
mod throw_direction_tests;
mod thrown_effect_tests;
mod trail_tests;

/// Ticks a watcher draws behind the host unless its test says otherwise.
const BEHIND: f64 = 8.0;

struct Watched {
    fixture: Fixture,
    host: HostSeat,
    watchers: Vec<Watcher>,
    owner: Owner,
    /// Each change of what the host's pawn really holds and does, by the stamp of the
    /// tick that made it.
    truth: Vec<Truth>,
    /// Draw a frame only every this many ticks.
    ticks_a_frame: u32,
    /// The shooter's next command tick.
    next: u32,
}

#[derive(Debug, Clone, PartialEq)]
struct Truth {
    stamp: u32,
    weapon: Option<String>,
    record: Option<wire::WireWeaponAction>,
}

impl Watched {
    /// `cast`'s pawn on the host, with its shooter joined over `link` and at rest.
    fn new(cast: Cast, link: LinkConfig) -> Self {
        Self::hosted(cast, link, None)
    }

    /// [`Self::new`] on a host whose ticks start from a script context, as shipped ones
    /// do: a respawn asked of it happens. Returns that context.
    fn scripted(mut cast: Cast, link: LinkConfig) -> (Self, ScriptCtx) {
        let mut ctx = ScriptCtx::new();
        ctx.slot_table = cast.client_ctx.slot_table.clone();
        // Its own would read a store this host never declared.
        cast.descriptors[0].weapon_speed = None;
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(cast.descriptors);
        // Committing them stamped their life states' ids.
        cast.descriptors = ctx.data_registry.borrow().entities.clone();
        let host = HostSession {
            ctx,
            seat: Seat(1),
            seed: None,
        };
        let watched = Self::hosted(cast, link, Some(host));
        let ctx = watched.fixture.host_ctx.clone().unwrap();
        (watched, ctx)
    }

    fn hosted(cast: Cast, link: LinkConfig, host: Option<HostSession>) -> Self {
        let mut fixture = Fixture::with_switch_setup(SwitchSetup {
            client_ctx: cast.client_ctx,
            host_descriptors: cast.descriptors.clone(),
            client_descriptors: cast.client.unwrap_or_else(|| cast.descriptors.clone()),
            observer_slots: ScriptCtx::new().slot_table,
            host,
            payload_after_baseline: false,
            link,
        });
        fixture.zones = cast.models;
        fixture.weapon_cues = Some(Default::default());
        fixture.attach_owner();
        Self {
            host: HostSeat::new(&cast.descriptors),
            fixture,
            watchers: Vec::new(),
            owner: Owner::default(),
            truth: Vec::new(),
            ticks_a_frame: 1,
            next: 90,
        }
    }

    /// Join another client over `link`, drawing [`BEHIND`] the host. It sees the pawn
    /// once its handshake and first baseline are through.
    fn watch(&mut self, link: LinkConfig) -> usize {
        // The fixture's own observer is client 8.
        let id = 20 + self.watchers.len() as u64;
        let watcher = Watcher::join(&mut self.fixture, id, link);
        self.watchers.push(watcher);
        self.watchers.len() - 1
    }

    /// [`Self::watch`], and run until the watcher has drawn the pawn for a while.
    fn watch_and_settle(&mut self, link: LinkConfig) -> usize {
        let index = self.watch(link);
        for _ in 0..600 {
            self.step(neutral());
            if self.watchers[index].log.frames().len() > 30 {
                return index;
            }
        }
        panic!("watcher {index} never drew the pawn");
    }

    /// The stamp of the last tick run.
    fn now(&self) -> u32 {
        netcode::stamp_of_completed_ticks(self.fixture.tick)
    }

    /// Run one tick on `command`, then draw a frame on every peer.
    fn step(&mut self, command: sim::SimCommand) {
        let in_tick = self.fixture.tick;
        self.fixture.step(self.next, command);
        let ran = self.next;
        self.next += 1;
        self.note_truth();
        let draws = in_tick.is_multiple_of(self.ticks_a_frame);
        self.host.observe_tick(&mut self.fixture, in_tick);
        if draws {
            self.host.draw(&mut self.fixture);
        }
        let now = self.now();
        self.owner
            .draw(&mut self.fixture, ran, now, self.ticks_a_frame);
        for watcher in &mut self.watchers {
            watcher.receive(&mut self.fixture);
            if draws {
                watcher.draw(&self.fixture, now);
            }
        }
    }

    fn note_truth(&mut self) {
        let registry = self.fixture.host.borrow();
        let inventory = registry.get_component::<Inventory>(self.fixture.host_actors.pawn);
        let held = inventory.ok().and_then(Inventory::active_wieldable);
        let weapon = held.and_then(|weapon| {
            let provenance = registry
                .get_component::<DescriptorProvenance>(weapon)
                .ok()?;
            Some(provenance.canonical_name.clone())
        });
        let record = self.record();
        drop(registry);
        let last = self.truth.last();
        if last.is_none_or(|last| (&last.weapon, last.record) != (&weapon, record)) {
            self.truth.push(Truth {
                stamp: self.now(),
                weapon,
                record,
            });
        }
    }

    /// The records the host has made since tick `since`, each with the tick it ended.
    fn actions_since(&self, since: u32) -> Vec<(wire::WireWeaponAction, u32)> {
        let truth = self.truth.iter().zip(self.truth.iter().skip(1));
        truth
            .filter(|(began, _)| began.stamp >= since)
            .filter_map(|(began, ended)| Some((began.record?, ended.stamp)))
            .collect()
    }

    /// Run `ticks`, the first of them on `press`. Returns that one's command tick.
    fn press(&mut self, press: sim::SimCommand, ticks: u32) -> u32 {
        let pressed = self.next;
        self.step(press);
        self.idle(ticks - 1);
        pressed
    }

    fn idle(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.step(neutral());
        }
    }

    /// Idle until `done`, which has ten seconds to come.
    #[track_caller]
    fn idle_until(&mut self, done: impl Fn(&Self) -> bool) {
        for _ in 0..600 {
            if done(self) {
                return;
            }
            self.idle(1);
        }
        panic!("it never came");
    }

    /// The stamp of the host tick that ran the shooter's command `command_tick`.
    fn applied(&self, command_tick: u32) -> u32 {
        let mut resolved = self.fixture.resolved_commands.iter();
        let (in_tick, _) = resolved
            .find(|(_, resolved)| resolved.client_tick == command_tick)
            .expect("the host ran the command");
        netcode::stamp_of_running_tick(*in_tick)
    }

    /// The pawn's record on the host, as of the last tick run.
    fn record(&self) -> Option<wire::WireWeaponAction> {
        let receive = self.fixture.receive.as_ref().unwrap();
        receive.set.weapon_action(self.fixture.host_actors.pawn)
    }

    /// Leave the weapon in `slot` three rounds short, reloading in `ms`.
    fn short(&self, slot: usize, style: ReloadStyle, ms: u32) {
        short_weapon(&self.fixture, slot, style, ms, 3);
    }

    /// Every peer but the shooter, by name.
    fn peers(&self) -> impl Iterator<Item = (String, &Log)> {
        let watchers = self.watchers.iter().enumerate();
        std::iter::once(("host seat".to_owned(), &self.host.log))
            .chain(watchers.map(|(index, watcher)| (format!("watcher {index}"), &watcher.log)))
    }

    /// Forget what every peer has drawn so far, and what the host did.
    fn clear_logs(&mut self) {
        self.truth.drain(..self.truth.len() - 1);
        self.host.log.clear();
        self.owner.clear();
        for watcher in &mut self.watchers {
            watcher.log.clear();
        }
    }
}

const ORIGIN: Option<&str> = Some(SLOT_NAMES[0]);
const TARGET: Option<&str> = Some(SLOT_NAMES[1]);
const THIRD: Option<&str> = Some(SLOT_NAMES[2]);

/// Every weapon lowers and raises in these.
fn timed(lower_ms: u32, raise_ms: u32) -> SlotTimings {
    [sim::EquipDurations { lower_ms, raise_ms }; 4]
}

fn dropping() -> sim::SimCommand {
    let mut command = neutral();
    command.drop_pressed = true;
    command.movement.drop_pressed = true;
    command
}

/// One round fired from a pressed trigger.
fn firing() -> sim::SimCommand {
    held(ActivationLane::Primary, true)
}

/// A link a peer half the world away has: 75 ms each way, and 5 % lost.
fn lossy() -> LinkConfig {
    mandated_link()
}

fn delayed(delay: u64) -> LinkConfig {
    LinkConfig {
        delay,
        ..LinkConfig::perfect()
    }
}
