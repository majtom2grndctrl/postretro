//! Hit zones, sockets read by gameplay and enemy muzzles pose the base state
//! alone: an action layer on the same body changes none of them.
//! See: context/lib/entity_model.md §7, §7b

use super::*;

use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::mesh::{
    ActionClip, ActionLayer, AnimationState, InterruptPolicy,
};
use postretro_model::skeleton::{Interp, Joint, JointTracks, Track};

use crate::scripting_systems::mesh_anim::animate_entity;
use crate::scripting_systems::muzzle_pose::{ClipPose, MuzzleMount, posed_muzzle_world};

const HAND_RADIUS: f32 = 0.2;
const NOW: f64 = 0.5;

/// A clip holding the hand at `hand`.
fn hand_at(name: &str, hand: Vec3) -> AnimationClip {
    AnimationClip {
        name: name.into(),
        duration: 1.0,
        joints: vec![
            JointTracks::default(),
            JointTracks {
                translation: Track::new(vec![0.0], vec![hand], Interp::Linear)
                    .expect("one finite key builds"),
                ..JointTracks::default()
            },
        ],
        ..AnimationClip::default()
    }
}

/// A hand on a root. Clip 0 holds it a metre up, clip 1 three metres aside.
fn armed_store() -> HitZoneStore {
    let joint = |parent| Joint {
        parent,
        inverse_bind: Mat4::IDENTITY.to_cols_array_2d(),
        rest_local: RestLocal::default(),
    };
    let skeleton = Skeleton {
        joints: vec![joint(None), joint(Some(0))],
    };
    let clips = vec![
        hand_at("idle", Vec3::Y),
        hand_at("reload", Vec3::new(3.0, 1.0, 0.0)),
    ];
    let joint_zones = vec![
        None,
        Some(JointZone {
            tag: "hand".into(),
            radius: Some(HAND_RADIUS),
        }),
    ];
    let model = ModelHitZones {
        derived_bound: derive_bound(&skeleton, &clips, &joint_zones),
        skeleton: Arc::new(skeleton),
        clips: Arc::new(clips),
        joint_zones,
        sockets: HashMap::from([("hand_r".to_string(), SocketBinding::SkinnedJoint(1))]),
        legs: Vec::new(),
        pose_stack: Arc::new(PoseModifierStack::default()),
        action_mask: ActionLayerMask::default(),
        skinned: true,
    };
    let mut store = HitZoneStore::new();
    store.models.insert("body".to_string(), model);
    store
}

fn state(clip: &str, clip_index: usize) -> AnimationState {
    AnimationState {
        clip: clip.into(),
        looping: true,
        crossfade_ms: 0.0,
        interrupt: InterruptPolicy::Snap,
        travel_speed: None,
        max_playback_rate: None,
        scale_with_speed: true,
        playback_rate: None,
        clip_index: Some(clip_index),
        glow: None,
    }
}

fn spawn_body(registry: &mut EntityRegistry, action: Option<ActionClip>) -> EntityId {
    let states = HashMap::from([
        ("idle".to_string(), state("idle", 0)),
        ("rifle_reload".to_string(), state("reload", 1)),
    ]);
    let mut animation = MeshAnimation::new(states, "idle".into());
    animation.entered_at = Some(0.0);
    animation.action = action.map_or_else(ActionLayer::default, ActionLayer::playing);
    let id = registry.spawn(Transform::default());
    registry
        .set_component(id, MeshComponent::animated("body".into(), animation))
        .unwrap();
    registry
        .set_component(
            id,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: HashMap::new(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
    id
}

#[test]
fn hit_zones_and_muzzle_ignore_the_action_layer() {
    let store = armed_store();
    let mut registry = EntityRegistry::new();
    let body = spawn_body(
        &mut registry,
        Some(ActionClip {
            clip_index: 1,
            time: 0.5,
            looping: false,
        }),
    );
    let mesh = registry.get_component::<MeshComponent>(body).unwrap();

    // Down the +X axis at the height both clips hold the hand: the first thing
    // struck is the base clip's hand, or the action's if it posed the zones.
    let hit = nearest_entity_hit(
        &registry,
        &store,
        NOW,
        Vec3::new(10.0, 1.0, 0.0),
        Vec3::NEG_X,
        100.0,
        0.0,
    )
    .expect("the hand is struck");
    assert_eq!(hit.target, body);
    assert_eq!(hit.zone.as_deref(), Some("hand"));
    assert!((hit.toi - (10.0 - HAND_RADIUS)).abs() < 1.0e-3, "{hit:?}");

    let socket = store
        .posed_socket_world(&registry, body, "hand_r", NOW)
        .expect("the hand socket poses");
    assert!(socket.abs_diff_eq(Vec3::Y, 1.0e-5), "{socket}");

    let muzzle = posed_muzzle_world(
        &store,
        Mat4::IDENTITY,
        mesh,
        ClipPose {
            state: "idle",
            time: NOW,
        },
        MuzzleMount::BodySocket("hand_r"),
        &mut Vec::new(),
    )
    .expect("the muzzle poses");
    assert!(muzzle.abs_diff_eq(Vec3::Y, 1.0e-5), "{muzzle}");

    let sampled = animate_entity(mesh.animation.as_ref().unwrap(), NOW, 0.0).unwrap();
    assert_eq!(sampled.sample.action, None);
}
