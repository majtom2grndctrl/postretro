// Test rig: the whole motion layer over a pawn that really switches, drops,
// vaults, reloads, fires and lands, presented on one timeline of frames.
// See: context/lib/testing_guide.md

use glam::{Mat4, Vec2, Vec3};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::{
    DescriptorComponentKind, DescriptorProvenance, DescriptorSpawnPath,
};
use postretro_entities::{
    EntityId, EntityTypeDescriptor, MovementEmission, ScriptCtx, Transform, WeaponEmission,
};
use postretro_foundation::{
    ActivationLane, ActivationStepDescriptor, ActivationToken, AmmoResource, MovementStateKind,
    PlayerMovementComponent, PlayerMovementDescriptor, PoseChannels, PoseParams, ReloadStyle,
    ShotId, VaultEntry, VaultParams, VaultPoseRow, VaultTrigger, ViewFeelParams,
    ViewmodelIdleDrift, ViewmodelKick, ViewmodelLookLag, ViewmodelMotionDescriptor,
    ViewmodelMotionGroup, ViewmodelMotionOffset, ViewmodelMotionPose, ViewmodelMotionRotation,
    ViewmodelReloadDip,
};
use postretro_physics::collision::CollisionWorld;
use postretro_physics::movement::{MovementInput, tick_with_immersion_and_armed};

use super::layer::ViewmodelMotion;
use super::offset::ViewmodelOffset;
use super::signals::{WeaponInHand, weapon_in_hand};
use super::{FrameClock, FrameInputs, ResolvedClips};
use crate::life_state_eye::LookTurn;
use crate::sim;
use crate::view_feel::presented_weight::MIN_RELEASE_S;
use crate::viewmodel::test_support::weapon_viewmodel_descriptor;

pub(crate) const TICK_60: f32 = 1.0 / 60.0;
pub(super) const EPS: f32 = 1.0e-4;
/// Frames at both ends of a tick and in its middle. A frame never reaches
/// alpha 1: that instant belongs to the next tick.
pub(super) const TICK_FRAMES: [f32; 3] = [0.0, 0.5, 0.999];
/// Where a renderer locked to the tick rate can sit inside every tick.
pub(super) const LOCKED_ALPHAS: [f32; 4] = [0.0, 0.3, 0.7, 0.999];

const EDGE_X: f32 = 5.0;
const LEDGE_TOP: f32 = 1.0;
/// Room ahead of the pawn, so a vault begins some ticks into a walk.
const RUN_UP: f32 = 1.5;

const MAGAZINE: u32 = 8;
const ROUNDS: &str = "rounds";

/// A dip along +X, which no lowered pose in these tests uses, so the offset's X
/// reads its weight alone.
pub(super) const DIP_RIGHT: f32 = 0.2;

pub(crate) fn reload_dip(ease_in: f32, ease_out: f32) -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        reload_dip: Some(ViewmodelMotionGroup::On(ViewmodelReloadDip {
            pose: ViewmodelMotionPose {
                position_from_center: ViewmodelMotionOffset {
                    right: DIP_RIGHT,
                    up: -0.1,
                    forward: 0.0,
                },
                rotation: ViewmodelMotionRotation {
                    roll: 12.0,
                    ..Default::default()
                },
            },
            ease_in,
            ease_out,
        })),
        ..Default::default()
    }
}

pub(super) fn look_lag(yaw: f32, pitch: f32, settle_rate: f32) -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        look_lag: Some(ViewmodelMotionGroup::On(ViewmodelLookLag {
            yaw,
            pitch,
            settle_rate,
        })),
        ..Default::default()
    }
}

/// A pose that moves one axis of each kind.
pub(super) fn delta(forward: f32, pitch: f32) -> ViewmodelMotionPose {
    ViewmodelMotionPose {
        position_from_center: ViewmodelMotionOffset {
            forward,
            ..Default::default()
        },
        rotation: ViewmodelMotionRotation {
            pitch,
            ..Default::default()
        },
    }
}

pub(super) fn fire_kick(pose: ViewmodelMotionPose, tension: f32) -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        fire_kick: Some(ViewmodelMotionGroup::On(ViewmodelKick { pose, tension })),
        ..Default::default()
    }
}

