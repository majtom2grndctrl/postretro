// Tests: the whole layer. What the weapon in hand's profile makes of the
// weight, overlaps, what clears it, and what it leaves alone.

use glam::{Mat4, Vec3};
use postretro_entities::components::mesh::{MeshAttachment, MeshComponent};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::{
    ENGINE_LOWERED_POSE, ReloadStyle, ViewmodelMotionDescriptor, ViewmodelMotionOffset,
    ViewmodelMotionPose, ViewmodelVaultShares, WeaponPlacementDescriptor,
};

use super::super::motion_test_fixtures::*;
use super::*;
use crate::alloc_probe::AllocSnapshot;
use crate::life_state_eye::LookTurn;
use crate::viewmodel::motion::FrameClock;
use crate::viewmodel::motion::signals::ReloadCycle;
use crate::viewmodel::transform::viewmodel_world_transform;

fn lowered(group: ViewmodelMotionGroup<ViewmodelMotionPose>) -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        lowered: Some(group),
        ..Default::default()
    }
}

fn vault(group: ViewmodelMotionGroup<ViewmodelVaultShares>) -> ViewmodelMotionDescriptor {
    ViewmodelMotionDescriptor {
        vault: Some(group),
        ..Default::default()
    }
}

/// The view-feel scale the options menu presents at these settings.
pub(super) fn presented_scale(slider: f32, reduce_motion: bool) -> f32 {
    use crate::options::{OsPreferences, PlayerOptions, ResolvedAccessibility};

    let mut options = PlayerOptions::default();
    options.view_feel_scale = slider;
    options.accessibility.reduce_motion = Some(reduce_motion);
    ResolvedAccessibility::resolve(&options, &OsPreferences::default()).presented_view_feel_scale()
}

/// Which channels hold the weapon off its placement, before any scale: lower,
/// reload dip, look lag, fire kick, landing kick, idle drift. The quick-melee dip needs
/// a second weapon in view (`quick_dip_tests.rs`). A frame with no length moves none of
/// them, so it reads what each one presents.
pub(super) fn moving(motion: &ViewmodelMotion) -> [bool; 6] {
    let ViewmodelMotion {
        lowered_weight,
        mut reload_dip,
        mut idle_drift,
        hand:
            DrawnMotion {
                look_lag,
                mut fire_kick,
                mut landing_kick,
                ..
            },
        ..
    } = *motion;
    let off = |pose: ViewmodelMotionPose| pose != ViewmodelMotionPose::default();
    [
        lowered_weight > 0.0,
        off(reload_dip.advance(None, ViewmodelMotionGroup::Off, 0.0)),
        look_lag.swing(1.0) != glam::Quat::IDENTITY,
        off(fire_kick.advance(0, ViewmodelMotionGroup::Off, 0.0)),
        off(landing_kick.advance(0, ViewmodelMotionGroup::Off, 0.0)),
        off(idle_drift.advance(false, ViewmodelMotionGroup::Off, 0.0)),
    ]
}

/// Tick a rig whose weapons take [`every_channel`] through a second in which
/// every one of them moves at once: a landing, a per-shell reload that a shot
/// cancels, and a switch, all while the player turns.
pub(super) fn busy_tick(rig: &mut Rig, tick: u32) {
    if tick == 20 {
        rig.lift(rig.pawn, 0.5);
    }
    rig.look = LookTurn {
        yaw: 0.03,
        pitch: -0.02,
    };
    rig.host_tick(match tick {
        30 => Press::Reload,
        34 => Press::Fire,
        35 => Press::Select(1),
        _ => Press::Nothing,
    });
}

pub(super) fn busy_weapon() -> Weapon {
    weapon(150, 200)
        .with(every_channel())
        .reloading(ReloadStyle::PerShell, 500, 3)
}

fn weights(frames: &[Shown]) -> Vec<f32> {
    frames.iter().map(|frame| frame.weight).collect()
}

/// `ticks` ticks of a pawn walking into a vault, pressing slot 1 at `press_at`.
fn vault_run(
    weapons: &[Weapon],
    blocks_fire: bool,
    press_at: Option<u32>,
    ticks: u32,
) -> (Rig, Vec<Shown>) {
    let mut player = vaulter(700.0);
    player.vault.as_mut().unwrap().allow_fire = !blocks_fire;
    let mut rig = Rig::with_player(TICK_60, weapons, &player);
    rig.walk = true;
    let mut frames = Vec::new();
    for tick in 0..ticks {
        let select = (press_at == Some(tick)).then_some(1);
        frames.extend(rig.play(select, &TICK_FRAMES));
    }
    (rig, frames)
}

