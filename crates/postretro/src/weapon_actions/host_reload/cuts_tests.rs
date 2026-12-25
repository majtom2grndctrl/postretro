// Tests: how long a cut waits, and what ends the wait. What an accept makes of one is
// proven over the shipped host's answers.

use postretro_entities::Transform;

use super::*;

fn declared(id: u32) -> PendingSwitchDeclaration {
    PendingSwitchDeclaration {
        declaration_id: id,
        target_slot: 1,
        held_origin_slot: 0,
        rollback_slot: 0,
        rollback_last_weapon_slot: None,
    }
}

struct Rig {
    registry: EntityRegistry,
    accepts: ClientAccepts,
    switches: VecDeque<PendingSwitchDeclaration>,
    starts: ActivationRecords,
    cuts: ReloadCuts,
}

impl Rig {
    fn new() -> (Self, [EntityId; 2]) {
        let mut registry = EntityRegistry::new();
        let weapons = [(); 2].map(|()| registry.spawn(Transform::default()));
        let rig = Self {
            registry,
            accepts: ClientAccepts::default(),
            switches: VecDeque::new(),
            starts: ActivationRecords::default(),
            cuts: ReloadCuts::default(),
        };
        (rig, weapons)
    }

    fn resolve(&mut self, now: f64) {
        let answers = HostAnswers {
            accepts: &self.accepts,
            switches: &self.switches,
            starts: &self.starts,
        };
        self.cuts.resolve(now, answers, &self.registry);
    }
}

#[test]
fn a_cut_ends_its_own_weapons_reload_until_the_input_is_refused() {
    let (mut rig, [cut, other]) = Rig::new();
    rig.switches.extend([declared(4), declared(5)]);
    rig.cuts.cut(cut, CutBy::Switch(4), 10.0);
    rig.cuts.cut(other, CutBy::Switch(5), 12.0);
    rig.resolve(20.0);
    for weapon in [cut, other] {
        assert!(rig.cuts.ended(weapon, 0) && rig.cuts.ended(weapon, u32::MAX));
        assert!(!rig.cuts.gave_back(weapon));
    }

    // The first is answered by nothing but leaving the queue.
    rig.switches.pop_front();
    rig.resolve(21.0);
    assert!(rig.cuts.gave_back(cut) && !rig.cuts.ended(cut, 0));
    assert!(!rig.cuts.gave_back(other) && rig.cuts.ended(other, 0));
    rig.resolve(22.0);
    assert!(!rig.cuts.gave_back(cut), "it was given back once");
    assert!(!rig.cuts.ended(cut, 0));
}

/// A start that the host dropped at its intake is never answered, and one this client
/// keeps no record of awaits nothing.
#[test]
fn an_unanswered_cut_waits_so_long_and_no_longer() {
    let (mut rig, [weapon, _]) = Rig::new();
    rig.switches.push_back(declared(0));
    rig.cuts.cut(weapon, CutBy::Switch(0), 100.0);
    rig.resolve(100.0 + MAX_WAIT_TICKS);
    assert!(rig.cuts.ended(weapon, 0));
    rig.resolve(101.0 + MAX_WAIT_TICKS);
    assert!(rig.cuts.gave_back(weapon) && !rig.cuts.ended(weapon, 0));

    let start = ActivationToken {
        start_tick: 7,
        lane: postretro_foundation::ActivationLane::Primary,
    };
    rig.cuts.cut(weapon, CutBy::Start(start), 2000.0);
    assert!(rig.cuts.ended(weapon, 0));
    rig.resolve(2000.0);
    assert!(!rig.cuts.ended(weapon, 0));
}

/// Shots of one start come tick after tick, and are one cut.
#[test]
fn a_start_cuts_once() {
    let (mut rig, [weapon, _]) = Rig::new();
    rig.switches.push_back(declared(3));
    for at in 0..50 {
        rig.cuts.cut(weapon, CutBy::Switch(3), f64::from(at));
    }
    assert_eq!(rig.cuts.pending.len(), 1);
}
