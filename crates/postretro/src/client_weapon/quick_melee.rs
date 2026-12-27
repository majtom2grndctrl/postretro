// The connected client's quick melee: its prediction beside the weapon in hand, by
// the pawn-level rules the host runs.
// See: context/lib/networking.md §Combat authority · context/lib/entity_model.md §Components (Weapon activations)

use postretro_entities::components::inventory::{Inventory, QUICK_MELEE_SLOT};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_foundation::{ActivationInput, ActivationToken, WeaponPlacementDescriptor};

use super::frame::{ClientWeaponFrame, PredictedStep, PredictedWeapon};
use crate::weapon::execution::ActivationCommand;
use crate::weapon::quick_melee::{
    HandCut, HandTick, QuickMeleeTick, advance_quick_melee, cut_hand, hand_permission,
};
use crate::weapon::{ReplicatedWeaponProjection, StartPermission};

/// The local pawn's quick-melee weapon, if the host gave it one.
fn local_quick_weapon(registry: &EntityRegistry) -> Option<EntityId> {
    let pawn = registry.local_player_movement_pawn()?;
    let quick = registry
        .get_component::<Inventory>(pawn)
        .ok()?
        .quick_melee?;
    registry.exists(quick).then_some(quick)
}

/// The execution the local pawn runs, on the weapon in hand or its quick-melee
/// weapon. The two never run at once.
pub(crate) fn local_live_execution(
    registry: &EntityRegistry,
) -> Option<(EntityId, ActivationToken)> {
    let hand = crate::local_active_wieldable(registry).map(|(_, weapon)| weapon);
    hand.into_iter()
        .chain(local_quick_weapon(registry))
        .find_map(|weapon| {
            let component = registry.get_component::<WeaponComponent>(weapon).ok()?;
            Some((weapon, component.state.activation_cursor()?.token))
        })
}

/// What quick melee did on one predicted tick.
#[derive(Default)]
pub(super) struct PredictedQuickMelee {
    pub hand: HandTick,
    input: ActivationInput,
}

impl PredictedQuickMelee {
    /// The one command both weapons' parts travel in. A tick starts at most one
    /// of them, and a charge a quick start cut goes with that start.
    pub fn merged_with(self, hand: ActivationInput) -> ActivationInput {
        let quick = self.input;
        let cut = match self.hand.cut {
            Some(HandCut::Charge(token)) => Some(token),
            _ => None,
        };
        ActivationInput {
            initiation: quick.initiation.or(hand.initiation),
            release: quick.release.or(hand.release),
            cancel: cut.or(quick.cancel).or(hand.cancel),
            strike: if quick.initiation.is_some() {
                quick.strike
            } else {
                hand.strike
            },
        }
    }
}

impl ClientWeaponFrame {
    /// Predict the quick weapon's part of a command, before the hand's. Runs
    /// every tick, whatever the hand holds.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn predict_quick_melee(
        &mut self,
        registry: &mut EntityRegistry,
        pawn: EntityId,
        in_hand: Option<(usize, EntityId)>,
        mut command: ActivationCommand,
        step: PredictedStep,
        alive: bool,
        fire_blocked: bool,
        projection: &ReplicatedWeaponProjection,
    ) -> PredictedQuickMelee {
        let Some(quick) = local_quick_weapon(registry) else {
            return PredictedQuickMelee::default();
        };
        let hand =
            in_hand.and_then(|(_, weapon)| registry.get_component::<WeaponComponent>(weapon).ok());
        let tick = QuickMeleeTick {
            alive,
            vaulting: fire_blocked,
            aimed: true,
            block_during_reload: step.block_during_reload,
            // The equip tick has already run both timers.
            hand_timer_ends: false,
            hand_lowers: step.hand_lowers,
        };
        // The host alone runs a reload, so its projection says whether one runs.
        let reload_blocks = hand.zip(in_hand).is_some_and(|(hand, (slot, _))| {
            projection.reloads(slot) && hand.block_during_reload.unwrap_or(step.block_during_reload)
        });
        let permission = if reload_blocks {
            StartPermission::Refused
        } else {
            hand_permission(hand, tick)
        };
        if let Some(token) = command.input.initiation {
            self.records.request(token, quick);
        }
        // In place: most ticks swing nothing, and a copy allocates.
        let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(quick, ComponentKind::Weapon)
        else {
            return PredictedQuickMelee::default();
        };
        let was_live = component
            .state
            .activation_cursor()
            .map(|cursor| cursor.token);
        let cooldown_before = component.cooldown_remaining_ms;
        let mut advance =
            advance_quick_melee(component, permission, &mut command, tick, step.dt_ms, true);
        // A cut by a gate or a switch leaves no terminal in the advance.
        if let Some(token) = was_live
            && component
                .state
                .activation_cursor()
                .is_none_or(|cursor| cursor.token != token)
        {
            self.records.local_terminal(token);
        }
        if advance.activation.initiated.is_some()
            && let Some((_, weapon)) = in_hand
            && let Ok(ComponentValue::Weapon(hand)) =
                registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        {
            advance.hand.cut = cut_hand(hand, tick.hand_timer_ends);
        }
        if let Some(HandCut::Charge(token)) = advance.hand.cut {
            self.records.local_terminal(token);
        }
        if let Some((start, (_, weapon))) = advance.activation.initiated.zip(in_hand) {
            self.quick_start = Some((weapon, start));
        }
        let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(quick, ComponentKind::Weapon)
        else {
            return PredictedQuickMelee::default();
        };
        self.settle_advance(
            component,
            PredictedWeapon {
                pawn,
                weapon: quick,
                slot: QUICK_MELEE_SLOT,
                // A strike leaves the body, not a muzzle.
                placement: WeaponPlacementDescriptor::default(),
                held: false,
            },
            advance.activation,
            &mut command,
            cooldown_before,
            &projection.of_quick_melee(),
        );
        PredictedQuickMelee {
            hand: advance.hand,
            input: command.input,
        }
    }

    /// Take the host's word on a quick weapon this client has never swung.
    /// After its first swing only the answers to its starts move its recovery.
    pub(crate) fn adopt_quick_recovery(
        registry: &mut EntityRegistry,
        predicted: &mut crate::weapon::ClientPredictedShots,
        projection: &ReplicatedWeaponProjection,
    ) {
        let Some((weapon, host)) = local_quick_weapon(registry).zip(projection.quick_melee) else {
            return;
        };
        let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        else {
            return;
        };
        if component.last_activation_tick.is_none() {
            predicted.reconcile_cooldown(weapon, component, host.cooldown_ms);
        }
    }
}