/// The first tick that ends in a vault, and the first after it.
fn vault_span() -> std::ops::Range<u32> {
    let mut probe = Rig::with_player(TICK_60, &[weapon(0, 0)], &vaulter(700.0));
    probe.walk = true;
    let mut start = 0;
    while !probe.vaulting() {
        probe.tick(None);
        start += 1;
    }
    let mut end = start;
    while probe.vaulting() {
        probe.tick(None);
        end += 1;
    }
    start - 1..end - 1
}

#[test]
fn switch_and_vault_overlap_presents_the_larger_weight() {
    let span = vault_span();
    let ticks = span.end + 60;
    let wide = vault(ViewmodelMotionGroup::On(ViewmodelVaultShares {
        ease_in: Some(0.4),
        ease_out: Some(0.45),
    }));
    let off = vault(ViewmodelMotionGroup::Off);
    let release_ticks = (MIN_RELEASE_TICKS + 1) as usize;
    for (lower_ms, raise_ms) in [(150, 200), (0, 0), (150, 0), (0, 200)] {
        for motions in [
            [None, None],
            [None, Some(wide)],
            [Some(wide), None],
            [None, Some(off)],
            [Some(off), None],
        ] {
            let weapons = motions.map(|motion| Weapon {
                motion,
                ..weapon(lower_ms, raise_ms)
            });
            // Each weapon's own vault with no switch, over the same ticks.
            let [vault_0, vault_1] =
                weapons.map(|held| weights(&vault_run(&[held], true, None, ticks).1));
            for press_at in span.start - 12..span.end + 2 {
                let label = format!(
                    "{lower_ms}/{raise_ms} ms, {motions:?}, pressed {} ticks into the vault",
                    press_at as i64 - i64::from(span.start)
                );
                let (rig, frames) = vault_run(&weapons, true, Some(press_at), ticks);
                let switch = weights(&vault_run(&weapons, false, Some(press_at), ticks).1);
                let swap = frames
                    .iter()
                    .position(|frame| frame.weapon == Some(rig.weapons[1]))
                    .unwrap();
                let press = press_at as usize * TICK_FRAMES.len();

                for (at, frame) in frames.iter().enumerate() {
                    if at < swap {
                        let larger = vault_0[at].max(switch[at]);
                        assert!(frame.weight >= larger, "{label}: frame {at}");
                        // A press before the vault rises from rest, so nothing
                        // but the two of them is left to present.
                        if at < press || press_at < span.start {
                            assert_eq!(frame.weight, larger, "{label}: frame {at}");
                        }
                    } else if at >= swap + release_ticks * TICK_FRAMES.len()
                        || at >= span.end as usize * TICK_FRAMES.len()
                    {
                        let larger = vault_1[at].max(switch[at]);
                        assert!(
                            (frame.weight - larger).abs() < EPS,
                            "{label}: frame {at}, {} for {larger}",
                            frame.weight
                        );
                    }
                }

                // The two ramps, a hand-over between them, and the vault's own.
                let ramps = [0.1, 0.1, 0.1];
                assert_no_step(frames[0], &frames[1..swap], &ramps, &label);
                // A raise's last tick is never drawn, so its end may cover one.
                let raised = &frames[swap..];
                let ended = raised.iter().position(|frame| !frame.switching).unwrap();
                if ended > 0 {
                    assert_no_step(raised[0], &raised[1..ended], &ramps, &label);
                    let last = raised[ended - 1].weight - raised[ended].weight;
                    assert!(last.abs() < 0.05, "{label}: ended by {last}");
                }
                assert_no_step(raised[ended], &raised[ended + 1..], &ramps, &label);
                let (before, after) = (frames[swap - 1].weight, frames[swap].weight);
                if lower_ms == 0 && raise_ms == 0 {
                    assert_no_step(frames[swap - 1], &frames[swap..=swap], &ramps, &label);
                } else if raise_ms > 0 {
                    assert_eq!(after, 1.0, "{label}: raises from full");
                } else {
                    // Only the switch's share of it may go with the old model.
                    let held = vault_0[swap - 1];
                    assert!(after <= before + EPS, "{label}: {before} to {after}");
                    assert!((after - held).abs() < 0.01, "{label}: {held} to {after}");
                }
            }
        }
    }
}

