// Fixed-command client weapon prediction, rendered-pose presentation, switch
// settlement and the active-slot re-sync.
// See: context/lib/networking.md §Combat authority · context/lib/input.md
mod equip;
mod frame;
mod pull_contacts;
mod quick_melee;
mod reconcile;
mod slot_resync;
mod swings;
mod switch_declaration;
pub(crate) use equip::client_equip_tick;
pub(crate) use frame::{ClientWeaponFrame, PredictedStep, QueuedShot, TickAim};
pub(crate) use pull_contacts::PullContacts;
pub(crate) use quick_melee::{local_live_execution, local_quick_weapon_of_host};
pub(crate) use reconcile::ActivationRecords;
#[cfg(test)]
pub(crate) use slot_resync::ACTIVE_SLOT_RESYNC_WINDOW_SECS;
pub(crate) use slot_resync::{ActiveSlotResync, ActiveSlotResyncObservation};
pub(crate) use switch_declaration::SwitchDeclaration;

use crate::{App, PresentedAimPose, input, netcode, sim, weapon};
use postretro_entities::EntityRegistry;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED;

/// Settle the host's answer to this client's newest switch declaration on the
/// local inventory and selection. A refusal rolls the inventory back and resets
/// the selection to the restored slot. A same-slot refusal that finds the
/// player steadily holding that slot changed nothing they hold, so an
/// in-progress cursor, dwell or commit survives it. The active-slot re-sync's
/// refusal is the case this exists for; a refusal rebased onto a round trip
/// back to the held slot matches too, and keeping the selection there is
/// equally harmless.
pub(crate) fn settle_switch_resolution(
    registry: &mut EntityRegistry,
    latch: &mut input::GameplayInputLatch,
    resolution: netcode::CurrentSwitchResolution,
) {
    let (target_slot, rollback_slot, last_weapon_slot) = match resolution {
        netcode::CurrentSwitchResolution::None => return,
        netcode::CurrentSwitchResolution::Accepted { last_weapon_slot } => {
            latch
                .wieldable_selection_mut()
                .confirm_latest_declaration(last_weapon_slot);
            return;
        }
        netcode::CurrentSwitchResolution::Refused {
            target_slot,
            rollback_slot,
            last_weapon_slot,
        } => (target_slot, rollback_slot, last_weapon_slot),
    };
    let Some(pawn) = registry.local_player_movement_pawn() else {
        return;
    };
    let held_steadily = target_slot == rollback_slot
        && slot_resync::local_selection(registry, pawn) == Some((target_slot, false));
    if !sim::refuse_local_wieldable_switch(registry, pawn, target_slot, rollback_slot) {
        return;
    }
    if held_steadily {
        return;
    }
    let active_slot = registry
        .get_component::<Inventory>(pawn)
        .ok()
        .map(|inventory| inventory.active_slot);
    latch
        .wieldable_selection_mut()
        .reset_to_active_with_last(active_slot, last_weapon_slot);
}

impl App {
    /// Re-declare the local active slot when the host's owner-private weapon
    /// projection has named a different slot for a full
    /// `ACTIVE_SLOT_RESYNC_WINDOW_SECS` with nothing in flight.
    /// The client owns selection, and the player sees the weapon they believe
    /// they hold, so the host converges to it; a false positive from a lagging
    /// projection is an idempotent accept on the host. The declaration rides
    /// the ordinary path with its own slot as rollback, so it starts no local
    /// lower or raise, and either outcome leaves the held weapon unchanged.
    pub(crate) fn client_observe_active_slot_resync(&mut self, client_tick: u32, dt: f32) {
        let Some(session) = self.session.as_mut() else {
            self.active_slot_resync.reset();
            return;
        };
        let Some(endpoint) = session.net_endpoint.as_mut() else {
            self.active_slot_resync.reset();
            return;
        };
        let projected_slot = netcode::client_weapon_projection(Some(&*endpoint)).agreed_slot();
        let observation = {
            let registry = session.scripting.script_ctx.registry.borrow();
            registry.local_player_movement_pawn().and_then(|pawn| {
                ActiveSlotResyncObservation::read(
                    &registry,
                    pawn,
                    endpoint.has_pending_switch_declarations(),
                    projected_slot,
                )
            })
        };
        let Some(observation) = observation else {
            self.active_slot_resync.reset();
            return;
        };
        let Some(slot) = self.active_slot_resync.observe(observation, dt) else {
            return;
        };
        // Inventory slots index a `WIELDABLE_SLOT_CAPACITY`-entry array, so
        // this always fits a `u8`; a corrupt slot skips the declaration rather
        // than naming a wrong one.
        let Some(declaration) = SwitchDeclaration::resync(slot) else {
            return;
        };
        log::info!(
            "[Net] host projects weapon slot {} but this client holds slot {slot}; re-declaring slot {slot}",
            projected_slot.map_or_else(|| "?".to_string(), |slot| slot.to_string()),
        );
        let last_weapon_slot = session
            .gameplay_input_latch
            .wieldable_selection()
            .last_weapon_slot();
        declaration.send(endpoint, client_tick, last_weapon_slot);
    }

