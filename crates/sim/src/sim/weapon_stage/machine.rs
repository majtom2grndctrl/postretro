use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_speed::{NEUTRAL_WEAPON_SPEED, reload_speed};
use postretro_entities::{AmmoReserve, EntityId, EntityRegistry};

use crate::weapon::quick_melee::{HandCut, HandTick};
use crate::weapon::{StartPermission, WeaponFireAuthorization, WeaponFireCommand};

use super::super::composed_durations::composed_reload_ms;
use super::super::{ReloadDelivery, ReloadOutcome};
use super::state::{
    StateTransition, WieldableStateEvent, resolve_expired_state, transition_wieldable_state,
};
use crate::weapon::execution::{
    ActivationCommand, WeaponActivationAdvance, advance_weapon_activation_with_shell_preemption,
};

pub(super) struct WeaponMachineTick {
    pub(super) authorization: WeaponFireAuthorization,
    pub(super) activation: WeaponActivationAdvance,
    pub(super) deliveries: Vec<ReloadDelivery>,
    pub(super) lowered: bool,
    /// This tick's accepted shot latched the weapon overheated.
    pub(super) overheat: bool,
    /// A fresh reload press ended what the weapon was running.
    pub(super) reload_press_cut: bool,
}

impl WeaponMachineTick {
    /// The tick of a weapon with no reload and no switch: its activation alone.
    pub(super) fn of_activation(activation: WeaponActivationAdvance) -> Self {
        Self {
            authorization: activation
                .authorization
                .unwrap_or(WeaponFireAuthorization::Rejected),
            overheat: activation.overheat,
            activation,
            deliveries: Vec::new(),
            lowered: false,
            reload_press_cut: false,
        }
    }
}

