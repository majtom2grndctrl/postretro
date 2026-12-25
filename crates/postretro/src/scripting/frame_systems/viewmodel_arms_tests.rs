// Tests: where the first-person arms put their palms, with the dev arms on the dev
// rifle's viewmodel.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::path::PathBuf;
use std::sync::Arc;

use glam::{Quat, Vec3};
use postretro_foundation::{
    ViewmodelMotionOffset, ViewmodelMotionPose, ViewmodelMotionRotation, WeaponPlacementDescriptor,
};
use postretro_model::anim::{resolve_drawn_pose, sample_drawn_world};
use postretro_model::clip_events::ClipEvent;
use postretro_model::fade_store::FadePoseStore;
use postretro_model::gltf_loader::{LoadedModel, SocketBinding, load_model};
use postretro_model::pose_modifier::{JointMask, ModifierEntry, PoseModifier, PoseModifierStack};
use postretro_model::skeleton::Skeleton;
use postretro_renderer::sample_palette_for_test;

use super::*;
use crate::scripting_systems::attachments::SocketPoseResolver;
use crate::scripting_systems::viewmodel_render::{ViewmodelCollector, ViewmodelDraw};
use crate::viewmodel::motion::offset::ViewmodelOffset;
use crate::viewmodel::test_support::{clip_at, placement, swaying_eye};
use crate::viewmodel::transform::viewmodel_world_transform;

const RIFLE: &str = "models/cyberpunk_weapons/rifle/view.gltf";
const ARMS: &str = "models/exo_red/arms.gltf";
const PALMS: [&str; 2] = ["palm_l", "palm_r"];
const LEFT: usize = 0;
const RIGHT: usize = 1;
/// The rifle's reload frees the left hand from the first of these to the second.
const RELEASED: (f32, f32) = (17.0 / 30.0, 0.9);

const CLOSE: f32 = 1.0e-4;

struct Rig {
    rifle: LoadedModel,
    arms: LoadedModel,
    store: HitZoneStore,
    fades: FadePoseStore,
    collector: ViewmodelCollector,
    placement: WeaponPlacementDescriptor,
    weapon: Mat4,
    seed: u32,
}

/// What one frame drew.
struct Drawn {
    weapon: MeshInstanceInput,
    arms: MeshInstanceInput,
    /// Each palm in the weapon's model space, left then right.
    palms: [Mat4; 2],
    grips: [Option<Mat4>; 2],
}

impl Rig {
    fn new() -> Self {
        let content = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
        let load = |path: &str| load_model(&content.join(path)).unwrap();
        let mut rig = Self {
            rifle: load(RIFLE),
            arms: load(ARMS),
            store: HitZoneStore::new(),
            fades: FadePoseStore::default(),
            collector: ViewmodelCollector::default(),
            // As the dev rifle is held.
            placement: placement(0.3, -0.45, 0.6, 0.0),
            weapon: Mat4::from_translation(Vec3::new(3.0, 1.0, -2.0)),
            seed: 7,
        };
        rig.install();
        rig
    }

    /// Put both models as they now stand in the store.
    fn install(&mut self) {
        for (path, model) in [(RIFLE, &self.rifle), (ARMS, &self.arms)] {
            let zones = ModelHitZones::build(model);
            self.store.insert_for_test(ModelHandle::from(path), zones);
        }
    }

    fn clip(&self, name: &str, time: f32) -> ActionClip {
        clip_at(&self.rifle.clips, name, time)
    }