/// Whole ticks in the 0.1 s a weight takes to change hands.
const MIN_RELEASE_TICKS: u32 = 6;

#[test]
fn lowered_false_and_missing_viewmodel_switches() {
    let still = weapon(150, 200).with(lowered(ViewmodelMotionGroup::Off));
    let posed = weapon(150, 200);
    for (weapons, still_slot) in [([still, posed], 0), ([posed, still], 1)] {
        let mut rig = Rig::new(&weapons);
        let mut frames = rig.play(Some(1), &TICK_FRAMES);
        frames.extend(rig.play_for(30, &TICK_FRAMES));
        let still = Some(rig.weapons[still_slot]);
        for frame in &frames {
            let expected = if frame.weapon == still {
                ViewmodelOffset::REST
            } else {
                ViewmodelOffset::from_pose(ENGINE_LOWERED_POSE.scaled(frame.weight))
            };
            assert_eq!(frame.offset, expected);
        }
        let played = |weapon| {
            frames
                .iter()
                .filter(|frame| (frame.weapon == still) == weapon)
                .map(|frame| frame.weight)
                .fold(0.0, f32::max)
        };
        assert!(played(true) > 0.9, "it tracks its weight all the same");
        assert!(played(false) > 0.9);
    }

    // Nothing to draw on the way down; the next weapon starts from the bottom.
    let mut rig = Rig::new(&[posed; 2]);
    rig.ctx.data_registry.borrow_mut().entities[0]
        .weapon
        .as_mut()
        .unwrap()
        .viewmodel = None;
    let mut frames = rig.play(Some(1), &TICK_FRAMES);
    frames.extend(rig.play_for(30, &TICK_FRAMES));
    let raised = frames
        .iter()
        .find(|frame| frame.weapon == Some(rig.weapons[1]))
        .unwrap();
    assert_eq!(raised.weight, 1.0);
    assert_eq!(
        raised.offset,
        ViewmodelOffset::from_pose(ENGINE_LOWERED_POSE)
    );
}

#[test]
fn unauthored_content_lowers_to_the_engine_pose_only() {
    let mut rig = Rig::new(&[weapon(150, 200).reloading(ReloadStyle::Magazine, 200, 3); 2]);
    assert!(rig.movement(rig.pawn).view_feel.is_none());
    let (mut reloading, mut shots, mut landings) = (0, 0, 0);
    rig.lift(rig.pawn, 0.25);
    for tick in 0..30 {
        let press = match tick {
            5 => Press::Reload,
            25 => Press::Fire,
            _ => Press::Nothing,
        };
        rig.look = LookTurn {
            yaw: 0.05,
            pitch: -0.05,
        };
        let pawn = rig.pawn;
        rig.host_tick(press);
        shots += shots_by(pawn, &rig.weapon_events);
        landings += landings_of(pawn, &rig.movement_events);
        for frame in rig.show(&TICK_FRAMES) {
            assert_eq!(frame.offset, ViewmodelOffset::REST, "nothing else moves it");
        }
        reloading += usize::from(rig.hand().unwrap().reload.is_some());
    }
    assert!(reloading > 5, "a reload included");
    assert_eq!((shots, landings), (1, 1), "a shot and a landing too");
    let mut frames = rig.play(Some(1), &TICK_FRAMES);
    frames.extend(rig.play_for(60, &TICK_FRAMES));
    let mut moved = 0;
    for frame in frames {
        let expected = ViewmodelOffset::from_pose(ENGINE_LOWERED_POSE.scaled(frame.weight));
        assert_eq!(frame.offset, expected);
        moved += usize::from(frame.offset != ViewmodelOffset::REST);
    }
    assert!(moved > 50);
}

