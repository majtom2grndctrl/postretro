// The first-person reload dip on a connected client: the host's real reload,
// as its replicated samples reach the owner over a conditioned link.
// See: context/lib/movement.md §1 · context/lib/networking.md §Combat authority

use glam::Mat4;
use postretro_foundation::{
    ReloadStyle, ViewmodelIdleDrift, ViewmodelMotionDescriptor, ViewmodelMotionGroup,
    ViewmodelMotionPose, ViewmodelReloadDip,
};

use super::presentation::{ALPHAS, FRAME_DT, active_slot, present_frames};
use super::*;
use crate::sound_events::{ReloadReading, ReloadSample};
use crate::viewmodel::motion::layer::ViewmodelMotion;

/// Metres to the right; the lowered pose has none, so X reads the dip alone.
const ACROSS: f32 = 0.2;
/// The fixture idles through every tick before it.
const PRESS: u32 = 90;

/// Four weapons that dip alike on the client, over [`moving_fixture`]'s reload.
fn reloading_fixture(
    link: LinkConfig,
    switch_ms: u32,
    reload: (ReloadStyle, u32, u32),
    (ease_in, ease_out): (f32, f32),
) -> Fixture {
    let motion = ViewmodelMotionDescriptor {
        reload_dip: Some(ViewmodelMotionGroup::On(ViewmodelReloadDip {
            pose: across(),
            ease_in,
            ease_out,
        })),
        ..Default::default()
    };
    moving_fixture(link, switch_ms, reload, motion)
}

fn across() -> ViewmodelMotionPose {
    let mut pose = ViewmodelMotionPose::default();
    pose.position_from_center.right = ACROSS;
    pose
}

/// Four weapons that move alike on the client, and a host whose first one is
/// `missing` rounds short and reloads in `ms`.
fn moving_fixture(
    link: LinkConfig,
    switch_ms: u32,
    (style, ms, missing): (ReloadStyle, u32, u32),
    motion: ViewmodelMotionDescriptor,
) -> Fixture {
    let fixture =
        Fixture::with_switch_timing_and_client_content(switch_ms, switch_ms, link, |descriptors| {
            for weapon in descriptors
                .iter_mut()
                .filter_map(|descriptor| descriptor.weapon.as_mut())
            {
                weapon.viewmodel_motion = Some(motion);
            }
        });
    let mut registry = fixture.host.borrow_mut();
    let Ok(ComponentValue::Weapon(weapon)) =
        registry.get_component_value_mut(fixture.host_actors.weapon, ComponentKind::Weapon)
    else {
        panic!("the host pawn holds a weapon")
    };
    weapon.magazine -= missing;
    let ammo = weapon.ammo.as_mut().unwrap();
    ammo.reload_style = style;
    ammo.reload_ms = ms;
    drop(registry);
    fixture
}

fn dip(motion: &ViewmodelMotion) -> f32 {
    motion.offset().apply(Mat4::IDENTITY).w_axis.x / ACROSS
}

fn sample(fixture: &Fixture) -> Option<ReloadSample> {
    match ReloadReading::for_local_pawn(&fixture.projection, &fixture.local.borrow()) {
        ReloadReading::Sample(sample) => Some(sample),
        _ => None,
    }
}

/// One tick of the client's presentation, and the sample behind it.
struct Presented {
    tick: u32,
    sample: Option<ReloadSample>,
    dips: [f32; ALPHAS.len()],
}

/// Press reload and present `ticks` from there.
fn present_reload(fixture: &mut Fixture, ticks: u32) -> Vec<Presented> {
    let mut motion = ViewmodelMotion::default();
    (PRESS..PRESS + ticks)
        .map(|tick| {
            let mut command = neutral();
            command.reload = tick == PRESS;
            fixture.step(tick, command);
            Presented {
                tick,
                sample: sample(fixture),
                dips: present_frames(fixture, &mut motion, dip),
            }
        })
        .collect()
}

