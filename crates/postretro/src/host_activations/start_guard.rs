// Admission of a remote pawn's starts, before the machine debits anything. A
// command's quick-melee part is admitted for its own weapon, beside the part
// the weapon in hand runs.
// See: context/lib/entity_model.md §4, §5 · context/lib/networking.md

use super::{recovery_ticks, wire_token};
use crate::{netcode, sim};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_foundation::{ActivatedWeapon, ActivationId, ActivationInput, ActivationToken};
use postretro_net::transport::NetServer;
use postretro_net::wire;
use postretro_sim::weapon::mode_selection::AttackModePress;

/// Whose command is judged, and on which host tick.
#[derive(Clone, Copy)]
pub(super) struct Shooter {
    client: u64,
    pawn: EntityId,
    /// The pawn's network id, once it has one.
    pawn_id: Option<u32>,
    fire_tick: u32,
    real_command: bool,
}

impl Shooter {
    pub(super) fn of(command: &sim::RemotePawnCommand) -> Self {
        Self {
            client: command.owner_client_id,
            pawn: command.pawn,
            pawn_id: command.shot_id.map(|shot| shot.pawn),
            fire_tick: command.fire_tick,
            real_command: command.real_command,
        }
    }

    fn activation(self, token: ActivationToken) -> Option<ActivationId> {
        self.pawn_id.map(|pawn| ActivationId { pawn, token })
    }
}

/// What one of the pawn's weapons runs of the command.
struct StartPart<'a> {
    weapon: Option<EntityId>,
    /// The weapon's (`Inventory::quick_start_slot`).
    start_slot: u8,
    /// The weapon in the client's hand as it made the start, whose switch refuses one
    /// on either weapon.
    hand: Option<EntityId>,
    /// The hand's attack-mode press; the quick weapon has no applied mode.
    mode_press: Option<AttackModePress>,
    activation: &'a mut ActivationInput,
    rejected: &'a mut Option<ActivationToken>,
}

/// Replay, concurrency, and cadence admission precede the authoritative resource
/// debit. The ledger is populated only by an actual successful machine start.
pub(crate) fn guard_initiation(
    registry: &mut EntityRegistry,
    allocator: &mut netcode::NetworkIdAllocator,
    queues: &mut netcode::HostCommandQueues,
    server: &mut NetServer,
    command: &mut sim::RemotePawnCommand,
) {
    let client = command.owner_client_id;
    if let Some((_, bound_weapon)) = queues
        .activations
        .live_binding(client, ActivatedWeapon::InHand)
    {
        command.weapon = Some(bound_weapon);
    }
    if let Some(weapon) = command.weapon {
        command.equip = queues.remote_equip_gate(
            client,
            weapon,
            command.reload_press_tick.unwrap_or(command.client_tick),
        );
    }
    // Only the retained press lane creates reload intent. A raw held level can
    // reach another weapon after a trimmed switch; its untouched latch must not
    // turn that same press into a new reload. Still feed the level to the machine
    // so refusals consume the latch and a release clears it normally.
    command.equip.reload_refused |= command.reload_press_tick.is_none();
    let shooter = Shooter::of(command);
    command.quick = guard_quick_melee(registry, allocator, queues, server, shooter, command);
    let mut activation = command
        .command
        .activation
        .for_weapon(ActivatedWeapon::InHand);
    let mut rejected = command
        .rejected_activation
        .filter(|token| token.lane.weapon() == ActivatedWeapon::InHand);
    command.start_aim = guard_start(
        registry,
        allocator,
        queues,
        server,
        shooter,
        StartPart {
            weapon: command.weapon,
            start_slot: command.command.firing_slot,
            hand: command.weapon,
            mode_press: command.command.attack_mode_press,
            activation: &mut activation,
            rejected: &mut rejected,
        },
    );
    command.command.activation = activation;
    command.rejected_activation = rejected;
}

