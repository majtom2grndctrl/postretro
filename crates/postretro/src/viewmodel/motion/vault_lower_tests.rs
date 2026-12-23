// Tests: the vault weight, through the whole layer, over vaults the movement
// sim runs itself.

use postretro_foundation::{ViewFeelParams, ViewmodelMotionDescriptor};

use super::super::motion_test_fixtures::*;
use super::*;

/// A pawn with this `viewFeel`, its climb this long.
fn climber(
    climb_ms: f32,
    view_feel: Option<ViewFeelParams>,
) -> postretro_foundation::PlayerMovementDescriptor {
    let mut player = vaulter(climb_ms);
    player.view_feel = view_feel;
    player
}

fn shares(ease_in: Option<f32>, ease_out: Option<f32>) -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        vault: Some(ViewmodelMotionGroup::On(ViewmodelVaultShares {
            ease_in,
            ease_out,
        })),
        ..Default::default()
    }
}

/// One whole vault: where in the climb each frame sits, 0..=1, and its weight.
struct Climb {
    path_s: f32,
    frames: Vec<(f32, f32)>,
}

impl Climb {
    /// The share of the climb over which the weapon came down, and over which
    /// it went back up, read off the frames that show it fully down.
    fn ramps(&self) -> (f32, f32) {
        let down: Vec<f32> = self
            .frames
            .iter()
            .filter(|(_, weight)| *weight >= 1.0)
            .map(|(progress, _)| *progress)
            .collect();
        (*down.first().unwrap(), 1.0 - down.last().unwrap())
    }

    fn assert_ramps(&self, ease_in: f32, ease_out: f32, label: &str) {
        // Three frames a tick.
        let frame = 0.51 * TICK_60 / self.path_s;
        let (down, up) = self.ramps();
        assert!((down - ease_in).abs() <= frame, "{label}: down over {down}");
        assert!((up - ease_out).abs() <= frame, "{label}: up over {up}");
    }
}

fn climb(rig: &mut Rig, alphas: &[f32]) -> Climb {
    rig.walk_into_vault();
    let mut frames = Vec::new();
    let mut path_s = 0.0;
    for &alpha in alphas {
        let weight = rig.frame(alpha);
        frames.push((presented(rig, alpha, &mut path_s), weight));
    }
    loop {
        rig.tick(None);
        if !rig.vaulting() {
            break;
        }
        for &alpha in alphas {
            let weight = rig.frame(alpha);
            frames.push((presented(rig, alpha, &mut path_s), weight));
        }
    }
    Climb { path_s, frames }
}

fn presented(rig: &Rig, alpha: f32, path_s: &mut f32) -> f32 {
    let vault = crate::frame_eye::presented_vault(
        &rig.ctx.registry.borrow(),
        &rig.movement(rig.pawn),
        TICK_60,
        alpha,
    )
    .unwrap();
    *path_s = vault.path_s;
    vault.progress
}

#[test]
fn vault_lowers_only_when_fire_is_blocked() {
    for allow_fire in [false, true] {
        let mut player = vaulter(420.0);
        player.vault.as_mut().unwrap().allow_fire = allow_fire;
        let mut rig = Rig::with_player(TICK_60, &[weapon(150, 200)], &player);
        let climb = climb(&mut rig, &TICK_FRAMES);
        let peak = climb.frames.iter().map(|frame| frame.1).fold(0.0, f32::max);
        assert_eq!(peak, if allow_fire { 0.0 } else { 1.0 });
        assert_eq!(rig.frame(0.0), 0.0);
    }
}

#[test]
fn vault_lowers_without_a_pose_row_or_view_feel() {
    let no_row = ViewFeelParams {
        pose: None,
        ..pose_row(0.0, 0.0)
    };
    for view_feel in [None, Some(no_row)] {
        let label = format!("view feel {}", view_feel.is_some());
        // Long enough for half the engine shares, then too short for them.
        for climb_ms in [3000.0, 420.0] {
            let player = climber(climb_ms, view_feel.clone());
            let mut rig = Rig::with_player(TICK_60, &[weapon(150, 200)], &player);
            let climb = climb(&mut rig, &TICK_FRAMES);
            let floor = MIN_RAMP_S / climb.path_s;
            let ease_in = VaultPoseRow::DEFAULT_EASE_IN / 2.0;
            let ease_out = VaultPoseRow::DEFAULT_EASE_OUT / 2.0;
            assert_eq!(climb_ms < 1000.0, floor > ease_in.max(ease_out));
            climb.assert_ramps(ease_in.max(floor), ease_out.max(floor), &label);
        }
    }
}

#[test]
fn vault_shares_halve_the_pose_row_unless_authored() {
    let weapon_shares = shares(Some(0.35), Some(0.12));
    for (motion, ease_in, ease_out) in [(None, 0.1, 0.2), (Some(weapon_shares), 0.35, 0.12)] {
        let held = Weapon {
            motion,
            ..weapon(150, 200)
        };
        let player = climber(2000.0, Some(pose_row(0.2, 0.4)));
        let mut rig = Rig::with_player(TICK_60, &[held], &player);
        climb(&mut rig, &TICK_FRAMES).assert_ramps(ease_in, ease_out, &format!("{motion:?}"));
    }

    // On a climb this short the floor is longer than either.
    let player = climber(500.0, Some(pose_row(0.2, 0.3)));
    let mut rig = Rig::with_player(TICK_60, &[weapon(150, 200)], &player);
    let short = climb(&mut rig, &TICK_FRAMES);
    let floor = MIN_RAMP_S / short.path_s;
    assert!(floor > 0.15);
    short.assert_ramps(floor, floor, "short climb");
}