/// Run the one ordered weapon machine shared by local and host-simulated pawns.
/// Reload entry must run before expiry and fire: a reload started this tick owns
/// the fire gate even when a short duration completes before that gate runs.
#[allow(clippy::too_many_arguments)]
pub(super) fn tick_weapon_machine(
    registry: &mut EntityRegistry,
    pawn: Option<EntityId>,
    weapon: EntityId,
    component: &mut WeaponComponent,
    reload: bool,
    command: &WeaponFireCommand,
    suppress_fire: bool,
    tick_dt: f32,
) -> WeaponMachineTick {
    let activation = ActivationCommand {
        tick: component.activation_clock,
        pawn: 0,
        real_command: true,
        input: Default::default(),
        controller_starts: true,
        primary: command.button,
        secondary: Default::default(),
        quick: Default::default(),
    };
    tick_weapon_machine_activation(
        registry,
        pawn,
        weapon,
        component,
        reload,
        command,
        suppress_fire,
        tick_dt,
        activation,
        HandTick::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tick_weapon_machine_activation(
    registry: &mut EntityRegistry,
    pawn: Option<EntityId>,
    weapon: EntityId,
    component: &mut WeaponComponent,
    reload: bool,
    command: &WeaponFireCommand,
    suppress_fire: bool,
    tick_dt: f32,
    activation_command: ActivationCommand,
    hand: HandTick,
) -> WeaponMachineTick {
    tick_weapon_machine_phases(
        registry,
        pawn,
        weapon,
        component,
        reload,
        command,
        suppress_fire,
        tick_dt,
        Some(activation_command),
        false,
        hand,
    )
}

/// Host gate refuses entry while still consuming the raw reload level. A held
/// refused press must not become a new edge when its client-tick gate opens.
#[allow(clippy::too_many_arguments)]
pub(super) fn tick_remote_weapon_machine(
    registry: &mut EntityRegistry,
    pawn: Option<EntityId>,
    weapon: EntityId,
    component: &mut WeaponComponent,
    reload: bool,
    command: &WeaponFireCommand,
    tick_dt: f32,
    activation_command: ActivationCommand,
    equip: super::super::RemoteEquipGate,
    hand: HandTick,
) -> WeaponMachineTick {
    let machine = tick_weapon_machine_phases(
        registry,
        pawn,
        weapon,
        component,
        reload,
        command,
        equip.begin_lower_after_machine.is_some(),
        tick_dt,
        Some(activation_command),
        equip.reload_refused || equip.begin_lower_after_machine.is_some(),
        hand,
    );
    if let Some(lower_ms) = equip.begin_lower_after_machine {
        super::begin_wieldable_lower(component, lower_ms);
    }
    machine
}

/// Prediction owns activation/input/resource clocks. The client equip pass only
/// advances timed lower/raise/reload state and leaves all input latches intact.
pub(super) fn tick_weapon_equip_only(
    registry: &mut EntityRegistry,
    pawn: Option<EntityId>,
    weapon: EntityId,
    component: &mut WeaponComponent,
    tick_dt: f32,
) -> WeaponMachineTick {
    tick_weapon_machine_phases(
        registry,
        pawn,
        weapon,
        component,
        false,
        &WeaponFireCommand {
            button: crate::weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            aim_origin: glam::Vec3::ZERO,
            aim_direction: glam::Vec3::Z,
            can_fire: false,
        },
        true,
        tick_dt,
        None,
        false,
        HandTick::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn tick_weapon_machine_phases(
    registry: &mut EntityRegistry,
    pawn: Option<EntityId>,
    weapon: EntityId,
    component: &mut WeaponComponent,
    reload: bool,
    command: &WeaponFireCommand,
    suppress_fire: bool,
    tick_dt: f32,
    activation_command: Option<ActivationCommand>,
    reload_refused: bool,
    hand: HandTick,
) -> WeaponMachineTick {
    let pawn = pawn.filter(|pawn| registry.exists(*pawn));
    let feedback_tick = component.begin_reload_feedback_tick();
    let mut deliveries = Vec::new();
    let mut reload_started_this_tick = false;
    let mut cancelled = None;
    let mut fresh_reload = false;
    match hand.cut {
        Some(HandCut::Charge(token)) => cancelled = Some(token),
        Some(HandCut::Reload { transferred }) => {
            deliveries.extend(pawn.map(|pawn| ReloadDelivery {
                pawn,
                weapon,
                outcome: ReloadOutcome::Cancelled { transferred },
            }))
        }
        None => {}
    }
    // Reloads begin on the host. A connected client's equip pass only advances
    // one between host samples, and its registry evaluates no speed.
    let reload_speed = match pawn {
        Some(pawn) if activation_command.is_some() => reload_speed(registry, pawn),
        _ => NEUTRAL_WEAPON_SPEED,
    };

    // 1. Reload intent. Pawnless ticks intentionally leave the edge untouched:
    // a held level becomes a real rising edge once its pawn returns.
    if activation_command.is_some()
        && let Some(pawn) = pawn
    {
        let reload_supported = !component.has_direct_ammo();
        let fresh_press = reload
            && reload_supported
            && !component.reload_press_consumed
            && !reload_refused
            && !hand.held
            && crate::sim::player_life::permits(
                registry,
                pawn,
                postretro_foundation::Capability::Reload,
            );
        fresh_reload = fresh_press;
        component.reload_press_consumed = reload;
        if fresh_press {
            cancelled = component.cancel_activation().or(cancelled);
        }
        if fresh_press
            && component.state.allows_reload()
            && let Some((Some(capacity), ammo_type, reload_ms, reload_style)) =
                component.effective().ammo.map(|ammo| {
                    (
                        ammo.capacity,
                        ammo.ammo_type.to_string(),
                        ammo.reload_ms,
                        ammo.reload_style,
                    )
                })
        {
            if component.magazine >= capacity {
                deliveries.push(ReloadDelivery {
                    pawn,
                    weapon,
                    outcome: ReloadOutcome::BlockedFull,
                });
            } else if registry
                .get_component::<AmmoReserve>(pawn)
                .map_or(0, |reserve| reserve.available(&ammo_type))
                == 0
            {
                deliveries.push(ReloadDelivery {
                    pawn,
                    weapon,
                    outcome: ReloadOutcome::BlockedEmpty,
                });
            } else if transition_wieldable_state(
                component,
                WieldableStateEvent::BeginReload {
                    duration_ms: composed_reload_ms(reload_ms, reload_speed),
                    reload_style,
                    feedback_tick,
                },
                None,
            ) == StateTransition::ReloadStarted
            {
                reload_started_this_tick = true;
                deliveries.push(ReloadDelivery {
                    pawn,
                    weapon,
                    outcome: ReloadOutcome::Started,
                });
            }
        }
    }

    // 2. Timer advance. The shared helper owns the sub-millisecond carry.
    let mut lowered = false;
    if component.state.is_timed_state()
        && let Some(overshoot_ms) = super::super::reload::advance_timer(component, tick_dt)
    {
        // 3. State expiry. Its meaning is selected by the state/event transition,
        // never by a second state match in the machine.
        lowered = resolve_expired_state(
            registry,
            pawn,
            weapon,
            component,
            overshoot_ms,
            reload_speed,
            feedback_tick,
            &mut deliveries,
        );
    }

    let mut activation = activation_command
        .map(|activation_command| {
            let carrier_reserve = pawn.and_then(|pawn| {
                match registry
                    .get_component_value_mut(pawn, postretro_entities::ComponentKind::AmmoReserve)
                {
                    Ok(postretro_entities::ComponentValue::AmmoReserve(reserve)) => Some(reserve),
                    _ => None,
                }
            });
            advance_weapon_activation_with_shell_preemption(
                component,
                carrier_reserve,
                activation_command,
                tick_dt.max(0.0) * 1000.0,
                false,
                if command.can_fire && !suppress_fire && !fresh_reload {
                    hand.permission()
                } else {
                    StartPermission::Refused
                },
                command.can_fire && !suppress_fire,
                !reload_started_this_tick,
                |component| {
                    let reload_consumed = component.reload_press_consumed;
                    if let StateTransition::ReloadCancelled { transferred } =
                        transition_wieldable_state(
                            component,
                            WieldableStateEvent::Cancel { feedback_tick },
                            None,
                        )
                        && let Some(pawn) = pawn
                    {
                        deliveries.push(ReloadDelivery {
                            pawn,
                            weapon,
                            outcome: ReloadOutcome::Cancelled { transferred },
                        });
                    }
                    component.reload_press_consumed = reload_consumed;
                },
            )
        })
        .unwrap_or_default();
    if let Some(token) = cancelled {
        activation.terminal = Some((
            token,
            postretro_combat_model::activation::ActivationTermination::Cancelled,
        ));
    }
    WeaponMachineTick {
        deliveries,
        lowered,
        reload_press_cut: fresh_reload,
        ..WeaponMachineTick::of_activation(activation)
    }
}

#[cfg(test)]
pub(super) fn deliver_reload_to_weapon(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    weapon: EntityId,
    reload_pressed: bool,
    tick_dt: f32,
) -> Vec<ReloadDelivery> {
    let Ok(mut component) = registry.get_component::<WeaponComponent>(weapon).cloned() else {
        return Vec::new();
    };
    let command = WeaponFireCommand {
        button: crate::weapon::FireButtonState {
            pressed: false,
            active: false,
        },
        aim_origin: glam::Vec3::ZERO,
        aim_direction: glam::Vec3::Z,
        can_fire: false,
    };
    let machine = tick_weapon_machine(
        registry,
        Some(pawn),
        weapon,
        &mut component,
        reload_pressed,
        &command,
        false,
        tick_dt,
    );
    let _ = registry.set_component(weapon, component);
    machine.deliveries
}