    pub(crate) fn predict_client_weapon_command(
        &mut self,
        command: &mut sim::SimCommand,
        tick: u32,
        dt: f32,
        hand_lowers: bool,
    ) {
        let Some(network_pawn) = netcode::client_local_pawn_network_id(
            self.session.as_ref().and_then(|s| s.net_endpoint.as_ref()),
        ) else {
            return;
        };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        // An empty hand fires nothing, but quick melee needs none.
        let hand = crate::local_active_wieldable(&registry).and_then(|(slot, id)| {
            let Some(netcode::NetEndpoint::Client { tuning, .. }) = session.net_endpoint.as_ref()
            else {
                return None;
            };
            Some((
                id,
                crate::client_fire_muzzle_terms(tuning.as_deref()?, slot)?,
            ))
        });
        if let Some((id, terms)) = &hand
            && let Ok(postretro_entities::ComponentValue::Weapon(component)) =
                registry.get_component_value_mut(*id, postretro_entities::ComponentKind::Weapon)
        {
            component.muzzle_offset = terms.muzzle_offset;
        }
        command.activation.strike.speed_thousandths =
            postretro_foundation::attack_speed_thousandths(
                session
                    .net_endpoint
                    .as_ref()
                    .map_or(NEUTRAL_WEAPON_SPEED, |endpoint| {
                        endpoint.client_weapon_attack_speed()
                    }),
            );
        let projection = netcode::client_weapon_projection(session.net_endpoint.as_ref());
        let slot_table = session.scripting.script_ctx.slot_table.borrow();
        let owner_alive = self.client_weapon.apply_owner_liveness(
            &mut registry,
            &slot_table,
            &mut session.gameplay_input_latch.activation,
        );
        self.client_weapon.predict_with_liveness_and_slots(
            &mut registry,
            command,
            PredictedStep {
                tick,
                pawn_network: network_pawn.0,
                dt_ms: dt * 1000.0,
                owner_alive,
                block_during_reload: self.switching.block_during_reload,
                hand_lowers,
            },
            hand.map(|(_, terms)| terms.placement),
            &projection,
            Some(&slot_table),
        );
        drop(slot_table);
        if let Some(press) = command.attack_mode_press
            && let Some(netcode::NetEndpoint::Client { time_sync, .. }) =
                session.net_endpoint.as_mut()
        {
            time_sync.attack_mode_selections.record_press(press.tick);
        }
        let active = local_live_execution(&registry).map(|(_, token)| token);
        session.gameplay_input_latch.activation.set_active(active);
    }

