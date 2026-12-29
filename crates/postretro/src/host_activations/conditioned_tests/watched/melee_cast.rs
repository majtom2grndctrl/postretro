// The watched pawn as a swordsman: two weapons of two stances each and a rifle in its
// slots, and a knife for quick melee, each strike and stance with clips of its own.
// See: context/lib/testing_guide.md

use postretro_model::ModelHandle;
use postretro_model::gltf_loader::SocketBinding;
use serde_json::Value;

use super::cast::HAND;
use super::*;
use crate::weapon_actions::machine_test_fixtures::BODY;
use crate::weapon_actions::melee_test_fixtures::{
    self as moves, AXE_VIEW, BLADE_VIEW, Clip, KNIFE_VIEW, RIFLE_VIEW, at_tick, moving,
};

pub(super) const BLADE: Option<&str> = ORIGIN;
pub(super) const AXE: Option<&str> = TARGET;
pub(super) const RIFLE: Option<&str> = THIRD;
pub(super) const KNIFE: &str = "knife";
const BLADE_SLOT: usize = 0;
const AXE_SLOT: usize = 1;
pub(super) const RIFLE_SLOT: usize = 2;

/// Ticks a watcher draws behind the host, more than a snapshot takes on [`links`] with
/// a few lost on the way.
pub(super) const WELL_BEHIND: f64 = 40.0;

/// Ticks past a strike's last by which every peer has heard that it ended, a snapshot or
/// two lost. Until then a body holds the last frame, as it does for a reload.
pub(super) const END_HEARD: u32 = 6;

impl Cast {
    /// A blade in hand, then an axe, then a rifle, and `knife` for quick melee.
    pub(super) fn melee(blade: Value, knife: Value) -> Self {
        let mut cast = Self::new(timed(0, 0));
        let slots = [blade, moves::axe(), moves::rifle(), moves::rifle()];
        for (slot, weapon) in slots.into_iter().enumerate() {
            let weapon = moves::entity(SLOT_NAMES[slot], weapon).weapon.unwrap();
            cast.edit(slot, |_, held| *held = weapon);
        }
        cast.descriptors.push(moves::entity(KNIFE, knife));
        let player = &mut cast.descriptors[0];
        player.weapon_speed = None;
        moves::teach_moves(player);
        player.inventory.as_mut().unwrap().quick_melee =
            postretro_entities::QuickMeleeChoice::Weapon(KNIFE.to_owned());
        let hand = [(HAND, SocketBinding::SkinnedJoint(0))];
        for path in [BODY, BLADE_VIEW, AXE_VIEW, KNIFE_VIEW, RIFLE_VIEW] {
            let model = moves::moves_model(&hand);
            cast.models.insert_for_test(ModelHandle::from(path), model);
        }
        cast
    }
}

/// The links a pinned ordering runs on: the mandated one, and one whose one-way delay
/// is 250 ms with the same jitter and loss.
pub(super) fn links() -> [LinkConfig; 2] {
    let slow = LinkConfig {
        delay: 250,
        ..lossy()
    };
    [lossy(), slow]
}

/// `cast`'s pawn with its shooter and one watcher over `link`, at rest and drawn.
pub(super) fn swordsman(cast: Cast, link: LinkConfig) -> Watched {
    let mut watched = Watched::new(cast, link);
    let watcher = watched.watch_and_settle(link);
    watched.watchers[watcher].clock = Clock::Behind(WELL_BEHIND);
    watched.idle(60);
    watched
}

pub(super) fn swinging() -> sim::SimCommand {
    firing()
}

pub(super) fn stabbing() -> sim::SimCommand {
    held(ActivationLane::Quick, true)
}

pub(super) fn next_stance() -> sim::SimCommand {
    let mut command = neutral();
    command.attack_mode_selector.next = 1;
    command
}

pub(super) fn to_blade() -> sim::SimCommand {
    selecting(BLADE_SLOT)
}

pub(super) fn to_axe() -> sim::SimCommand {
    selecting(AXE_SLOT)
}

/// What a peer's frame shows on the body.
pub(super) fn body(frame: &Drawn) -> Clip {
    moving(&frame.layer)
}

impl Watched {
    /// Run `command`, and on until the host records a strike of the blade in hand or of
    /// the quick weapon. Returns the record.
    pub(super) fn strike(&mut self, command: sim::SimCommand) -> wire::WireWeaponAction {
        let since = self.now();
        self.step(command);
        self.idle_until(|watched| {
            let record = watched.record();
            record.is_some_and(|record| {
                record.start_tick > since
                    && matches!(record.kind, wire::WireWeaponActionKind::Strike(_))
            })
        });
        self.record().unwrap()
    }
}

/// `log` shows `clip` through every tick of `strike` it drew before `until`, each at the
/// phase the record gives it. Returns how many frames that was.
#[track_caller]
pub(super) fn assert_swings(
    who: &str,
    log: &Log,
    clip: &str,
    strike: &wire::WireWeaponAction,
    until: f64,
) -> usize {
    let ticks = strike.duration_ms * 60 / 1000;
    let start = f64::from(strike.start_tick);
    let swings = log
        .frames()
        .iter()
        .filter(|frame| frame.tick >= start && frame.tick < (start + f64::from(ticks)).min(until));
    let mut frames = 0;
    for frame in swings {
        let into = (frame.tick - start) as f32;
        assert!(
            at_tick(body(frame), clip, into, ticks),
            "{who}: {:?} on tick {}, {into} into `{clip}`",
            body(frame),
            frame.tick
        );
        frames += 1;
    }
    frames
}

/// What `log` rests in from `tick` on, each clip once in a row.
pub(super) fn clips_from(log: &Log, tick: f64) -> Vec<Option<&'static str>> {
    let frames = log.frames().iter().filter(|frame| frame.tick >= tick);
    let mut clips: Vec<_> = frames
        .map(|frame| body(frame).map(|(clip, _)| clip))
        .collect();
    clips.dedup();
    clips
}

/// The shooter's own body goes through `clips`, and is in the phase of its record in
/// each of `swings`. Its clock is the shipped one, which can reach a swing or its end
/// just before the news of it does.
#[track_caller]
pub(super) fn assert_own_body(
    watched: &Watched,
    clips: &[&'static str],
    swings: &[(&str, wire::WireWeaponAction)],
) {
    let log = &watched.owner.body;
    let shown: Vec<_> = clips.iter().copied().map(Some).collect();
    assert_eq!(clips_from(log, 0.0), shown, "the shooter's own body");
    for (clip, swing) in swings {
        let ticks = swing.duration_ms * 60 / 1000;
        for frame in log.frames() {
            if body(frame).is_some_and(|(shown, _)| shown == *clip) {
                let into = (frame.tick - f64::from(swing.start_tick)) as f32;
                assert!(
                    at_tick(body(frame), clip, into.min(ticks as f32), ticks),
                    "{:?}, {into} into the shooter's own `{clip}`",
                    body(frame)
                );
            }
        }
    }
}