#[test]
fn mod_default_pose_lowers_a_weapon_that_authors_none() {
    let pose = ViewmodelMotionPose {
        position_from_center: ViewmodelMotionOffset {
            right: 0.1,
            up: -0.8,
            forward: 0.0,
        },
        ..Default::default()
    };
    let mut rig = Rig::new(&[weapon(150, 200); 2]);
    rig.ctx.data_registry.borrow_mut().default_viewmodel_motion =
        Some(lowered(ViewmodelMotionGroup::On(pose)));
    rig.play(Some(1), &TICK_FRAMES);
    let frame = *rig.play_for(4, &TICK_FRAMES).last().unwrap();
    assert!(frame.weight > 0.2);
    assert_eq!(
        frame.offset,
        ViewmodelOffset::from_pose(pose.scaled(frame.weight))
    );
}

#[test]
fn weapon_actions_ignore_the_scale() {
    // A view feel that visibly scales, over a reload, then a vault and a switch
    // at once.
    let mut player = vaulter(700.0);
    player.view_feel = Some(pose_row(0.2, 0.3));
    let run = |slider: f32, reduce_motion: bool| {
        let scale = presented_scale(slider, reduce_motion);
        let held =
            weapon(150, 200)
                .with(reload_dip(0.2, 0.2))
                .reloading(ReloadStyle::Magazine, 250, 3);
        let mut rig = Rig::with_player(TICK_60, &[held; 2], &player);
        rig.view_feel_scale = scale;
        let mut view_feel = crate::view_feel::ViewFeelState::default();
        let (mut followed, mut descriptor) = (None, None);
        rig.walk = true;
        let mut displacements = Vec::new();
        let mut views = Vec::new();
        let mut switched_in_a_climb = false;
        for tick in 0..70 {
            if tick == 1 {
                rig.host_tick(Press::Reload);
            } else {
                rig.tick((tick == 20).then_some(1));
            }
            rig.frame(0.5);
            let equips = rig.hand().is_some_and(|hand| hand.equip.is_some());
            switched_in_a_climb |= rig.vaulting() && equips;
            let driver = crate::frame_eye::view_feel_driver(
                &rig.ctx.registry.borrow(),
                1.7,
                1.7,
                TICK_60,
                0.5,
            );
            let aim = crate::local_eye::PresentedAimPose {
                position: Vec3::new(0.0, 1.7, 0.0),
                yaw: 0.4,
                pitch: -0.2,
            };
            let eye = crate::frame_eye::assemble_frame_eye(
                aim.frame_eye_inputs(1.6, crate::camera::HFOV, driver, &[], TICK_60, scale),
                crate::frame_eye::ViewFeelTracking {
                    state: &mut view_feel,
                    followed_pawn: &mut followed,
                    descriptor: &mut descriptor,
                },
            );
            views.push(eye.camera.view_matrix);
            let placement = WeaponPlacementDescriptor::default();
            let draw = |offset| {
                eye.camera.view_matrix * viewmodel_world_transform(&eye, &placement, offset)
            };
            let offset = rig.motion.offset();
            let rest = draw(ViewmodelOffset::REST);
            displacements.push((offset, (draw(offset).w_axis - rest.w_axis).truncate()));
        }
        assert!(switched_in_a_climb, "both lower the weapon at once");
        (scale, views, displacements)
    };
    let (full, views_full, shown_full) = run(1.0, false);
    assert_eq!(full, 1.0);
    assert!(
        shown_full.iter().any(|(_, moved)| moved.length() > 0.4),
        "the weapon lowers"
    );
    let dipped = |offset: &ViewmodelOffset| offset.apply(Mat4::IDENTITY).w_axis.x;
    assert!(
        shown_full
            .iter()
            .any(|(offset, _)| dipped(offset) > 0.9 * DIP_RIGHT),
        "and dips through its reload"
    );
    for (slider, reduce_motion) in [(0.0, false), (1.0, true)] {
        let (scale, views, shown) = run(slider, reduce_motion);
        assert_eq!(scale, 0.0);
        assert_ne!(views, views_full, "the scale turned the view feel off");
        for ((offset, moved), (offset_full, moved_full)) in shown.iter().zip(&shown_full) {
            assert_eq!(offset, offset_full);
            assert!((*moved - *moved_full).length() < 1.0e-5);
        }
    }
}

