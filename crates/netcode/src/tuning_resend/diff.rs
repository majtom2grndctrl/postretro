//! Diff of live pawn state in `EntityRegistry` against the last sent
//! [`TuningPayload`]. It runs for every guest on every host frame, so it compares
//! in place and clones only what changed.

use postretro_combat_model::{EnvironmentTuning, TuningPayload, WieldableTuningPayload};
use postretro_entities::components::inventory::{
    HandQuickMelee, Inventory, WIELDABLE_SLOT_CAPACITY,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor};
use postretro_foundation::{
    AmmoResource, ProjectileDescriptor, QuickMeleeChoice, WeaponPlacementDescriptor,
};

use crate::tuning_payload::partial::{LifeStatesUpdate, TuningUpdate};
use crate::{build_wieldable_row, tuning_payload};

fn projectile_matches_stripped(
    live: Option<&ProjectileDescriptor>,
    sent: Option<&ProjectileDescriptor>,
) -> bool {
    match (live, sent) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let light_ok = match (&a.visual.light, &b.visual.light) {
                (None, None) => true,
                (Some(l1), Some(l2)) => {
                    l1.color == l2.color
                        && l1.intensity == l2.intensity
                        && l1.falloff_range == l2.falloff_range
                        && l1.falloff_model == l2.falloff_model
                }
                _ => false,
            };
            let mut body_ok = false;
            if a.speed == b.speed
                && a.radius == b.radius
                && a.lifetime_ms == b.lifetime_ms
                && a.visual.trail == b.visual.trail
                && light_ok
                && a.visual.impact_light == b.visual.impact_light
            {
                use postretro_foundation::ProjectileBodyVisual;
                body_ok = match (&a.visual.body, &b.visual.body) {
                    (
                        ProjectileBodyVisual::Sprite {
                            sprite: s1,
                            size: z1,
                            opacity: o1,
                            rotation: r1,
                            tint: t1,
                            emissive: e1,
                            frame_duration_ms: f1,
                        },
                        ProjectileBodyVisual::Sprite {
                            sprite: s2,
                            size: z2,
                            opacity: o2,
                            rotation: r2,
                            tint: t2,
                            emissive: e2,
                            frame_duration_ms: f2,
                        },
                    ) => {
                        s1 == s2
                            && z1 == z2
                            && o1 == o2
                            && r1 == r2
                            && t1 == t2
                            && e1 == e2
                            && f1 == f2
                    }
                    (
                        ProjectileBodyVisual::Model { model: m1, glow: _ },
                        ProjectileBodyVisual::Model { model: m2, glow: _ },
                    ) => m1 == m2,
                    _ => false,
                };
            }
            body_ok
        }
        _ => false,
    }
}

fn ammo_matches_live(weapon: &WeaponComponent, sent: Option<&AmmoResource>) -> bool {
    match (weapon.ammo.as_ref(), sent) {
        (None, None) => true,
        (Some(live), Some(sent)) => {
            let expected_cap = live.capacity;
            let expected_reload_ms = expected_cap.map(|_| live.reload_ms);
            let expected_reload_style = expected_cap.map(|_| live.reload_style);
            sent.magazine == expected_cap
                && sent.cost_per_shot == live.cost_per_shot
                && sent.reserve == 0
                && sent.reload_ms == expected_reload_ms
                && sent.reload_style == expected_reload_style
                && sent.ammo_type() == live.ammo_type
        }
        _ => false,
    }
}

/// What quick melee swings over a weapon, named without a copy.
#[derive(Clone, Copy)]
enum LiveQuickMelee<'a> {
    Omitted,
    Off,
    Weapon(&'a str),
}

