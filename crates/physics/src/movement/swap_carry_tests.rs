// Which of a pawn's timers and counts its heir goes on with past a swap.

use super::*;
use crate::movement::tests::canonical_descriptor;
use postretro_foundation::{BoolOrIr, DashParams, NumberOrIr, SwimParams, VaultParams};

/// A class that dashes, vaults, swims and jumps again in the air.
fn pawn() -> PlayerMovementComponent {
    let mut class = canonical_descriptor();
    class.air.jumps = 2;
    class.dash = Some(DashParams {
        boost_speed: NumberOrIr::Literal(12.0),
        momentum_retention: NumberOrIr::Literal(0.5),
        steer_control: NumberOrIr::Literal(0.2),
        dash_drag: NumberOrIr::Literal(20.0),
        cooldown_ms: NumberOrIr::Literal(900.0),
        air_dashes: 3,
        preserve_vertical: BoolOrIr::Literal(false),
    });
    class.swim = Some(SwimParams {
        speed: 4.0,
        accel: 10.0,
        sink_speed: 0.5,
        enter_depth: 0.6,
        exit_depth: 0.4,
        fluid_jump_velocity: None,
    });
    class.vault = Some(VaultParams {
        max_height: 1.5,
        swim_max_height: 1.0,
        duration_ms: 400.0,
        from: Default::default(),
        allow_fire: false,
    });
    PlayerMovementComponent::from_descriptor(&class)
}

/// In the air, part-way through every timer.
fn left() -> PlayerMovementComponent {
    let mut left = pawn();
    left.ground = GroundRef::Airborne;
    left.dash_cooldown_ms = 640.0;
    left.air_dashes_remaining = 1;
    left.air_jumps_remaining = 0;
    left.air_ticks = 9;
    left.coyote_timer_ms = 150.0;
    left.jump_buffer_timer_ms = 70.0;
    left.jump_spent = !left.jump_spent;
    left.swim_reentry_latched = true;
    left.life_state_elapsed_ticks = 400;
    left
}

/// As an arrival leaves a new pawn: set down on a floor it found.
fn arrived() -> PlayerMovementComponent {
    let mut heir = pawn();
    heir.ground = GroundRef::World;
    heir.last_floor_normal = Some(Vec3::Y);
    heir
}

fn seam() -> SeamlessMapping {
    SeamlessMapping::new(
        Vec3::new(4.0, 1.0, -6.0),
        0.3,
        Vec3::new(-30.0, 9.0, 12.0),
        1.4,
    )
}

#[test]
fn every_timer_and_count_goes_on_out_of_the_seam() {
    let left = left();
    let mut heir = arrived();
    carry_through_swap(&left, &mut heir, Some(&seam()));
    assert_eq!(heir, left, "all that differs from a new pawn");
}

// At a start only what is the player's and not of a place holds.
#[test]
fn a_start_keeps_the_dash_cooldown_and_the_age_of_the_life_alone() {
    let mut heir = arrived();
    carry_through_swap(&left(), &mut heir, None);
    let mut expected = arrived();
    expected.dash_cooldown_ms = 640.0;
    expected.life_state_elapsed_ticks = 400;
    assert_eq!(heir, expected);
}

#[test]
fn no_ground_of_the_level_left_is_copied() {
    let mut left = left();
    left.ground = GroundRef::Mover(7);
    left.last_floor_normal = Some(Vec3::new(0.6, 0.8, 0.0));
    for found in [arrived(), {
        let mut falling = arrived();
        falling.ground = GroundRef::Airborne;
        falling.last_floor_normal = None;
        falling
    }] {
        let mut heir = found.clone();
        carry_through_swap(&left, &mut heir, Some(&seam()));
        assert_eq!(heir.ground, found.ground);
        assert_eq!(heir.last_floor_normal, found.last_floor_normal);
    }
}

#[test]
fn a_count_never_passes_what_the_next_class_allows() {
    let mut left = left();
    (left.air_jumps_remaining, left.air_dashes_remaining) = (2, 3);
    let mut heir = arrived();
    heir.air.jumps = 1;
    heir.dash = None;
    carry_through_swap(&left, &mut heir, Some(&seam()));
    assert_eq!(
        (heir.air_jumps_remaining, heir.air_dashes_remaining),
        (1, 0)
    );
}

#[test]
fn another_life_state_starts_its_clock_over() {
    let mut left = left();
    left.life_state = 4;
    let mut heir = arrived();
    carry_through_swap(&left, &mut heir, Some(&seam()));
    assert_eq!(heir.life_state_elapsed_ticks, 0);
}

fn vaulting(mover: Option<u32>) -> PlayerMovementComponent {
    let mut left = left();
    left.movement_state = MovementState::Vault {
        elapsed_ms: 150.0,
        target: Vec3::new(5.0, 2.0, -7.0),
        start_offset: Vec3::new(-0.6, -1.2, 0.1),
        mover,
        entry_speed: 6.0,
    };
    left
}

#[test]
fn a_vault_goes_on_to_its_ledge_through_the_seam() {
    let mut heir = arrived();
    let seam = seam();
    carry_through_swap(&vaulting(None), &mut heir, Some(&seam));
    let expected = MovementState::Vault {
        elapsed_ms: 150.0,
        target: seam.point(Vec3::new(5.0, 2.0, -7.0)),
        start_offset: seam.vector(Vec3::new(-0.6, -1.2, 0.1)),
        mover: None,
        entry_speed: 6.0,
    };
    assert_eq!(heir.movement_state, expected);
    assert!(heir.swim_reentry_latched, "it may have left water");
}

// The mover stayed behind. So does the latch, which only the vault's end clears.
#[test]
fn a_vault_onto_a_mover_is_broken_off() {
    let mut heir = arrived();
    carry_through_swap(&vaulting(Some(7)), &mut heir, Some(&seam()));
    assert_eq!(heir.movement_state, MovementState::Normal);
    assert!(!heir.swim_reentry_latched);
}

#[test]
fn a_swimmer_swims_on_where_the_next_class_can() {
    let mut left = left();
    left.movement_state = MovementState::Swim { fluid: 2 };
    let mut heir = arrived();
    carry_through_swap(&left, &mut heir, Some(&seam()));
    assert_eq!(heir.movement_state, MovementState::Swim { fluid: 2 });

    let mut heir = arrived();
    heir.swim = None;
    carry_through_swap(&left, &mut heir, Some(&seam()));
    assert_eq!(heir.movement_state, MovementState::Normal);
}
