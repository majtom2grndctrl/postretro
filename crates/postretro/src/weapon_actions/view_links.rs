// What a weapon's first-person entries resolve to on this machine: clips of its own
// viewmodel, and what their events sound and raise.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::collections::{BTreeMap, HashSet};

use postretro_entities::DataRegistry;
use postretro_entities::components::animation::DEFAULT_CROSSFADE_MS;

use super::arms::check_release_spans;
use super::clip_links::{LinkedClip, link_clip, warn_once};
use super::plays::Plays;
use super::quick_view::KnownWeapon;
use super::track::{ActionEntry, FiredEvent, WeaponKey};
use super::weapon_links::{Entries, WeaponLinks};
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
    plays: Plays,
    event: usize,
}

#[derive(Clone, Debug)]
struct ViewLink {
    weapon: String,
    /// `None` for a weapon with no viewmodel, which has no clips to read.
    view: Option<View>,
}

#[derive(Clone, Debug)]
struct View {
    model: String,
    clips: WeaponLinks<ViewClip>,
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
            view: link_view(content, models, weapon, warned),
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
            link.view = link_view(content, models, &link.weapon, warned);
        }
    }

    pub(super) fn clear(&mut self) {
        self.weapons.clear();
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.weapons.is_empty()
    }

    pub(super) fn known(&self, weapon: WeaponKey) -> KnownWeapon {
        fn model(link: &ViewLink) -> Option<&str> {
            Some(&link.view.as_ref()?.model)
        }
        let own = self.weapons.get(&weapon.0).and_then(model);
        let mut links = self.weapons.iter();
        let first = own.and_then(|own| links.find(|(_, link)| model(link) == Some(own)));
        KnownWeapon {
            key: weapon,
            model: first.map(|(&key, _)| WeaponKey(key)),
        }
    }

    /// What the track shows of `plays`, if `weapon` has an entry that resolved.
    pub(super) fn entry(&self, weapon: WeaponKey, plays: Plays) -> Option<ActionEntry<'_>> {
        Some(self.clip(weapon, plays)?.clip.entry())
    }

    /// The mark `fired` passed, to ask what it does.
    pub(super) fn mark(&self, fired: FiredEvent<'_>) -> Option<ViewMark> {
        let (weapon, plays) = (fired.weapon, fired.action);
        let mut events = self.clip(weapon, plays)?.clip.events.iter();
        let event = events.position(|event| event.name == fired.event)?;
        Some(ViewMark {
            weapon,
            plays,
            event,
        })
    }

    /// The sound key `mark` plays.
    pub(super) fn sound(&self, mark: ViewMark) -> Option<&str> {
        let clip = &self.clip(mark.weapon, mark.plays)?.clip;
        let sound = clip.sounds.get(&clip.events.get(mark.event)?.name);
        sound.map(String::as_str)
    }

    /// The reaction `mark` raises.
    pub(super) fn emits(&self, mark: ViewMark) -> Option<&str> {
        let ViewClip { clip, emits } = self.clip(mark.weapon, mark.plays)?;
        let emits = emits.get(&clip.events.get(mark.event)?.name);
        emits.map(String::as_str)
    }

    /// Which of `weapon`'s actions a clip shows while the mode at `mode` is applied.
    pub(super) fn resolved(&self, weapon: WeaponKey, mode: Option<u8>) -> ResolvedClips {
        let has = |plays| self.clip(weapon, plays).is_some();
        ResolvedClips {
            draw: has(Plays::Draw),
            put_away: has(Plays::PutAway),
            reload: has(Plays::Reload),
            idle: has(Plays::Idle(mode)),
        }
    }

    /// Whether the archetype `weapon` has a reload clip that sounds a key `is_loaded`
    /// knows.
    pub(super) fn voices_reload(&self, weapon: &str, is_loaded: impl Fn(&str) -> bool) -> bool {
        let mut links = self.weapons.values();
        let link = links.find(|link| link.weapon == weapon);
        link.and_then(|link| link.view.as_ref()?.clips.get(Plays::Reload))
            .is_some_and(|reload| reload.clip.sounds_with(is_loaded))
    }

    fn clip(&self, weapon: WeaponKey, plays: Plays) -> Option<&ViewClip> {
        self.weapons.get(&weapon.0)?.view.as_ref()?.clips.get(plays)
    }
}

/// Resolve `weapon`'s view entries against the viewmodel it draws, `None` where it draws
/// none. After a reload that is still the one the level loaded, whatever model the new
/// content names.
fn link_view(
    content: &DataRegistry,
    models: &HitZoneStore,
    weapon: &str,
    warned: &mut HashSet<String>,
) -> Option<View> {
    let descriptor = find_descriptor(&content.entities, weapon)?
        .weapon
        .as_ref()?;
    // Spelled as the draw reads it.
    let viewmodel = descriptor.viewmodel.as_deref()?.trim();
    if viewmodel.is_empty() {
        return None;
    }
    let model = models.get_by_name(viewmodel);
    let entries = Entries {
        clips: descriptor.clips.as_ref().map(|clips| &clips.view),
        of_charge: |charge| charge.view.as_ref(),
        of_strike: |strike| strike.view.as_ref(),
        of_mode: |mode| mode.view.as_ref()?.idle.as_ref(),
    };
    let clips = WeaponLinks::of(descriptor, &entries, "view", |entry, what| {
        if model.is_some_and(|model| !model.skinned) {
            warn_once(
                warned,
                format!(
                    "`{weapon}` view clips: viewmodel `{viewmodel}` has no skin for a clip to \
                     move; the entries play nothing"
                ),
            );
            return None;
        }
        let mut warn = |problem: String| {
            let on = format!("on viewmodel `{viewmodel}`");
            warn_once(warned, format!("`{weapon}` {what} {on}: {problem}"));
        };
        let mut clip = link_clip(
            model,
            &entry.clip,
            entry.crossfade_ms.unwrap_or(DEFAULT_CROSSFADE_MS),
            entry.events.keys().map(String::as_str),
            &mut warn,
        )?;
        if let Some(model) = model {
            check_release_spans(model, clip.clip_index, warn);
        }
        let mut emits = BTreeMap::new();
        for (event, does) in &entry.events {
            if let Some(sound) = &does.sound {
                clip.sounds.insert(event.clone(), sound.clone());
            }
            if let Some(reaction) = &does.emits {
                emits.insert(event.clone(), reaction.clone());
            }
        }
        Some(ViewClip { clip, emits })
    });
    Some(View {
        model: viewmodel.to_owned(),
        clips,
    })
}
