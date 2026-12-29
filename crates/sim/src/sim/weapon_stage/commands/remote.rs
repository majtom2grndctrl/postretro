// Weapon activation consumer and resolution seam.
// See: context/lib/entity_model.md §4, §5 · context/lib/networking.md
use super::quick::{
    advance_remote_quick_melee, rest_other_remote_quick_melee, rest_remote_quick_melee,
};
use super::*;
use crate::sim::weapon_stage::machine::WeaponMachineTick;
use crate::sim::{RemoteQuickMelee, RemoteStartAim};
use crate::weapon::execution::ActivationCommand;
use crate::weapon::quick_melee::{HandTick, QuickMeleeTick};
use postretro_foundation::{ActivatedWeapon, ActivationToken};

/// Prediction slack in a splash declaration's on-path tolerance: the eye's
/// prediction error between the client's launch and the host's rebuild.
pub(crate) const SPLASH_ON_PATH_SLACK: f32 = 0.25;

/// Distance from `point` to the ray from `origin` along `direction`.
fn offset_from_ray(origin: Vec3, direction: Vec3, point: Vec3) -> f32 {
    let direction = direction.normalize_or_zero();
    let offset = point - origin;
    (offset - direction * offset.dot(direction)).length()
}

/// What every remote weapon's tick reads besides its own command.
#[derive(Clone, Copy)]
pub(in crate::sim) struct RemoteWeaponScene<'a> {
    pub(in crate::sim) descriptors: &'a [EntityTypeDescriptor],
    pub(in crate::sim) default_weapon_placement: Option<&'a WeaponPlacementDescriptor>,
    pub(in crate::sim) collision_world: &'a CombinedCollisionWorld<'a>,
    pub(in crate::sim) hit_zone_store: &'a HitZoneStore,
    pub(in crate::sim) friendly_fire: LiveFriendlyFire<'a>,
    pub(in crate::sim) anim_time: f64,
    pub(in crate::sim) mod_block_during_reload: bool,
}

/// The part of a remote pawn's command that one of its weapons runs.
struct WeaponPart<'a> {
    remote: &'a RemotePawnCommand,
    runs: ActivatedWeapon,
    weapon: Option<EntityId>,
    shot_id: Option<postretro_foundation::ShotId>,
    rejected: Option<ActivationToken>,
    start_aim: Option<RemoteStartAim>,
    activation: ActivationCommand,
}

impl<'a> WeaponPart<'a> {
    fn new(
        remote: &'a RemotePawnCommand,
        runs: ActivatedWeapon,
        shot_id: Option<postretro_foundation::ShotId>,
    ) -> Self {
        Self {
            remote,
            runs,
            weapon: remote.weapon,
            shot_id,
            rejected: remote.rejected_activation,
            start_aim: remote.start_aim,
            activation: ActivationCommand {
                tick: remote.fire_tick,
                pawn: shot_id.map_or(0, |id| id.pawn),
                real_command: remote.real_command,
                input: remote.command.activation,
                controller_starts: false,
                primary: remote.command.fire_button,
                secondary: remote.command.secondary_button,
                quick: remote.command.quick_button,
            }
            .for_weapon(runs),
        }
    }

    fn in_hand(remote: &'a RemotePawnCommand) -> Self {
        Self::new(remote, ActivatedWeapon::InHand, remote.shot_id)
    }

    fn quick(remote: &'a RemotePawnCommand, quick: &RemoteQuickMelee) -> Self {
        let mut part = Self::new(remote, ActivatedWeapon::Quick, quick.shot_id);
        part.weapon = Some(quick.weapon);
        part.rejected = quick.rejected_activation;
        part.start_aim = quick.start_aim;
        part.activation.input = quick.activation;
        part
    }
}