#[test]
fn active_motion_leaves_aim_eye_muzzle_and_mount_unchanged() {
    use crate::projectile_emergence::drawn_launch_point;

    let muzzle = Vec3::new(0.0, 0.05, -0.6);
    let run = |advance: bool| {
        let mut rig = Rig::new(&[busy_weapon(); 2]);
        let mut holder = MeshComponent::stateless("models/pawn.glb".into());
        holder.attachments = vec![MeshAttachment::unresolved(
            "hand_r".into(),
            "models/w_world.glb".into(),
        )];
        rig.ctx
            .registry
            .borrow_mut()
            .set_component(rig.pawn, holder)
            .unwrap();
        let mut app = crate::startup::lifecycle::tests::test_app();
        app.session.as_mut().unwrap().scripting.script_ctx = rig.ctx.clone();
        let mut lowest = 0.0_f32;
        let mut all_moving = false;
        let mut seen = Vec::new();
        rig.walk = true;
        for tick in 0..60 {
            busy_tick(&mut rig, tick);
            rig.look = crate::life_state_eye::apply_look(
                &rig.ctx.registry.borrow(),
                &mut app.camera,
                rig.look.yaw,
                rig.look.pitch,
            );
            for alpha in TICK_FRAMES {
                if advance {
                    rig.frame(alpha);
                    app.presentation.viewmodel_motion = rig.motion;
                    all_moving |= moving(&rig.motion) == [true; 6];
                }
                lowest = lowest.min(
                    app.presentation
                        .viewmodel_motion
                        .offset()
                        .apply(Mat4::IDENTITY)
                        .w_axis
                        .y,
                );
                let aim = app.render_aim_pose(app.presented_aim_pose(alpha));
                let (origin, direction) = aim.aim_ray();
                let eye = crate::frame_eye::assemble_frame_eye(
                    aim.frame_eye_inputs(1.6, crate::camera::HFOV, None, &[], TICK_60, 1.0),
                    crate::frame_eye::ViewFeelTracking {
                        state: &mut app.view_feel_state,
                        followed_pawn: &mut app.view_feel_followed_pawn,
                        descriptor: &mut app.view_feel_descriptor,
                    },
                );
                let registry = rig.ctx.registry.borrow();
                seen.push((
                    (origin, direction),
                    (eye.camera.eye_position, eye.camera.view_projection),
                    crate::weapon::muzzle_world_origin(
                        origin,
                        direction,
                        &WeaponPlacementDescriptor::default(),
                        muzzle,
                    ),
                    drawn_launch_point(
                        &registry,
                        postretro_netcode::LaunchShooter {
                            entity: rig.pawn,
                            eye_height: 0.5,
                        },
                    ),
                    registry
                        .get_component::<MeshComponent>(rig.pawn)
                        .unwrap()
                        .clone(),
                ));
            }
        }
        (lowest, all_moving, seen)
    };
    let (active, all_moving, with) = run(true);
    let (rest, _, without) = run(false);
    assert!(all_moving, "every channel at once");
    assert!(active < -0.4 && rest == 0.0, "lowered by {active}");
    assert!(with.iter().any(|frame| frame.3.is_some()));
    assert_eq!(with, without);
}

#[test]
fn host_signals_ignore_other_pawns() {
    for others_act in [true, false] {
        let mut rig = Rig::new(&[weapon(150, 200); 2]);
        let (other, others_weapons) = rig.spawn_pawn(&vaulter(420.0), 2);
        // A dip that would show any reload read at once.
        rig.ctx.data_registry.borrow_mut().default_viewmodel_motion = Some(reload_dip(0.0, 0.0));
        rig.walk = !others_act;
        let mut peak = 0.0_f32;
        let mut other_acted = false;
        for tick in 0..60 {
            let press = (tick == 2).then_some(1);
            rig.tick_pawn(other, others_act, press.filter(|_| others_act));
            let own = press.filter(|_| !others_act);
            for frame in rig.play(own, &TICK_FRAMES) {
                peak = peak.max(frame.weight);
            }
            let registry = rig.ctx.registry.borrow();
            other_acted |= weapon_in_hand(&registry, other).unwrap().equip.is_some()
                && rig.movement(other).movement_state.kind()
                    == postretro_foundation::MovementStateKind::Vault;
            if others_act {
                assert_eq!(rig.hand().unwrap().equip, None);
                assert_eq!(rig.hand().unwrap().reload, None);
                assert_eq!(rig.motion.offset(), ViewmodelOffset::REST);
                let clock = FrameClock {
                    tick_dt: TICK_60,
                    ticks: 1,
                    alpha: 0.5,
                    frame_dt: TICK_60,
                };
                assert_eq!(fire_blocking_vault(&registry, rig.pawn, clock), None);
            }
        }
        assert_eq!(other_acted, others_act);
        if others_act {
            let mut reloading = rig
                .ctx
                .registry
                .borrow()
                .get_component::<WeaponComponent>(others_weapons[1])
                .unwrap()
                .clone();
            reloading.state = WieldableState::Reloading;
            reloading.state_total_ms = 500;
            reloading.state_remaining_ms = 250;
            let mut registry = rig.ctx.registry.borrow_mut();
            registry
                .set_component(others_weapons[1], reloading)
                .unwrap();
            assert!(weapon_in_hand(&registry, other).unwrap().reload.is_some());
            drop(registry);
            for frame in rig.play(None, &TICK_FRAMES) {
                assert_eq!(frame.offset, ViewmodelOffset::REST);
            }
        }
        if others_act {
            assert_eq!(peak, 0.0);
        } else {
            assert!(peak > 0.9);
        }
    }
}