pub(super) fn landing_kick(pose: ViewmodelMotionPose, tension: f32) -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        landing_kick: Some(ViewmodelMotionGroup::On(ViewmodelKick { pose, tension })),
        ..Default::default()
    }
}

pub(super) fn idle_drift(pose: ViewmodelMotionPose, frequency: f32) -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        idle_drift: Some(ViewmodelMotionGroup::On(ViewmodelIdleDrift {
            pose,
            frequency,
        })),
        ..Default::default()
    }
}

/// Every channel at once, each strong enough to see.
pub(crate) fn every_channel() -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        lowered: None,
        vault: None,
        look_lag: look_lag(4.0, 3.0, 10.0).look_lag,
        fire_kick: fire_kick(delta(-0.05, 3.0), 12.0).fire_kick,
        landing_kick: landing_kick(delta(0.0, -4.0), 8.0).landing_kick,
        reload_dip: reload_dip(0.2, 0.2).reload_dip,
        idle_drift: idle_drift(delta(0.03, 2.0), 1.0).idle_drift,
        quick_melee: None,
    }
}

/// How a weapon reloads, and how many rounds it starts short.
#[derive(Debug, Clone, Copy)]
pub(super) struct Reload {
    pub(super) style: ReloadStyle,
    pub(super) ms: u32,
    pub(super) missing: u32,
}

/// One weapon the rig's pawn carries, as local content authors it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Weapon {
    pub(super) lower_ms: u32,
    pub(super) raise_ms: u32,
    pub(super) motion: Option<ViewmodelMotionDescriptor>,
    pub(super) reload: Option<Reload>,
    /// Pellets a shot throws; 0 leaves it at one.
    pub(super) pellets: u32,
    /// Gap in ms between the three shots of one press. 0 fires one.
    pub(super) burst_ms: u32,
}

pub(crate) fn weapon(lower_ms: u32, raise_ms: u32) -> Weapon {
    Weapon {
        lower_ms,
        raise_ms,
        ..Weapon::default()
    }
}

impl Weapon {
    pub(crate) fn with(mut self, motion: ViewmodelMotionDescriptor) -> Self {
        self.motion = Some(motion);
        self
    }

    pub(crate) fn reloading(mut self, style: ReloadStyle, ms: u32, missing: u32) -> Self {
        self.reload = Some(Reload { style, ms, missing });
        self
    }

    pub(super) fn descriptor(self, name: &str) -> EntityTypeDescriptor {
        let mut entity = weapon_viewmodel_descriptor(name, Some("models/w.glb"), None);
        let weapon = entity.weapon.as_mut().unwrap();
        weapon.lower_ms = self.lower_ms;
        weapon.raise_ms = self.raise_ms;
        weapon.viewmodel_motion = self.motion;
        weapon.pellet_count = self.pellets.max(1);
        if self.burst_ms > 0 {
            let shot = weapon.primary.steps[0].clone();
            let wait = ActivationStepDescriptor::Wait {
                duration_ms: self.burst_ms as f32,
            };
            weapon.primary.steps = vec![shot.clone(), wait.clone(), shot.clone(), wait, shot];
        }
        weapon.ammo = self.reload.map(|reload| AmmoResource {
            resource: AmmoResource::resource_handle(ROUNDS),
            magazine: Some(MAGAZINE),
            cost_per_shot: 1,
            reserve: 0,
            reload_ms: Some(reload.ms),
            reload_style: Some(reload.style),
        });
        entity
    }
}

/// A `viewFeel` whose only part is a vault pose row with these shares.
pub(super) fn pose_row(ease_in: f32, ease_out: f32) -> ViewFeelParams {
    ViewFeelParams {
        pose: Some(PoseParams {
            slide: None,
            vault: Some(VaultPoseRow {
                channels: PoseChannels {
                    pitch: 0.0,
                    roll: 4.0,
                    eye_drop: 0.0,
                    fov: 0.0,
                },
                ease_in,
                ease_out,
                ledge_focus: None,
            }),
        }),
        bob: None,
        tilt: None,
        sway: None,
        impulse: None,
    }
}