/// Run every remote pawn's weapons: first its quick-melee ones, of which one may start
/// and end what the hand was doing, then the weapon in hand.
pub(in crate::sim) fn run_remote_weapon_commands(
    registry: &Rc<RefCell<EntityRegistry>>,
    remote_pawn_commands: &[RemotePawnCommand],
    scene: RemoteWeaponScene<'_>,
    tick_dt: f32,
) -> RemoteWeaponCommandResult {
    let mut registry = registry.borrow_mut();
    let mut result = RemoteWeaponCommandResult::default();
    for remote in remote_pawn_commands {
        let in_hand = WeaponPart::in_hand(remote);
        rest_other_remote_quick_melee(&mut registry, remote, &in_hand.activation, tick_dt);
        let hand = remote.quick.as_ref().map_or(HandTick::default(), |quick| {
            let part = WeaponPart::quick(remote, quick);
            if rest_remote_quick_melee(&mut registry, remote, quick, part.activation, tick_dt) {
                return HandTick::default();
            }
            run_weapon_part(
                &mut registry,
                &part,
                HandTick::default(),
                scene,
                tick_dt,
                &mut result,
            )
        });
        run_weapon_part(&mut registry, &in_hand, hand, scene, tick_dt, &mut result);
        let hand_started = result.activation_progress.last().is_some_and(|progress| {
            progress.pawn == remote.pawn
                && Some(progress.weapon) == remote.weapon
                && progress.advance.initiated.is_some()
        });
        weapon::shown_swing::settle_shown_swings(&mut registry, remote.pawn, hand_started);
    }
    result
}

