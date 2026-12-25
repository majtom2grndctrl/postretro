// Tests: what the first-person weapon draws and hands on, with the dev rifle's
// skinned viewmodel and its rigid model.
// See: context/lib/rendering_pipeline.md §9

use std::path::PathBuf;

use glam::Vec3;
use postretro_entities::components::mesh::ActionClip;
use postretro_model::BonePaletteEntry;
use postretro_model::anim::{ActionLayerMask, Loop};
use postretro_model::gltf_loader::{LoadedModel, load_model};
use postretro_model::pose_modifier::JointMask;
use postretro_model::sample_params::ClipSample;
use postretro_renderer::sample_palette_for_test;

use super::*;
use crate::scripting_systems::hit_zones::{ModelHitZones, ModelLoadWarningOwner};

const SKINNED: &str = "models/cyberpunk_weapons/rifle/view.gltf";
const RIGID: &str = "models/cyberpunk_weapons/rifle/model.gltf";
const SEED: u32 = 7;

struct Rifle {
    model: LoadedModel,
    store: HitZoneStore,
    fades: FadePoseStore,
    collector: ViewmodelCollector,
}

impl Rifle {
    fn new() -> Self {
        let content = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
        let mut store = HitZoneStore::new();
        for path in [SKINNED, RIGID] {
            store.insert_from_load(path, &content, ModelLoadWarningOwner::GameSide);
        }
        Self {
            model: load_model(&content.join(SKINNED)).expect("the rifle's viewmodel loads"),
            store,
            fades: FadePoseStore::default(),
            collector: ViewmodelCollector::default(),
        }
    }

    fn clip(&self, name: &str, time: f32) -> ActionClip {
        let mut clips = self.model.clips.iter();
        ActionClip {
            clip_index: clips.position(|clip| clip.name == name).unwrap(),
            time,
            looping: false,
        }
    }

    fn collect(&mut self, model: &str, action: ActionLayer) -> MeshInstanceInput {
        let draw = ViewmodelDraw {
            model,
            transform: Mat4::from_translation(Vec3::new(0.3, -0.2, -0.6)),
            seed: SEED,
            action,
            glow: None,
            arms: None,
        };
        self.collector.collect(draw, &self.store, &mut self.fades)
    }

    fn palette(&self, sample: &MeshSampleParams, owner: FadeOwner) -> Vec<BonePaletteEntry> {
        sample_palette_for_test(&self.model, sample, None, owner, &self.fades)
    }

    /// The pose a world entity draws with `clip` as its base.
    fn base_palette(&self, clip: ActionClip) -> Vec<BonePaletteEntry> {
        let primary = ClipSample {
            clip_index: clip.clip_index,
            time: clip.time,
            loop_policy: Loop::Clamp,
        };
        let sample = MeshSampleParams {
            primary,
            ..MeshSampleParams::rest()
        };
        self.palette(&sample, FadeOwner::Entity(SEED))
    }

    /// The palette the joints handed on would skin with.
    fn posed_palette(&self) -> Vec<BonePaletteEntry> {
        let joints = self.collector.posed().unwrap().joints;
        let skeleton = self.model.skeleton.joints.iter();
        let posed = joints.iter().zip(skeleton).map(|(world, joint)| {
            let matrix = *world * Mat4::from_cols_array_2d(&joint.inverse_bind);
            BonePaletteEntry {
                matrix: matrix.to_cols_array_2d(),
            }
        });
        posed.collect()
    }
}

