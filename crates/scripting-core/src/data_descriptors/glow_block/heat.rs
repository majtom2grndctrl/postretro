// Validation of `glow.byHeat`: a glow that follows the weapon's heat resource,
// or the visual heat it states for itself.
// See: context/lib/scripting.md §7

use postretro_foundation::PresentationEasing;
use postretro_foundation::data_descriptors::{UnchargedGlow, VisualHeat};

use super::super::DescriptorError;
use super::super::strict_block::{Fields, Range, RawValue, invalid};
use super::{glow_from_value, level, one_of, open_form, positive, required};

const VISUAL_HEAT_FIELDS: [&str; 5] = [
    "heatPerShot",
    "hotAt",
    "coolPerSecond",
    "coolDelayMs",
    "easing",
];
/// As the `PresentationEasing` script type spells them.
const EASINGS: [(&str, PresentationEasing); 4] = [
    ("linear", PresentationEasing::Linear),
    ("easeIn", PresentationEasing::EaseIn),
    ("easeOut", PresentationEasing::EaseOut),
    ("easeInOut", PresentationEasing::EaseInOut),
];

pub(super) fn by_heat(value: RawValue, path: &str) -> Result<UnchargedGlow, DescriptorError> {
    let authored = ["cold", "hot", "overheated", "visualHeat"];
    let mut form = open_form(value, path, "byHeat", &authored, &[])?;
    let cold = level(&mut form, "cold")?;
    let hot = level(&mut form, "hot")?;
    let overheated = form.take("overheated");
    match (form.take("visualHeat"), overheated) {
        (Some(_), Some((_, overheated))) => Err(invalid(format!(
            "`{overheated}` cannot sit beside `visualHeat`, which never overheats; remove one"
        ))),
        (Some((value, path)), None) => Ok(UnchargedGlow::ByVisualHeat {
            cold,
            hot,
            visual_heat: visual_heat(value, path)?,
        }),
        (None, overheated) => Ok(UnchargedGlow::ByHeat {
            cold,
            hot,
            overheated: match overheated {
                None => None,
                Some((value, path)) => glow_from_value(Some(value), &path)?,
            },
        }),
    }
}

fn visual_heat(value: RawValue, path: String) -> Result<VisualHeat, DescriptorError> {
    let unknown = |key: &str| {
        format!(
            "`{path}.{key}` is not a visual heat field; expected {}",
            one_of(&VISUAL_HEAT_FIELDS)
        )
    };
    let value = value.empty_list_as_block();
    let mut heat = Fields::open(value, path.clone(), unknown, &VISUAL_HEAT_FIELDS)?;
    let mut above_zero = |key: &str| required(&mut heat, key, Range::above_zero()).map(positive);
    Ok(VisualHeat {
        heat_per_shot: above_zero("heatPerShot")?,
        hot_at: above_zero("hotAt")?,
        cool_per_second: above_zero("coolPerSecond")?,
        // As the heat resource defaults its own.
        cool_delay_ms: heat
            .number("coolDelayMs", Range::non_negative())?
            .unwrap_or(0.0) as f32,
        easing: easing(&mut heat)?,
    })
}

/// Absent, the glow follows heat evenly.
fn easing(heat: &mut Fields) -> Result<PresentationEasing, DescriptorError> {
    let Some((value, path)) = heat.take("easing") else {
        return Ok(PresentationEasing::Linear);
    };
    EASINGS
        .into_iter()
        .find(|(name, _)| matches!(&value, RawValue::Text(text) if text == name))
        .map(|(_, easing)| easing)
        .ok_or_else(|| {
            invalid(format!(
                "`{path}` must be {}",
                one_of(&EASINGS.map(|(name, _)| name))
            ))
        })
}