/// One weapon's tick. `hand` is what the quick weapon left of the hand's; the
/// quick weapon's own call returns it.
fn run_weapon_part(
    registry: &mut EntityRegistry,
    part: &WeaponPart<'_>,
    hand: HandTick,
    scene: RemoteWeaponScene<'_>,
    tick_dt: f32,
    result: &mut RemoteWeaponCommandResult,
) -> HandTick {
    let RemoteWeaponScene {
        descriptors,
        default_weapon_placement,
        collision_world,
        hit_zone_store,
        friendly_fire,
        anim_time,
        ..
    } = scene;
    let remote = part.remote;
    // A start this command carries, admitted or refused by the guard. Every
    // path that runs no machine still settles it, so its token reaches a
    // terminal and the client learns of the refusal.
    let start = part.activation.input.initiation.or(part.rejected);
    let refuse_start = |weapon: EntityId, recovery_ms: f32| {
        start.map(|token| super::super::super::RemoteActivationProgress {
            pawn: remote.pawn,
            owner_client_id: remote.owner_client_id,
            weapon,
            tick: remote.fire_tick,
            recovery_ms,
            advance: weapon::execution::WeaponActivationAdvance {
                rejected: Some(token),
                ..Default::default()
            },
            reload_press_cut: false,
        })
    };
    let mut swung = HandTick::default();
    // The guard binds a weapon to every start and settles one with none.
    let Some(weapon) = part.weapon else {
        return swung;
    };
    // Remote authorization requires live ownership. A delayed command for a
    // despawned pawn must not mutate its former weapon or mint an open shot.
    if !registry.exists(remote.pawn) {
        let recovery_ms = registry
            .get_component::<WeaponComponent>(weapon)
            .map_or(0.0, |component| component.cooldown_remaining_ms);
        result
            .activation_progress
            .extend(refuse_start(weapon, recovery_ms));
        return swung;
    }
    let Ok(mut weapon_component) = registry.get_component::<WeaponComponent>(weapon).cloned()
    else {
        result.activation_progress.extend(refuse_start(weapon, 0.0));
        return swung;
    };
    // The command bound its weapon before this tick's drop or hand-over
    // ran. A weapon that has since left the pawn's inventory is neither
    // fired nor ticked for it; a start bound to it is refused.
    if registry
        .get_component::<Inventory>(remote.pawn)
        .is_ok_and(|inventory| !inventory.carries(weapon))
    {
        result
            .activation_progress
            .extend(refuse_start(weapon, weapon_component.cooldown_remaining_ms));
        return swung;
    }
    // A delivered owner selection applies to the instance the owner held
    // at its client tick, before this tick's start decision. It refuses
    // nothing for the pawn's life state: the owner already judged it.
    if part.runs == ActivatedWeapon::InHand
        && let Some(press) = remote.command.attack_mode_press
    {
        weapon::mode_selection::apply_remote_attack_mode_press(
            &mut weapon_component,
            press,
            tick_dt,
        );
    }
    // Gates judge the mode this tick's work runs in: a live execution's
    // captured mode, else the applied mode a start takes.
    let firing_mode = weapon_component.firing_mode();
    let firing = weapon_component.effective_in(firing_mode);
    let firing_resolution = firing.resolution;
    let pose_available = (firing_resolution == ResolutionMode::Hitscan
        && firing.knockback.is_none())
        || remote_projectile_aim(registry, part).is_some();
    let descriptor_available =
        firing_resolution != ResolutionMode::Projectile || firing.projectile.is_some();
    let pawn_alive = weapon::pawn_gate::pawn_can_fire(registry, remote.pawn);
    if !pawn_alive {
        weapon_component.cancel_activation();
    }
    let command = WeaponFireCommand {
        button: remote.command.fire_button,
        aim_origin: Vec3::ZERO,
        aim_direction: Vec3::Z,
        can_fire: part.shot_id.is_some() && pose_available && descriptor_available && pawn_alive,
    };
    let mut machine = match part.runs {
        ActivatedWeapon::InHand => super::super::machine::tick_remote_weapon_machine(
            registry,
            Some(remote.pawn),
            weapon,
            &mut weapon_component,
            remote.command.reload,
            &command,
            tick_dt,
            part.activation,
            remote.equip,
            hand,
        ),
        ActivatedWeapon::Quick => {
            let advance = advance_remote_quick_melee(
                registry,
                remote,
                &mut weapon_component,
                part.activation,
                QuickMeleeTick {
                    alive: pawn_alive,
                    // A vault cancels and refuses at intake, by client tick.
                    vaulting: false,
                    aimed: command.can_fire,
                    block_during_reload: scene.mod_block_during_reload,
                    hand_timer_ends: false,
                    hand_lowers: remote.equip.begin_lower_after_machine.is_some(),
                },
                tick_dt,
            );
            swung = advance.hand;
            WeaponMachineTick::of_activation(advance.activation)
        }
    };
    if let Some(rejected) = part.rejected {
        machine.activation.rejected = Some(rejected);
        weapon_component.end_refused_combo(rejected);
    }
    let frozen = machine
        .activation
        .shot
        .clone()
        .map(|attempt| weapon::freeze_weapon_shot(&weapon_component, attempt));
    let shot_id = machine.activation.attempted;
    // Judged in the mode the attempt ran in, so a projectile mode's shot on
    // a hitscan weapon gets the projectile correction (research O26).
    let attempt_mode = machine
        .activation
        .shot
        .as_ref()
        .map_or_else(|| weapon_component.firing_mode(), |shot| shot.mode);
    let projectile_fire_intended = machine.activation.attempted.is_some()
        && weapon_component.effective_in(attempt_mode).resolution == ResolutionMode::Projectile;
    result
        .activation_progress
        .push(super::super::super::RemoteActivationProgress {
            pawn: remote.pawn,
            owner_client_id: remote.owner_client_id,
            weapon,
            tick: remote.fire_tick,
            recovery_ms: weapon_component.cooldown_remaining_ms,
            advance: machine.activation.clone(),
            reload_press_cut: machine.reload_press_cut,
        });
    result.reload_emissions.extend(
        machine
            .deliveries
            .iter()
            .map(|delivery| reload_emission(registry, delivery)),
    );
    result.reload_deliveries.extend(machine.deliveries);
    // Without a frozen shot, the mode the tick's work ran in.
    let fallback = weapon_component.effective_in(firing_mode);
    let damage = frozen
        .as_ref()
        .map_or(fallback.damage, |shot| shot.activation.values.damage);
    let knockback = frozen
        .as_ref()
        .map_or(fallback.knockback, |shot| shot.knockback);
    let range = frozen
        .as_ref()
        .map_or(fallback.range, |shot| shot.activation.values.range);
    let pellet_count = frozen
        .as_ref()
        .map_or(fallback.pellet_count, |shot| shot.pellet_count) as usize;
    let credit_source = frozen.as_ref().map_or_else(
        || fallback.credit_source.to_string(),
        |shot| shot.credit_source.clone(),
    );
    let damage_type = registry.damage_type_index(
        frozen
            .as_ref()
            .map_or(fallback.damage_type, |shot| shot.damage_type.as_deref()),
    );
    let damage_type_name = frozen
        .as_ref()
        .and_then(|_| registry.dealt_damage_type_name(damage_type));
    let resolution = frozen
        .as_ref()
        .map_or(fallback.resolution, |shot| shot.resolution);
    let projectile = frozen.as_ref().and_then(|shot| shot.projectile.clone());
    let splash = frozen.as_ref().and_then(|shot| shot.splash.clone());
    // A mode's own projectile presents under a class naming the mode.
    let projectile_mode = frozen
        .as_ref()
        .and_then(|shot| weapon_component.projectile_mode_name(shot.activation.mode))
        .map(str::to_owned);
    // Projectile fire origins deliberately read the live host component,
    // which is the host-spawned source for authored muzzle content.
    let muzzle_offset = weapon_component.muzzle_offset;
    let _ = registry.set_component(weapon, weapon_component);
    // A remote pawn's shot sounds from that pawn, with its weapon's sounds.
    let remote_emission = |address| WeaponEmission {
        sounds: frozen.as_ref().map(|shot| shot.sounds.clone()),
        action: if address == "activate" {
            frozen.as_ref().map(|shot| shot.action().clone())
        } else {
            None
        },
        shot_id,
        address,
        emitter: entity_emitter(registry, remote.pawn),
        weapon: descriptor_name(registry, weapon),
        shooter: None,
        damage_type: damage_type_name.clone(),
        origin: None,
    };
    match machine.authorization {
        WeaponFireAuthorization::Accepted => {
            result.weapon_events.push(remote_emission("activate"));
            if machine.overheat {
                result.weapon_events.push(remote_emission("overheat"));
            }
        }
        WeaponFireAuthorization::Empty => {
            result.weapon_events.push(remote_emission("dry_fire"));
            if projectile_fire_intended && let Some(shot_id) = shot_id {
                result
                    .rejected_projectile_fires
                    .push(RemoteProjectileFireRejection {
                        owner_client_id: remote.owner_client_id,
                        shot_id,
                    });
            }
            return swung;
        }
        WeaponFireAuthorization::Rejected => {
            if projectile_fire_intended && let Some(shot_id) = shot_id {
                result
                    .rejected_projectile_fires
                    .push(RemoteProjectileFireRejection {
                        owner_client_id: remote.owner_client_id,
                        shot_id,
                    });
            }
            return swung;
        }
    }
    let Some(shot_id) = shot_id else {
        return swung;
    };
    // The launched muzzle's distance off the eye ray; zero with no muzzle.
    let mut muzzle_lateral_offset = 0.0_f32;
    let (
        is_projectile,
        fire_origin,
        projectile_direction,
        timeout_budget_ticks,
        projectile_presentation,
    ) = match resolution {
        ResolutionMode::Hitscan => {
            // Freeze direction's origin with the shot. The later declaration
            // still validates LOS/range from the live eye, but strafing after
            // FIRE must not rotate its knockback.
            let fire_origin = match remote_projectile_aim(registry, part) {
                Some((eye, _)) => eye,
                // Amount-only FIRE can still be authorized before a pawn
                // has movement; existing HIT validation requires its eye.
                None if knockback.is_none() => Vec3::ZERO,
                None => return swung,
            };
            (false, fire_origin, None, MAX_OPEN_SHOT_AGE_TICKS, None)
        }
        ResolutionMode::Melee => {
            // Its declarations are judged by the pawn at their own ticks.
            let Some((eye, _)) = remote_projectile_aim(registry, part) else {
                return swung;
            };
            (false, eye, None, MAX_OPEN_SHOT_AGE_TICKS, None)
        }
        ResolutionMode::Projectile => {
            let Some(projectile) = projectile.as_ref() else {
                log::warn!(
                    "[Net] authorized projectile weapon has no projectile descriptor; dropping shot"
                );
                result
                    .rejected_projectile_fires
                    .push(RemoteProjectileFireRejection {
                        owner_client_id: remote.owner_client_id,
                        shot_id,
                    });
                return swung;
            };
            let Some((eye, direction)) = remote_projectile_aim(registry, part) else {
                log::warn!(
                    "[Net] remote projectile fire has no finite aim or no pawn eye; dropping shot"
                );
                result
                    .rejected_projectile_fires
                    .push(RemoteProjectileFireRejection {
                        owner_client_id: remote.owner_client_id,
                        shot_id,
                    });
                return swung;
            };
            let canonical_name = registry
                .get_component::<DescriptorProvenance>(weapon)
                .ok()
                .map(|provenance| provenance.canonical_name.clone())
                .unwrap_or_default();
            let authored_placement = descriptors
                .iter()
                .find(|descriptor| {
                    descriptor.canonical_name.as_deref() == Some(canonical_name.as_str())
                })
                .and_then(|descriptor| descriptor.weapon.as_ref())
                .and_then(|weapon| weapon.placement.as_ref());
            let placement = postretro_foundation::resolve_weapon_placement(
                default_weapon_placement,
                None,
                authored_placement,
                None,
            );
            // The client may launch from its muzzle even where the host
            // falls back to the eye, so this reads the composed muzzle, not
            // the frozen origin.
            muzzle_lateral_offset = muzzle_offset.map_or(0.0, |muzzle_local| {
                offset_from_ray(
                    eye,
                    direction,
                    weapon::muzzle_world_origin(eye, direction, &placement, muzzle_local),
                )
            });
            // Authorization, observer presentation, and the host march freeze
            // the pose reconstructed from the same authored rules as prediction.
            let allegiance = crate::sim::allegiance::ShotAllegiance::new(
                registry,
                friendly_fire,
                crate::sim::allegiance::AllegianceStamp::current(registry, remote.pawn),
                damage_type,
            );
            let (fire_origin, projectile_direction) = weapon::resolve_projectile_launch_pose(
                Some(remote.pawn),
                eye,
                direction,
                &placement,
                muzzle_offset,
                projectile.radius,
                collision_world,
                registry,
                hit_zone_store,
                allegiance,
                anim_time,
                range,
            );
            let descriptor_class = (!canonical_name.is_empty()).then(|| {
                postretro_foundation::projectile_presentation_name(
                    &canonical_name,
                    projectile_mode.as_deref(),
                )
            });
            let projectile_presentation =
                descriptor_class.map(|descriptor_class| RemoteProjectilePresentationLaunch {
                    action: frozen.as_ref().map(|shot| shot.action().clone()),
                    model_scale: frozen
                        .as_ref()
                        .map_or(1.0, |shot| shot.projectile_model_scale),
                    owner_client_id: remote.owner_client_id,
                    shot_id,
                    origin: fire_origin,
                    direction: projectile_direction,
                    range,
                    descriptor_class,
                    projectile: projectile.clone(),
                });
            (
                true,
                fire_origin,
                Some(projectile_direction),
                projectile_timeout_budget_ticks(
                    range,
                    projectile.speed,
                    projectile.lifetime_ms / 1000.0,
                    tick_dt,
                ),
                projectile_presentation,
            )
        }
    };
    let projectile_radius = if is_projectile {
        projectile.as_ref().map(|projectile| projectile.radius)
    } else {
        None
    };
    // A splash declaration counts where it lies this close to the host's
    // frozen path. A non-late FIRE's two paths share the eye ray and part by
    // at most the launched muzzle's offset off that ray; a late start's part
    // by the pawn's movement since its start (`networking.md` §Combat authority).
    let splash_on_path_tolerance = match (splash.as_ref(), projectile_radius) {
        (Some(_), Some(radius)) if radius.is_finite() && radius >= 0.0 => {
            Some(radius + muzzle_lateral_offset + SPLASH_ON_PATH_SLACK)
        }
        _ => None,
    };
    let melee = frozen.as_ref().and_then(|shot| {
        let strike = shot.activation.strike?;
        Some(MeleeShot {
            arc_degrees: shot.activation.compiled_strike()?.arc_degrees,
            base_tick: strike.base_tick,
            window: strike.window(),
            judged: None,
            struck: Vec::new(),
            answered: false,
            closed_tick: None,
        })
    });
    result.authorized_shots.push(OpenAuthorizedShot {
        shot: AuthorizedShot {
            sounds: frozen.as_ref().map(|shot| shot.sounds.clone()),
            action: frozen.as_ref().map(|shot| shot.action().clone()),
            source_weapon: descriptor_name(registry, weapon),
            shot_id,
            pawn: remote.pawn,
            pawn_life: postretro_entities::components::player_movement::life_counter(
                registry,
                remote.pawn,
            ),
            pawn_faction: crate::sim::allegiance::entity_faction(registry, remote.pawn),
            weapon,
            fire_tick: remote.fire_tick,
            damage,
            knockback,
            range,
            pellet_count,
            credit_source,
            damage_type,
            splash,
            projectile_radius,
            projectile_direction,
            projectile_speed: projectile.as_ref().map(|projectile| projectile.speed),
            projectile_lifetime_seconds: projectile
                .as_ref()
                .map(|projectile| projectile.lifetime_ms / 1_000.0),
            projectile_tick_seconds: is_projectile.then_some(tick_dt),
            splash_on_path_tolerance,
            is_projectile,
            fire_origin,
            facing_yaw: remote_aim_angles(part).0,
            timeout_budget_ticks,
            melee,
        },
        owner_client_id: remote.owner_client_id,
    });
    result
        .projectile_presentation_launches
        .extend(projectile_presentation);
    swung
}