fn apart(a: &[BonePaletteEntry], b: &[BonePaletteEntry]) -> f32 {
    assert_eq!(a.len(), b.len());
    let floats = |palette: &[BonePaletteEntry]| -> Vec<f32> {
        let columns = palette.iter().flat_map(|entry| entry.matrix);
        columns.flatten().collect()
    };
    let pairs = floats(a).into_iter().zip(floats(b));
    pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

const SAME: f32 = 1.0e-4;

#[test]
fn a_skinned_viewmodel_plans_its_clip_pose() {
    let mut rifle = Rifle::new();
    let reload = rifle.clip("reload", 0.7);
    let instance = rifle.collect(SKINNED, ActionLayer::playing(reload));
    assert!(instance.resample, "a clip moves every frame");
    let drawn = rifle.palette(&instance.sample, instance.fade_owner);
    assert!(apart(&drawn, &rifle.base_palette(reload)) < SAME);
    assert!(apart(&drawn, &rifle.posed_palette()) < SAME);
    let bind = vec![
        BonePaletteEntry {
            matrix: Mat4::IDENTITY.to_cols_array_2d(),
        };
        drawn.len()
    ];
    assert!(apart(&drawn, &bind) > 0.01, "the clip moves the magazine");

    // The left grip goes where its joint goes.
    let posed = rifle.collector.posed().unwrap();
    assert_eq!(posed.joints.len(), rifle.model.skeleton.joints.len());
    let grip = posed.socket(&rifle.store, "grip_l").unwrap();
    assert!(posed.joints.contains(&grip));
    assert_eq!(posed.socket(&rifle.store, "palm_l"), None);

    // With nothing to play it rests as its file stands.
    let rest = rifle.collect(SKINNED, ActionLayer::default());
    assert_eq!(rest.sample, MeshSampleParams::rest());
    let drawn = rifle.palette(&rest.sample, rest.fade_owner);
    assert!(apart(&drawn, &rifle.posed_palette()) < SAME);

    rifle.collector.begin_frame();
    assert!(rifle.collector.posed().is_none(), "a frame that draws none");
}

/// The weapon has no base layer, so no joint of it is left out of its action.
#[test]
fn a_viewmodel_that_tags_an_upper_body_still_plays_its_whole_clip() {
    let mut rifle = Rifle::new();
    let mut tagged = JointMask::new();
    assert!(tagged.insert(0));
    let model = rifle.store.get_by_name(SKINNED).unwrap();
    let model = ModelHitZones::for_test(
        model.skeleton.clone(),
        model.clips.clone(),
        Vec::new(),
        Default::default(),
        None,
        Vec::new(),
        model.pose_stack.clone(),
    )
    .with_action_mask(ActionLayerMask::from_upper_body(tagged));
    rifle
        .store
        .insert_for_test(ModelHandle::from(SKINNED), model);
    rifle.model.pose_masks.upper_body = tagged;

    let reload = rifle.clip("reload", 0.7);
    let instance = rifle.collect(SKINNED, ActionLayer::playing(reload));
    let whole = rifle.base_palette(reload);
    let drawn = rifle.palette(&instance.sample, instance.fade_owner);
    assert!(apart(&drawn, &whole) < SAME);
    assert!(apart(&rifle.posed_palette(), &whole) < SAME);
}

/// A shot that cuts a fade goes on from the pose drawn, and a body on the same seed
/// keeps the pose it was cut in.
#[test]
fn an_interrupted_fade_goes_on_from_the_drawn_pose_beside_a_body_of_its_seed() {
    let mut rifle = Rifle::new();
    let (idle, reload) = (rifle.clip("idle", 0.0), rifle.clip("reload", 0.7));
    let fire = rifle.clip("fire", 0.0);
    let cut = ActionLayer::fading(Some(idle), Some(reload), 0.5);
    let before = rifle.collect(SKINNED, cut);
    let before = rifle.palette(&before.sample, before.fade_owner);

    let body = ActionLayer::interrupting(
        1,
        ActionLayer::playing(reload).blend().unwrap(),
        Some(fire),
        0.0,
    );
    let body_owner = FadeOwner::Entity(SEED);
    let body_sample = MeshSampleParams {
        action: action_layer::sample(body),
        ..MeshSampleParams::rest()
    };
    let captures = FadeCaptures {
        action: action_layer::capture(body),
        ..FadeCaptures::default()
    };
    let handle = ModelHandle::from(SKINNED);
    let posed = SocketPoseResolver::new(&rifle.store).posed(&handle);
    rifle
        .fades
        .collect(body_owner, &body_sample, &captures, posed);
    let after = ActionLayer::interrupting(1, cut.blend().unwrap(), Some(fire), 0.0);
    let after = rifle.collect(SKINNED, after);
    rifle.fades.end_collection();

    let viewmodel = rifle.palette(&after.sample, after.fade_owner);
    assert!(apart(&viewmodel, &before) < SAME, "stepped");
    assert!(apart(&viewmodel, &rifle.posed_palette()) < SAME);
    let body = rifle.palette(&body_sample, body_owner);
    assert!(apart(&body, &rifle.base_palette(reload)) < SAME);
    assert!(apart(&body, &viewmodel) > 0.001, "two poses");
}

/// It keeps the palette it sampled once, whatever its weapon's clips would play.
#[test]
fn a_rigid_viewmodel_draws_as_it_always_has() {
    let mut rifle = Rifle::new();
    let reload = rifle.clip("reload", 0.7);
    let instance = rifle.collect(RIGID, ActionLayer::playing(reload));
    assert_eq!(instance.sample, MeshSampleParams::rigid());
    assert!(!instance.resample);
    assert_eq!(instance.pose_inputs, None);
    let posed = rifle.collector.posed().unwrap();
    assert!(posed.joints.is_empty());
    assert!(posed.socket(&rifle.store, "muzzle").is_some());
}

/// A connected client seeds its first-person weapon by its pawn until it holds a
/// weapon entity, so one seed can change models.
#[test]
fn a_cached_palette_never_serves_another_model() {
    let mut rifle = Rifle::new();
    let mut key = |model| {
        let instance = rifle.collect(model, ActionLayer::default());
        instance.palette_cache_key
    };
    let skinned = key(SKINNED);
    let rigid = key(RIGID);
    assert_ne!(skinned, rigid);
    assert_eq!(key(SKINNED), skinned);
    assert_eq!(key(RIGID), rigid);
    rifle.collector.clear();
    let later = rifle.collect(RIGID, ActionLayer::default());
    assert!(![skinned, rigid].contains(&later.palette_cache_key));
}