    pub(crate) fn run_client_fire_path_post_loop(
        &mut self,
        frame_dt: f32,
        anim_time: f64,
        presented_aim: PresentedAimPose,
        pending: &mut Vec<postretro_entities::WeaponEmission>,
    ) {
        self.client_fire_resolutions.clear();
        if !self.is_connected_client() {
            return;
        }
        let Some(ctx) = self
            .session
            .as_ref()
            .map(|session| session.scripting.script_ctx.clone())
        else {
            return;
        };
        // The owner's selection cue, at the press, ahead of this frame's shots.
        for (pawn, weapon) in std::mem::take(&mut self.client_weapon.mode_selects) {
            let registry = ctx.registry.borrow();
            pending.push(weapon::mode_select_emission(
                &postretro_sim::emission::entity_emitter(&registry, pawn),
                postretro_sim::emission::descriptor_name(&registry, weapon),
            ));
        }
        // Share interpolation and mover carry with the view, while keeping
        // cosmetic view feel out of fire origin and authored muzzle placement.
        // A shot whose tick preceded a teleport later in this frame keeps its own
        // tick's eye and view instead: the presented pose is the arrival.
        let presented_ray = presented_aim.aim_ray();
        let frame_teleport =
            crate::runtime_teleporters::local_teleport_identity(&ctx.registry.borrow());
        // Predicted pellets cross the same digest-bound volumes the host holds.
        // Fluid crossings read only the volumes, so the view's gravity and
        // viscosities are inert here; they are still the host's installed
        // values, never this client's own: the gravity from the payload (inert
        // zero before one installs), the viscosities from the table the
        // volumes resolved against, which on a client is the host's.
        let level_gravity = self
            .session
            .as_ref()
            .and_then(|session| session.net_endpoint.as_ref())
            .and_then(netcode::NetEndpoint::client_host_environment)
            .map_or(0.0, |environment| environment.level_gravity);
        for mut queued in std::mem::take(&mut self.client_weapon.due) {
            if !self
                .client_weapon
                .records
                .correct_new_shot(&mut queued.shot)
            {
                continue;
            }
            if queued.shot.resolution == postretro_foundation::ResolutionMode::Melee {
                self.begin_client_swing(&mut ctx.registry.borrow_mut(), queued, pending);
                continue;
            }
            let id = queued.shot.activation.shot_id;
            let (origin, direction) = match queued.tick_aim {
                Some(tick) if tick.teleport != frame_teleport => tick.pose.aim_ray(),
                _ => presented_ray,
            };
            // The client's shot sees movers where its movement prediction has
            // them, never at the presented pose.
            let collision_world = crate::collision::moving::CombinedCollisionWorld::new(
                &self.collision_world,
                &self.kinematic_mover_colliders,
                &self.kinematic_mover_tick_states,
                crate::collision::MovingBody::Nobody,
            );
            let resolution = {
                let registry = ctx.registry.borrow();
                let data_registry = ctx.data_registry.borrow();
                let friendly_fire_overlay = ctx.friendly_fire.borrow();
                // The original immutable data remains usable after replacement/drop.
                let component = queued.component;
                weapon::resolve_client_shot(
                    Some(queued.pawn),
                    component,
                    &queued.pellet_salt,
                    queued.slot,
                    origin,
                    direction,
                    &queued.placement,
                    &collision_world,
                    postretro_collision::EnvironmentView::new(
                        level_gravity,
                        &self.environment_volumes,
                        self.environment_fluids.viscosities(),
                    ),
                    &registry,
                    &self
                        .session
                        .as_ref()
                        .expect("live client session")
                        .hit_zone_store,
                    // This client's digest-verified table under the host's last
                    // overlay record, so prediction passes the bodies the host's
                    // resolution passes.
                    postretro_entities::LiveFriendlyFire::new(
                        &data_registry.factions,
                        &friendly_fire_overlay,
                    ),
                    anim_time,
                    queued.shot.clone(),
                )
            };
            self.client_predicted_shots.predict(
                id,
                queued.weapon,
                &resolution,
                queued.cooldown_before,
                queued.cooldown_after,
                queued.presentation,
            );
            let pull = PullContacts::freeze(
                &mut ctx.registry.borrow_mut(),
                queued.weapon,
                &queued.shot,
                &resolution,
                origin,
            );
            let shooter =
                postretro_sim::emission::entity_emitter(&ctx.registry.borrow(), queued.pawn);
            let effects = weapon::client_pull_effects(
                queued.presentation,
                resolution.projectile_launch.is_some(),
                !pull.contacts.is_empty(),
            );
            // The burst follows the `impact` address: a dry or silent pull raises
            // neither, and a later verdict never retracts it.
            if effects.addresses.contains(&"impact") {
                pull.throw_bursts(&mut ctx.registry.borrow_mut(), &collision_world);
            }
            for address in effects.addresses {
                pending.push(postretro_entities::WeaponEmission {
                    sounds: Some(queued.shot.sounds.clone()),
                    action: Some(queued.shot.action().clone()),
                    shot_id: Some(id),
                    address,
                    emitter: if address == "impact" {
                        postretro_entities::Emitter::Contacts(pull.contacts.clone())
                    } else {
                        shooter.clone()
                    },
                    weapon: pull.weapon.clone(),
                    shooter: None,
                    damage_type: pull.damage_type.clone(),
                    origin: (address == "impact").then_some(origin),
                });
            }
            let mut spawned = false;
            if let Some(launch) = resolution.projectile_launch.clone() {
                // One scoped lease covers spawn and visibility. A temporary
                // borrow in an if-let condition would remain live in its body.
                let mut registry = ctx.registry.borrow_mut();
                if let Some(projectile) = sim::spawn_projectile(
                    &mut registry,
                    queued.pawn,
                    queued.weapon,
                    launch,
                    Some(id),
                    sim::ProjectileSource {
                        weapon: pull.weapon,
                        activation: None,
                        attackerless: false,
                    },
                ) {
                    sim::set_predicted_projectile_visible(
                        &mut registry,
                        projectile,
                        queued.presentation == weapon::ClientPullPresentation::Fire,
                    );
                    spawned = true;
                }
            }
            if resolution.projectile_launch.is_none() || !spawned {
                let (hits, world) = if resolution.projectile_launch.is_none() {
                    (
                        resolution.hits.as_slice(),
                        resolution.world_contacts.as_slice(),
                    )
                } else {
                    (&[][..], &[][..])
                };
                let _ = netcode::client_send_hit_declaration(
                    self.session.as_mut().and_then(|s| s.net_endpoint.as_mut()),
                    id,
                    0,
                    hits,
                    world,
                );
            }
            self.client_fire_resolutions.push(resolution);
        }
        self.sweep_client_swings(anim_time, pending);
        self.advance_client_predicted_projectiles(frame_dt, anim_time, pending);
    }
}

#[cfg(test)]
mod quick_melee_ammo_tests;
#[cfg(test)]
mod tests;
