// What posing weapon clips costs the CPU on a frame: the dev player's body, the dev
// rifle in first person, and the dev arms that hold it. It bounds nothing and only
// prints. Run it on purpose, alone, on a quiet machine:
//   cargo test --release -p postretro-engine --bin postretro-engine -- --ignored --nocapture --test-threads=1 weapon_clip_sampling_cost
// See: context/lib/rendering_pipeline.md §9

//! Each row is one drawn thing on one frame: its collection, and the palette the mesh
//! pass samples for it. Its clip moves on between frames. The driver that picks the
//! clip, the upload and the GPU are outside it.

use std::hint::black_box;
use std::time::Instant;

use glam::{Mat4, Vec3};
use postretro_entities::components::mesh::{ActionClip, ActionLayer};
use postretro_foundation::WeaponPlacementDescriptor;
use postretro_model::ModelHandle;
use postretro_model::anim::{resolve_drawn_pose, sample_drawn_palette};
use postretro_model::fade_store::FadePoseStore;
use postretro_render_cpu::mesh_instances::MeshInstanceInput;
use postretro_visibility::VisibleCells;

use super::dev_body_test_fixtures::{DevBody, Move, TICK, aiming_on_a_step};
use crate::model_glow::ModelGlow;
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting_systems::attachments::SocketPoseResolver;
use crate::scripting_systems::hit_zones::{HitZoneStore, ModelLoadWarningOwner};
use crate::scripting_systems::mesh_render::MeshRenderCollector;
use crate::scripting_systems::viewmodel_render::ViewmodelDraw;

const SKINNED: &str = "models/cyberpunk_weapons/rifle/view.gltf";
const RIGID: &str = "models/cyberpunk_weapons/rifle/model.gltf";

const FRAMES: u32 = 5_000;
const WARMUPS: usize = 2;
const RUNS: usize = 15;

/// What the action layer does in a row.
#[derive(Debug, Clone, Copy)]
enum Layer {
    Nothing,
    Playing,
    Fading,
    /// A fade that cut into another, whose drawn pose it goes on from.
    Interrupting,
}

impl Layer {
    /// Frame `frame` of clip `to`, or of its fade out of clip `from`.
    fn at(self, frame: u32, from: usize, to: usize) -> ActionLayer {
        let clip = |clip_index| ActionClip {
            clip_index,
            time: (frame % 60) as f32 / 60.0,
            looping: false,
        };
        let weight = (frame % 8 + 1) as f32 / 10.0;
        match self {
            Self::Nothing => ActionLayer::default(),
            Self::Playing => ActionLayer::playing(clip(to)),
            Self::Fading => ActionLayer::fading(Some(clip(from)), Some(clip(to)), weight),
            Self::Interrupting => {
                // One fade every eight frames, as short as the shortest authored ones.
                let cut = ActionLayer::fading(Some(clip(from)), Some(clip(to)), 0.5);
                let tag = u64::from(frame / 8) + 1;
                ActionLayer::interrupting(tag, cut.blend().unwrap(), Some(clip(from)), weight)
            }
        }
    }
}

/// Time `frame` over every run, print the row and return its median, in microseconds.
fn measure(label: &str, mut frame: impl FnMut(u32)) -> f64 {
    let mut runs = Vec::new();
    for run in 0..WARMUPS + RUNS {
        let started = Instant::now();
        for index in 0..FRAMES {
            frame(index);
        }
        let each = started.elapsed().as_secs_f64() * 1e6 / f64::from(FRAMES);
        if run >= WARMUPS {
            runs.push(each);
        }
    }
    runs.sort_by(f64::total_cmp);
    let (median, last) = (runs[RUNS / 2], runs[RUNS - 1]);
    eprintln!(
        "[SamplingCost] {label:<44} {median:7.2} us  ({:.2} to {last:.2})",
        runs[0]
    );
    median
}

/// The palette the mesh pass samples for `instance`.
fn sample_palette(
    instance: &MeshInstanceInput,
    models: &HitZoneStore,
    fades: &FadePoseStore,
    palette: &mut Vec<postretro_model::BonePaletteEntry>,
) {
    let resolver = SocketPoseResolver::new(models);
    let model = resolver.posed(&instance.model).expect("the model is in");
    let model = model.for_owner(instance.fade_owner);
    let pose = resolve_drawn_pose(&instance.sample, instance.fade_owner, model.clips, fades);
    sample_drawn_palette(model, &pose, instance.pose_inputs.as_ref(), palette);
    black_box(palette);
}

fn clip_index(models: &HitZoneStore, model: &str, name: &str) -> usize {
    let mut clips = models.get_by_name(model).unwrap().clips.iter();
    let index = clips.position(|clip| clip.name == name);
    index.unwrap_or_else(|| panic!("`{model}` has a clip `{name}`"))
}