impl LiveQuickMelee<'_> {
    fn matches(self, sent: &QuickMeleeChoice) -> bool {
        match (self, sent) {
            (Self::Omitted, QuickMeleeChoice::Omitted) | (Self::Off, QuickMeleeChoice::Off) => true,
            (Self::Weapon(live), QuickMeleeChoice::Weapon(sent)) => live == sent,
            _ => false,
        }
    }

    fn to_choice(self) -> QuickMeleeChoice {
        match self {
            Self::Omitted => QuickMeleeChoice::Omitted,
            Self::Off => QuickMeleeChoice::Off,
            Self::Weapon(name) => QuickMeleeChoice::Weapon(name.to_string()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn row_matches_live(
    weapon_id: EntityId,
    canonical_name: &str,
    weapon: &WeaponComponent,
    authored: Option<&postretro_foundation::WeaponDescriptor>,
    default_weapon_placement: Option<&WeaponPlacementDescriptor>,
    live_quick_melee: LiveQuickMelee<'_>,
    sent: &WieldableTuningPayload,
) -> bool {
    // Exhaustive, so a new field joins the compare.
    let WieldableTuningPayload {
        canonical_name: sent_name,
        placement,
        muzzle_offset,
        range,
        primary,
        secondary,
        damage,
        knockback,
        projectile,
        splash,
        ammo,
        heat,
        pellet_count,
        spread_degrees,
        bloom_per_shot_degrees,
        bloom_max_degrees,
        bloom_decay_degrees_per_second,
        bloom_decay_delay_ms,
        movement_spread_degrees,
        spread_vertical_bias,
        resolution,
        lower_ms,
        raise_ms,
        block_during_reload,
        secondary_route,
        modes,
        mode_numbers,
        default_mode,
        mode_switch_ms,
        quick_melee,
        instance,
        applied_mode,
    } = sent;
    // stat-seam: a tuning row carries the base fields with the mode table
    // beside them, so each is compared as it stands and no mode is resolved.
    if *instance != weapon_id.to_raw()
        || sent_name != canonical_name
        || *applied_mode
            != postretro_scripting_core::player_slots::applied_attack_mode_number(weapon)
        || !live_quick_melee.matches(quick_melee)
        || *range != weapon.range
        || *damage != weapon.damage
        || *knockback != weapon.knockback
        || *splash != weapon.splash
        || *pellet_count != weapon.pellet_count
        || *spread_degrees != weapon.spread_degrees
        || *bloom_per_shot_degrees != weapon.bloom_per_shot_degrees
        || *bloom_max_degrees != weapon.bloom_max_degrees
        || *bloom_decay_degrees_per_second != weapon.bloom_decay_degrees_per_second
        || *bloom_decay_delay_ms != weapon.bloom_decay_delay_ms
        || *movement_spread_degrees != weapon.movement_spread_degrees
        || *spread_vertical_bias != weapon.spread_vertical_bias
        || *resolution != weapon.resolution
        || *lower_ms != weapon.lower_ms
        || *raise_ms != weapon.raise_ms
        || *block_during_reload != weapon.block_during_reload
        || *secondary_route != weapon.secondary_route
        || *mode_switch_ms != weapon.mode_switch_ms
        || *muzzle_offset != weapon.muzzle_offset.map(|offset| offset.to_array())
        || *heat != weapon.heat.as_ref().map(|heat| heat.tuning)
        || !ammo_matches_live(weapon, ammo.as_ref())
        || !projectile_matches_stripped(weapon.projectile.as_ref(), projectile.as_ref())
    {
        return false;
    }
    let expected_placement = postretro_foundation::resolve_weapon_placement(
        default_weapon_placement,
        None,
        authored.and_then(|w| w.placement.as_ref()),
        None,
    );
    if *placement != expected_placement {
        return false;
    }
    let expected_default = authored
        .and_then(|w| w.default_mode.as_deref())
        .filter(|name| weapon.attack_modes.iter().any(|m| &*m.name == *name));
    if default_mode.as_deref() != expected_default {
        return false;
    }
    if !weapon
        .primary
        .matches_stripped(primary, weapon.activation_programs.primary.as_deref())
    {
        return false;
    }
    match (weapon.secondary.as_deref(), secondary.as_ref()) {
        (None, None) => {}
        (Some(live), Some(sent_sec))
            if live.matches_stripped(sent_sec, weapon.activation_programs.secondary.as_deref()) => {
        }
        _ => return false,
    }
    if weapon.attack_modes.len() != modes.len() || mode_numbers.len() != weapon.attack_modes.len() {
        return false;
    }
    for (index, ((live_mode, sent_mode), &sent_num)) in weapon
        .attack_modes
        .iter()
        .zip(modes)
        .zip(mode_numbers)
        .enumerate()
    {
        if live_mode.number != sent_num
            || *live_mode.name != *sent_mode.name
            || sent_mode.label.as_deref()
                != (live_mode.label != live_mode.name).then_some(&*live_mode.label)
            || sent_mode.secondary_route != live_mode.secondary_route
            || sent_mode.range_scale
                != (live_mode.range_scale != 1.0).then_some(live_mode.range_scale)
            || sent_mode.splash != live_mode.splash
            || sent_mode.damage_type.is_some()
            || sent_mode.clips.is_some()
            || !projectile_matches_stripped(
                live_mode.projectile.as_ref(),
                sent_mode.projectile.as_ref(),
            )
        {
            return false;
        }
        let own = weapon.activation_programs.modes.get(index);
        let primary_prog = own.and_then(|o| o.primary.as_ref().and_then(|p| p.as_deref()));
        let secondary_prog = own.and_then(|o| o.secondary.as_ref().and_then(|p| p.as_deref()));
        match (live_mode.primary.as_deref(), sent_mode.primary.as_ref()) {
            (None, None) => {}
            (Some(a), Some(b)) if a.matches_stripped(b, primary_prog) => {}
            _ => return false,
        }
        match (live_mode.secondary.as_deref(), sent_mode.secondary.as_ref()) {
            (None, None) => {}
            (Some(a), Some(b)) if a.matches_stripped(b, secondary_prog) => {}
            _ => return false,
        }
    }
    true
}

/// Diff `pawn`'s live state in `registry` directly against `last` without
/// cloning or building unchanged weapon rows. Returns `None` when identical.
#[allow(clippy::too_many_arguments)]
pub(super) fn diff_live_against_sent(
    last: &TuningPayload,
    registry: &EntityRegistry,
    pawn: EntityId,
    descriptors: &[EntityTypeDescriptor],
    default_weapon_placement: Option<&WeaponPlacementDescriptor>,
    environment: &EnvironmentTuning,
    life_state_names: &[String],
    life_state_table_revision: u8,
) -> Option<TuningUpdate> {
    let class = registry
        .get_component::<DescriptorProvenance>(pawn)
        .ok()
        .map(|provenance| provenance.canonical_name.as_str())
        .unwrap_or("player");
    let descriptor = descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(class));

    let mut update = TuningUpdate::empty();

    let live_movement = descriptor.and_then(|descriptor| descriptor.movement.as_ref());
    let movement_changed = match (live_movement, last.movement.as_ref()) {
        (None, None) => false,
        (Some(live), Some(sent)) => !live.same_simulation(sent),
        _ => true,
    };
    if movement_changed {
        update.movement = Some(live_movement.cloned().map(|mut m| {
            m.view_feel = None;
            m.sounds = None;
            m
        }));
    }

    if last.environment != *environment {
        update.environment = Some(environment.clone());
    }

    let switch_speed = postretro_entities::components::weapon_speed::switch_speed(registry, pawn);
    if switch_speed != last.weapon_switch_speed {
        update.weapon_switch_speed = Some(switch_speed);
    }
    let attack_speed = postretro_entities::components::weapon_speed::attack_speed(registry, pawn);
    if attack_speed != last.weapon_attack_speed {
        update.weapon_attack_speed = Some(attack_speed);
    }

    let names = || tuning_payload::player_life_state_names(descriptors, life_state_names);
    let profiles = || tuning_payload::life_state_profiles(descriptor);
    let sent_names = last.life_state_names.iter().map(|(id, name)| (*id, name));
    let sent_profiles = last.life_state_profiles.iter();
    let sent_profiles = sent_profiles.map(|(id, profile)| (*id, profile));
    if last.life_state_table_revision != life_state_table_revision
        || !sent_names.eq(names())
        || !sent_profiles.eq(profiles())
    {
        update.life_states = Some(LifeStatesUpdate {
            life_state_names: names().map(|(id, name)| (id, name.clone())).collect(),
            life_state_profiles: profiles()
                .map(|(id, profile)| (id, profile.clone()))
                .collect(),
            life_state_table_revision,
        });
    }

    let inventory = registry.get_component::<Inventory>(pawn).ok();
    let quick_name_of = |weapon_id: EntityId| -> Option<&str> {
        let _ = registry.get_component::<WeaponComponent>(weapon_id).ok()?;
        let provenance = registry
            .get_component::<DescriptorProvenance>(weapon_id)
            .ok()?;
        Some(provenance.canonical_name.as_str())
    };
    let live_own_quick = inventory
        .and_then(|inv| inv.own_quick_melee)
        .and_then(quick_name_of);
    if live_own_quick != last.quick_melee.as_deref() {
        update.quick_melee = Some(live_own_quick.map(str::to_string));
    }

    let find_weapon_desc = |name: &str| {
        descriptors
            .iter()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
            .and_then(|descriptor| descriptor.weapon.as_ref())
    };

    // Quick-melee weapon rows: only build if missing or differing from `last`.
    if let Some(inventory) = inventory {
        for weapon_id in inventory.quick_weapons() {
            let Ok(provenance) = registry.get_component::<DescriptorProvenance>(weapon_id) else {
                continue;
            };
            let Ok(weapon) = registry.get_component::<WeaponComponent>(weapon_id) else {
                continue;
            };
            let name = provenance.canonical_name.as_str();
            let authored = find_weapon_desc(name);
            let sent = last
                .quick_weapons
                .iter()
                .find(|row| row.canonical_name == name);
            let matches = sent.is_some_and(|sent| {
                row_matches_live(
                    weapon_id,
                    name,
                    weapon,
                    authored,
                    default_weapon_placement,
                    LiveQuickMelee::Omitted,
                    sent,
                )
            });
            if !matches
                && let Some(mut row) =
                    build_wieldable_row(registry, weapon_id, descriptors, default_weapon_placement)
            {
                row.strip_local_presentation();
                update.quick_weapons.push(row);
            }
        }
    }

    // Wieldable slots 0..64: only build rows that actually changed.
    for slot in 0..WIELDABLE_SLOT_CAPACITY {
        let sent = last.wieldables[slot].as_ref();
        let live_id = inventory.and_then(|inv| inv.wieldables[slot]);
        match (live_id, sent) {
            (None, None) => {}
            (None, Some(_)) => {
                update.rows.push((slot, None));
            }
            (Some(weapon_id), sent) => {
                let Ok(provenance) = registry.get_component::<DescriptorProvenance>(weapon_id)
                else {
                    if sent.is_some() {
                        update.rows.push((slot, None));
                    }
                    continue;
                };
                let Ok(weapon) = registry.get_component::<WeaponComponent>(weapon_id) else {
                    if sent.is_some() {
                        update.rows.push((slot, None));
                    }
                    continue;
                };
                let name = provenance.canonical_name.as_str();
                let authored = find_weapon_desc(name);
                let quick_choice = inventory.map_or(LiveQuickMelee::Omitted, |inv| {
                    match inv.hand_quick_melee[slot] {
                        HandQuickMelee::Unresolved | HandQuickMelee::Pawns => {
                            LiveQuickMelee::Omitted
                        }
                        HandQuickMelee::Off => LiveQuickMelee::Off,
                        HandQuickMelee::Weapon(q_id) => {
                            quick_name_of(q_id).map_or(LiveQuickMelee::Off, LiveQuickMelee::Weapon)
                        }
                    }
                });
                let matches = sent.is_some_and(|sent| {
                    row_matches_live(
                        weapon_id,
                        name,
                        weapon,
                        authored,
                        default_weapon_placement,
                        quick_choice,
                        sent,
                    )
                });
                if !matches
                    && let Some(mut row) = build_wieldable_row(
                        registry,
                        weapon_id,
                        descriptors,
                        default_weapon_placement,
                    )
                {
                    row.quick_melee = quick_choice.to_choice();
                    row.strip_local_presentation();
                    update.rows.push((slot, Some(row)));
                }
            }
        }
    }

    (!update.is_empty()).then_some(update)
}
