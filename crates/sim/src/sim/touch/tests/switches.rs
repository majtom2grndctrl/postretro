//! Players in reach of a use trigger and a use seam, through the whole fixed
//! tick.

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
pub(super) const CLIENT: u64 = 7;
pub(super) const NEAR: Vec3 = Vec3::new(0.0, 1.0, -0.6);

/// A scene whose first pawn is the local player, standing in a use trigger and
/// a use seam.
pub(super) struct Switches {
    pub(super) scene: Scene,
    pub(super) trigger: EntityId,
    pub(super) bridge: TriggerVolumeBridge,
    pub(super) system: TriggerSystem,
    pub(super) seams: SeamStage,
}

/// What one tick's presses worked.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Worked {
    pub(super) trigger: bool,
    pub(super) seam: bool,
}

pub(super) const BOTH: Worked = Worked {
    trigger: true,
    seam: true,
};
pub(super) const NEITHER: Worked = Worked {
    trigger: false,
    seam: false,
};

impl Switches {
    pub(super) fn new(when_full: WhenFull, slots: u8) -> Self {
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
    pub(super) fn rebuild_seam(&mut self) {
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

    pub(super) fn player(&self, pawn: EntityId) -> PlayerId {
        if pawn == self.scene.pawns[0] {
            PlayerId::Local(pawn)
        } else {
            PlayerId::Remote(CLIENT)
        }
    }

    pub(super) fn press(&mut self, pressed: &[(EntityId, Press)]) -> Worked {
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

    pub(super) fn choice(&self) -> PressChoice {
        self.scene
            .system
            .choice(PlayerId::Local(self.scene.pawns[0]))
    }

    /// Take the switch and the seam out of reach.
    pub(super) fn walk_off(&mut self) {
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