/// A rig 6 ticks into a lower.
fn lowering() -> Rig {
    let mut rig = Rig::new(&[weapon(150, 200); 2]);
    rig.play(Some(1), &TICK_FRAMES);
    rig.play_for(5, &TICK_FRAMES);
    assert!(rig.motion.lowered_weight() > 0.5);
    rig
}

#[test]
fn change_of_followed_pawn_starts_from_rest() {
    let mut rig = lowering();
    let (next, _) = rig.spawn_pawn(&vaulter(420.0), 2);
    rig.ctx
        .registry
        .borrow_mut()
        .mark_local_player_pawn(next)
        .unwrap();
    assert_eq!(rig.frame(0.999), 0.0);
    assert_eq!(rig.motion.offset(), ViewmodelOffset::REST);

    // Losing the pawn clears it too.
    let mut rig = lowering();
    let registry = postretro_entities::EntityRegistry::new();
    let clock = FrameClock {
        tick_dt: TICK_60,
        ticks: 0,
        alpha: 0.999,
        frame_dt: TICK_60,
    };
    rig.motion.advance(
        &registry,
        &Default::default(),
        FrameInputs::quiet(None, clock),
    );
    assert_eq!(rig.motion, ViewmodelMotion::default());
}

#[test]
fn respawn_mid_switch_leaves_the_switch_and_its_weight_running() {
    let mut rig = lowering();
    let mut untouched = lowering();
    rig.respawn_at(Vec3::new(-20.0, 0.0, 3.0));
    let mut shown = Vec::new();
    let mut expected = Vec::new();
    for _ in 0..30 {
        shown.extend(weights(&rig.play(None, &TICK_FRAMES)));
        expected.extend(weights(&untouched.play(None, &TICK_FRAMES)));
    }
    assert_eq!(shown, expected);
    assert_eq!(rig.active_slot(), 1, "the switch completed");
}

#[test]
fn client_before_its_inventory_exists_presents_no_weight() {
    let mut rig = Rig::new(&[weapon(150, 200); 2]);
    let inventory = {
        use postretro_entities::components::inventory::Inventory;
        let mut registry = rig.ctx.registry.borrow_mut();
        let inventory = registry
            .get_component::<Inventory>(rig.pawn)
            .unwrap()
            .clone();
        registry
            .set_component(rig.pawn, Inventory::default())
            .unwrap();
        inventory
    };
    // Vaulting with fire blocked included: there is no weapon to lower.
    rig.walk_into_vault();
    for frame in rig.play_for(9, &TICK_FRAMES) {
        assert_eq!(frame.weight, 0.0);
        assert_eq!(frame.offset, ViewmodelOffset::REST);
    }
    assert!(rig.vaulting());
    // It arrives while the vault runs: the weapon eases down, never steps.
    rig.ctx
        .registry
        .borrow_mut()
        .set_component(rig.pawn, inventory)
        .unwrap();
    let frames = rig.play_for(4, &TICK_FRAMES);
    assert!(frames.last().unwrap().weight > 0.0);
    let from = Shown {
        at_s: frames[0].at_s - TICK_60,
        weight: 0.0,
        ..frames[0]
    };
    assert_no_step(from, &frames, &[0.1, 0.1], "inventory arrives mid-vault");
}

