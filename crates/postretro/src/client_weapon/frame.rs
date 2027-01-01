// Each real command advances central state once and freezes every due shot.
// See: context/lib/networking.md §Combat authority · context/lib/entity_model.md §5
use super::quick_melee::local_live_execution;
use super::reconcile::ActivationRecords;
use super::swings::ClientSwings;
use crate::weapon::StartPermission;
use crate::weapon::execution::{ActivationCommand, WeaponActivationAdvance};
use crate::weapon::quick_melee::HandTick;
use crate::{sim, weapon};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_foundation::{ActivatedWeapon, ActivationToken, ShotId, WeaponPlacementDescriptor};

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

/// The tick one command predicts.
#[derive(Clone, Copy)]
pub(crate) struct PredictedStep {
    pub tick: u32,
    pub pawn_network: u32,
    pub dt_ms: f32,
    /// What the host last said of this pawn's life.
    pub owner_alive: bool,
    /// The mod's `blockDuringReload`, for a weapon that authors none.
    pub block_during_reload: bool,
    /// The equip pass before it put the weapon in hand away:
    /// [`super::EquipTick::hand_lowers`].
    pub hand_lowers: bool,
}

/// One of the local pawn's two weapons, as a tick predicts it.
pub(super) struct PredictedWeapon {
    pub pawn: EntityId,
    pub weapon: EntityId,
    pub slot: usize,
    pub placement: WeaponPlacementDescriptor,
    /// A quick swing is live, so this weapon starts nothing.
    pub held: bool,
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
    /// The weapon in hand as quick melee started on the last predicted tick,
    /// and that start: whatever reload the host runs there ends.
    pub quick_start: Option<(EntityId, ActivationToken)>,
}

/// The slot a command names as in the local pawn's hand. An empty hand names none:
/// the host may have put a gun in the slot by now, which this command does not fire
/// and whose quick melee it does not swing.
fn hand_slot(registry: &EntityRegistry, pawn: EntityId) -> u8 {
    registry
        .get_component::<Inventory>(pawn)
        .ok()
        .filter(|inventory| inventory.active_wieldable().is_some())
        .and_then(|inventory| u8::try_from(inventory.active_slot).ok())
        .unwrap_or(u8::MAX)
}

