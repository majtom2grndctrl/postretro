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
    let joint = || Joint {
        parent: None,
        inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
        rest_local: RestLocal::default(),
    };
    let clips = clips
        .iter()
        .map(|&(name, duration, hit)| AnimationClip {
            name: name.to_string(),
            duration,
            joints: Vec::new(),
            travel_speed: None,
            events: hit
                .map(|(time, end)| ClipEvent {
                    name: HIT_EVENT.to_string(),
                    time,
                    end,
                })
                .into_iter()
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