#[test]
fn layer_advance_allocates_nothing() {
    let control = AllocSnapshot::arm();
    let boxed = std::hint::black_box(Box::new([0u8; 32]));
    assert!(control.allocs_since() >= 1, "the probe sees an allocation");
    drop(boxed);

    // Mid-lower inside a vault, a repoint and the raise after it, then a reload
    // this peer runs and one a host replicates.
    let mut player = vaulter(700.0);
    player.view_feel = Some(pose_row(0.2, 0.3));
    let held = weapon(150, 200)
        .with(every_channel())
        .reloading(ReloadStyle::Magazine, 200, 3);
    let mut rig = Rig::with_player(TICK_60, &[held; 2], &player);
    rig.walk_into_vault();
    let mut peak = 0.0_f32;
    let mut dips = [0.0_f32; 2];
    let mut moved = [false; 6];
    for tick in 0..100 {
        match tick {
            // Off the ledge it climbed onto, to land.
            65 => rig.lift(rig.pawn, 0.5),
            50 => rig.host_tick(Press::Reload),
            90 => rig.host_tick(Press::Fire),
            66.. => rig.host_tick(Press::Nothing),
            _ => rig.tick((tick == 3).then_some(1)),
        }
        let replicating = tick >= 75;
        let host_reload = replicating.then(|| ReloadCycle {
            progress: ((tick - 75) as f32 / 24.0).min(1.0),
            length_s: 0.4,
            begins: tick == 75,
        });
        let registry = rig.ctx.registry.borrow();
        let content = rig.ctx.data_registry.borrow();
        let clock = FrameClock {
            tick_dt: TICK_60,
            ticks: 1,
            alpha: 0.5,
            frame_dt: TICK_60,
        };
        let inputs = FrameInputs {
            host_reload,
            look: LookTurn {
                yaw: 0.02,
                pitch: 0.02,
            },
            weapon_events: &rig.weapon_events,
            movement_events: &rig.movement_events,
            ..FrameInputs::quiet(Some(rig.pawn), clock)
        };
        let probe = AllocSnapshot::arm();
        rig.motion.advance(&registry, &content, inputs);
        let allocs = probe.allocs_since();
        assert_eq!(allocs, 0, "tick {tick}");
        rig.weapon_events.clear();
        rig.movement_events.clear();
        for (moved, moves) in moved.iter_mut().zip(moving(&rig.motion)) {
            *moved |= moves;
        }
        peak = peak.max(rig.motion.lowered_weight());
        let across = rig.motion.offset().apply(Mat4::IDENTITY).w_axis.x / DIP_RIGHT;
        let dip = &mut dips[usize::from(replicating)];
        *dip = dip.max(across);
    }
    assert_eq!(peak, 1.0);
    assert!(dips.iter().all(|dip| *dip > 0.9), "{dips:?}");
    assert_eq!(moved, [true; 6], "every channel ran");
}

// Every channel at once, on a pawn that is another one half-way: none of them starts
// over or ends.
#[test]
fn the_weapon_moves_on_through_a_swap() {
    let mut rigs = [(); 2].map(|()| Rig::new(&[busy_weapon(); 2]));
    let mut all_moving = false;
    for tick in 0..90 {
        if tick == 37 {
            all_moving = moving(&rigs[1].motion).iter().filter(|it| **it).count() >= 4;
            let heirs = {
                let mut registry = rigs[1].ctx.registry.borrow_mut();
                crate::seam_carry::tests::cross(&mut registry, rigs[1].pawn)
            };
            let rig = &mut rigs[1];
            rig.pawn = heirs.of(rig.pawn).unwrap();
            for weapon in &mut rig.weapons {
                *weapon = heirs.of(*weapon).unwrap();
            }
            rig.motion.pass_to(&heirs);
        }
        let [stayed, crossed] = rigs.each_mut().map(|rig| {
            busy_tick(rig, tick);
            rig.frame(0.5);
            rig.motion.offset()
        });
        assert_eq!(stayed, crossed, "tick {tick}");
    }
    assert!(all_moving, "it crossed with most of them under way");

    rigs[0].motion.pass_to(&Default::default());
    assert_eq!(rigs[0].motion, ViewmodelMotion::default());
}