#[test]
fn partial_vault_group_fills_from_the_pose_row() {
    for (group, ease_in, ease_out) in [
        (shares(Some(0.35), None), 0.35, 0.2),
        (shares(None, Some(0.35)), 0.1, 0.35),
    ] {
        let player = climber(2000.0, Some(pose_row(0.2, 0.4)));
        let mut rig = Rig::with_player(TICK_60, &[weapon(150, 200).with(group)], &player);
        // The mod default's group is not where the other share comes from.
        rig.ctx.data_registry.borrow_mut().default_viewmodel_motion =
            Some(shares(Some(0.45), Some(0.45)));
        climb(&mut rig, &TICK_FRAMES).assert_ramps(ease_in, ease_out, &format!("{group:?}"));
    }
}

#[test]
fn vault_ramps_have_a_floor_and_end_with_the_gate() {
    let halved = climber(420.0, Some(pose_row(0.0, 0.0)));
    let authored = shares(Some(0.0), Some(0.0));
    for (climb_ms, motion, view_feel) in [
        (420.0, None, halved.view_feel.clone()),
        (420.0, Some(authored), None),
        (433.0, Some(authored), None),
        // Two ramps of 0.1 s do not fit: half the climb each.
        (150.0, Some(authored), None),
    ] {
        for alpha in LOCKED_ALPHAS {
            let label = format!("{climb_ms} ms, {motion:?}, alpha {alpha}");
            let held = Weapon {
                motion,
                ..weapon(150, 200)
            };
            let player = climber(climb_ms, view_feel.clone());
            let mut rig = Rig::with_player(TICK_60, &[held], &player);
            rig.walk_into_vault();
            let mut open_ticks = 0;
            let mut frames = vec![rig.frame(alpha)];
            let mut path_s = 0.0;
            presented(&rig, alpha, &mut path_s);
            while open_ticks < 12 {
                rig.tick(None);
                // The gate is read as a tick starts, so this one's reading is
                // what the next tick's press meets.
                let blocked =
                    postretro_sim::weapon::pawn_gate::vault_blocks_fire(&rig.movement(rig.pawn));
                let weight = rig.frame(alpha);
                frames.push(weight);
                open_ticks += u32::from(!blocked);
                if open_ticks > 1 {
                    assert_eq!(weight, 0.0, "{label}: up a tick after fire returns");
                }
                if !rig.vaulting() {
                    assert_eq!(weight, 0.0, "{label}: no release past the climb");
                }
            }
            let floor_s = MIN_RAMP_S.min(path_s / 2.0);
            let steepest = frames
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0, f32::max);
            assert!(
                steepest <= 1.5 * TICK_60 / floor_s + EPS,
                "{label}: moved {steepest} in a tick"
            );
            let peak = frames.iter().copied().fold(0.0, f32::max);
            assert!(peak > 0.9, "{label}: came down to {peak}");
        }
    }
}

/// The movement a vaulting pawn has after each tick, from the vault's first to
/// two past its exit.
fn authoritative_vault() -> Vec<postretro_foundation::PlayerMovementComponent> {
    let mut rig = Rig::new(&[weapon(150, 200)]);
    rig.walk_into_vault();
    let mut states = vec![rig.movement(rig.pawn)];
    while rig.vaulting() {
        rig.tick(None);
        states.push(rig.movement(rig.pawn));
    }
    rig.tick(None);
    states.push(rig.movement(rig.pawn));
    states
}

#[test]
fn reconciled_vault_never_steps_the_weapon() {
    let states = authoritative_vault();
    let exit = states.len() - 2;
    let normal = states.last().unwrap().clone();
    assert!(exit > 20);
    // The tick of the host's vault each local tick ends up on. `None` is no
    // vault at all.
    let run = |from: usize, to: usize| (from..to).map(Some);
    let cases: [(&str, Vec<Option<usize>>); 6] = [
        ("joined part-way", run(9, exit).collect()),
        ("joined as it comes back up", run(exit - 5, exit).collect()),
        ("rewound", run(0, 5).chain(run(1, exit)).collect()),
        (
            "rewound as it comes back up",
            run(0, exit - 2).chain(run(exit - 9, exit)).collect(),
        ),
        ("skipped ahead", run(0, 3).chain(run(12, exit)).collect()),
        ("ended early", run(0, 11).collect()),
    ];
    for (label, ticks) in cases {
        let mut rig = Rig::new(&[weapon(150, 200)]);
        let mut frames = rig.play_for(2, &TICK_FRAMES);
        let ended_early = label == "ended early";
        for state in ticks.iter().copied().chain([None; 12]) {
            rig.set_movement(state.map_or(&normal, |tick| &states[tick]).clone());
            frames.extend(rig.play(None, &TICK_FRAMES));
        }
        let peak = frames.iter().map(|frame| frame.weight).fold(0.0, f32::max);
        assert!(peak > 0.1, "{label}: {peak}");
        // A correction eases over a tenth of a second while the climb's own
        // ramp, as short, runs under it. Near the top it has only what is left
        // of the climb.
        let shortest = if label == "joined as it comes back up" {
            5.0 * TICK_60
        } else {
            MIN_RAMP_S
        };
        assert_no_step(frames[0], &frames[1..], &[shortest, MIN_RAMP_S], label);
        assert_eq!(frames.last().unwrap().weight, 0.0, "{label}");

        let after = &frames[(2 + ticks.len()) * TICK_FRAMES.len()..];
        if ended_early {
            assert!(after[2].weight > 0.1, "{label}: it releases");
            for pair in after.windows(2) {
                assert!(pair[1].weight <= pair[0].weight, "{label}");
            }
        } else {
            assert!(after.iter().all(|frame| frame.weight == 0.0), "{label}");
        }
    }
}
