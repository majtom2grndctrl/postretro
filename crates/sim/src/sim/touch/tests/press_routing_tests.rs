//! Whether a press goes to an item, or to the trigger and the seam it was
//! pressed in, through the whole fixed tick.

use std::cell::RefCell;

use glam::Vec3;
use postretro_entities::data_descriptors::WhenFull;
use postretro_entities::{
    EntityId, SeamComponent, Transform, TriggerActivation, TriggerCommand, TriggerFireMode,
    TriggerVolumeComponent,
};
use postretro_level_format::environment_volumes::{EnvironmentBrush, EnvironmentPlane};
use postretro_level_format::seams::{SeamActivation, SeamMode, SeamRecord, SeamsSection};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;

use super::dropped_scene::{Press, Scene, TICK_DT};
use super::*;
use crate::ai_host::AiTickResult;
use crate::kinematic_mover::MoverTickStateTable;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::trigger_volume_bridge::TriggerVolumeBridge;
use crate::seam_stage::SeamStage;
use crate::seam_system::SeamBindingTable;
use crate::sim::tests::{remote_command, sim_command};
use crate::sim::{
    PostMovementCommand, SeamTickContext, TimingGate, TriggerTickContext,
    simulate_tick_with_presentation_aim,
};
use crate::trigger_bindings::TriggerBindingTable;
use crate::trigger_system::TriggerSystem;

/// Who owns the second pawn of a scene, from afar.
const CLIENT: u64 = 7;
const NEAR: Vec3 = Vec3::new(0.0, 1.0, -0.6);

/// A scene whose first pawn is the local player, standing in a use trigger and
/// a use seam.
struct Switches {
    scene: Scene,
    trigger: EntityId,
    bridge: TriggerVolumeBridge,
    system: TriggerSystem,
    seams: SeamStage,
}

/// What one tick's presses worked.
#[derive(Debug, PartialEq, Eq)]
struct Worked {
    trigger: bool,
    seam: bool,
}

const BOTH: Worked = Worked {
    trigger: true,
    seam: true,
};
const NEITHER: Worked = Worked {
    trigger: false,
    seam: false,
};

impl Switches {
    fn new(when_full: WhenFull, slots: u8) -> Self {
        let scene = Scene::new(when_full, slots);
        let mut bridge = TriggerVolumeBridge::new();
        let trigger = {
            let mut registry = scene.ctx.registry.borrow_mut();
            registry.mark_local_player_pawn(scene.pawns[0]).unwrap();
            let trigger = registry.spawn(Transform::default());
            let volume = TriggerVolumeComponent::new(
                TriggerActivation::Use,
                String::new(),
                String::new(),
                String::new(),
                TriggerCommand::Start,
                TriggerFireMode::Multiple,
                // It is armed again a tick later, and until then shows it fired.
                1.0,
                true,
            );
            registry.set_component(trigger, volume).unwrap();
            bridge.insert_for_test(trigger, Vec3::splat(-4.0), Vec3::splat(4.0));
            trigger
        };
        let mut switches = Self {
            scene,
            trigger,
            bridge,
            system: TriggerSystem::default(),
            seams: SeamStage::default(),
        };
        switches.rebuild_seam();
        switches
    }

    /// A seam lets a player who used it use it again only once they have left.
    fn rebuild_seam(&mut self) {
        let record = SeamRecord {
            source_entity: 1,
            name: "door".into(),
            target: "next".into(),
            activation: SeamActivation::Use,
            mode: SeamMode::Classic,
            enabled_on_spawn: true,
            brushes: vec![cube(4.0)],
            landmark_origin: [0.0; 3],
            landmark_yaw: 0.0,
            reactions: Default::default(),
        };
        let section = SeamsSection {
            seams: vec![record],
        };
        self.seams = SeamStage::install(&section, false);
        let mut registry = self.scene.ctx.registry.borrow_mut();
        let seam = registry.spawn(Transform::default());
        let component = SeamComponent {
            index: 0,
            source_entity: 1,
            name: "door".into(),
            armed: true,
            reactions: Default::default(),
        };
        registry.set_component(seam, component).unwrap();
        self.seams.bind_entity(0, seam);
    }