/// A pawn that vaults over `climb_ms`, with fire blocked and no `viewFeel`.
pub(super) fn vaulter(climb_ms: f32) -> PlayerMovementDescriptor {
    let mut descriptor = crate::tests::minimal_player_descriptor();
    descriptor.vault = Some(VaultParams {
        max_height: 1.6,
        swim_max_height: 0.9,
        duration_ms: climb_ms,
        from: VaultEntry {
            air: Some(VaultTrigger::Auto),
            ground: Some(VaultTrigger::Auto),
            swim: None,
        },
        allow_fire: false,
    });
    descriptor
}

/// Floor at y = 0 up to a riser at [`EDGE_X`], and a top at [`LEDGE_TOP`].
fn ledge_world() -> CollisionWorld {
    let (x, y) = (EDGE_X, LEDGE_TOP);
    CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-50.0, 0.0, -50.0),
            Vec3::new(x, 0.0, -50.0),
            Vec3::new(x, 0.0, 50.0),
            Vec3::new(-50.0, 0.0, 50.0),
            Vec3::new(x, y, -50.0),
            Vec3::new(x, y, 50.0),
            Vec3::new(60.0, y, -50.0),
            Vec3::new(60.0, y, 50.0),
        ],
        vec![
            [0, 2, 1],
            [0, 3, 2],
            [1, 5, 4],
            [1, 2, 5],
            [4, 7, 6],
            [4, 5, 7],
        ],
    )
}

/// What the local player presses for one authoritative tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Press {
    Nothing,
    Reload,
    Fire,
    Select(usize),
}

pub(crate) struct Rig {
    pub(crate) ctx: ScriptCtx,
    pub(crate) pawn: EntityId,
    pub(super) weapons: Vec<EntityId>,
    pub(super) motion: ViewmodelMotion,
    /// Walk into the ledge, so the pawn vaults.
    pub(super) walk: bool,
    /// The player's look the next frame applies.
    pub(super) look: LookTurn,
    pub(super) view_feel_scale: f32,
    /// Which of its actions each weapon's clips show.
    pub(super) clips: Vec<ResolvedClips>,
    /// What the ticks since the last frame emitted.
    pub(crate) weapon_events: Vec<WeaponEmission>,
    pub(crate) movement_events: Vec<MovementEmission>,
    tick_dt: f32,
    world: CollisionWorld,
    hit_zones: crate::scripting_systems::hit_zones::HitZoneStore,
    ticks: u32,
    ticks_since_frame: u32,
    /// The instant the last frame showed, in ticks.
    shown: f64,
}

impl Rig {
    pub(crate) fn new(weapons: &[Weapon]) -> Self {
        Self::with_player(TICK_60, weapons, &vaulter(420.0))
    }

    pub(super) fn with_player(
        tick_dt: f32,
        weapons: &[Weapon],
        player: &PlayerMovementDescriptor,
    ) -> Self {
        let ctx = ScriptCtx::new();
        ctx.data_registry.borrow_mut().entities = weapons
            .iter()
            .enumerate()
            .map(|(slot, weapon)| weapon.descriptor(&format!("weapon-{slot}")))
            .collect();
        let mut rig = Self {
            pawn: EntityId::from_raw(0),
            weapons: Vec::new(),
            motion: ViewmodelMotion::default(),
            walk: false,
            look: LookTurn::default(),
            view_feel_scale: 1.0,
            clips: vec![ResolvedClips::default(); weapons.len()],
            weapon_events: Vec::new(),
            movement_events: Vec::new(),
            tick_dt,
            world: ledge_world(),
            hit_zones: Default::default(),
            ticks: 0,
            ticks_since_frame: 0,
            shown: 0.0,
            ctx,
        };
        (rig.pawn, rig.weapons) = rig.spawn_pawn(player, weapons.len());
        for (slot, weapon) in weapons.iter().enumerate() {
            let mut live = rig.live_weapon(slot);
            live.magazine -= weapon.reload.map_or(0, |reload| reload.missing);
            rig.ctx
                .registry
                .borrow_mut()
                .set_component(rig.weapons[slot], live)
                .unwrap();
        }
        rig.follow(rig.pawn);
        // One frame at rest, as before any test starts.
        assert_eq!(rig.frame_after(0.0, tick_dt), 0.0);
        rig
    }

