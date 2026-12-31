// A level's animated baked lights as its map authors them, for reading how bright each gets while no
// bridge holds the level.
// See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Held compose)

use postretro_entities::components::light::LightComponent;
use postretro_level_format::sh_volume::AnimationDescriptor;
use postretro_level_loader::{LevelWorld, MapLight};

use super::{animated_promotion_window_max, map_light_to_component};

/// One light per `AnimatedBakedLights` row, as [`super::LightBridge`] holds it
/// before a script changes one. A row no static map light answers to is dark.
#[derive(Debug, Default)]
pub(crate) struct AuthoredAnimatedLights(Vec<Option<LightComponent>>);

impl AuthoredAnimatedLights {
    pub(crate) fn of_level(world: &LevelWorld) -> Self {
        Self::joined(
            &world.lights,
            world.animation_descriptors(),
            world.animated_direct_descriptor_indices(),
        )
    }

    fn joined(lights: &[MapLight], descriptors: &[AnimationDescriptor], roster: &[u32]) -> Self {
        let light = |&slot: &u32| {
            // The first in map order, as the bridge joins them.
            let mut baked = lights.iter().filter(|light| !light.is_dynamic);
            let light = baked.find(|light| light.animated_slot == Some(slot))?;
            Some(map_light_to_component(
                light,
                descriptors.get(slot as usize),
            ))
        };
        Self(roster.iter().map(light).collect())
    }

    /// Into `out`, by row, the brightest each gets within a promotion of `now`:
    /// what the bridge tells the renderer at that script time.
    pub(crate) fn window_brightness(&self, now: f32, out: &mut Vec<f32>) {
        out.clear();
        out.extend(self.0.iter().map(|light| {
            let light = light.as_ref();
            // An authored curve repeats for ever, so it keeps no start time.
            light.map_or(0.0, |light| animated_promotion_window_max(light, None, now))
        }));
    }
}

#[cfg(test)]
mod tests {
    use postretro_entities::EntityRegistry;
    use postretro_level_loader::{FalloffModel, LightType, ShadowType};

    use super::super::LightBridge;
    use super::*;

    fn lamp(animated_slot: Option<u32>, is_dynamic: bool) -> MapLight {
        MapLight {
            origin: [0.0; 3],
            light_type: LightType::Point,
            intensity: 1.0,
            color: [1.0; 3],
            falloff_model: FalloffModel::Linear,
            falloff_range: 5.0,
            cone_angle_inner: 0.0,
            cone_angle_outer: 0.0,
            cone_direction: [0.0; 3],
            is_dynamic,
            casts_entity_shadows: true,
            animated_slot,
            tags: vec![],
            cell_index: 0,
            shadow_type: ShadowType::StaticLightMap,
        }
    }

    fn curve(period: f32, phase: f32, brightness: &[f32]) -> AnimationDescriptor {
        AnimationDescriptor {
            period,
            phase,
            base_color: [1.0; 3],
            brightness: brightness.to_vec(),
            ..Default::default()
        }
    }

    /// Under a roster with a row no light answers to, one two lights answer to
    /// and one repeated.
    #[test]
    fn a_held_levels_lights_read_as_bright_as_the_bridge_tells_the_renderer() {
        let descriptors = [
            curve(2.0, 0.0, &[0.0, 0.0, 1.0, 0.0]),
            curve(0.7, 0.4, &[0.1, 0.9]),
            curve(0.0, 0.0, &[0.25, 1.0]),
        ];
        let lights = [
            lamp(Some(1), true),
            lamp(Some(1), false),
            lamp(Some(0), false),
            lamp(Some(0), false),
            lamp(None, false),
            lamp(Some(2), false),
        ];
        let roster = [9, 1, 0, 2, 1];
        let authored = AuthoredAnimatedLights::joined(&lights, &descriptors, &roster);
        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level_with_influences(&lights, &[], &descriptors, &mut registry, 0);
        bridge.set_animated_baked_promotion_roster(&roster);

        let mut held = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for frame in 0..200 {
            let now = 3.0 + frame as f32 * 0.03;
            authored.window_brightness(now, &mut held);
            bridge.resend();
            let update = bridge.update(&mut registry, now, 0.0);
            let update = update.expect("it was told to send");
            assert_eq!(held, update.animated_window_brightness, "at {now}");
            seen.extend(held.iter().map(|brightness| brightness.to_bits()));
        }
        assert_eq!(held.len(), roster.len());
        assert!(seen.len() > 10, "control: the curves move");
    }
}