impl ClientWeaponFrame {
    pub fn clear(&mut self) {
        self.due.clear();
        self.records.clear();
        self.suppressed = None;
        self.mode_selects.clear();
        self.swings.clear();
        self.quick_start = None;
    }
    /// Cancel what the local pawn runs, as whatever took its input away does.
    /// `capture` last heard of an execution as a tick began; a start of that tick may
    /// have taken over from it.
    pub fn suspend(
        &mut self,
        registry: &EntityRegistry,
        capture: &mut crate::input::ActivationInputCapture,
    ) {
        let live = local_live_execution(registry);
        if live.is_some() {
            self.suppressed = live;
        }
        capture.set_active(live.map(|(_, token)| token));
        capture.suspend();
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
            && let Some((weapon, _)) = local_live_execution(registry)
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
        hand_lowers: bool,
    ) -> Option<ActivationToken> {
        self.predict_with_liveness(
            registry,
            command,
            PredictedStep {
                tick,
                pawn_network,
                dt_ms,
                owner_alive: true,
                block_during_reload: false,
                hand_lowers,
            },
            Some(placement),
            projection,
        )
    }
    /// Advance the local pawn's quick-melee weapon and the one in its hand by
    /// one command, and leave in `command` what the host must hear of it.
    /// `placement`: that of the weapon in hand, or `None` to leave it alone.
    /// Returns the start the command carries, on either weapon.
    pub fn predict_with_liveness(
        &mut self,
        registry: &mut EntityRegistry,
        command: &mut sim::SimCommand,
        step: PredictedStep,
        placement: Option<WeaponPlacementDescriptor>,
        projection: &weapon::ReplicatedWeaponProjection,
    ) -> Option<ActivationToken> {
        self.predict_with_liveness_and_slots(registry, command, step, placement, projection, None)
    }
    /// [`Self::predict_with_liveness`] enriched with the client's replicated
    /// [`postretro_entities::SlotTable`] so direct-ammo weapons (in hand and
    /// `quickMelee`) read `player.resource.<name>` locally.
    pub fn predict_with_liveness_and_slots(
        &mut self,
        registry: &mut EntityRegistry,
        command: &mut sim::SimCommand,
        step: PredictedStep,
        placement: Option<WeaponPlacementDescriptor>,
        projection: &weapon::ReplicatedWeaponProjection,
        slots: Option<&postretro_entities::SlotTable>,
    ) -> Option<ActivationToken> {
        self.quick_start = None;
        self.records.advance_time(step.dt_ms);
        let pawn = registry.local_player_movement_pawn()?;
        let in_hand = crate::local_active_wieldable(registry);
        command.firing_slot = hand_slot(registry, pawn);
        let alive =
            step.owner_alive && postretro_sim::weapon::pawn_gate::pawn_can_fire(registry, pawn);
        // Judged before this tick's movement is predicted: the pawn as the tick
        // starts, the state every fire path reads.
        let fire_blocked = postretro_sim::weapon::pawn_gate::pawn_fire_blocked(registry, pawn);
        let sent = ActivationCommand {
            tick: step.tick,
            pawn: step.pawn_network,
            real_command: true,
            input: command.activation,
            controller_starts: true,
            primary: command.fire_button,
            secondary: command.secondary_button,
            quick: command.quick_button,
        };
        let mut hand = sent.for_weapon(ActivatedWeapon::InHand);
        let predicted_hand = in_hand.zip(placement);
        if let Some(((_, weapon), _)) = predicted_hand {
            self.ready_hand(
                registry,
                pawn,
                weapon,
                command,
                &mut hand,
                step,
                alive,
                fire_blocked,
            );
        }
        let quick = self.predict_quick_melee(
            registry,
            pawn,
            in_hand,
            sent.for_weapon(ActivatedWeapon::Quick),
            step,
            alive,
            fire_blocked,
            projection,
            slots,
        );
        let mut hand_started = false;
        if let Some(((slot, weapon), placement)) = predicted_hand {
            hand_started = self.predict_hand(
                registry,
                PredictedWeapon {
                    pawn,
                    weapon,
                    slot,
                    placement,
                    held: quick.hand.held,
                },
                &mut hand,
                command.reload,
                step,
                alive && !fire_blocked,
                projection,
                slots,
            );
        }
        weapon::shown_swing::settle_shown_swings(registry, pawn, hand_started);
        command.fire_button = hand.primary;
        command.secondary_button = hand.secondary;
        command.activation = quick.merged_with(hand.input);
        if self.suppressed.is_some_and(|(weapon, token)| {
            command.activation.cancel == Some(token)
                && (in_hand.is_some_and(|(_, hand)| hand == weapon)
                    || token.lane.weapon() == ActivatedWeapon::Quick)
        }) {
            self.suppressed = None;
        }
        command.activation.initiation
    }
    /// What the weapon in hand takes before quick melee decides: the gates'
    /// cancel, then the mode a selection press picks.
    #[allow(clippy::too_many_arguments)]
    fn ready_hand(
        &mut self,
        registry: &mut EntityRegistry,
        pawn: EntityId,
        weapon: EntityId,
        command: &mut sim::SimCommand,
        hand: &mut ActivationCommand,
        step: PredictedStep,
        alive: bool,
        fire_blocked: bool,
    ) {
        let may_select = postretro_sim::sim::player_life::permits(
            registry,
            pawn,
            postretro_foundation::Capability::Fire,
        );
        let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        else {
            return;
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
        let selected = postretro_sim::weapon::mode_selection::apply_attack_mode_selection(
            component,
            hand,
            command.attack_mode_selector,
            may_select,
            step.dt_ms / 1000.0,
        );
        command.attack_mode_press = selected.and_then(|_| {
            postretro_sim::weapon::mode_selection::attack_mode_press(component, step.tick)
        });
        if command.attack_mode_press.is_some() {
            self.mode_selects.push((pawn, weapon));
        }
        postretro_sim::weapon::pawn_gate::hold_presses_over_gate(
            component,
            &mut hand.primary,
            &mut hand.secondary,
            fire_blocked,
        );
        // The release this command carries, and so sends, is the held one:
        // the host-remote lane sees it stamped on the first open tick.
        postretro_sim::weapon::pawn_gate::hold_release_over_gate(component, hand, fire_blocked);
    }
    /// Whether the weapon in hand began an activation.
    #[allow(clippy::too_many_arguments)]
    fn predict_hand(
        &mut self,
        registry: &mut EntityRegistry,
        part: PredictedWeapon,
        command: &mut ActivationCommand,
        reload: bool,
        step: PredictedStep,
        may_fire: bool,
        projection: &weapon::ReplicatedWeaponProjection,
        slots: Option<&postretro_entities::SlotTable>,
    ) -> bool {
        let reload_allowed = postretro_sim::sim::player_life::permits(
            registry,
            part.pawn,
            postretro_foundation::Capability::Reload,
        );
        let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(part.weapon, ComponentKind::Weapon)
        else {
            return false;
        };
        if let Some(token) = command.input.initiation {
            self.records.request(token, part.weapon);
        }
        let cooldown_before = component.cooldown_remaining_ms;
        let hand = HandTick {
            held: part.held,
            ..HandTick::default()
        };
        // A press on the tick the hand is put away is spent on the weapon that left,
        // never kept for the one now up. A gun already up fires on it.
        let spent = step.hand_lowers
            && component.effective().resolution == postretro_foundation::ResolutionMode::Melee;
        let advanced =
            weapon::activation_prediction::advance_predicted_weapon_tick_with_reload_gate(
                component,
                *command,
                reload,
                step.dt_ms,
                if may_fire && !spent {
                    hand.permission()
                } else {
                    StartPermission::Refused
                },
                reload_allowed && !part.held,
            );
        let started = advanced.initiated.is_some();
        let hand_projection =
            projection.with_carrier_resource_from_slots(component, part.slot, slots);
        self.settle_advance(
            component,
            part,
            advanced,
            command,
            cooldown_before,
            &hand_projection,
        );
        started
    }
    /// Take one weapon's advance: what it began, ended and fired, and what
    /// `command` must tell the host of it.
    pub(super) fn settle_advance(
        &mut self,
        component: &mut WeaponComponent,
        part: PredictedWeapon,
        advanced: WeaponActivationAdvance,
        command: &mut ActivationCommand,
        cooldown_before: f32,
        projection: &weapon::ReplicatedWeaponProjection,
    ) {
        let id = part.weapon;
        let melee = component.effective().resolution == postretro_foundation::ResolutionMode::Melee;
        if let Some(token) = advanced.initiated {
            command.input.initiation = Some(token);
            command.input.strike = advanced.declared;
            command.input.release = advanced.released.or(command.input.release);
            self.records.request(token, id);
        } else {
            // Only a start declares a strike.
            command.input.strike = Default::default();
        }
        if let Some(token) = advanced.rejected {
            self.records.local_terminal(token);
            // A press that swings nothing here is only kept or consumed, as is
            // any press made during a quick swing. The host would refuse it, and
            // a refused start ends the combo on both.
            if (melee || part.held) && advanced.initiated.is_none() {
                command.input.initiation = None;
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
                    .local_terminal(shot.activation.shot_id.activation().token);
                return;
            }
            let presentation =
                weapon::client_shot_presentation(component, part.slot, projection, &shot);
            // The host will refuse it, so it shows no swing either.
            if presentation != weapon::ClientPullPresentation::Fire {
                component.swing = None;
            }
            self.records.retain_shot(id, &shot, presentation);
            self.due.push(QueuedShot {
                component: component.clone(),
                pawn: part.pawn,
                weapon: id,
                slot: part.slot,
                pellet_salt: component.descriptor_identity.to_string(),
                placement: part.placement,
                shot,
                presentation,
                cooldown_before,
                cooldown_after: component.cooldown_remaining_ms,
                tick_aim: None,
            });
        }
        if let Some(open) = advanced.open_strike {
            self.swings.open(part.pawn, command.tick, open);
        }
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