/// The body running, aiming and stepping up, its gun in its hand.
fn body_cost(body: &mut DevBody, model: &str, layer: Layer) -> f64 {
    let [hold, reload] =
        ["idle_aiming", "reloading"].map(|clip| clip_index(&body.store, model, clip));
    let world = crate::runtime_movers::tests::single_cell_world(Default::default());
    let glow = ModelGlow::default();
    let mut collector = MeshRenderCollector::new();
    let mut palette = Vec::new();
    // Well past the crossfade into the run, which would sample a second base clip.
    let began = 40.0 * f64::from(TICK);
    measure(&format!("body, action {layer:?}"), |frame| {
        body.act(layer.at(frame, hold, reload));
        collector.collect_with_mirror(
            &body.registry,
            &world,
            &VisibleCells::DrawAll,
            None,
            1.0,
            began + f64::from(frame) * f64::from(TICK),
            &body.tables,
            Vec3::ZERO,
            &body.store,
            &mut body.fades,
            &glow,
        );
        body.fades.end_collection();
        let [drawn, _gun] = collector.instances() else {
            panic!("the body, then its gun");
        };
        assert_eq!(
            drawn.sample.action.is_some(),
            !matches!(layer, Layer::Nothing)
        );
        sample_palette(drawn, &body.store, &body.fades, &mut palette);
    })
}

/// The first-person weapon `model`, held by the player's arms or by none.
fn view_cost(
    body: &mut DevBody,
    placement: &WeaponPlacementDescriptor,
    model: &str,
    layer: Layer,
    arms: bool,
) -> f64 {
    let [idle, reload] = match model {
        SKINNED => ["idle", "reload"].map(|clip| clip_index(&body.store, model, clip)),
        _ => [0; 2],
    };
    let content = body.ctx.data_registry.borrow();
    let held = body
        .actions
        .arms(&body.registry, &content, body.pawn, placement)
        .expect("the dev player has arms");
    let mut collector = MeshRenderCollector::new();
    // It draws nothing of the world, so each frame holds the view alone.
    let nothing = postretro_entities::EntityRegistry::new();
    let world = crate::runtime_movers::tests::single_cell_world(Default::default());
    let glow = ModelGlow::default();
    let mut palette = Vec::new();
    let held_by = if arms { "with arms" } else { "alone" };
    let kind = if model == SKINNED { "skinned" } else { "rigid" };
    measure(
        &format!("{kind} weapon {held_by}, action {layer:?}"),
        |frame| {
            collector.collect_with_mirror(
                &nothing,
                &world,
                &VisibleCells::DrawAll,
                None,
                1.0,
                0.0,
                &body.tables,
                Vec3::ZERO,
                &body.store,
                &mut body.fades,
                &glow,
            );
            let mut held = held;
            held.hold_seconds = f64::from(frame) * f64::from(TICK);
            let draw = ViewmodelDraw {
                model,
                transform: Mat4::from_translation(Vec3::new(3.0, 1.0, -2.0)),
                seed: 7,
                action: layer.at(frame, idle, reload),
                glow: None,
                arms: arms.then_some(held),
            };
            collector.collect_viewmodel(draw, &body.store, &mut body.fades);
            body.fades.end_collection();
            let drawn = collector.instances();
            assert_eq!(drawn.len(), 1 + usize::from(arms));
            for instance in drawn {
                // A rigid weapon's palette is sampled once and kept.
                if instance.resample {
                    sample_palette(instance, &body.store, &body.fades, &mut palette);
                }
            }
        },
    )
}

#[test]
#[ignore = "measurement: run with --ignored --nocapture --test-threads=1"]
fn weapon_clip_sampling_cost() {
    let mut body = DevBody::new();
    let content = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    let (body_model, arms_model, placement) = {
        let data = body.ctx.data_registry.borrow();
        let player = find_descriptor(&data.entities, "player").unwrap();
        let rifle = find_descriptor(&data.entities, "reference_rifle").unwrap();
        (
            player.mesh.as_ref().unwrap().model.clone(),
            player.arms.as_ref().unwrap().model.clone(),
            rifle.weapon.as_ref().unwrap().placement.clone().unwrap(),
        )
    };
    for model in [SKINNED, RIGID, &arms_model] {
        body.store
            .insert_from_load(model, &content, ModelLoadWarningOwner::GameSide);
    }
    let joints = |model: &str| {
        let resolver = SocketPoseResolver::new(&body.store);
        let posed = resolver.posed(&ModelHandle::from(model)).unwrap();
        posed.skeleton.joints.len()
    };
    eprintln!(
        "[SamplingCost] {} build, {RUNS} runs of {FRAMES} frames after {WARMUPS} warmups: median (least to most); \
         joints: body {}, weapon {}, arms {}",
        if cfg!(debug_assertions) {
            "dev"
        } else {
            "release"
        },
        joints(&body_model),
        joints(SKINNED),
        joints(&arms_model),
    );

    for tick in 0..40 {
        body.walk(Move::Run, f64::from(tick) * f64::from(TICK));
    }
    body.pose(Some(aiming_on_a_step()));
    let layers = [Layer::Playing, Layer::Fading, Layer::Interrupting];
    let still = body_cost(&mut body, &body_model, Layer::Nothing);
    let bodies = layers.map(|layer| body_cost(&mut body, &body_model, layer) - still);

    let rigid = view_cost(&mut body, &placement, RIGID, Layer::Nothing, false);
    let mut views = [0.0; 3];
    let mut arms = [0.0; 3];
    for (index, layer) in layers.into_iter().enumerate() {
        let alone = view_cost(&mut body, &placement, SKINNED, layer, false);
        let with_arms = view_cost(&mut body, &placement, SKINNED, layer, true);
        views[index] = alone - rigid;
        arms[index] = with_arms - alone;
    }
    for (index, layer) in layers.into_iter().enumerate() {
        eprintln!(
            "[SamplingCost] added while {layer:?}: a body {:.2} us, the weapon {:.2} us, the arms {:.2} us",
            bodies[index], views[index], arms[index]
        );
    }
}