/// The `(yaw, pitch)` a shot fires along. A delivered start fires along the aim
/// its own command declared. Intake already rejects non-finite aim, so the
/// fallback to the delivering command's aim is defence in depth.
fn remote_aim_angles(part: &WeaponPart<'_>) -> (f32, f32) {
    part.start_aim
        .filter(|aim| aim.yaw.is_finite() && aim.pitch.is_finite())
        .map_or(
            (
                part.remote.command.movement.facing_yaw,
                part.remote.aim_pitch,
            ),
            |aim| (aim.yaw, aim.pitch),
        )
}

fn remote_projectile_aim(registry: &EntityRegistry, part: &WeaponPart<'_>) -> Option<(Vec3, Vec3)> {
    let remote = part.remote;
    let transform = registry.get_component::<Transform>(remote.pawn).ok()?;
    let movement = registry
        .get_component::<PlayerMovementComponent>(remote.pawn)
        .ok()?;
    let (yaw, pitch) = remote_aim_angles(part);
    if !yaw.is_finite() || !pitch.is_finite() {
        return None;
    }
    let direction = Vec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let length_squared = direction.length_squared();
    if !length_squared.is_finite() || length_squared <= 1.0e-12 {
        return None;
    }
    Some((
        transform.position + Vec3::Y * movement.capsule.eye_height,
        direction / length_squared.sqrt(),
    ))
}