fn links() -> [(&'static str, LinkConfig); 4] {
    [
        ("perfect", LinkConfig::perfect()),
        ("mandated", mandated_link()),
        (
            "mandated, other seed",
            LinkConfig {
                seed: 0x1234_5678,
                ..mandated_link()
            },
        ),
        (
            "a fifth lost",
            LinkConfig {
                loss_probability: 0.2,
                ..mandated_link()
            },
        ),
    ]
}

#[test]
fn client_reload_dip_is_smooth_between_samples() {
    for (link_name, link) in links() {
        for (style, ms, cycles) in [
            (ReloadStyle::Magazine, 1500, 1),
            (ReloadStyle::PerShell, 600, 3),
        ] {
            let label = format!("{link_name}, {style:?} of {ms} ms");
            let cycle_s = ms as f32 / 1000.0;
            let mut fixture = reloading_fixture(link, 150, (style, ms, 3), (0.2, 0.2));
            let ticks = (cycle_s * cycles as f32 / DT) as u32 + 60;
            let shown = present_reload(&mut fixture, ticks);

            let first_sample = shown
                .iter()
                .position(|tick| tick.sample.is_some_and(|sample| sample.active))
                .unwrap();
            assert!(shown[first_sample].tick > PRESS, "{label}: a round trip");
            for tick in &shown[..first_sample] {
                assert_eq!(tick.dips, [0.0; 4], "{label}: nothing on the local press");
            }

            let frames: Vec<f32> = shown.iter().flat_map(|tick| tick.dips).collect();
            // A ramp over a fifth of a cycle or a release over a tenth of a
            // second, by a clock that may run at some twice its pace.
            let bound = 1.5 * FRAME_DT / (0.2 * cycle_s).max(0.1) * 2.5;
            for pair in frames.windows(2) {
                assert!(
                    (pair[1] - pair[0]).abs() <= bound,
                    "{label}: {pair:?} within {bound}"
                );
            }
            // Between samples every frame of a ramp still moves.
            let coming_down = &frames[first_sample * ALPHAS.len()..];
            let down_at = coming_down.iter().position(|dip| *dip > 0.9).unwrap();
            for pair in coming_down[..down_at].windows(2).skip(1) {
                assert!(pair[1] > pair[0], "{label}: {pair:?} on the way down");
            }
            let dips = frames
                .windows(2)
                .filter(|pair| pair[0] < 0.5 && pair[1] >= 0.5)
                .count();
            assert_eq!(dips, cycles, "{label}");
            assert_eq!(*frames.last().unwrap(), 0.0, "{label}: back at rest");
        }
    }
}

#[test]
fn client_reload_dip_never_runs_backwards_within_a_cycle() {
    // Eased in over the whole cycle and never out, the dip grows with progress
    // until the host's reload ends.
    for (link_name, link) in links() {
        let mut fixture =
            reloading_fixture(link, 150, (ReloadStyle::Magazine, 1500, 3), (1.0, 0.0));
        let shown = present_reload(&mut fixture, 150);
        let running: Vec<&Presented> = shown
            .iter()
            .skip_while(|tick| !tick.sample.is_some_and(|sample| sample.active))
            .take_while(|tick| !tick.sample.is_some_and(|sample| !sample.active))
            .collect();
        let samples: std::collections::BTreeSet<u32> = running
            .iter()
            .filter_map(|tick| tick.sample.map(|sample| sample.progress.to_bits()))
            .collect();
        assert!(
            (15..running.len()).contains(&samples.len()),
            "{link_name}: samples are rarer than ticks"
        );
        let frames: Vec<f32> = running.iter().flat_map(|tick| tick.dips).collect();
        for pair in frames.windows(2) {
            assert!(
                pair[1] > pair[0] || pair[1] > 0.99,
                "{link_name}: {pair:?} grows every frame"
            );
            assert!(pair[1] >= pair[0], "{link_name}: {pair:?}");
        }
        assert!(*frames.last().unwrap() > 0.95, "{link_name}");
    }
}

#[test]
fn echoed_completion_starts_no_dip() {
    // With no ease out the envelope at full progress is full weight.
    let spec = (ReloadStyle::Magazine, 500, 3);
    let mut fixture = reloading_fixture(mandated_link(), 150, spec, (0.2, 0.0));
    let mut motion = ViewmodelMotion::default();
    let mut seen_active = false;
    let mut echoed = 0;
    let mut last = 0.0;
    for tick in PRESS..PRESS + 120 {
        let mut command = neutral();
        command.reload = tick == PRESS;
        fixture.step(tick, command);
        let active = sample(&fixture).is_some_and(|sample| sample.active);
        seen_active |= active;
        let over = seen_active && !active;
        let host = fixture.projection;
        if over && (3..12).contains(&(echoed % 20)) {
            // The host's completion, delivered again after the flag fell.
            fixture.projection.reload_active.as_mut().unwrap().value = true;
            fixture.projection.reload_progress.as_mut().unwrap().value = 1.0;
        }
        echoed += u32::from(over);
        let frames = present_frames(&fixture, &mut motion, dip);
        // Nor on a client that first sees the reload by its echo.
        if over {
            let mut joining = ViewmodelMotion::default();
            assert_eq!(present_frames(&fixture, &mut joining, dip), [0.0; 4]);
            for dip in frames {
                assert!(dip <= last, "tick {tick}: {last} to {dip} only releases");
                last = dip;
            }
        }
        last = frames[ALPHAS.len() - 1];
        fixture.projection = host;
    }
    assert!(echoed > 40, "the echo came both mid-release and at rest");
    assert_eq!(last, 0.0);
}

#[test]
fn client_reload_sample_for_another_slot_is_ignored() {
    // A link slow enough that the host reloads its old weapon for some while
    // after the client has the new one up.
    let link = LinkConfig {
        delay: 200,
        jitter: 0,
        loss_probability: 0.0,
        seed: MANDATED_SEED,
    };
    // The switch lands before the client has seen the reload, then amid it.
    for (switch_after, dipped) in [(20, false), (60, true)] {
        let label = format!("switched {switch_after} ticks after the reload");
        let spec = (ReloadStyle::Magazine, 1500, 3);
        let mut fixture = reloading_fixture(link, 0, spec, (0.1, 0.1));
        let mut motion = ViewmodelMotion::default();
        let mut mismatched = 0;
        let mut last = 0.0;
        for tick in PRESS..PRESS + 150 {
            let mut command = if tick == PRESS + switch_after {
                selecting(1)
            } else {
                neutral()
            };
            command.reload = tick == PRESS;
            fixture.step(tick, command);
            let frames = present_frames(&fixture, &mut motion, dip);
            if active_slot(&fixture) == 0 {
                last = frames[ALPHAS.len() - 1];
                continue;
            }
            if mismatched == 0 {
                assert_eq!(last > 0.9, dipped, "{label}: {last}");
            }
            if sample(&fixture).is_some_and(|sample| sample.active) {
                assert_eq!(fixture.projection.reload_active.unwrap().slot, 0);
                mismatched += 1;
            }
            for dip in frames {
                assert!(dip <= last, "{label}, tick {tick}: {last} to {dip}");
                last = dip;
            }
            if mismatched > 12 {
                assert_eq!(last, 0.0, "{label}: released, however long it lasts");
            }
        }
        assert!(mismatched > 12, "{label}: {mismatched}");
        assert_eq!(last, 0.0, "{label}");
    }
}

// The client's own weapon stays idle through a reload the host runs, so only
// the replicated sample says the weapon is busy.
#[test]
fn client_idle_drift_stops_through_the_hosts_reload() {
    use crate::viewmodel::motion::signals::weapon_in_hand;

    /// Once the drift is all the way in.
    const RELOAD: u32 = PRESS + 60;

    // Up and down is a quarter cycle behind X, so read the two together.
    let mut pose = across();
    pose.position_from_center.up = ACROSS;
    let motion = ViewmodelMotionDescriptor {
        idle_drift: Some(ViewmodelMotionGroup::On(ViewmodelIdleDrift {
            pose,
            frequency: 0.5,
        })),
        ..Default::default()
    };
    for (link_name, link) in links() {
        let spec = (ReloadStyle::Magazine, 1500, 3);
        let mut fixture = moving_fixture(link, 150, spec, motion);
        let mut motion = ViewmodelMotion::default();
        let (mut reloading_ticks, mut stopped, mut last) = (0, 0, None::<f32>);
        for tick in PRESS..RELOAD + 240 {
            let mut command = neutral();
            command.reload = tick == RELOAD;
            fixture.step(tick, command);
            let sizes = present_frames(&fixture, &mut motion, |motion| {
                let moved = motion.offset().apply(Mat4::IDENTITY).w_axis;
                moved.truncate().length() / ACROSS
            });
            for size in sizes {
                if let Some(last) = last {
                    // Out over 0.15 s and in over 0.5 s, each a smoothstep.
                    let bound = 1.5 * FRAME_DT / 0.15 + 1.0e-4;
                    assert!((size - last).abs() <= bound, "{link_name}, tick {tick}");
                }
                last = Some(size);
            }
            let hand = weapon_in_hand(&fixture.local.borrow(), fixture.local_actors.pawn);
            assert!(hand.unwrap().idle, "{link_name}: the client's own is idle");
            if sample(&fixture).is_some_and(|sample| sample.active) {
                reloading_ticks += 1;
                stopped += u32::from(sizes == [0.0; 4]);
            } else if reloading_ticks == 0 && tick >= RELOAD - 1 {
                assert!(sizes[3] > 0.99, "{link_name}: drifts until the host says");
            }
        }
        assert!(reloading_ticks > 60, "{link_name}: {reloading_ticks}");
        assert!(stopped + 12 > reloading_ticks, "{link_name}: {stopped}");
        assert!(last.unwrap() > 0.99, "{link_name}: and drifts again after");
    }
}
