// Each real command advances central state once and freezes every due shot.
// See: context/lib/networking.md §Combat authority · context/lib/entity_model.md §5
use super::reconcile::ActivationRecords;
use super::swings::ClientSwings;
use crate::{sim, weapon};
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_foundation::{ActivationToken, ShotId, WeaponPlacementDescriptor};

pub(crate) struct QueuedShot {
    pub component: postretro_entities::components::weapon::WeaponComponent,
    pub pawn: EntityId,
    pub weapon: EntityId,
    pub slot: usize,
    pub pellet_salt: String,
    pub placement: WeaponPlacementDescriptor,
    pub shot: weapon::ResolvedWeaponShot,
    pub presentation: weapon::ClientPullPresentation,
    pub cooldown_before: f32,
    pub cooldown_after: f32,
    /// The settled aim at the end of this shot's firing tick, frozen by
    /// [`ClientWeaponFrame::close_tick_aim`]. `None` until that tick ends.
    pub tick_aim: Option<TickAim>,
}

/// The camera aim at the end of a firing tick and the local pawn's teleport
/// identity then. A later tick of the same frame can teleport the pawn; a shot
/// from before it resolves from this aim, the eye and view the host fires it
/// from, rather than the frame's presented arrival view.
#[derive(Clone, Copy)]
pub(crate) struct TickAim {
    pub pose: crate::PresentedAimPose,
    pub teleport: Option<crate::runtime_teleporters::TeleportIdentity>,
}