    /// A pawn facing the ledge, holding one of each weapon.
    pub(super) fn spawn_pawn(
        &self,
        player: &PlayerMovementDescriptor,
        weapons: usize,
    ) -> (EntityId, Vec<EntityId>) {
        let content = self.ctx.data_registry.borrow();
        let mut registry = self.ctx.registry.borrow_mut();
        let pawn = registry.spawn(Transform {
            position: Vec3::new(
                EDGE_X - player.capsule.radius - RUN_UP,
                player.capsule.half_height + player.capsule.radius,
                0.0,
            ),
            ..Transform::default()
        });
        registry
            .set_component(pawn, PlayerMovementComponent::from_descriptor(player))
            .unwrap();
        let mut inventory = Inventory::default();
        let mut held = Vec::new();
        for (slot, descriptor) in content.entities.iter().take(weapons).enumerate() {
            let name = descriptor.canonical_name.as_deref().unwrap();
            let entity = registry.spawn(Transform::default());
            registry
                .set_component(
                    entity,
                    WeaponComponent::from_descriptor(descriptor.weapon.as_ref().unwrap()),
                )
                .unwrap();
            registry
                .set_component(
                    entity,
                    DescriptorProvenance {
                        canonical_name: name.to_owned(),
                        owned_components: [DescriptorComponentKind::Weapon].into_iter().collect(),
                        map_overrides: Default::default(),
                        spawn_path: DescriptorSpawnPath::DefaultWeapon,
                    },
                )
                .unwrap();
            inventory.wieldables[slot] = Some(entity);
            held.push(entity);
        }
        registry.set_component(pawn, inventory).unwrap();
        let mut reserve = postretro_entities::AmmoReserve::new();
        reserve.credit(ROUNDS, 100);
        registry.set_component(pawn, reserve).unwrap();
        (pawn, held)
    }

    /// One tick of the local pawn: movement, then its weapon.
    pub(super) fn tick(&mut self, select: Option<usize>) {
        self.tick_pawn(self.pawn, self.walk, select);
        self.ticks += 1;
        self.ticks_since_frame += 1;
    }

    /// One tick of any pawn, with no frame of its own.
    pub(super) fn tick_pawn(&self, pawn: EntityId, walk: bool, select: Option<usize>) {
        if walk {
            let mut movement = self.movement(pawn);
            let mut registry = self.ctx.registry.borrow_mut();
            let mut transform = *registry.get_component::<Transform>(pawn).unwrap();
            transform.position = tick_with_immersion_and_armed(
                &mut movement,
                &MovementInput {
                    wish_dir: Vec2::new(1.0, 0.0),
                    jump_pressed: false,
                    dash_pressed: false,
                    running: false,
                    crouch_intent: false,
                    facing_yaw: 0.0,
                    facing_pitch: 0.0,
                    use_pressed: false,
                    drop_pressed: false,
                    trade_pressed: false,
                },
                &self.world,
                postretro_collision::EnvironmentView::level_only(-20.32),
                self.tick_dt,
                transform.position,
                &[],
                |_| false,
            )
            .0;
            registry.set_component(pawn, movement).unwrap();
            registry.set_component(pawn, transform).unwrap();
        }
        sim::simulate_client_wieldable_tick(
            self.ctx.registry.clone(),
            &self.world,
            &self.hit_zones,
            Some(pawn),
            false,
            select,
            crate::weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            false,
            0.0,
            self.tick_dt,
            postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
        );
    }

    /// One authoritative tick of the local pawn, as a host or a single player
    /// runs it: the only kind that starts a reload or fires.
    pub(crate) fn host_tick(&mut self, press: Press) {
        self.host_tick_beside(press, None);
    }