#[cfg(test)]
mod tests {
    use crate::sim::tests::{remote_command, run_remote_only_tick, weapon_component};
    use postretro_entities::components::inventory::Inventory;
    use postretro_entities::components::weapon::WeaponComponent;
    use postretro_entities::{EntityId, EntityRegistry, Transform};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn armed_pawn(holds_weapon: bool) -> (Rc<RefCell<EntityRegistry>>, EntityId, EntityId) {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let (pawn, weapon) = {
            let mut registry = registry.borrow_mut();
            let pawn = registry.spawn(Transform::default());
            let weapon = registry.spawn(Transform::default());
            registry
                .set_component(weapon, weapon_component("weapon.test.remote"))
                .unwrap();
            let mut inventory = Inventory::default();
            inventory.wieldables[0] = holds_weapon.then_some(weapon);
            registry.set_component(pawn, inventory).unwrap();
            (pawn, weapon)
        };
        (registry, pawn, weapon)
    }

    // Regression: a drop earlier in the same tick left the command bound to the
    // dropped weapon, and the remote weapon stage fired it anyway.
    #[test]
    fn remote_fire_never_fires_a_weapon_that_left_the_pawns_inventory() {
        let (held, pawn, weapon) = armed_pawn(true);
        let events = run_remote_only_tick(
            held,
            &[remote_command(pawn, Some(weapon), 42, 9, true, false)],
        );
        assert_eq!(events.authorized_shots.len(), 1, "a held weapon fires");

        let (dropped, pawn, weapon) = armed_pawn(false);
        let command = remote_command(pawn, Some(weapon), 42, 9, true, false);
        let start = command.command.activation.initiation;
        let events = run_remote_only_tick(dropped.clone(), &[command]);
        assert!(events.authorized_shots.is_empty());
        assert!(crate::emission::weapon_addresses(&events.weapon).is_empty());
        let [progress] = events.remote_activation_progress.as_slice() else {
            panic!(
                "the bound start settles: {:?}",
                events.remote_activation_progress
            );
        };
        assert_eq!(progress.advance.rejected, start, "its start is refused");
        assert!(progress.advance.attempted.is_none());
        assert_eq!(
            dropped
                .borrow()
                .get_component::<WeaponComponent>(weapon)
                .unwrap()
                .shells_fired,
            0
        );
    }

