// Tests: what the layer leaves to a weapon's own clips, over switches, reloads and
// vaults the sim runs itself.
// See: context/lib/movement.md §1

use postretro_foundation::{ReloadStyle, ViewmodelMotionGroup};

use super::ResolvedClips;
use super::motion_test_fixtures::*;
use super::offset::ViewmodelOffset;

const EVERY_CLIP: ResolvedClips = ResolvedClips {
    draw: true,
    put_away: true,
    reload: true,
    idle: true,
};

/// Through a rest, a whole reload, a rest and a shot.
fn busy_run(weapon: Weapon, clips: ResolvedClips) -> Vec<ViewmodelOffset> {
    let mut rig = Rig::new(&[weapon]);
    rig.clips[0] = clips;
    let mut offsets = Vec::new();
    for tick in 0..120 {
        let press = match tick {
            20 => Press::Reload,
            90 => Press::Fire,
            _ => Press::Nothing,
        };
        let frames = rig.play_host(press, &TICK_FRAMES);
        offsets.extend(frames.iter().map(|frame| frame.offset));
    }
    offsets
}

/// Either half of a switch may have a clip alone, and each weapon answers for its own.
#[test]
fn each_clip_replaces_only_its_own_stand_in() {
    for (lower_clip, raise_clip) in [(false, false), (true, false), (false, true), (true, true)] {
        let label = format!("lower {lower_clip}, raise {raise_clip}");
        let mut rig = Rig::new(&[weapon(150, 200); 2]);
        // The clips that play no part in this switch say the opposite.
        rig.clips = vec![
            ResolvedClips {
                put_away: lower_clip,
                draw: !raise_clip,
                ..Default::default()
            },
            ResolvedClips {
                put_away: !lower_clip,
                draw: raise_clip,
                ..Default::default()
            },
        ];
        rig.play_for(3, &TICK_FRAMES);
        let mut frames = rig.play(Some(1), &TICK_FRAMES);
        frames.extend(rig.play_for(40, &TICK_FRAMES));
        let of = |slot: usize| {
            let held = Some(rig.weapons[slot]);
            let frames = frames.iter().filter(move |frame| frame.weapon == held);
            frames.map(|frame| frame.weight).collect::<Vec<_>>()
        };
        let (lowering, raising) = (of(0), of(1));
        let peak = lowering.iter().copied().fold(0.0, f32::max);
        if lower_clip {
            assert_eq!(peak, 0.0, "{label}");
        } else {
            assert!(peak > 0.85, "{label}: lowered to {peak}");
        }
        if raise_clip {
            assert!(raising.iter().all(|weight| *weight == 0.0), "{label}");
        } else {
            assert_eq!(raising[0], 1.0, "{label}: raises from full");
            assert_eq!(raising.last(), Some(&0.0), "{label}");
        }
    }

    // A reload clip is a profile with no dip, and an idle clip one with no drift.
    // Everything else moves on, the kick of a shot included.
    let moving = every_channel();
    let gun = weapon(0, 0).reloading(ReloadStyle::Magazine, 500, 3);
    let every_channel_moves = busy_run(gun.with(moving), ResolvedClips::default());
    for (reload, idle) in [(true, false), (false, true), (true, true)] {
        let mut without = moving;
        if reload {
            without.reload_dip = Some(ViewmodelMotionGroup::Off);
        }
        if idle {
            without.idle_drift = Some(ViewmodelMotionGroup::Off);
        }
        let clips = ResolvedClips {
            reload,
            idle,
            ..Default::default()
        };
        let label = format!("reload {reload}, idle {idle}");
        let shown = busy_run(gun.with(moving), clips);
        assert_eq!(
            shown,
            busy_run(gun.with(without), Default::default()),
            "{label}"
        );
        assert_ne!(shown, every_channel_moves, "{label}");
        let kicked = &shown[90 * TICK_FRAMES.len()..];
        assert!(
            kicked.iter().any(|offset| *offset != ViewmodelOffset::REST),
            "{label}: the kick stays"
        );
    }
}

/// The clip starts from the held pose, which a weapon still coming up is not in yet.
#[test]
fn a_half_raised_weapon_settles_under_its_put_away_clip() {
    let mut rig = Rig::new(&[weapon(150, 200); 2]);
    rig.clips[1].put_away = true;
    let raised = rig.weapons[1];
    rig.play(Some(1), &TICK_FRAMES);
    let half_up = loop {
        let shown = *rig.play_for(1, &TICK_FRAMES).last().unwrap();
        if shown.weapon == Some(raised) && shown.weight < 0.6 {
            break shown;
        }
    };
    assert!(half_up.weight > 0.3, "{}", half_up.weight);

    let mut frames = rig.play(Some(0), &TICK_FRAMES);
    frames.extend(rig.play_for(7, &TICK_FRAMES));
    let lowering = |frame: &Shown| frame.weapon == Some(raised) && frame.switching;
    assert!(frames.iter().all(lowering), "its clip runs throughout");
    assert_releases(half_up, &frames, "a cut raise");
}

#[test]
fn a_vault_lowers_a_fully_authored_weapon() {
    let mut rig = Rig::new(&[weapon(150, 200)]);
    rig.clips[0] = EVERY_CLIP;
    rig.walk_into_vault();
    let mut peak = 0.0_f32;
    while rig.vaulting() {
        peak = peak.max(rig.frame(0.5));
        rig.tick(None);
    }
    assert_eq!(peak, 1.0);
}

/// Clips take no scale, and what they replaced stays away at every one, so the
/// weapon is drawn where its clip puts it.
#[test]
fn clips_ignore_view_feel_scale() {
    let gun = weapon(150, 200)
        .with(reload_dip(0.2, 0.2))
        .reloading(ReloadStyle::Magazine, 300, 3);
    for clips in [ResolvedClips::default(), EVERY_CLIP] {
        for scale in [0.0, 0.5, 1.0] {
            let mut rig = Rig::new(&[gun; 2]);
            rig.view_feel_scale = scale;
            rig.clips = vec![clips; 2];
            let mut frames = Vec::new();
            for tick in 0..60 {
                let press = match tick {
                    5 => Press::Reload,
                    30 => Press::Select(1),
                    _ => Press::Nothing,
                };
                frames.extend(rig.play_host(press, &TICK_FRAMES));
            }
            let moved = |frames: &[Shown]| {
                let mut offsets = frames.iter().map(|frame| frame.offset);
                offsets.any(|offset| offset != ViewmodelOffset::REST)
            };
            let (reload, switch) = frames.split_at(30 * TICK_FRAMES.len());
            let stand_ins = clips == ResolvedClips::default();
            assert_eq!(moved(reload), stand_ins, "scale {scale}: the reload");
            assert_eq!(moved(switch), stand_ins, "scale {scale}: the switch");
        }
    }
}
