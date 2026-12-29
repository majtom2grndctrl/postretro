// Validation of a weapon's `clips` block and an attack mode's, shared by both runtimes.
// See: context/lib/entity_model.md §Components (Weapon clips) · context/lib/scripting.md §1 (parser twins)

use std::collections::BTreeMap;

use postretro_foundation::data_descriptors::{
    BodyClipEntry, BodyClipEvent, MAX_DESCRIPTOR_CUE_NAME_BYTES, ViewClipEntry, ViewClipEvent,
    WeaponClipAction, WeaponClipSet, WeaponClips, validate_sound_key,
};

use super::DescriptorError;
use super::strict_block::{
    Fields, Range, RawValue, inherited_key, invalid, open_listed_or_empty as open,
};

const WEAPON: &str = "components.weapon";
pub(crate) const WEAPON_CLIPS_KEY: &str = "clips";

/// How many nested blocks `clips` holds: itself, a view, an entry, the entry's
/// `events`, and one event.
pub(crate) const CLIPS_BLOCK_DEPTH: u8 = 5;

/// A weapon inherits `clips` rather than owning it.
pub(crate) fn inherited_weapon_clips() -> DescriptorError {
    inherited_key(WEAPON, WEAPON_CLIPS_KEY)
}

/// Validate a weapon's clips as one VM read them; `None` is an absent or nil
/// block. `has_viewmodel` is whether the weapon names the model that
/// `clips.view` takes its clips from.
pub(crate) fn weapon_clips_from_value(
    value: Option<RawValue>,
    has_viewmodel: bool,
) -> Result<Option<WeaponClips>, DescriptorError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let path = format!("{WEAPON}.{WEAPON_CLIPS_KEY}");
    let mut clips = open(value, path, "clips view", &["view", "body"])?;
    let view = clips.take("view");
    if let Some((_, path)) = &view
        && !has_viewmodel
    {
        return Err(view_needs_viewmodel(path));
    }
    Ok(Some(WeaponClips {
        view: clip_set(view, view_entry)?,
        body: clip_set(clips.take("body"), body_entry)?,
    }))
}

/// `path` names clips of a viewmodel the weapon does not have.
pub(super) fn view_needs_viewmodel(path: &str) -> DescriptorError {
    invalid(format!(
        "`{path}` names clips of the weapon's viewmodel; author `{WEAPON}.viewmodel` too"
    ))
}

/// Judge the `clips` of the attack mode at `mode`, whose fields then cross in the
/// mode's own declaration.
pub(crate) fn check_mode_clips(value: Option<RawValue>, mode: &str) -> Result<(), DescriptorError> {
    let Some(value) = value else {
        return Ok(());
    };
    let path = format!("{mode}.{WEAPON_CLIPS_KEY}");
    let mut clips = open(value, path, "clips view", &["view", "body"])?;
    if let Some((pose, path)) = mode_pose(clips.take("view"))? {
        view_entry(pose, path)?;
    }
    if let Some((pose, path)) = mode_pose(clips.take("body"))? {
        body_entry(pose, path)?;
    }
    Ok(())
}

/// A mode's one entry for a view.
fn mode_pose(
    view: Option<(RawValue, String)>,
) -> Result<Option<(RawValue, String)>, DescriptorError> {
    let Some((value, path)) = view else {
        return Ok(None);
    };
    Ok(open(value, path, "clip of an attack mode", &["idle"])?.take("idle"))
}

/// One view's entries, each read by `entry` from its value and full path.
fn clip_set<T>(
    set: Option<(RawValue, String)>,
    entry: impl Fn(RawValue, String) -> Result<T, DescriptorError>,
) -> Result<WeaponClipSet<T>, DescriptorError> {
    let Some((value, path)) = set else {
        return Ok(WeaponClipSet::default());
    };
    let actions = WeaponClipAction::ALL.map(WeaponClipAction::key);
    let mut set = open(value, path, "weapon action", &actions)?;
    WeaponClipSet::try_from_entries(|action| {
        set.take(action.key())
            .map(|(value, path)| entry(value, path))
            .transpose()
    })
}

pub(super) fn view_entry(value: RawValue, path: String) -> Result<ViewClipEntry, DescriptorError> {
    let allowed = ["clip", "crossfadeMs", "events"];
    let mut entry = open(value, path, "view clip field", &allowed)?;
    Ok(ViewClipEntry {
        clip: entry.required_name("clip")?,
        crossfade_ms: entry
            .number("crossfadeMs", Range::non_negative())?
            .map(|value| value as f32),
        events: events(&mut entry, view_event)?,
    })
}

pub(super) fn body_entry(value: RawValue, path: String) -> Result<BodyClipEntry, DescriptorError> {
    let mut entry = open(value, path, "body clip field", &["state", "events"])?;
    Ok(BodyClipEntry {
        state: entry.required_name("state")?,
        events: events(&mut entry, body_event)?,
    })
}

/// An entry's events, keyed by the clip mark each one answers. A mark is
/// content, so any non-empty name passes; one the clip lacks warns at load.
fn events<T>(
    entry: &mut Fields,
    event: impl Fn(RawValue, String) -> Result<T, DescriptorError>,
) -> Result<BTreeMap<String, T>, DescriptorError> {
    let Some((value, path)) = entry.take("events") else {
        return Ok(BTreeMap::new());
    };
    let RawValue::Block(block) = value.empty_list_as_block() else {
        return Err(invalid(format!("`{path}` must be an object")));
    };
    block.refuse_inherited(&path)?;
    block
        .fields
        .into_iter()
        .map(|(name, value)| {
            if name.trim().is_empty() {
                return Err(invalid(format!("`{path}` holds an event with no name")));
            }
            let event = event(value, format!("{path}.{name}"))?;
            Ok((name, event))
        })
        .collect()
}

fn view_event(value: RawValue, path: String) -> Result<ViewClipEvent, DescriptorError> {
    let allowed = ["sound", "emits"];
    let mut event = open(value, path.clone(), "view event field", &allowed)?;
    let sound = event.name("sound")?;
    if let Some(key) = &sound {
        validate_sound_key(&event.path_of("sound"), key)?;
    }
    let emits = event.name("emits")?;
    if let Some(name) = &emits
        && name.len() > MAX_DESCRIPTOR_CUE_NAME_BYTES
    {
        return Err(invalid(format!(
            "`{path}.emits` must be at most {MAX_DESCRIPTOR_CUE_NAME_BYTES} UTF-8 bytes"
        )));
    }
    if sound.is_none() && emits.is_none() {
        return Err(invalid(format!("`{path}` needs a `sound` or an `emits`")));
    }
    Ok(ViewClipEvent { sound, emits })
}

fn body_event(value: RawValue, path: String) -> Result<BodyClipEvent, DescriptorError> {
    let mut event = open(value, path, "body event field", &["sound"])?;
    let sound = event.required_name("sound")?;
    validate_sound_key(&event.path_of("sound"), &sound)?;
    Ok(BodyClipEvent { sound })
}
