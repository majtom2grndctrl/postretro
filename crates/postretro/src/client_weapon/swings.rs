// A connected client's own swings: each predicted tick inside a strike's hit
// window sweeps once and declares the bodies it newly touched.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, EntityRegistry, WeaponEmission};
use postretro_foundation::{ActivationToken, ResolutionMode, ShotId};
use postretro_sim::body_line::BodyLine;
use postretro_sim::sim::strike_stage::{StrikeWielder, StrikeWorld, SweptStrike, sweep_strike};
use postretro_sim::weapon::melee::sweep::AimRay;

use super::{QueuedShot, TickAim};
use crate::{App, netcode, weapon};

/// One tick a strike's window was open on, swept once the frame's ticks end.
struct OpenTick {
    pawn: EntityId,
    tick: u32,
    open: weapon::execution::ResolvedActivationShot,
    /// The pawn and its aim as the tick ended.
    stood: Option<(BodyLine, TickAim)>,
}

struct Swing {
    shot: ShotId,
    pawn: EntityId,
    weapon: EntityId,
    last_tick: u32,
    /// The weapon as the strike began; it remembers whom the strike has hit.
    component: WeaponComponent,
    presentation: weapon::ClientPullPresentation,
    declared: bool,
    over: bool,
}

impl Swing {
    /// Whether the weapon still runs this strike.
    fn runs(&self, registry: &EntityRegistry) -> bool {
        registry
            .get_component::<WeaponComponent>(self.weapon)
            .ok()
            .and_then(|weapon| weapon.state.activation_cursor())
            .is_some_and(|cursor| cursor.token == self.shot.activation().token)
    }
}

/// The bodies one tick newly touched.
pub(crate) struct SwungTick {
    pub tick: u32,
    pub pawn: EntityId,
    pub weapon: EntityId,
    pub presentation: weapon::ClientPullPresentation,
    pub swept: SweptStrike,
}

impl SwungTick {
    pub fn shot_id(&self) -> ShotId {
        self.swept.shot.activation.shot_id
    }