/// The command's quick-melee part, its start admitted or refused, on the weapon the
/// client swings: the one that the gun in its own hand names, for the host's hand may
/// still hold the last. `None` when that gun has none.
fn guard_quick_melee(
    registry: &mut EntityRegistry,
    allocator: &mut netcode::NetworkIdAllocator,
    queues: &mut netcode::HostCommandQueues,
    server: &mut NetServer,
    shooter: Shooter,
    command: &sim::RemotePawnCommand,
) -> Option<sim::RemoteQuickMelee> {
    let mut activation = command
        .command
        .activation
        .for_weapon(ActivatedWeapon::Quick);
    // A start may be delivered by a later command, which names a later hand.
    let hand_slot = activation
        .initiation
        .and_then(|start| queues.start_hand_slot(shooter.client, start))
        .unwrap_or(command.command.firing_slot);
    let hand_slot = usize::from(hand_slot);
    let inventory = registry.get_component::<Inventory>(shooter.pawn).ok();
    let weapon = queues
        .activations
        .live_binding(shooter.client, ActivatedWeapon::Quick)
        .map(|(_, bound)| bound)
        .or_else(|| inventory?.quick_melee_over_slot(hand_slot));
    let start_slot = inventory.map_or(0, |inventory| inventory.quick_start_slot(hand_slot));
    let hand = inventory.and_then(|inventory| *inventory.wieldables.get(hand_slot)?);
    let mut rejected = command
        .rejected_activation
        .filter(|token| token.lane.weapon() == ActivatedWeapon::Quick);
    let start_aim = guard_start(
        registry,
        allocator,
        queues,
        server,
        shooter,
        StartPart {
            weapon,
            start_slot: start_slot as u8,
            hand,
            mode_press: None,
            activation: &mut activation,
            rejected: &mut rejected,
        },
    );
    Some(sim::RemoteQuickMelee {
        weapon: weapon?,
        shot_id: command.shot_id,
        activation,
        rejected_activation: rejected,
        start_aim,
    })
}

/// Admit or refuse the start `part` carries. Returns the aim an admitted start's
/// shot fires along, when that is not the command's own.
fn guard_start(
    registry: &mut EntityRegistry,
    allocator: &mut netcode::NetworkIdAllocator,
    queues: &mut netcode::HostCommandQueues,
    server: &mut NetServer,
    shooter: Shooter,
    part: StartPart<'_>,
) -> Option<sim::RemoteStartAim> {
    // The lane refused a retained start: it never binds this tick's weapon, so
    // its refusal reports its own weapon's recovery.
    if let Some(token) = part.rejected.take() {
        let weapon = refused_start_weapon(registry, queues, shooter.client, shooter.pawn, token);
        let recovery = weapon.map_or(0, |weapon| recovery_ticks(registry, weapon));
        if let Some(weapon) = weapon
            && let Ok(ComponentValue::Weapon(component)) =
                registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        {
            component.end_refused_combo(token);
        }
        reject_initiation(queues, server, shooter, token, recovery);
    }
    let token = part.activation.initiation?;
    let id = shooter.activation(token);
    let weapon_available = part.weapon.is_some_and(|weapon| {
        registry.exists(shooter.pawn) && registry.get_component::<WeaponComponent>(weapon).is_ok()
    });
    let ledger_allows = id.is_some_and(|id| {
        queues
            .activations
            .can_accept(shooter.client, id, shooter.fire_tick)
    });
    let cadence = match part.weapon {
        Some(weapon) => queues.activation_cadence(
            shooter.client,
            weapon,
            part.start_slot,
            token.start_tick,
            continues_chain(registry, weapon, token, part.mode_press),
        ),
        None => netcode::CadenceVerdict::Unrecorded,
    };
    // A start is judged by the shooter's fire gate at its own tick. Every
    // delivered start is stamped by `stamp_start_fire_gate`, which callers run
    // after resolving and before this guard; the live, pre-movement pawn is
    // only a release-build fallback should that order break.
    let stamped = queues.start_fire_blocked(shooter.client, token);
    debug_assert!(
        stamped.is_some(),
        "stamp_start_fire_gate must stamp a delivered start before guard_initiation judges it"
    );
    let fire_blocked = stamped.unwrap_or_else(|| {
        postretro_sim::weapon::pawn_gate::pawn_fire_blocked(registry, shooter.pawn)
    });
    if !shooter.real_command
        || !weapon_available
        || !ledger_allows
        || cadence == netcode::CadenceVerdict::Refused
        || fire_blocked
        || part
            .hand
            .is_some_and(|hand| queues.switch_start_refused(shooter.client, hand, token.start_tick))
    {
        part.activation.initiation = None;
        *part.rejected = Some(token);
        // A missing machine cannot emit progress, so settle its denial here.
        if !weapon_available || id.is_none() {
            let recovery = part
                .weapon
                .map_or(0, |weapon| recovery_ticks(registry, weapon));
            reject_initiation(queues, server, shooter, token, recovery);
            *part.rejected = None;
        }
    } else if cadence == netcode::CadenceVerdict::Eligible
        && let Some(weapon) = part.weapon
        && let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
    {
        // Client spacing already covers the recovery this weapon's own execution
        // began, and the lane's host half held the start until host time, less
        // the ticks the weapon spent holstered, did too. The host countdown
        // started when the host fired, so it would refuse a start that playout
        // delivered compressed.
        component.cooldown_remaining_ms = 0.0;
    }
    let aim = part
        .activation
        .initiation
        .zip(part.weapon)
        .and_then(|(start, weapon)| {
            start_aim(registry, queues, shooter, weapon, start, part.mode_press)
        });
    // Ensure private weapon instances have a stable owner-outcome identity
    // before any shot is debited or presentation is sent.
    if let Some(weapon) = part.weapon {
        allocator.stamp(weapon);
    }
    aim
}