    fn player(&self, pawn: EntityId) -> PlayerId {
        if pawn == self.scene.pawns[0] {
            PlayerId::Local(pawn)
        } else {
            PlayerId::Remote(CLIENT)
        }
    }

    fn press(&mut self, pressed: &[(EntityId, Press)]) -> Worked {
        let mut presses = TouchPresses::default();
        for &(pawn, press) in pressed {
            presses.press(
                self.player(pawn),
                press == Press::Use,
                press == Press::Drop,
                press == Press::Trade,
            );
        }
        let remote: Vec<_> = self.scene.pawns[1..]
            .iter()
            .map(|&pawn| remote_command(pawn, None, 1, 1, false, false))
            .collect();
        let ctx = &self.scene.ctx;
        simulate_tick_with_presentation_aim(
            ctx.registry.clone(),
            &floor_world(),
            &HitZoneStore::new(),
            None,
            postretro_collision::EnvironmentView::level_only(-9.81),
            false,
            0.0,
            (0.0, 0.0),
            &mut ProgressTracker::new(),
            |_, _, _, _| AiTickResult {
                events: vec![],
                projectile_spawns: vec![],
            },
            &[],
            &mut MoverTickStateTable::default(),
            &remote,
            &sim_command(false, false),
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            TICK_DT,
            &mut self.scene.system,
            &mut Default::default(),
            &self.scene.descriptors,
            0,
            &Default::default(),
            &RefCell::default(),
            &Default::default(),
            None,
            &presses,
            Some(TriggerTickContext {
                item_points: None,
                teleporters: None,
                seams: Some(SeamTickContext {
                    stage: &mut self.seams,
                    bindings: &SeamBindingTable::default(),
                }),
                system: &mut self.system,
                bridge: &self.bridge,
                bindings: &TriggerBindingTable::default(),
                slot_table: ctx.slot_table.clone(),
                script_ctx: Some(ctx.clone()),
                auto_close_timers: None,
                use_edges: &presses.use_pressed,
            }),
            |_, _, _| {},
            |_| {},
            TimingGate::OFF,
        );
        let registry = ctx.registry.borrow();
        let trigger = registry
            .get_component::<TriggerVolumeComponent>(self.trigger)
            .unwrap();
        Worked {
            trigger: trigger.rearm_remaining_ms > 0.0,
            seam: !self.seams.take_activations(SeamMode::Classic).is_empty(),
        }
    }

    fn choice(&self) -> PressChoice {
        self.scene
            .system
            .choice(PlayerId::Local(self.scene.pawns[0]))
    }

    /// Take the switch and the seam out of reach.
    fn walk_off(&mut self) {
        self.bridge
            .insert_for_test(self.trigger, Vec3::splat(80.0), Vec3::splat(81.0));
        self.seams = SeamStage::default();
    }
}

