// What a weapon's `clips.view` resolves to on this machine: clips of its own
// viewmodel, and what their events sound and raise.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::collections::{BTreeMap, HashSet};
use std::convert::Infallible;

use postretro_entities::DataRegistry;
use postretro_entities::components::animation::DEFAULT_CROSSFADE_MS;
use postretro_foundation::{WeaponClipAction, WeaponClipSet};

use super::arms::check_release_spans;
use super::clip_links::{LinkedClip, link_clip, warn_once};
use super::track::{ActionEntry, FiredEvent, WeaponKey};
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::viewmodel::motion::ResolvedClips;

#[derive(Debug, Clone, PartialEq)]
struct ViewClip {
    clip: LinkedClip,
    /// Reaction name by event name.
    emits: BTreeMap<String, String>,
}

/// One event of a resolved view clip, good for as long as the clips it was read from.
#[derive(Debug, Clone, Copy)]
pub(super) struct ViewMark {
    weapon: WeaponKey,
    action: WeaponClipAction,
    event: usize,
}

#[derive(Clone, Debug)]
struct ViewLink {
    weapon: String,
    clips: WeaponClipSet<ViewClip>,
}

/// View clips by weapon archetype. No wielder has a part in them.
#[derive(Clone, Debug, Default)]
pub(super) struct ViewLinks {
    /// By [`WeaponKey`], in the order the names were met.
    weapons: BTreeMap<u32, ViewLink>,
}

impl ViewLinks {
    /// Resolve `weapon`, unless it is already.
    pub(super) fn link(
        &mut self,
        content: &DataRegistry,
        models: &HitZoneStore,
        key: WeaponKey,
        weapon: &str,
        warned: &mut HashSet<String>,
    ) {
        self.weapons.entry(key.0).or_insert_with(|| ViewLink {
            weapon: weapon.to_owned(),
            clips: link_view(content, models, weapon, warned),
        });
    }

    /// Resolve again every weapon there is.
    pub(super) fn relink(
        &mut self,
        content: &DataRegistry,
        models: &HitZoneStore,
        warned: &mut HashSet<String>,
    ) {
        for link in self.weapons.values_mut() {
            link.clips = link_view(content, models, &link.weapon, warned);
        }
    }

    pub(super) fn clear(&mut self) {
        self.weapons.clear();
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.weapons.is_empty()
    }

    /// What the track shows of `action`, if `weapon` has an entry that resolved.
    pub(super) fn entry(
        &self,
        weapon: WeaponKey,
        action: WeaponClipAction,
    ) -> Option<ActionEntry<'_>> {
        Some(self.clip(weapon, action)?.clip.entry())
    }

    /// The mark `fired` passed, to ask what it does.
    pub(super) fn mark(&self, fired: FiredEvent<'_>) -> Option<ViewMark> {
        let FiredEvent { weapon, action, .. } = fired;
        let mut events = self.clip(weapon, action)?.clip.events.iter();
        let event = events.position(|event| event.name == fired.event)?;
        Some(ViewMark {
            weapon,
            action,
            event,
        })
    }

    /// The sound key `mark` plays.
    pub(super) fn sound(&self, mark: ViewMark) -> Option<&str> {
        let clip = &self.clip(mark.weapon, mark.action)?.clip;
        let sound = clip.sounds.get(&clip.events.get(mark.event)?.name);
        sound.map(String::as_str)
    }

    /// The reaction `mark` raises.
    pub(super) fn emits(&self, mark: ViewMark) -> Option<&str> {
        let ViewClip { clip, emits } = self.clip(mark.weapon, mark.action)?;
        let emits = emits.get(&clip.events.get(mark.event)?.name);
        emits.map(String::as_str)
    }

    /// Which of `weapon`'s actions a clip shows.
    pub(super) fn resolved(&self, weapon: WeaponKey) -> ResolvedClips {
        let has = |action| self.clip(weapon, action).is_some();
        ResolvedClips {
            draw: has(WeaponClipAction::Draw),
            put_away: has(WeaponClipAction::PutAway),
            reload: has(WeaponClipAction::Reload),
            idle: has(WeaponClipAction::Idle),
        }
    }

    /// Whether the archetype `weapon` has a reload clip that sounds a key `is_loaded`
    /// knows.
    pub(super) fn voices_reload(&self, weapon: &str, is_loaded: impl Fn(&str) -> bool) -> bool {
        let mut links = self.weapons.values();
        let link = links.find(|link| link.weapon == weapon);
        link.and_then(|link| link.clips.reload.as_ref())
            .is_some_and(|reload| reload.clip.sounds_with(is_loaded))
    }

    fn clip(&self, weapon: WeaponKey, action: WeaponClipAction) -> Option<&ViewClip> {
        self.weapons.get(&weapon.0)?.clips.get(action)
    }
}

/// Resolve `weapon`'s view entries against the viewmodel it draws. After a reload
/// that is still the one the level loaded, whatever model the new content names.
fn link_view(
    content: &DataRegistry,
    models: &HitZoneStore,
    weapon: &str,
    warned: &mut HashSet<String>,
) -> WeaponClipSet<ViewClip> {
    let descriptor = find_descriptor(&content.entities, weapon);
    let descriptor = descriptor.and_then(|entity| entity.weapon.as_ref());
    let Some((clips, viewmodel)) =
        descriptor.and_then(|weapon| Some((weapon.clips.as_ref()?, weapon.viewmodel.as_deref()?)))
    else {
        return WeaponClipSet::default();
    };
    // Spelled as the draw reads it.
    let viewmodel = viewmodel.trim();
    let model = models.get_by_name(viewmodel);
    let authored = |action| clips.view.get(action).is_some();
    if model.is_some_and(|model| !model.skinned) && WeaponClipAction::ALL.into_iter().any(authored)
    {
        warn_once(
            warned,
            format!(
                "`{weapon}` clips.view: viewmodel `{viewmodel}` has no skin for a clip to move; \
                 the entries play nothing"
            ),
        );
        return WeaponClipSet::default();
    }
    let linked = WeaponClipSet::try_from_entries(|action| {
        let Some(entry) = clips.view.get(action) else {
            return Ok::<_, Infallible>(None);
        };
        let mut warn = |problem: String| {
            let path = format!("clips.view.{}", action.key());
            let on = format!("on viewmodel `{viewmodel}`");
            warn_once(warned, format!("`{weapon}` {path} {on}: {problem}"));
        };
        let clip = link_clip(
            model,
            &entry.clip,
            entry.crossfade_ms.unwrap_or(DEFAULT_CROSSFADE_MS),
            entry.events.keys().map(String::as_str),
            &mut warn,
        );
        if let (Some(model), Some(clip)) = (model, &clip) {
            check_release_spans(model, clip.clip_index, warn);
        }
        Ok(clip.map(|mut clip| {
            let mut emits = BTreeMap::new();
            for (event, does) in &entry.events {
                if let Some(sound) = &does.sound {
                    clip.sounds.insert(event.clone(), sound.clone());
                }
                if let Some(reaction) = &does.emits {
                    emits.insert(event.clone(), reaction.clone());
                }
            }
            ViewClip { clip, emits }
        }))
    });
    match linked {
        Ok(linked) => linked,
        Err(never) => match never {},
    }
}
