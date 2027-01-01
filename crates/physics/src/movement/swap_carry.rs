// A pawn's movement as its heir goes on with it, when one level swaps in for another.
// See: context/lib/entity_model.md §7e (What a swap keeps) · context/lib/movement.md §6 (Teleport)

use glam::Vec3;
use postretro_collision::EnvironmentView;
use postretro_foundation::{
    GroundRef, ImmersionComponent, MovementState, PlayerMovementComponent, SeamlessMapping,
};

use super::environment::resolve_at_tick_start;

/// Give `heir` the timers and counts of `left`, the same player's movement in
/// the level left behind. `through` maps that level onto the heir's when the
/// heir came out of the seam, its arrival applied; without one it stands at a
/// player start, where nothing about the place it left holds.
///
/// Every field is named, so a new one compiles only once someone decides.
pub fn carry_through_swap(
    left: &PlayerMovementComponent,
    heir: &mut PlayerMovementComponent,
    through: Option<&SeamlessMapping>,
) {
    let PlayerMovementComponent {
        // The heir's class sets them.
        ground_params: _,
        air: _,
        fall: _,
        slopes: _,
        spacing_radius: _,
        cos_walkable: _,
        dash: _,
        dash_programs: _,
        crouch: _,
        slide: _,
        swim: _,
        vault: _,
        view_feel: _,
        sounds: _,
        standing_half_height: _,
        standing_eye_height: _,
        knockback: _,
        stuck_stop_enabled: _,
        stuck_stop_threshold: _,
        coyote_ms: _,
        jump_buffer_ms: _,
        // The arrival brings them, turned as the seam turns.
        capsule: _,
        velocity: _,
        knockback_velocity: _,
        push_velocity: _,
        // They name the level left: the arrival looks for a floor of its own.
        ground,
        last_floor_normal: _,
        // Kept.
        air_jumps_remaining,
        air_dashes_remaining,
        dash_cooldown_ms,
        air_ticks,
        movement_state,
        coyote_timer_ms,
        jump_buffer_timer_ms,
        jump_spent,
        swim_reentry_latched,
        // Asked again before every tick.
        vault_barred: _,
        // Its cuts and latches are of teleporters of the level left.
        teleport: _,
        // A new pawn enters the state its class starts in, which stamps these.
        life_state,
        life_state_elapsed_ticks,
        life_state_table_revision,
        life_movement_abilities: _,
        life_look: _,
        life_fire: _,
        life_switch_weapon: _,
        life_reload: _,
        life_use: _,
        life_touch: _,
        life_occupancy: _,
        life_damageable: _,
        life_speed_scale: _,
        life_posture: _,
        assistable: _,
        // Whoever compared them went with the level left.
        life_state_entry: _,
        life_counter: _,
        // Written anew every tick; no hold crosses.
        assist_progress: _,
        assist_received_progress: _,
    } = left;

    heir.dash_cooldown_ms = *dash_cooldown_ms;
    if (heir.life_state, heir.life_state_table_revision)
        == (*life_state, *life_state_table_revision)
    {
        heir.life_state_elapsed_ticks = *life_state_elapsed_ticks;
    }
    let Some(through) = through else {
        return;
    };

    heir.air_jumps_remaining = (*air_jumps_remaining).min(heir.air.jumps);
    let dashes = heir.dash.as_ref().map_or(0, |dash| dash.air_dashes);
    heir.air_dashes_remaining = (*air_dashes_remaining).min(dashes);
    heir.air_ticks = *air_ticks;
    heir.coyote_timer_ms = *coyote_timer_ms;
    heir.jump_buffer_timer_ms = *jump_buffer_timer_ms;
    heir.jump_spent = *jump_spent;
    // One in the air is not set down here: its next tick lands it, and says so.
    if !ground.is_grounded() {
        heir.ground = GroundRef::Airborne;
        heir.last_floor_normal = None;
    }

    let mut vault_ended = false;
    match *movement_state {
        MovementState::Vault {
            elapsed_ms,
            target,
            start_offset,
            mover: None,
            entry_speed,
        } if heir.vault.is_some() => {
            heir.movement_state = MovementState::Vault {
                elapsed_ms,
                target: through.point(target),
                start_offset: through.vector(start_offset),
                mover: None,
                entry_speed,
            };
        }
        // Its ledge rode a mover, which stayed behind. The arrival broke it off.
        MovementState::Vault { .. } => vault_ended = true,
        // Fluids are the mod's, so the index holds. The next tick follows the
        // fluid it is in, or leaves the water where this level has none.
        MovementState::Swim { fluid } if heir.swim.is_some() => {
            heir.movement_state = MovementState::Swim { fluid };
        }
        // The arrival brings the rest.
        MovementState::Swim { .. }
        | MovementState::Normal
        | MovementState::Dash { .. }
        | MovementState::Crouching { .. }
        | MovementState::Sliding { .. } => {}
    }
    // A vault broken off gives up the latch it set, or a pawn still in deep
    // water could not swim.
    heir.swim_reentry_latched = *swim_reentry_latched && !vault_ended;
}

/// How deep in the fluids of its own level `component` stands with its centre at
/// `body`: what `player.immersion` reads until its first tick.
pub fn immersion_at(
    component: &PlayerMovementComponent,
    environment: EnvironmentView<'_>,
    body: Vec3,
) -> ImmersionComponent {
    let resolved = resolve_at_tick_start(component, environment, body);
    ImmersionComponent {
        immersion: resolved.immersion,
        fluid: resolved.fluid,
    }
}

#[cfg(test)]
#[path = "swap_carry_tests.rs"]
mod tests;
