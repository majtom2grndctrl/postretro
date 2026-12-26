// A freshly assembled sky section put where the level's own stands: its anchors, textures and controls.
// See: context/plans/in-progress/living-sky/index.md (Decisions, Authoring)

use postretro_level_format::sky::{
    MAX_SKY_CONTROLS, SkyControl, SkyHelperRule, SkySection, SkyTexture,
};

/// What only the built level knows, taken from `baked` by name: each sky's
/// anchor, which textures wear which sky, and the order of the controls, so
/// every control keeps its place and its start. A control `baked` lacks goes
/// after them. `section` holds no sky that `baked` does not. The error is why
/// the level cannot hold it.
pub(super) fn place(mut section: SkySection, baked: &SkySection) -> Result<SkySection, String> {
    for sky in &mut section.skies {
        let held = baked.skies.iter().find(|held| held.name == sky.name);
        sky.anchor = held.map_or(sky.anchor, |held| held.anchor);
    }
    section.textures = baked
        .textures
        .iter()
        .filter_map(|worn| {
            let name = &baked.skies.get(usize::from(worn.sky))?.name;
            let sky = section.skies.iter().position(|sky| &sky.name == name)?;
            Some(SkyTexture {
                texture: worn.texture,
                sky: sky as u16,
            })
        })
        .collect();
    keep_controls(&mut section, &baked.controls)?;
    Ok(section)
}

fn keep_controls(section: &mut SkySection, held: &[SkyControl]) -> Result<(), String> {
    let mut controls = held.to_vec();
    let moved: Vec<u8> = section
        .controls
        .drain(..)
        .map(|control| {
            let at = controls.iter().position(|held| held.name == control.name);
            at.unwrap_or_else(|| {
                controls.push(control);
                controls.len() - 1
            }) as u8
        })
        .collect();
    if controls.len() > MAX_SKY_CONTROLS {
        return Err(format!(
            "with the level's controls the skies would hold {} controls, past {MAX_SKY_CONTROLS}; \
             rebuild the map",
            controls.len()
        ));
    }
    section.controls = controls;

    let remap = |control: &mut u8| *control = moved[usize::from(*control)];
    for sky in &mut section.skies {
        sky.city_glow_strength.control.iter_mut().for_each(remap);
        for layer in &mut sky.layers {
            layer.speed.control.iter_mut().for_each(remap);
            for helper in layer.glow.iter_mut().chain(&mut layer.visible) {
                match &mut helper.rule {
                    SkyHelperRule::DrivenBy { control, .. }
                    | SkyHelperRule::Streak { control, .. } => remap(control),
                    SkyHelperRule::Blink { .. } => {}
                }
            }
        }
    }
    Ok(())
}