    fn arms_draw(&self) -> ArmsDraw<'static> {
        let (offset, rotation) = self.placement.camera_space();
        ArmsDraw {
            model: ARMS,
            // The arms' origin is at the eye.
            from_weapon: Mat4::from_rotation_translation(rotation, offset).inverse(),
            hold_seconds: 0.0,
        }
    }

    /// The weapon and its arms, if any draw.
    fn collect(&mut self, action: ActionLayer) -> (MeshInstanceInput, Option<MeshInstanceInput>) {
        let draw = ViewmodelDraw {
            model: RIFLE,
            transform: self.weapon,
            seed: self.seed,
            action,
            glow: None,
            arms: Some(self.arms_draw()),
        };
        self.collector.begin_frame();
        let weapon = self.collector.collect(draw, &self.store, &mut self.fades);
        let arms = self.collector.collect_arms(draw, &self.store);
        self.fades.end_collection();
        self.collector.end_collection();
        (weapon, arms)
    }

    fn draw(&mut self, action: ActionLayer) -> Drawn {
        let (weapon, arms) = self.collect(action);
        let arms = arms.expect("arms draw");
        let posed = self.collector.posed().unwrap();
        let grips = GRIP_SOCKETS.map(|grip| posed.socket(&self.store, grip));
        let from_weapon = self.arms_draw().from_weapon;
        let palms = self.palms(arms.sample, arms.pose_inputs.unwrap());
        Drawn {
            weapon,
            arms,
            palms: palms.map(|palm| from_weapon * palm),
            grips,
        }
    }

    /// Each palm in the arms' model space, by the sampler mounts are posed with.
    fn palms(&self, sample: MeshSampleParams, inputs: PoseInputs) -> [Mat4; 2] {
        let handle = ModelHandle::from(ARMS);
        let model = SocketPoseResolver::new(&self.store).posed(&handle).unwrap();
        let owner = FadeOwner::Viewmodel(self.seed);
        let pose = resolve_drawn_pose(&sample, owner, model.clips, &self.fades);
        let mut joints = Vec::new();
        sample_drawn_world(model, &pose, Some(&inputs), &mut joints);
        let arms = self.store.get(&handle).unwrap();
        PALMS.map(|palm| arms.posed_socket(palm, &joints).unwrap())
    }

    /// Each palm in the weapon's model space while neither hand grips.
    fn held(&self) -> [Mat4; 2] {
        let from_weapon = self.arms_draw().from_weapon;
        let arms = self.store.get_by_name(ARMS).unwrap();
        let sample = hold_sample(arms, 0.0).unwrap();
        let palms = self.palms(sample, PoseInputs::default());
        palms.map(|palm| from_weapon * palm)
    }
}