/// An uncharged start's shot fires along the aim its own command declared, not
/// the aim of whichever later command delivered it. A charged action fires at
/// its release, along the delivering command's aim. The lane holds a release
/// the client held over a vault until its own tick resolves, so that command
/// is the release's own and the aim is the client's.
pub(super) fn start_aim(
    registry: &EntityRegistry,
    queues: &netcode::HostCommandQueues,
    shooter: Shooter,
    weapon: EntityId,
    token: ActivationToken,
    press: Option<AttackModePress>,
) -> Option<sim::RemoteStartAim> {
    if action_charges(registry, weapon, token.lane, press) {
        return None;
    }
    queues.start_aim_in_registry(shooter.client, token, shooter.pawn, registry)
}

/// The mode a start takes: the applied mode once any selection press its
/// command delivers has applied, as the weapon stage applies it before the
/// start decision (research O25).
fn start_mode(component: &WeaponComponent, press: Option<AttackModePress>) -> Option<u8> {
    press
        .and_then(|press| {
            postretro_sim::weapon::mode_selection::listed_attack_mode(component, press.mode)
        })
        .or(component.applied_mode)
}

/// Whether a start is the next strike of `weapon`'s open chain, which the
/// recovery it interrupts never holds.
fn continues_chain(
    registry: &EntityRegistry,
    weapon: EntityId,
    token: ActivationToken,
    press: Option<AttackModePress>,
) -> bool {
    registry
        .get_component::<WeaponComponent>(weapon)
        .is_ok_and(|component| {
            component
                .continued_chain(token.lane, start_mode(component, press), token.start_tick)
                .is_some()
        })
}

/// Whether a start's action on `lane` of `weapon` charges: its shot fires at
/// the release. Judged in the mode the start takes ([`start_mode`]).
pub(super) fn action_charges(
    registry: &EntityRegistry,
    weapon: EntityId,
    lane: postretro_foundation::ActivationLane,
    press: Option<AttackModePress>,
) -> bool {
    registry
        .get_component::<WeaponComponent>(weapon)
        .is_ok_and(|component| {
            let mode = start_mode(component, press);
            postretro_sim::weapon::execution::action_descriptor(component, mode, lane)
                .is_some_and(|action| action.charge.is_some())
        })
}

/// The weapon a refused retained start was for, if any. The delivering command may
/// name another; the client applies a refusal's recovery to the start's own weapon.
pub(super) fn refused_start_weapon(
    registry: &EntityRegistry,
    queues: &netcode::HostCommandQueues,
    client: u64,
    pawn: EntityId,
    token: ActivationToken,
) -> Option<EntityId> {
    let slot = queues.refused_start_slot(client, token)?;
    registry
        .get_component::<Inventory>(pawn)
        .ok()?
        .weapon_by_start_slot(usize::from(slot))
}

fn reject_initiation(
    queues: &mut netcode::HostCommandQueues,
    server: &mut NetServer,
    shooter: Shooter,
    token: ActivationToken,
    recovery_ticks: u32,
) {
    let client = shooter.client;
    if let Some(id) = shooter.activation(token) {
        queues.activations.terminal(client, id, shooter.fire_tick);
    }
    queues.activation_terminal(client, token);
    netcode::send_activation_outcome(
        server,
        client,
        wire::ActivationOutcome::InitiationRejected {
            token: wire_token(token),
            recovery_ticks,
        },
    );
}
