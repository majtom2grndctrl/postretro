//! Player-movement refresh builder for hot reload, carrying live posture.
//! See: context/lib/entity_model.md §7b · context/lib/movement.md §4 (Swim, Vault)

use postretro_foundation::CapsuleParams;

use super::*;

pub(super) fn plan_movement_replace(
    entity: EntityId,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
) -> Result<ComponentValue, String> {
    let descriptor = new_descriptor
        .movement
        .as_ref()
        .ok_or_else(|| "new descriptor has no movement component".to_string())?;
    let live = registry
        .get_component::<PlayerMovementComponent>(entity)
        .map_err(|err| format!("live movement component unavailable: {err}"))?;

    let mut refreshed = PlayerMovementComponent::from_descriptor(descriptor);
    // Preserve live physics integration, including the external-impulse and
    // push-drift layers. Dropping either would reclassify it as voluntary
    // velocity and let the next movement tick erase it through ordinary speed
    // caps.
    // Descriptor-derived response tuning reseeds from the new descriptor.
    refreshed.velocity = live.velocity;
    refreshed.knockback_velocity = live.knockback_velocity;
    refreshed.push_velocity = live.push_velocity;
    refreshed.ground = live.ground;
    refreshed.air_ticks = live.air_ticks;
    // The vault bar is the caller's liveness verdict, not tuning; a reload while
    // dead must not let the pawn vault before the next verdict.
    refreshed.vault_barred = live.vault_barred;
    refreshed.life_state = live.life_state;
    refreshed.life_state_elapsed_ticks = live.life_state_elapsed_ticks;
    refreshed.life_state_entry = live.life_state_entry;
    refreshed.life_counter = live.life_counter;
    refreshed.life_state_table_revision = live.life_state_table_revision;
    postretro_foundation::carry_life_state_stamps(live, &mut refreshed);
    // Assist progress is accumulator output, not tuning: the HUD reads it
    // between ticks, so a rebuilt 0 would flash the bars empty until the next
    // pass rewrites them.
    refreshed.assist_progress = live.assist_progress;
    refreshed.assist_received_progress = live.assist_received_progress;
    // Hot-reload is a descriptor swap, not a mid-game state resume: every ability
    // budget reseeds from the new descriptor rather than carrying the live (now
    // stale-against-the-new-max) count across. `air_jumps_remaining` and
    // `air_dashes_remaining` come back full from `from_descriptor`,
    // `dash_cooldown_ms` resets to 0, and `movement_state` drops to `Normal` so no
    // in-flight `Dash` survives with a refreshed budget and cleared cooldown. This
    // is what makes an authored change to `air.jumps` (or the dash budget) take
    // effect immediately on save instead of only after the next landing.
    //
    // `Swim` is the exception: it is the pawn's medium, entered by immersion, not
    // an ability with a budget. A swimmer whose new descriptor still swims keeps
    // `Swim` and its fluid, so the reload re-emits no `swim_started` and its
    // 3D drift layer stays coherent. The fluid-jump re-entry latch is live
    // position history, not a budget: it carries too, so a reload mid-leap cannot
    // drop the pawn straight back into swim. A new descriptor without a `swim`
    // block leaves swim as an exit does (`leave_swim_without_swim_block`).
    //
    // A reload mid-vault drops it to `Normal` through the component's shared
    // early end (`break_off_vault`), as death and an abort do: the path
    // velocity goes, and so does a swim-entered vault's latch, or a pawn still
    // in deep water could never swim again.
    //
    // A crouched capsule is live geometry too (`carry_live_posture`).
    refreshed.movement_state = match live.movement_state {
        state @ (MovementState::Swim { .. } | MovementState::Vault { .. }) => state,
        _ => MovementState::Normal,
    };
    refreshed.swim_reentry_latched = live.swim_reentry_latched;
    refreshed.teleport = live.teleport.clone();
    refreshed.break_off_vault();
    carry_live_posture(
        &mut refreshed,
        live,
        descriptor.crouch.as_ref().map(|crouch| crouch.half_height),
    );
    refreshed.leave_swim_without_swim_block();
    Ok(ComponentValue::PlayerMovement(Box::new(refreshed)))
}

/// How far a movement refresh raises a pawn's centre so it rests on its floor as
/// before: the capsule hangs from the centre, so one that grows or shrinks about
/// it would otherwise sink into the floor or leave it. Any floor, at any height
/// and slope: a capsule touches a slope beside its lowest point, so a wider one
/// needs more room over a steep face than over a level one. Headroom goes
/// unchecked, as a reload has no collision world.
pub(super) fn feet_kept_rise(live: &PlayerMovementComponent, refreshed: &ComponentValue) -> f32 {
    let ComponentValue::PlayerMovement(refreshed) = refreshed else {
        return 0.0;
    };
    let floor_up = live
        .last_floor_normal
        .map(|normal| normal.y)
        .filter(|&up| up > 0.0 && live.ground.is_grounded())
        .unwrap_or(1.0);
    let reach = |capsule: &CapsuleParams| capsule.half_height + capsule.radius / floor_up;
    reach(&refreshed.capsule) - reach(&live.capsule)
}

/// Keep a crouched pawn's live capsule across a movement refresh. The rebuilt
/// component is standing size about the same centre, so a pawn crouched on a
/// floor would come back with its feet `standing − crouched` half-heights
/// below it; a forced crouch then shrinks about those feet on the next tick
/// and pins them there. A client's tuning rebuild carries the live capsule,
/// so the host must too or the two diverge.
///
/// Applies while the live pawn is `Crouching` or `Sliding`, or holds any
/// non-standing capsule (a forced-crouch swimmer). The half-height is bounded
/// by the new crouch block's, a shrink about the centre that never overlaps;
/// the eye stays where its easing was, bounded by the capsule top. `Swim`
/// keeps its medium; any other state becomes `Crouching`, as a slide handoff
/// does, so the next tick eases the eye and owns the stand-up retry. A capsule
/// that bounds to standing size leaves the rebuilt standing one untouched.
pub(super) fn carry_live_posture(
    refreshed: &mut PlayerMovementComponent,
    live: &PlayerMovementComponent,
    crouch_half_height: Option<f32>,
) {
    let crouched = matches!(
        live.movement_state,
        MovementState::Crouching { .. } | MovementState::Sliding { .. }
    ) || !live.capsule_is_standing();
    if !crouched {
        return;
    }
    let half_height = crouch_half_height.map_or(live.capsule.half_height, |bound| {
        live.capsule.half_height.min(bound)
    });
    refreshed.capsule.half_height = half_height;
    if refreshed.capsule_is_standing() {
        refreshed.capsule.half_height = refreshed.standing_half_height;
        return;
    }
    refreshed.capsule.eye_height = live
        .capsule
        .eye_height
        .min(half_height + refreshed.capsule.radius);
    if !matches!(refreshed.movement_state, MovementState::Swim { .. }) {
        refreshed.movement_state = MovementState::Crouching {
            eye_current: refreshed.capsule.eye_height,
        };
    }
}