fn apart(a: Mat4, b: Mat4) -> f32 {
    let columns = a.to_cols_array().into_iter().zip(b.to_cols_array());
    columns.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

#[track_caller]
fn assert_on_grip(drawn: &Drawn, hand: usize) {
    let off = apart(drawn.palms[hand], drawn.grips[hand].unwrap());
    assert!(off < CLOSE, "{} is {off} off its grip", PALMS[hand]);
}

#[test]
fn each_palm_meets_its_grip_at_rest_in_clips_and_through_fades() {
    let mut rig = Rig::new();
    let mut grips = Vec::new();
    let mut check = |rig: &mut Rig, action: ActionLayer| {
        let drawn = rig.draw(action);
        assert_on_grip(&drawn, LEFT);
        assert_on_grip(&drawn, RIGHT);
        grips.push(drawn.grips[LEFT].unwrap());
        drawn
    };

    let rest = check(&mut rig, ActionLayer::default());
    let idle = rig.clip("idle", 0.4);
    check(&mut rig, ActionLayer::playing(idle));
    for time in [0.2, 0.45, 1.0, 1.3] {
        let reload = rig.clip("reload", time);
        check(&mut rig, ActionLayer::playing(reload));
    }
    // A shot cuts the reload's fade in, and goes on from the pose drawn.
    let cut = ActionLayer::fading(Some(idle), Some(rig.clip("reload", 0.3)), 0.6);
    check(&mut rig, cut);
    let fire = rig.clip("fire", 0.05);
    for weight in [0.0, 0.4, 0.9] {
        let layer = ActionLayer::interrupting(1, cut.blend().unwrap(), Some(fire), weight);
        check(&mut rig, layer);
    }
    let moved = grips.iter().map(|grip| apart(*grip, grips[0]));
    assert!(moved.fold(0.0, f32::max) > 0.1, "the clips move the grip");

    // The renderer skins the arms from the same pose.
    let Drawn { arms, palms, .. } = rest;
    let owner = arms.fade_owner;
    let inputs = arms.pose_inputs.as_ref();
    let palette = sample_palette_for_test(&rig.arms, &arms.sample, inputs, owner, &rig.fades);
    for (palm, name) in palms.into_iter().zip(PALMS) {
        let Some(SocketBinding::SkinnedJoint(joint)) = rig.arms.sockets.get(name) else {
            panic!("a skinned palm");
        };
        let inverse_bind = rig.arms.skeleton.joints[*joint].inverse_bind;
        let skin = Mat4::from_cols_array_2d(&palette[*joint].matrix);
        let world = rig.arms_draw().from_weapon * skin;
        let bound = palm * Mat4::from_cols_array_2d(&inverse_bind);
        assert!(apart(world, bound) < CLOSE, "{name}");
    }
}

#[test]
fn hands_without_grips_hold_and_no_weapon_plans_no_arms() {
    let mut rig = Rig::new();
    let held = rig.held();
    let whole = (rig.rifle.sockets.clone(), rig.arms.pose_stack.clone());

    // One grip: the other hand keeps the clip's pose.
    rig.rifle.sockets.remove(GRIP_SOCKETS[LEFT]);
    rig.install();
    let drawn = rig.draw(ActionLayer::default());
    assert!(apart(drawn.palms[LEFT], held[LEFT]) < CLOSE);
    assert_on_grip(&drawn, RIGHT);
    // None: the weapon draws alone.
    rig.rifle.sockets.remove(GRIP_SOCKETS[RIGHT]);
    rig.install();
    assert!(rig.collect(ActionLayer::default()).1.is_none());
    rig.rifle.sockets = whole.0;

    // Arms with a side that cannot be solved still solve the other.
    let [_, right] = whole.1.arm_chains();
    assert!(right.is_some());
    rig.arms.pose_stack = PoseModifierStack::new(vec![ModifierEntry {
        mask: JointMask::new(),
        modifier: PoseModifier::HandIk {
            arms: [None, right],
        },
    }]);
    rig.install();
    let drawn = rig.draw(ActionLayer::default());
    assert!(apart(drawn.palms[LEFT], held[LEFT]) < CLOSE);
    assert_on_grip(&drawn, RIGHT);

    // Arms with no `hold`, and arms that never loaded.
    let mut clips = rig.arms.clips.iter();
    let hold = clips.position(|clip| clip.name == HOLD_CLIP).unwrap();
    rig.arms.clips[hold].name = "held".to_owned();
    rig.install();
    assert!(rig.collect(ActionLayer::default()).1.is_none());
    rig.arms.clips[hold].name = HOLD_CLIP.to_owned();
    rig.store = HitZoneStore::new();
    let rifle = ModelHitZones::build(&rig.rifle);
    rig.store.insert_for_test(ModelHandle::from(RIFLE), rifle);
    assert!(rig.collect(ActionLayer::default()).1.is_none());

    // A frame that draws no weapon has none to hold.
    rig.install();
    rig.collector.begin_frame();
    let draw = ViewmodelDraw {
        model: RIFLE,
        transform: Mat4::IDENTITY,
        seed: rig.seed,
        action: ActionLayer::default(),
        glow: None,
        arms: Some(rig.arms_draw()),
    };
    assert!(rig.collector.collect_arms(draw, &rig.store).is_none());
}

/// A viewmodel with no skin is held by where its file puts its grips.
#[test]
fn a_rigid_weapon_is_held_by_its_rest_grips() {
    let mut rig = Rig::new();
    let rest = rig.draw(ActionLayer::default());
    let grips = GRIP_SOCKETS.into_iter().zip(rest.grips);
    let sockets = grips.map(|(name, grip)| {
        (
            name.to_owned(),
            SocketBinding::RigidRest(grip.expect("a grip")),
        )
    });
    let rigid = ModelHitZones::for_test(
        Arc::new(Skeleton { joints: Vec::new() }),
        Default::default(),
        Vec::new(),
        sockets.collect(),
        None,
        Vec::new(),
        Default::default(),
    );
    rig.store.insert_for_test(ModelHandle::from(RIFLE), rigid);
    let drawn = rig.draw(ActionLayer::default());
    assert_eq!(drawn.weapon.sample, MeshSampleParams::rigid());
    assert_on_grip(&drawn, LEFT);
    assert_on_grip(&drawn, RIGHT);
}

#[test]
fn the_arm_solve_ignores_the_motion_layer() {
    let mut rig = Rig::new();
    let (eye, askew) = swaying_eye();
    rig.placement = askew;
    let moving = ViewmodelOffset::from_pose(ViewmodelMotionPose {
        position_from_center: ViewmodelMotionOffset {
            right: 0.05,
            up: -0.3,
            forward: -0.1,
        },
        rotation: ViewmodelMotionRotation {
            yaw: 10.0,
            pitch: -40.0,
            roll: 15.0,
        },
    })
    .swung(Quat::from_rotation_y(0.2));
    let reload = ActionLayer::playing(rig.clip("reload", 0.3));
    let [still, moved] = [ViewmodelOffset::REST, moving].map(|offset| {
        rig.weapon = viewmodel_world_transform(&eye, &rig.placement, offset);
        rig.draw(reload)
    });

    assert!(apart(still.weapon.transform, moved.weapon.transform) > 0.1);
    assert_eq!(still.arms.sample, moved.arms.sample);
    assert_eq!(still.arms.pose_inputs, moved.arms.pose_inputs);
    // Both models go by one rigid move, so what the arms hold they go on holding.
    let on_screen = |drawn: &Drawn| drawn.weapon.transform.inverse() * drawn.arms.transform;
    assert!(apart(on_screen(&still), rig.arms_draw().from_weapon) < CLOSE);
    assert!(apart(on_screen(&moved), rig.arms_draw().from_weapon) < CLOSE);
    assert_eq!(moved.arms.fade_owner, moved.weapon.fade_owner);
    assert_ne!(moved.arms.palette_cache_key, moved.weapon.palette_cache_key);
}

/// Between two frames this far apart a hand on its way moves less than [`STEP`].
const FRAME: f32 = 1.0 / 600.0;
const STEP: f32 = 0.03;

#[test]
fn a_release_span_returns_the_hand_without_a_step() {
    let mut rig = Rig::new();
    let held = rig.held();
    let (start, end) = RELEASED;
    let mut last: Option<Mat4> = None;
    let mut off = |palm: Mat4| last.replace(palm).map_or(0.0, |last| apart(last, palm));
    let mut left_grip = false;
    for frame in 0..=900 {
        let time = frame as f32 * FRAME;
        let drawn = rig.draw(ActionLayer::playing(rig.clip("reload", time)));
        assert!(off(drawn.palms[LEFT]) < STEP, "a step at {time} s");
        assert_on_grip(&drawn, RIGHT);
        if !(start..end).contains(&time) {
            assert_on_grip(&drawn, LEFT);
        } else if (0.3..0.7).contains(&((time - start) / (end - start))) {
            assert!(apart(drawn.palms[LEFT], held[LEFT]) < CLOSE, "at {time} s");
            left_grip = true;
        }
    }
    assert!(left_grip);

    // Cut while the hand is away, then again on its way back.
    let away = ActionLayer::playing(rig.clip("reload", 0.6));
    let mut last = rig.draw(away).palms[LEFT];
    assert!(apart(last, held[LEFT]) > 0.01, "leaving");
    let (fire, idle) = (rig.clip("fire", 0.0), rig.clip("idle", 0.0));
    let mut cut = away.blend().unwrap();
    for (tag, to, share) in [(1, fire, 0.5), (2, idle, 1.0)] {
        for step in 0..=100 {
            let weight = share * step as f32 / 100.0;
            let layer = ActionLayer::interrupting(tag, cut, Some(to), weight);
            let drawn = rig.draw(layer);
            let moved = apart(drawn.palms[LEFT], last);
            let most = if step == 0 { CLOSE } else { STEP };
            assert!(moved < most, "{moved} at {weight} of fade {tag}");
            assert_on_grip(&drawn, RIGHT);
            last = drawn.palms[LEFT];
            if weight >= 1.0 {
                assert_on_grip(&drawn, LEFT);
            } else if step == 100 {
                cut = layer.blend().unwrap();
            }
        }
    }
}

#[test]
fn a_release_span_at_a_clips_end_has_the_hand_back_there() {
    let mut rig = Rig::new();
    let reload = rig.clip("reload", 0.0);
    let clip = &mut rig.rifle.clips[reload.clip_index];
    let duration = clip.duration;
    clip.events = RELEASE_SPANS
        .map(|name| ClipEvent {
            name: name.to_owned(),
            time: 0.5,
            end: Some(duration),
        })
        .to_vec();
    rig.install();
    for looping in [false, true] {
        let at = |time| {
            ActionLayer::playing(ActionClip {
                time,
                looping,
                ..reload
            })
        };
        for time in [duration, duration + 0.2] {
            let drawn = rig.draw(at(time));
            assert_on_grip(&drawn, LEFT);
            assert_on_grip(&drawn, RIGHT);
        }
        let away = rig.draw(at(1.0));
        assert!(apart(away.palms[LEFT], rig.held()[LEFT]) < CLOSE);
        assert!(apart(away.palms[RIGHT], rig.held()[RIGHT]) < CLOSE);
    }
}

/// Two shots in a reload, the second interrupting the first one's fade out of it: the
/// second starts from a hand which only the first one's frames could place.
fn two_shots(rig: &Rig) -> [ActionLayer; 2] {
    let away = ActionLayer::playing(rig.clip("reload", 0.7));
    let fire = Some(rig.clip("fire", 0.0));
    let first = ActionLayer::interrupting(1, away.blend().unwrap(), fire, 0.2);
    let second = ActionLayer::interrupting(2, first.blend().unwrap(), fire, 0.2);
    [first, second]
}

#[test]
fn a_view_without_the_weapon_leaves_the_hands_fade_alone() {
    let mut rig = Rig::new();
    let [first, second] = two_shots(&rig);
    rig.draw(first);
    let before = rig.draw(second);
    assert!(apart(before.palms[LEFT], before.grips[LEFT].unwrap()) > 0.05);
    // A picture from another eye, in the frame that then draws the player's own view.
    rig.collector.begin_frame();
    let after = rig.draw(second);
    assert!(apart(before.palms[LEFT], after.palms[LEFT]) < CLOSE);
}

#[test]
fn a_hand_whose_fades_are_forgotten_is_where_a_fresh_one_would_be() {
    let mut rig = Rig::new();
    let [first, second] = two_shots(&rig);
    rig.draw(first);
    rig.fades.clear();
    rig.collector.forget_fades();
    let forgotten = rig.draw(second);
    let mut fresh = Rig::new();
    let fresh = fresh.draw(second);
    assert_eq!(forgotten.arms.pose_inputs, fresh.arms.pose_inputs);
    assert_eq!(forgotten.palms, fresh.palms);
}

/// The new weapon is another entity, on the first frame of its own pose.
#[test]
fn a_weapon_change_carries_no_release_over() {
    let mut rig = Rig::new();
    let away = ActionLayer::playing(rig.clip("reload", 0.7));
    let fire = rig.clip("fire", 0.0);
    let cut = ActionLayer::interrupting(1, away.blend().unwrap(), Some(fire), 0.2);
    let idle = rig.clip("idle", 0.0);
    let settled = ActionLayer::playing(idle).blend().unwrap();
    for fresh in [
        ActionLayer::default(),
        ActionLayer::playing(rig.clip("draw", 0.3)),
        // A fade of its own, under the tag the last weapon's had.
        ActionLayer::interrupting(1, settled, Some(fire), 0.0),
    ] {
        rig.seed = 7;
        let released = rig.draw(cut);
        assert!(apart(released.palms[LEFT], released.grips[LEFT].unwrap()) > 0.1);
        rig.seed = 8;
        let drawn = rig.draw(fresh);
        assert_on_grip(&drawn, LEFT);
        assert_on_grip(&drawn, RIGHT);
    }

    // A weapon with no grip for the hand that is leaving has it in `hold` at once.
    let held = rig.held();
    let leaving = ActionLayer::playing(rig.clip("reload", 0.6));
    rig.seed = 7;
    let released = rig.draw(leaving);
    assert!(apart(released.palms[LEFT], held[LEFT]) > 0.01);
    rig.rifle.sockets.remove(GRIP_SOCKETS[LEFT]);
    rig.install();
    rig.seed = 8;
    let drawn = rig.draw(ActionLayer::playing(idle));
    assert!(apart(drawn.palms[LEFT], held[LEFT]) < CLOSE);
    assert_on_grip(&drawn, RIGHT);
}