    /// The same, beside a connected client's pawn and the weapon it presses
    /// fire with.
    pub(super) fn host_tick_beside(
        &mut self,
        press: Press,
        remote_shooter: Option<(EntityId, EntityId)>,
    ) {
        let button = |pressed| crate::weapon::FireButtonState {
            pressed,
            active: pressed,
        };
        let command = sim::SimCommand {
            quick_button: Default::default(),
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
            assist_held: false,
            input_tick: self.ticks,
            movement: MovementInput {
                wish_dir: if self.walk { Vec2::X } else { Vec2::ZERO },
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.0,
                facing_pitch: 0.0,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
            },
            fire_button: button(press == Press::Fire),
            secondary_button: button(false),
            activation: Default::default(),
            reload: press == Press::Reload,
            firing_slot: 0,
            select_slot: match press {
                Press::Select(slot) => Some(slot),
                _ => None,
            },
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        };
        let start = ActivationToken {
            start_tick: self.ticks,
            lane: ActivationLane::Primary,
        };
        let remote = remote_shooter.map(|(pawn, weapon)| {
            let mut command = command.clone();
            command.fire_button = button(true);
            command.activation.initiation = Some(start);
            sim::RemotePawnCommand {
                quick: None,
                reload_press_tick: None,
                equip: Default::default(),
                real_command: true,
                rejected_activation: None,
                pawn,
                owner_client_id: 7,
                weapon: Some(weapon),
                shot_id: Some(ShotId::from_parts(42, self.ticks, start.lane, 0)),
                fire_tick: self.ticks,
                client_tick: self.ticks,
                aim_pitch: 0.0,
                start_aim: None,
                command,
            }
        });
        let events = sim::simulate_tick(
            self.ctx.registry.clone(),
            &self.world,
            &self.hit_zones,
            None,
            postretro_collision::EnvironmentView::level_only(-20.32),
            None,
            0.0,
            &mut Default::default(),
            postretro_ai::tick_runner!(&mut postretro_ai::AiRuntime::new()),
            &[],
            &mut Default::default(),
            remote.as_slice(),
            &command,
            |_| sim::PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::X,
            },
            self.tick_dt,
            None,
            |_| {},
        );
        crate::append_tick_weapon_script_events(
            &mut self.weapon_events,
            events.weapon,
            events.reload,
        );
        self.movement_events.extend(events.movement);
        self.ticks += 1;
        self.ticks_since_frame += 1;
    }

    /// The frame that shows `alpha` of the way from the previous tick to the
    /// latest one. Returns the weight it presents.
    pub(super) fn frame(&mut self, alpha: f32) -> f32 {
        let instant = f64::from(self.ticks) + f64::from(alpha);
        let frame_dt = ((instant - self.shown) * f64::from(self.tick_dt)) as f32;
        self.shown = instant;
        self.frame_after(alpha, frame_dt)
    }

    pub(super) fn frame_after(&mut self, alpha: f32, frame_dt: f32) -> f32 {
        let clock = FrameClock {
            tick_dt: self.tick_dt,
            ticks: std::mem::take(&mut self.ticks_since_frame),
            alpha,
            frame_dt,
        };
        let held = self.hand().map(|hand| hand.weapon);
        let slot = self.weapons.iter().position(|id| Some(*id) == held);
        let resolved_clips = slot.map(|slot| self.clips[slot]).unwrap_or_default();
        let registry = self.ctx.registry.borrow();
        let content = self.ctx.data_registry.borrow();
        self.motion.advance(
            &registry,
            &content,
            FrameInputs {
                look: std::mem::take(&mut self.look),
                weapon_events: &self.weapon_events,
                movement_events: &self.movement_events,
                resolved_clips,
                view_feel_scale: self.view_feel_scale,
                ..FrameInputs::quiet(crate::followed_player_pawn(&registry), clock)
            },
        );
        self.weapon_events.clear();
        self.movement_events.clear();
        self.motion.lowered_weight()
    }

    /// One tick, then its frames. Returns each frame's instant in seconds and
    /// weight.
    pub(super) fn play(&mut self, select: Option<usize>, alphas: &[f32]) -> Vec<Shown> {
        self.tick(select);
        self.show(alphas)
    }

    /// [`Self::play`] over an authoritative tick.
    pub(super) fn play_host(&mut self, press: Press, alphas: &[f32]) -> Vec<Shown> {
        self.host_tick(press);
        self.show(alphas)
    }

    pub(super) fn show(&mut self, alphas: &[f32]) -> Vec<Shown> {
        alphas
            .iter()
            .map(|&alpha| {
                self.frame(alpha);
                self.last_shown()
            })
            .collect()
    }

    /// What the last frame presented.
    pub(super) fn last_shown(&self) -> Shown {
        Shown {
            at_s: (self.shown * f64::from(self.tick_dt)) as f32,
            weight: self.motion.lowered_weight(),
            offset: self.motion.offset(),
            weapon: self.hand().map(|hand| hand.weapon),
            switching: self.hand().is_some_and(|hand| hand.equip.is_some()),
        }
    }

    pub(super) fn play_for(&mut self, ticks: u32, alphas: &[f32]) -> Vec<Shown> {
        (0..ticks).flat_map(|_| self.play(None, alphas)).collect()
    }

    pub(super) fn hand(&self) -> Option<WeaponInHand> {
        weapon_in_hand(&self.ctx.registry.borrow(), self.pawn)
    }

    pub(super) fn active_slot(&self) -> usize {
        self.ctx
            .registry
            .borrow()
            .get_component::<Inventory>(self.pawn)
            .unwrap()
            .active_slot
    }

    pub(super) fn movement(&self, pawn: EntityId) -> PlayerMovementComponent {
        self.ctx
            .registry
            .borrow()
            .get_component::<PlayerMovementComponent>(pawn)
            .unwrap()
            .clone()
    }

    pub(super) fn set_movement(&self, movement: PlayerMovementComponent) {
        self.ctx
            .registry
            .borrow_mut()
            .set_component(self.pawn, movement)
            .unwrap();
    }

    /// Lift a pawn `height` off the floor, to fall and land.
    pub(crate) fn lift(&self, pawn: EntityId, height: f32) {
        let mut registry = self.ctx.registry.borrow_mut();
        let mut transform = *registry.get_component::<Transform>(pawn).unwrap();
        transform.position.y += height;
        registry.set_component(pawn, transform).unwrap();
    }

    pub(super) fn follow(&self, pawn: EntityId) {
        self.ctx
            .registry
            .borrow_mut()
            .mark_local_player_pawn(pawn)
            .unwrap();
    }

    pub(super) fn vaulting(&self) -> bool {
        self.movement(self.pawn).movement_state.kind() == MovementStateKind::Vault
    }

    /// Walk until the tick the vault begins on, with a frame per tick.
    pub(super) fn walk_into_vault(&mut self) {
        self.walk = true;
        for _ in 0..600 {
            self.tick(None);
            if self.vaulting() {
                return;
            }
            assert_eq!(self.frame(0.5), 0.0, "at rest before the vault");
        }
        panic!("the pawn never vaulted");
    }

    /// The host refuses the switch in flight.
    pub(super) fn refuse(&self, refused_slot: usize, rollback_slot: usize) {
        assert!(sim::refuse_local_wieldable_switch(
            &mut self.ctx.registry.borrow_mut(),
            self.pawn,
            refused_slot,
            rollback_slot,
        ));
    }

    pub(super) fn drop_slot(&self, slot: usize) {
        sim::release_wieldable_for_test(&mut self.ctx.registry.borrow_mut(), self.pawn, slot)
            .expect("the slot holds a weapon");
    }

    /// Respawn the local pawn at `foot_anchor` through the sim's tick start.
    pub(super) fn respawn_at(&mut self, foot_anchor: Vec3) {
        const PLAYER: &str = "player";
        let mut player = weapon_viewmodel_descriptor(PLAYER, None, None);
        player.weapon = None;
        player.movement = Some(vaulter(420.0));
        self.ctx.data_registry.borrow_mut().entities.push(player);
        self.ctx
            .registry
            .borrow_mut()
            .set_component(
                self.pawn,
                DescriptorProvenance {
                    canonical_name: PLAYER.to_owned(),
                    owned_components: Default::default(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::PlayerSpawn,
                },
            )
            .unwrap();
        self.ctx.respawn_placements.borrow_mut().map_order =
            vec![postretro_entities::RespawnPlacement {
                map_index: 0,
                foot_anchor,
                yaw: 1.5,
            }];
        self.ctx.pending_respawns.borrow_mut().insert(
            self.pawn,
            postretro_entities::RespawnRequest {
                pawn: self.pawn,
                health: None,
                state: None,
            },
        );
        let pending = sim::begin_tick(&self.ctx.registry, Some(&self.ctx));
        let mut registry = self.ctx.registry.borrow_mut();
        let (_, turns) = sim::finish_tick_start(pending, &mut registry, &self.world, |_| None);
        assert_eq!(turns.len(), 1, "the pawn respawned");
        let position = registry
            .get_component::<Transform>(self.pawn)
            .unwrap()
            .position;
        assert!((position.x - foot_anchor.x).abs() < 0.01);
    }

    /// Commit an edited weapon to content and refresh the live one, as a hot
    /// reload does.
    pub(super) fn hot_reload(&self, slot: usize, edited: Weapon) {
        use postretro_scripting_core::refresh_plan::{
            apply_descriptor_refresh_plan, plan_descriptor_refresh,
        };
        let old = self.ctx.data_registry.borrow().entities.clone();
        let mut new = old.clone();
        new[slot] = edited.descriptor(&format!("weapon-{slot}"));
        let mut registry = self.ctx.registry.borrow_mut();
        let plan = plan_descriptor_refresh(&old, &new, &registry);
        assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        self.ctx.data_registry.borrow_mut().entities = new;
    }

    pub(super) fn live_weapon(&self, slot: usize) -> WeaponComponent {
        self.ctx
            .registry
            .borrow()
            .get_component::<WeaponComponent>(self.weapons[slot])
            .unwrap()
            .clone()
    }
}

