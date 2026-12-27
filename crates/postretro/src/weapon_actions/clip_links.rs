// What a weapon's `clips` resolve to on this machine: a clip, a fade and event
// sounds for each action, and the one warning each authoring error gets.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::convert::Infallible;

use postretro_entities::DataRegistry;
use postretro_foundation::{BodyClipEntry, WeaponClipAction, WeaponClipSet};
use postretro_model::clip_events::ClipEvent;

use super::arms::check_arms;
use super::track::{ActionEntry, WeaponKey};
use super::view_links::ViewLinks;
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};

/// A character class, as the wielder of a weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct WielderKey(u32);

/// One action's entry, resolved against the model that plays it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LinkedClip {
    pub(super) clip_index: usize,
    length: f32,
    crossfade_ms: f32,
    /// The clip's events the entry names; no other does anything.
    pub(super) events: Vec<ClipEvent>,
    /// Sound key by event name.
    pub(super) sounds: BTreeMap<String, String>,
}

impl LinkedClip {
    pub(super) fn entry(&self) -> ActionEntry<'_> {
        ActionEntry {
            clip_index: self.clip_index,
            length: self.length,
            crossfade_ms: self.crossfade_ms,
            events: &self.events,
        }
    }

    /// Whether an event of the clip plays a sound whose key `is_loaded` knows.
    pub(super) fn sounds_with(&self, is_loaded: impl Fn(&str) -> bool) -> bool {
        let mut events = self.events.iter();
        events.any(|event| {
            let sound = self.sounds.get(&event.name);
            sound.is_some_and(|sound| is_loaded(sound))
        })
    }
}

/// What `weapon` plays on `wielder`'s body.
#[derive(Clone, Debug)]
struct BodyLink {
    wielder: String,
    weapon: String,
    clips: WeaponClipSet<LinkedClip>,
}

/// Weapon clips by archetype, from this machine's own content. Never read off a
/// weapon entity: a connected client's carries the host's tuning, without clips.
///
/// Each pair of wielder and weapon resolves once. A changed descriptor snapshot
/// resolves them again in [`sync`](Self::sync), and [`clear_level`](Self::clear_level)
/// forgets them with the models they index.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClipLinks {
    /// Entity names to their keys, which outlive a level.
    names: HashMap<String, u32>,
    bodies: BTreeMap<(WielderKey, u32), BodyLink>,
    pub(super) views: ViewLinks,
    /// The errors already warned about this level.
    warned: HashSet<String>,
    generation: Option<u64>,
}

impl ClipLinks {
    /// Follow `content` when its descriptors changed, so a reloaded `clips` block
    /// plays from the next evaluation and a new error in it warns.
    pub(crate) fn sync(&mut self, content: &DataRegistry, models: &HitZoneStore) {
        let generation = content.entity_types_generation();
        if self.generation == Some(generation) {
            return;
        }
        self.generation = Some(generation);
        for link in self.bodies.values_mut() {
            link.clips = link_body(
                content,
                models,
                &link.wielder,
                &link.weapon,
                &mut self.warned,
            );
        }
        self.views.relink(content, models, &mut self.warned);
    }

    /// Resolve every weapon's view, and the bodies of what every player class starts
    /// with, so their errors warn at load, beside those of its arms.
    pub(crate) fn check_loadouts(&mut self, content: &DataRegistry, models: &HitZoneStore) {
        self.sync(content, models);
        check_arms(content, models, &mut self.warned);
        for entity in content.entities.iter().filter(|it| it.weapon.is_some()) {
            if let Some(name) = &entity.canonical_name {
                self.view(content, models, name);
            }
        }
        for player in content
            .entities
            .iter()
            .filter(|entity| entity.movement.is_some() && entity.mesh.is_some())
        {
            let (Some(name), Some(inventory)) = (&player.canonical_name, &player.inventory) else {
                continue;
            };
            for weapon in &inventory.loadout {
                self.body(content, models, name, weapon);
            }
        }
    }

    /// The keys `weapon` plays on `wielder`'s body under. The first call for a pair
    /// resolves it, and warns; a later one allocates nothing.
    pub(crate) fn body(
        &mut self,
        content: &DataRegistry,
        models: &HitZoneStore,
        wielder: &str,
        weapon: &str,
    ) -> (WielderKey, WeaponKey) {
        let wielder_key = WielderKey(self.name(wielder));
        let weapon_key = self.name(weapon);
        if let Entry::Vacant(entry) = self.bodies.entry((wielder_key, weapon_key)) {
            entry.insert(BodyLink {
                wielder: wielder.to_owned(),
                weapon: weapon.to_owned(),
                clips: link_body(content, models, wielder, weapon, &mut self.warned),
            });
        }
        (wielder_key, WeaponKey(weapon_key))
    }

    /// The key `weapon` plays in its wielder's own view under. The first call for a
    /// weapon resolves it, and warns; a later one allocates nothing.
    pub(crate) fn view(
        &mut self,
        content: &DataRegistry,
        models: &HitZoneStore,
        weapon: &str,
    ) -> WeaponKey {
        let key = WeaponKey(self.name(weapon));
        let warned = &mut self.warned;
        self.views.link(content, models, key, weapon, warned);
        key
    }

