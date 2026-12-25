// Validation of a player's `arms` block, shared by both runtimes.
// See: context/lib/entity_model.md §Components (Weapon clips) · context/lib/scripting.md §1 (parser twins)

use postretro_foundation::data_descriptors::{
    ArmsDescriptor, PlacementOffset, PlacementRotation, WeaponPlacementDescriptor,
    is_portable_content_relative_asset_path,
};

use super::DescriptorError;
use super::strict_block::{Range, RawValue, inherited_key, invalid, open_listed};

const COMPONENTS: &str = "components";
pub(crate) const ARMS_KEY: &str = "arms";

/// How many nested blocks `arms` holds: itself, `placement`, and the
/// placement's `positionFromCenter` or `rotation`.
pub(crate) const ARMS_BLOCK_DEPTH: u8 = 3;

/// A descriptor's `components` inherits `arms` rather than owning it.
pub(crate) fn inherited_arms() -> DescriptorError {
    inherited_key(COMPONENTS, ARMS_KEY)
}

/// Validate the arms as one VM read them. Whether the descriptor may carry
/// them is a cross-component check.
pub(crate) fn arms_from_value(value: RawValue) -> Result<ArmsDescriptor, DescriptorError> {
    let path = format!("{COMPONENTS}.{ARMS_KEY}");
    let mut arms = open_listed(value, path, "player arms field", &["model", "placement"])?;
    let model = arms.required_name("model")?;
    if !is_portable_content_relative_asset_path(&model) {
        return Err(invalid(format!(
            "`{}` must be a content-relative model path using forward slashes with no parent traversal, got `{model}`",
            arms.path_of("model")
        )));
    }
    let placement = match arms.take("placement") {
        None => WeaponPlacementDescriptor::default(),
        Some((value, path)) => placement(value, path)?,
    };
    Ok(ArmsDescriptor { model, placement })
}

/// The value a weapon's `placement` takes, read strictly so a misspelled field
/// is named at its own path here.
fn placement(value: RawValue, path: String) -> Result<WeaponPlacementDescriptor, DescriptorError> {
    let allowed = ["positionFromCenter", "rotation"];
    let mut placement = open_listed(value, path, "placement field", &allowed)?;
    let offset = match placement.take("positionFromCenter") {
        None => PlacementOffset::default(),
        Some((value, path)) => {
            let allowed = ["right", "up", "forward"];
            let mut offset = open_listed(value, path, "position field", &allowed)?;
            PlacementOffset {
                right: offset.channel("right", Range::finite())?,
                up: offset.channel("up", Range::finite())?,
                forward: offset.channel("forward", Range::finite())?,
            }
        }
    };
    let rotation = match placement.take("rotation") {
        None => PlacementRotation::default(),
        Some((value, path)) => {
            let allowed = ["yaw", "pitch", "roll"];
            let mut rotation = open_listed(value, path, "rotation field", &allowed)?;
            PlacementRotation {
                yaw: rotation.channel("yaw", Range::finite())?,
                pitch: rotation.channel("pitch", Range::finite())?,
                roll: rotation.channel("roll", Range::finite())?,
            }
        }
    };
    Ok(WeaponPlacementDescriptor { offset, rotation })
}