/// What one frame presented.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shown {
    pub(super) at_s: f32,
    pub(super) weight: f32,
    pub(super) offset: ViewmodelOffset,
    pub(super) weapon: Option<EntityId>,
    /// Whether an equip transition is running.
    pub(super) switching: bool,
}

impl Shown {
    /// The offset's shift in camera axes, metres.
    pub(super) fn shift(&self) -> Vec3 {
        self.offset.apply(Mat4::IDENTITY).w_axis.truncate()
    }

    /// The weight of a [`reload_dip`].
    pub(super) fn dip(&self) -> f32 {
        self.shift().x / DIP_RIGHT
    }
}

/// Assert no frame moves further than smoothsteps this long could, all running
/// at once. A smoothstep's steepest slope is 1.5.
pub(super) fn assert_no_step(from: Shown, frames: &[Shown], ramps_s: &[f32], label: &str) {
    let slope: f32 = ramps_s.iter().map(|ramp_s| 1.5 / ramp_s).sum();
    let mut last = from;
    for &frame in frames {
        let bound = slope * (frame.at_s - last.at_s) + EPS;
        assert!(
            (frame.weight - last.weight).abs() <= bound,
            "{label}: stepped {} to {} in {} s",
            last.weight,
            frame.weight,
            frame.at_s - last.at_s
        );
        last = frame;
    }
}

/// Assert `frames` only fall from `from`, over a tenth of a second and no more.
pub(super) fn assert_releases(from: Shown, frames: &[Shown], label: &str) {
    assert!(from.weight > 0.1, "{label}: something to release");
    assert_no_step(from, frames, &[MIN_RELEASE_S / from.weight], label);
    for pair in frames.windows(2) {
        assert!(pair[1].weight <= pair[0].weight, "{label}: {pair:?}");
    }
    for frame in frames {
        let elapsed = frame.at_s - from.at_s;
        if elapsed < MIN_RELEASE_S * 0.9 {
            assert!(frame.weight > 0.0, "{label}: still falling at {elapsed} s");
        } else if elapsed > MIN_RELEASE_S + 1.0e-4 {
            assert_eq!(frame.weight, 0.0, "{label}: at rest by {elapsed} s");
        }
    }
    assert_eq!(frames.last().unwrap().weight, 0.0, "{label}");
}