    // Regression: a start reaching the weapon stage after its pawn or weapon
    // component vanished earlier in the tick was dropped silently: no progress,
    // so its token never settled and the client never learned of the refusal.
    #[test]
    fn remote_start_whose_pawn_or_weapon_vanished_this_tick_is_still_refused() {
        let (gone_pawn, pawn, weapon) = armed_pawn(true);
        gone_pawn.borrow_mut().despawn(pawn).unwrap();
        let (gone_component, other_pawn, other_weapon) = armed_pawn(true);
        gone_component
            .borrow_mut()
            .remove_component::<WeaponComponent>(other_weapon)
            .unwrap();
        for (registry, pawn, weapon) in [
            (gone_pawn, pawn, weapon),
            (gone_component, other_pawn, other_weapon),
        ] {
            let mut command = remote_command(pawn, Some(weapon), 42, 9, true, false);
            let start = command.command.activation.initiation;
            let events = run_remote_only_tick(registry.clone(), std::slice::from_ref(&command));
            let [progress] = events.remote_activation_progress.as_slice() else {
                panic!("the start settles: {:?}", events.remote_activation_progress);
            };
            assert_eq!(progress.advance.rejected, start);
            assert!(events.authorized_shots.is_empty());

            // A start the guard already refused settles the same way.
            command.command.activation.initiation = None;
            command.rejected_activation = start;
            let events = run_remote_only_tick(registry, &[command]);
            let [progress] = events.remote_activation_progress.as_slice() else {
                panic!(
                    "the refusal settles: {:?}",
                    events.remote_activation_progress
                );
            };
            assert_eq!(progress.advance.rejected, start);
        }
    }
}
