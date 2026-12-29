// Models whose clips time strikes, for tests here and in dependent crates.

use std::collections::HashMap;
use std::sync::Arc;

use postretro_foundation::HIT_EVENT;
use postretro_model::ModelHandle;
use postretro_model::skeleton::{AnimationClip, ClipEvent, Joint, RestLocal, Skeleton};

use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};

/// A clip's `hit` event, if it has one: when it is, and when it ends if it lasts.
pub type Hit = Option<(f32, Option<f32>)>;

/// Load `model` with a clip per entry, its name, its length and its `hit`, all in
/// seconds. One with no joint has no skin.
pub fn add_model(
    models: &mut HitZoneStore,
    model: &str,
    joints: usize,
    clips: &[(&str, f32, Hit)],
) {
    let marked: Vec<_> = clips
        .iter()
        .map(|&(name, duration, hit)| {
            let hit = hit.map(|(time, end)| (HIT_EVENT, time, end));
            (name, duration, Vec::from_iter(hit))
        })
        .collect();
    add_marked_model(models, model, joints, &marked);
}

/// An event's name, when it is, and when it ends if it lasts.
pub type Mark<'a> = (&'a str, f32, Option<f32>);

/// [`add_model`], with every event of each clip.
pub fn add_marked_model(
    models: &mut HitZoneStore,
    model: &str,
    joints: usize,
    clips: &[(&str, f32, Vec<Mark<'_>>)],
) {
    let joint = || Joint {
        parent: None,
        inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
        rest_local: RestLocal::default(),
    };
    let clips = clips
        .iter()
        .map(|(name, duration, events)| AnimationClip {
            name: name.to_string(),
            duration: *duration,
            joints: Vec::new(),
            travel_speed: None,
            events: events
                .iter()
                .map(|&(name, time, end)| ClipEvent {
                    name: name.to_string(),
                    time,
                    end,
                })
                .collect(),
        })
        .collect();
    models.insert_for_test(
        ModelHandle::from(model),
        ModelHitZones::for_test(
            Arc::new(Skeleton {
                joints: (0..joints).map(|_| joint()).collect(),
            }),
            Arc::new(clips),
            Vec::new(),
            HashMap::new(),
            None,
            Vec::new(),
            Default::default(),
        ),
    );
}