    pub fn hits(&self) -> Vec<weapon::LocalHitRecord> {
        self.swept
            .impacts
            .iter()
            .filter_map(|impact| {
                Some(weapon::LocalHitRecord {
                    target: impact.target?,
                    point: impact.point,
                    zone: impact.zone.clone(),
                    normal: impact.normal,
                })
            })
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct ClientSwings {
    swings: Vec<Swing>,
    ticks: Vec<OpenTick>,
}

impl ClientSwings {
    pub fn clear(&mut self) {
        self.swings.clear();
        self.ticks.clear();
    }

    /// Queue the sweep of a tick whose window is open.
    pub fn open(
        &mut self,
        pawn: EntityId,
        tick: u32,
        open: weapon::execution::ResolvedActivationShot,
    ) {
        self.ticks.push(OpenTick {
            pawn,
            tick,
            open,
            stood: None,
        });
    }

    /// Freeze where each pawn stood, and its aim, for the ticks just queued.
    pub fn close_tick(&mut self, registry: &EntityRegistry, aim: TickAim) {
        for queued in self.ticks.iter_mut().filter(|tick| tick.stood.is_none()) {
            queued.stood = BodyLine::of(registry, queued.pawn, 0.0).map(|body| (body, aim));
        }
    }

    /// Begin the swing a melee shot starts, and predict its shot. The shot has
    /// no hits yet: they come from the ticks its window is open on.
    pub fn begin(&mut self, predicted: &mut weapon::ClientPredictedShots, queued: QueuedShot) {
        let Some(strike) = queued.shot.activation.strike else {
            return;
        };
        let id = queued.shot.activation.shot_id;
        predicted.predict(
            id,
            queued.weapon,
            &weapon::ClientFireResolution {
                client_tick: id.start_tick,
                hits: Vec::new(),
                world_contacts: Vec::new(),
                fluid_splashes: Vec::new(),
                projectile_launch: None,
            },
            queued.cooldown_before,
            queued.cooldown_after,
            queued.presentation,
        );
        self.swings.push(Swing {
            shot: id,
            pawn: queued.pawn,
            weapon: queued.weapon,
            last_tick: strike.window().1,
            component: queued.component,
            presentation: queued.presentation,
            declared: false,
            over: false,
        });
    }

    /// Sweep the queued ticks in order, against bodies as `registry` shows
    /// them now. Returns the ticks that touched somebody new.
    pub fn sweep(&mut self, registry: &EntityRegistry, world: StrikeWorld<'_>) -> Vec<SwungTick> {
        let mut swung = Vec::new();
        for OpenTick {
            pawn,
            tick,
            open,
            stood,
        } in self.ticks.drain(..)
        {
            let Some(swing) = self
                .swings
                .iter_mut()
                .find(|swing| swing.shot == open.shot_id)
            else {
                continue;
            };
            swing.over |= tick == swing.last_tick;
            let Some((body, aim)) = stood else {
                continue;
            };
            let wielder = StrikeWielder {
                entity: pawn,
                body,
                yaw: aim.pose.yaw,
                aim: AimRay {
                    origin: body.eye,
                    direction: aim.pose.aim_ray().1,
                },
            };
            let Some(swept) = sweep_strike(registry, world, &wielder, &mut swing.component, open)
            else {
                continue;
            };
            swing.declared = true;
            swung.push(SwungTick {
                tick,
                pawn: swing.pawn,
                weapon: swing.weapon,
                presentation: swing.presentation,
                swept,
            });
        }
        swung
    }

    /// Drop each swing that can declare no more. The host answers only a swing
    /// that declared, so one that did not takes its predicted shot with it.
    pub fn settle(
        &mut self,
        registry: &EntityRegistry,
        predicted: &mut weapon::ClientPredictedShots,
    ) {
        self.swings.retain(|swing| {
            let live = !swing.over && swing.runs(registry);
            if !live && !swing.declared {
                predicted.refuse_hit(swing.shot);
            }
            live
        });
    }

    /// Drop what a refused start of `weapon` swung.
    pub fn retract(
        &mut self,
        predicted: &mut weapon::ClientPredictedShots,
        token: ActivationToken,
        weapon: EntityId,
    ) {
        self.swings.retain(|swing| {
            let kept = swing.weapon != weapon || swing.shot.activation().token != token;
            if !kept {
                predicted.refuse_hit(swing.shot);
            }
            kept
        });
    }
}

impl App {
    /// Begin a melee shot's swing with its start cue. It declares nothing yet.
    pub(super) fn begin_client_swing(
        &mut self,
        registry: &mut EntityRegistry,
        queued: QueuedShot,
        pending: &mut Vec<WeaponEmission>,
    ) {
        debug_assert_eq!(queued.shot.resolution, ResolutionMode::Melee);
        let id = queued.shot.activation.shot_id;
        let effects = weapon::client_pull_effects(queued.presentation, false, false);
        let damage_type = registry.damage_type_index(queued.shot.damage_type.as_deref());
        let damage_type = registry.dealt_damage_type_name(damage_type);
        for address in effects.addresses {
            pending.push(WeaponEmission {
                sounds: Some(queued.shot.sounds.clone()),
                action: Some(queued.shot.action().clone()),
                shot_id: Some(id),
                address,
                emitter: postretro_sim::emission::entity_emitter(registry, queued.pawn),
                weapon: postretro_sim::emission::descriptor_name(registry, queued.weapon),
                shooter: None,
                damage_type: damage_type.clone(),
                origin: None,
            });
        }
        self.client_weapon
            .swings
            .begin(&mut self.client_predicted_shots, queued);
    }

    /// Sweep this frame's open window ticks. A contact shows at once and goes
    /// to the host stamped with its tick.
    pub(super) fn sweep_client_swings(
        &mut self,
        anim_time: f64,
        pending: &mut Vec<WeaponEmission>,
    ) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let ctx = session.scripting.script_ctx.clone();
        let collision = crate::collision::moving::CombinedCollisionWorld::new(
            &self.collision_world,
            &self.kinematic_mover_colliders,
            &self.kinematic_mover_tick_states,
            crate::collision::MovingBody::Nobody,
        );
        let swung = {
            let data_registry = ctx.data_registry.borrow();
            let friendly_fire = ctx.friendly_fire.borrow();
            self.client_weapon.swings.sweep(
                &ctx.registry.borrow(),
                StrikeWorld {
                    collision: &collision,
                    hit_zones: &session.hit_zone_store,
                    friendly_fire: postretro_entities::LiveFriendlyFire::new(
                        &data_registry.factions,
                        &friendly_fire,
                    ),
                    anim_time,
                },
            )
        };
        for tick in swung {
            let id = tick.shot_id();
            let _ = netcode::client_send_hit_declaration(
                session.net_endpoint.as_mut(),
                id,
                tick.tick,
                &tick.hits(),
                &[],
            );
            if tick.presentation != weapon::ClientPullPresentation::Fire {
                continue;
            }
            self.client_predicted_shots.mark_hitmarker(id);
            let mut registry = ctx.registry.borrow_mut();
            let shooter = postretro_sim::emission::entity_emitter(&registry, tick.pawn);
            let name = postretro_sim::emission::descriptor_name(&registry, tick.weapon);
            pending.extend(
                tick.swept
                    .present(&mut registry, &collision, &shooter, name),
            );
        }
        self.client_weapon
            .swings
            .settle(&ctx.registry.borrow(), &mut self.client_predicted_shots);
    }
}
