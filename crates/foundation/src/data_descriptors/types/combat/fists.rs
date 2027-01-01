//! `fists`: the engine's own weapon, in every mod, that a player who chooses no
//! quick-melee weapon swings. It names no model or sound, which a mod may lack.

use super::{ResolutionMode, WeaponDescriptor, default_lower_ms, default_raise_ms};
use crate::{
    ActivationStepDescriptor, ActivationTrigger, KnockbackDescriptor, StrikeDescriptor,
    StrikeScaleDescriptor, StrikeSpanMs, WeaponActivationDescriptor,
};

/// The SDK's `fists`: registered by every mod, declared by none.
pub const FISTS_NAME: &str = "fists";

const DAMAGE: f32 = 15.0;
const REACH_METERS: f32 = 2.0;
const ARC_DEGREES: f32 = 90.0;
const SWING_MS: u32 = 350;
const WINDOW_MS: StrikeSpanMs = StrikeSpanMs {
    start_ms: 80,
    end_ms: 160,
};
const RECOVERY_MS: f32 = 450.0;
const KNOCKBACK_SPEED: f32 = 2.0;

pub fn fists_weapon() -> WeaponDescriptor {
    let punch = StrikeDescriptor {
        name: "punch".to_string(),
        arc: ARC_DEGREES,
        reach: None,
        damage: None,
        damage_type: None,
        swing_ms: Some(SWING_MS),
        window: Some(WINDOW_MS),
        chain: None,
        knockback: None,
        scale: StrikeScaleDescriptor::default(),
        view: None,
        body: None,
    };
    WeaponDescriptor {
        damage: DAMAGE,
        knockback: Some(KnockbackDescriptor {
            speed: KNOCKBACK_SPEED,
            upward_bias: 0.0,
            direction: None,
        }),
        pellet_count: 1,
        spread_degrees: 0.0,
        bloom_per_shot_degrees: 0.0,
        bloom_max_degrees: 0.0,
        bloom_decay_degrees_per_second: 0.0,
        bloom_decay_delay_ms: 0.0,
        movement_spread_degrees: 0.0,
        spread_vertical_bias: 0.0,
        range: REACH_METERS,
        primary: WeaponActivationDescriptor {
            steps: vec![ActivationStepDescriptor::Strike(Box::new(punch))],
            ..WeaponActivationDescriptor::single(ActivationTrigger::Press, RECOVERY_MS)
        },
        secondary: None,
        secondary_route: None,
        resolution: ResolutionMode::Melee,
        projectile: None,
        splash: None,
        credit_source: None,
        damage_type: None,
        viewmodel: None,
        sounds: None,
        placement: None,
        viewmodel_motion: None,
        quick_melee: Default::default(),
        clips: None,
        glow: None,
        muzzle_offset: None,
        ammo: None,
        heat: None,
        lower_ms: default_lower_ms(),
        raise_ms: default_raise_ms(),
        block_during_reload: None,
        modes: Vec::new(),
        default_mode: None,
        mode_switch_ms: 0,
        impact: None,
    }
}