#[derive(Default)]
pub(crate) struct ClientWeaponFrame {
    pub due: Vec<QueuedShot>,
    pub records: ActivationRecords,
    pub suppressed: Option<(EntityId, ActivationToken)>,
    /// The owner's applied selections this frame, each `(pawn, weapon)`, for
    /// one positioned cue at the press.
    pub mode_selects: Vec<(EntityId, EntityId)>,
    pub swings: ClientSwings,
}
impl ClientWeaponFrame {
    pub fn clear(&mut self) {
        self.due.clear();
        self.records.clear();
        self.suppressed = None;
        self.mode_selects.clear();
        self.swings.clear();
    }
    pub fn suspend(&mut self, registry: &EntityRegistry) {
        if let Some((_, id)) = crate::local_active_wieldable(registry)
            && let Ok(component) = registry
                .get_component::<postretro_entities::components::weapon::WeaponComponent>(id)
            && let Some(cursor) = component.state.activation_cursor()
        {
            self.suppressed = Some((id, cursor.token));
        }
    }
    /// Owner-private death is a lifecycle fact, independent of local health
    /// simulation. Already produced shots and flights retain their semantics.
    pub fn apply_owner_liveness(
        &mut self,
        registry: &mut EntityRegistry,
        slots: &postretro_entities::SlotTable,
        capture: &mut crate::input::ActivationInputCapture,
    ) -> bool {
        let alive = !slots.get("player.health").is_some_and(|slot| {
            matches!(slot.value, Some(postretro_entities::SlotValue::Number(health)) if health <= 0.0 || !health.is_finite())
        });
        let alive = registry
            .local_player_movement_pawn()
            .and_then(|pawn| {
                let movement = registry
                    .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
                    .ok()?;
                postretro_foundation::player_capability(
                    movement,
                    postretro_foundation::Capability::Fire,
                )
                .map(|_| postretro_sim::weapon::pawn_gate::pawn_can_fire(registry, pawn))
            })
            .unwrap_or(alive);
        if !alive
            && let Some((_, weapon)) = crate::local_active_wieldable(registry)
            && let Ok(ComponentValue::Weapon(component)) =
                registry.get_component_value_mut(weapon, ComponentKind::Weapon)
            && let Some(token) = component.cancel_activation()
        {
            self.records.local_terminal(token);
            capture.terminal(token);
            if self.suppressed == Some((weapon, token)) {
                self.suppressed = None;
            }
        }
        alive
    }
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn predict(
        &mut self,
        registry: &mut EntityRegistry,
        command: &mut sim::SimCommand,
        tick: u32,
        pawn_network: u32,
        dt_ms: f32,
        placement: WeaponPlacementDescriptor,
        projection: &weapon::ReplicatedWeaponProjection,
    ) -> Option<ActivationToken> {
        self.predict_with_liveness(
            registry,
            command,
            tick,
            pawn_network,
            dt_ms,
            placement,
            projection,
            true,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn predict_with_liveness(
        &mut self,
        registry: &mut EntityRegistry,
        command: &mut sim::SimCommand,
        tick: u32,
        pawn_network: u32,
        dt_ms: f32,
        placement: WeaponPlacementDescriptor,
        projection: &weapon::ReplicatedWeaponProjection,
        owner_alive: bool,
    ) -> Option<ActivationToken> {
        self.records.advance_time(dt_ms);
        let pawn = registry.local_player_movement_pawn()?;
        let (slot, id) = crate::local_active_wieldable(registry)?;
        let pellet_salt = {
            let component = registry
                .get_component::<postretro_entities::components::weapon::WeaponComponent>(id)
                .ok()?;
            std::sync::Arc::clone(&component.descriptor_identity)
        };
        command.firing_slot = u8::try_from(slot).ok()?;
        let alive = owner_alive && postretro_sim::weapon::pawn_gate::pawn_can_fire(registry, pawn);
        // Judged before this tick's movement is predicted: the pawn as the tick
        // starts, the state every fire path reads.
        let fire_blocked = postretro_sim::weapon::pawn_gate::pawn_fire_blocked(registry, pawn);
        let reload_allowed = postretro_sim::sim::player_life::permits(
            registry,
            pawn,
            postretro_foundation::Capability::Reload,
        );
        let may_select = postretro_sim::sim::player_life::permits(
            registry,
            pawn,
            postretro_foundation::Capability::Fire,
        );
        let ComponentValue::Weapon(component) = registry
            .get_component_value_mut(id, ComponentKind::Weapon)
            .ok()?
        else {
            return None;
        };
        // A closed vault gate cancels as death does, except a charge whose
        // action opts out of vault interruption: it keeps charging.
        let gate_cancels =
            fire_blocked && !postretro_sim::weapon::pawn_gate::vault_spares_activation(component);
        // Every tick, as the host does: a finished strike's combo and a kept
        // press end with the execution.
        if (!alive || gate_cancels)
            && let Some(token) = component.cancel_activation()
        {
            self.records.local_terminal(token);
        }
        // A selection applies on its press, before the vault's press hold and
        // the start decision, as on the host; the command then sends the mode
        // it reached for the host to converge on.
        let mut selection = weapon::execution::ActivationCommand {
            tick,
            pawn: pawn_network,
            real_command: true,
            input: command.activation,
            controller_starts: true,
            primary: command.fire_button,
            secondary: command.secondary_button,
        };
        let selected = postretro_sim::weapon::mode_selection::apply_attack_mode_selection(
            component,
            &mut selection,
            command.attack_mode_selector,
            may_select,
            dt_ms / 1000.0,
        );
        command.activation = selection.input;
        command.fire_button = selection.primary;
        command.secondary_button = selection.secondary;
        command.attack_mode_press = selected.and_then(|_| {
            postretro_sim::weapon::mode_selection::attack_mode_press(component, tick)
        });
        if command.attack_mode_press.is_some() {
            self.mode_selects.push((pawn, id));
        }
        postretro_sim::weapon::pawn_gate::hold_presses_over_gate(
            component,
            &mut command.fire_button,
            &mut command.secondary_button,
            fire_blocked,
        );
        // The release this command carries, and so sends, is the held one:
        // the host-remote lane sees it stamped on the first open tick.
        postretro_sim::weapon::pawn_gate::hold_release_over_gate(
            component,
            &mut command.activation,
            command.fire_button,
            command.secondary_button,
            fire_blocked,
            tick,
        );
        if let Some(token) = command.activation.initiation {
            self.records.request(token, id);
        }
        let before = component.cooldown_remaining_ms;
        let melee = component.effective().resolution == postretro_foundation::ResolutionMode::Melee;
        let advanced =
            weapon::activation_prediction::advance_predicted_weapon_tick_with_reload_gate(
                component,
                weapon::execution::ActivationCommand {
                    tick,
                    pawn: pawn_network,
                    real_command: true,
                    input: command.activation,
                    controller_starts: true,
                    primary: command.fire_button,
                    secondary: command.secondary_button,
                },
                command.reload,
                dt_ms,
                alive && !fire_blocked,
                reload_allowed,
            );
        if let Some(token) = advanced.initiated {
            command.activation.initiation = Some(token);
            command.activation.strike = advanced.declared;
            command.activation.release = advanced.released.or(command.activation.release);
            self.records.request(token, id);
        } else {
            // Only a start declares a strike.
            command.activation.strike = Default::default();
        }
        if let Some(token) = advanced.rejected {
            self.records.local_terminal(token);
            // A press that swings nothing here is only kept or consumed. The
            // host would refuse it, and a refused start ends the combo on both.
            if melee && advanced.initiated.is_none() {
                command.activation.initiation = None;
            }
        }
        if let Some((token, _)) = advanced.terminal {
            self.records.local_terminal(token);
        }
        if let Some(attempt) = advanced.shot {
            let mut shot = weapon::freeze_weapon_shot(component, attempt);
            if !self.records.correct_new_shot(&mut shot) {
                component.cancel_activation();
                self.records
                    .local_terminal(postretro_foundation::ActivationToken {
                        start_tick: shot.activation.shot_id.start_tick,
                        lane: shot.activation.shot_id.lane,
                    });
                return advanced.initiated.or(command.activation.initiation);
            }
            let presentation = weapon::client_shot_presentation(component, slot, projection, &shot);
            self.records.retain_shot(id, &shot, presentation);
            self.due.push(QueuedShot {
                component: component.clone(),
                pawn,
                weapon: id,
                slot,
                pellet_salt: pellet_salt.to_string(),
                placement,
                shot,
                presentation,
                cooldown_before: before,
                cooldown_after: component.cooldown_remaining_ms,
                tick_aim: None,
            });
        }
        if let Some(open) = advanced.open_strike {
            self.swings.open(pawn, tick, open);
        }
        if self
            .suppressed
            .is_some_and(|(weapon, token)| weapon == id && command.activation.cancel == Some(token))
        {
            self.suppressed = None;
        }
        advanced.initiated.or(command.activation.initiation)
    }
    /// Freeze the end-of-tick aim onto every shot and sweep this tick queued. Call
    /// once per predicted tick, after the camera has followed the predicted pawn.
    pub fn close_tick_aim(&mut self, registry: &EntityRegistry, aim: TickAim) {
        self.swings.close_tick(registry, aim);
        for queued in self
            .due
            .iter_mut()
            .filter(|queued| queued.tick_aim.is_none())
        {
            queued.tick_aim = Some(aim);
        }
    }
    /// Retract what a rejected activation predicted on `owner_weapon`: its shots
    /// still due this frame, its swing, and every live predicted projectile of
    /// `token`.
    pub(crate) fn retract_rejected_activation(
        &mut self,
        registry: &mut EntityRegistry,
        predicted: &mut weapon::ClientPredictedShots,
        token: ActivationToken,
        owner_weapon: EntityId,
    ) {
        self.due.retain(|queued| {
            let id = queued.shot.activation.shot_id;
            queued.weapon != owner_weapon
                || id.start_tick != token.start_tick
                || id.lane != token.lane
        });
        self.swings.retract(predicted, token, owner_weapon);
        let shots: Vec<ShotId> = registry
            .iter_with_kind(ComponentKind::Projectile)
            .filter_map(|(_, value)| {
                let ComponentValue::Projectile(projectile) = value else {
                    return None;
                };
                projectile.predicted_shot_id.filter(|id| {
                    id.start_tick == token.start_tick
                        && id.lane == token.lane
                        && projectile.owner_weapon == owner_weapon
                })
            })
            .collect();
        for id in shots {
            let _ = predicted.apply_verdict(registry, id, false, false);
        }
    }
}