fn cube(half: f32) -> EnvironmentBrush {
    let plane = |normal: Vec3| EnvironmentPlane {
        normal: normal.to_array(),
        distance: half,
    };
    EnvironmentBrush {
        aabb_min: [-half; 3],
        aabb_max: [half; 3],
        planes: [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .flat_map(|axis| [plane(axis), plane(-axis)])
            .collect(),
    }
}

#[test]
fn item_beats_trigger_and_seam_trade_yields_to_switch_trades_flag_and_p11_contention() {
    // With an item to take, the press takes it, one of them, and works nothing.
    let mut switches = Switches::new(WhenFull::Trade, 2);
    let pawn = switches.scene.pawns[0];
    let first = switches.scene.place("rifle", NEAR);
    let second = switches.scene.place("shotgun", Vec3::new(0.5, 1.0, -0.6));
    switches.press(&[]);
    let taken = ItemChoice {
        item: first,
        trades: false,
    };
    assert_eq!(switches.choice().by_use, Some(taken), "a slot is free");
    assert_eq!(switches.press(&[(pawn, Press::Use)]), NEITHER);
    assert_eq!(switches.scene.carried(pawn), [first]);
    assert_eq!(switches.press(&[(pawn, Press::Use)]), NEITHER);
    assert_eq!(switches.scene.carried(pawn), [first, second]);

    // With none, both work, as they do for a player with no item near.
    assert_eq!(switches.choice().by_use, None);
    assert!(switches.choice().world_use);
    assert_eq!(switches.press(&[(pawn, Press::Use)]), BOTH);

    // A press that would only trade is the switch's.
    switches.rebuild_seam();
    let pistol = switches.scene.place("pistol", NEAR);
    switches.press(&[]);
    assert_eq!(switches.choice().by_use, None);
    let traded = ItemChoice {
        item: pistol,
        trades: true,
    };
    assert_eq!(switches.choice().by_trade, Some(traded));
    assert_eq!(switches.press(&[(pawn, Press::Use)]), BOTH);
    assert!(switches.scene.on_floor(pistol));

    // Away from it, the press trades and says so.
    switches.walk_off();
    switches.press(&[]);
    assert_eq!(switches.choice().by_use, Some(traded));
    assert!(!switches.choice().world_use);
    switches.press(&[(pawn, Press::Use)]);
    assert_eq!(switches.scene.in_hand(pawn), Some(pistol));
    assert!(switches.scene.on_floor(first));
}

#[test]
fn of_two_players_pressing_for_one_item_neither_works_the_switch() {
    let mut switches = Switches::new(WhenFull::Leave, 1);
    let local = switches.scene.pawns[0];
    let remote = switches.scene.add_player(Vec3::new(1.2, 1.3, 0.0), 1);
    let item = switches.scene.place("rifle", Vec3::new(0.6, 1.0, -0.6));

    let worked = switches.press(&[(local, Press::Use), (remote, Press::Use)]);

    assert_eq!(worked, NEITHER);
    let carried = [local, remote].map(|pawn| switches.scene.carried(pawn));
    assert_eq!(carried.concat(), [item], "one of them has it");

    // It is gone: the next press of either works the switch.
    assert_eq!(switches.press(&[(remote, Press::Use)]), BOTH);
}

#[test]
fn trade_wieldable_works_no_trigger_and_no_seam() {
    let mut switches = Switches::new(WhenFull::Leave, 1);
    let pawn = switches.scene.pawns[0];
    assert_eq!(switches.press(&[(pawn, Press::Trade)]), NEITHER);
    let held = switches.scene.give(pawn, "pistol");
    let item = switches.scene.place("rifle", NEAR);
    assert_eq!(switches.press(&[(pawn, Press::Trade)]), NEITHER);
    assert_eq!(switches.scene.in_hand(pawn), Some(item));
    assert!(switches.scene.on_floor(held));
}

#[test]
fn a_switch_that_cannot_fire_yet_is_nothing_to_press_for() {
    let mut switches = Switches::new(WhenFull::Trade, 1);
    let pawn = switches.scene.pawns[0];
    switches.seams = SeamStage::default();
    let edit = |switches: &Switches, edit: fn(&mut TriggerVolumeComponent)| {
        let mut registry = switches.scene.ctx.registry.borrow_mut();
        let trigger = registry.get_component::<TriggerVolumeComponent>(switches.trigger);
        let mut trigger = trigger.unwrap().clone();
        edit(&mut trigger);
        registry.set_component(switches.trigger, trigger).unwrap();
    };
    switches.press(&[]);
    assert!(switches.choice().world_use);
    for unable in [
        (|trigger| trigger.armed = false) as fn(&mut TriggerVolumeComponent),
        |trigger| {
            trigger.fire_mode = TriggerFireMode::Once;
            trigger.latched = true;
        },
        |trigger| trigger.rearm_remaining_ms = 5000.0,
    ] {
        edit(&switches, unable);
        switches.press(&[]);
        assert!(!switches.choice().world_use);
        edit(&switches, |trigger| {
            trigger.armed = true;
            trigger.fire_mode = TriggerFireMode::Multiple;
            trigger.latched = false;
            trigger.rearm_remaining_ms = 0.0;
        });
    }

    // So a press beside it trades.
    edit(&switches, |trigger| trigger.armed = false);
    switches.scene.give(pawn, "pistol");
    let item = switches.scene.place("rifle", NEAR);
    switches.press(&[(pawn, Press::Use)]);
    assert_eq!(switches.scene.in_hand(pawn), Some(item));
}