    /// What the track shows of `action` on `wielder`'s body, if the pair resolved
    /// and has an entry for it.
    pub(crate) fn body_entry(
        &self,
        wielder: WielderKey,
        weapon: WeaponKey,
        action: WeaponClipAction,
    ) -> Option<ActionEntry<'_>> {
        let clip = self.body_clip(wielder, weapon, action)?;
        Some(clip.entry())
    }

    /// The sound key a body event of `action` plays. The local body is silent to its
    /// own player, so only another pawn's asks.
    pub(crate) fn body_sound(
        &self,
        wielder: WielderKey,
        weapon: WeaponKey,
        action: WeaponClipAction,
        event: &str,
    ) -> Option<&str> {
        let clip = self.body_clip(wielder, weapon, action)?;
        clip.sounds.get(event).map(String::as_str)
    }

    /// Whether a body event of `weapon`'s reload sounds here, and so stands in for the
    /// weapon's own reload sounds. An event its clip lacks does not, nor a key that
    /// `is_loaded` does not know.
    pub(super) fn reload_sounds_on_body(
        &self,
        wielder: WielderKey,
        weapon: WeaponKey,
        is_loaded: impl Fn(&str) -> bool,
    ) -> bool {
        self.body_clip(wielder, weapon, WeaponClipAction::Reload)
            .is_some_and(|clip| clip.sounds_with(is_loaded))
    }

    /// Forget every resolved clip and every warning given: the models go with the
    /// level.
    pub(crate) fn clear_level(&mut self) {
        self.bodies.clear();
        self.views.clear();
        self.warned.clear();
        self.generation = None;
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.bodies.is_empty() && self.views.is_empty() && self.warned.is_empty()
    }

    fn body_clip(
        &self,
        wielder: WielderKey,
        weapon: WeaponKey,
        action: WeaponClipAction,
    ) -> Option<&LinkedClip> {
        self.bodies.get(&(wielder, weapon.0))?.clips.get(action)
    }

    fn name(&mut self, name: &str) -> u32 {
        if let Some(&key) = self.names.get(name) {
            return key;
        }
        let key = self.names.len() as u32;
        self.names.insert(name.to_owned(), key);
        key
    }
}

/// Resolve `weapon`'s body entries against the states `wielder` declares. Those are
/// the live pawn's too: a reload holds back `mesh` edits until the next level.
fn link_body(
    content: &DataRegistry,
    models: &HitZoneStore,
    wielder: &str,
    weapon: &str,
    warned: &mut HashSet<String>,
) -> WeaponClipSet<LinkedClip> {
    let clips = find_descriptor(&content.entities, weapon)
        .and_then(|entity| entity.weapon.as_ref())
        .and_then(|weapon| weapon.clips.as_ref());
    let mesh = find_descriptor(&content.entities, wielder).and_then(|entity| entity.mesh.as_ref());
    let (Some(clips), Some(mesh)) = (clips, mesh) else {
        return WeaponClipSet::default();
    };
    let model = models.get_by_name(&mesh.model);
    let linked = WeaponClipSet::try_from_entries(|action| {
        let Some(BodyClipEntry { state, events }) = clips.body.get(action) else {
            return Ok::<_, Infallible>(None);
        };
        let path = format!("clips.body.{}", action.key());
        let mut warn = |problem: String| {
            warn_once(
                warned,
                format!("`{weapon}` {path} on entity `{wielder}`: {problem}"),
            );
        };
        let Some(declared) = mesh.animations.get(state) else {
            warn(format!(
                "it declares no animation state `{state}`; the entry plays nothing"
            ));
            return Ok(None);
        };
        let mut clip = link_clip(
            model,
            &declared.clip,
            declared.crossfade_ms,
            events.keys().map(String::as_str),
            |problem| warn(format!("state `{state}`: {problem}")),
        );
        if let Some(clip) = &mut clip {
            clip.sounds = events
                .iter()
                .map(|(name, event)| (name.clone(), event.sound.clone()))
                .collect();
        }
        Ok(clip)
    });
    match linked {
        Ok(linked) => linked,
        Err(never) => match never {},
    }
}

/// Find clip `name` and those of its events that `events` names, passing `warn`
/// each one that is missing.
pub(super) fn link_clip<'e>(
    model: Option<&ModelHitZones>,
    name: &str,
    crossfade_ms: f32,
    events: impl Iterator<Item = &'e str> + Clone,
    mut warn: impl FnMut(String),
) -> Option<LinkedClip> {
    let found = model.and_then(|model| {
        let mut clips = model.clips.iter().enumerate();
        clips.find(|(_, clip)| clip.name == name)
    });
    let Some((clip_index, clip)) = found else {
        warn(format!(
            "the model has no clip `{name}`; the entry plays nothing"
        ));
        return None;
    };
    for event in events.clone() {
        if !clip.events.iter().any(|marked| marked.name == event) {
            warn(format!(
                "clip `{name}` has no event `{event}`; the event does nothing"
            ));
        }
    }
    let named = |marked: &&ClipEvent| events.clone().any(|event| event == marked.name);
    Some(LinkedClip {
        clip_index,
        length: clip.duration,
        crossfade_ms,
        events: clip.events.iter().filter(named).cloned().collect(),
        sounds: BTreeMap::new(),
    })
}

/// The message names everything the error depends on, so it is its own key: the
/// same error stays quiet through a reload, and another one there warns.
pub(super) fn warn_once(warned: &mut HashSet<String>, message: String) {
    if !warned.contains(&message) {
        log::warn!("[Weapon clips] {message}");
        warned.insert(message);
    }
}

#[cfg(test)]
#[path = "clip_links_tests.rs"]
mod tests;
