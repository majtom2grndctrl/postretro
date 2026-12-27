// The spread cone's seeded random stream.

use super::super::spawn::sample_cone_direction;
use super::*;

#[test]
fn fixed_seed_emitter_cone_sequence_survives_shared_sampler_extraction() {
    let axis = Vec3::new(0.3, 0.8, -0.5).normalize();
    let mut state = EmitterBridgeState::new(0x00C0_FFEE);
    let expected = [
        Vec3::new(
            f32::from_bits(0x3E9A_3EE4),
            f32::from_bits(0x3F63_C9EC),
            f32::from_bits(0xBEAF_80DC),
        ),
        Vec3::new(
            f32::from_bits(0x3EDB_DF68),
            f32::from_bits(0x3F5F_5C4A),
            f32::from_bits(0xBE6E_AA7B),
        ),
        Vec3::new(
            f32::from_bits(0x3E02_053C),
            f32::from_bits(0x3F4C_0FB2),
            f32::from_bits(0xBF17_1FB2),
        ),
        Vec3::new(
            f32::from_bits(0x3E3D_E848),
            f32::from_bits(0x3F54_F4C0),
            f32::from_bits(0xBF05_E8C2),
        ),
    ];

    for expected in expected {
        let actual = sample_cone_direction(axis, 0.45, &mut state);
        assert_eq!(actual.x.to_bits(), expected.x.to_bits());
        assert_eq!(actual.y.to_bits(), expected.y.to_bits());
        assert_eq!(actual.z.to_bits(), expected.z.to_bits());
    }
}

#[test]
fn emitter_cone_degenerate_paths_do_not_consume_rng_draws() {
    let mut state = EmitterBridgeState::new(0x00C0_FFEE);
    let initial_state = state.rand_state;

    assert_eq!(
        sample_cone_direction(Vec3::ZERO, std::f32::consts::FRAC_PI_4, &mut state),
        Vec3::Y
    );
    assert_eq!(sample_cone_direction(Vec3::Y, 0.0, &mut state), Vec3::Y);
    assert_eq!(state.rand_state, initial_state);
}
