// Authored weapon clips: which clip of the weapon's viewmodel, and which state
// of the wielder's body, each weapon action plays.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What a weapon is doing, as far as its clips are concerned. The weapon's
/// state picks it, for both views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WeaponClipAction {
    Idle,
    Fire,
    Reload,
    Draw,
    PutAway,
}

impl WeaponClipAction {
    pub const ALL: [Self; 5] = [
        Self::Idle,
        Self::Fire,
        Self::Reload,
        Self::Draw,
        Self::PutAway,
    ];

    /// The authored key of this action in `clips.view` and `clips.body`.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Fire => "fire",
            Self::Reload => "reload",
            Self::Draw => "draw",
            Self::PutAway => "putAway",
        }
    }
}

/// A weapon's `clips` block. Presentation only: each peer resolves it from its
/// own content by weapon archetype, and the tuning payload never carries it.
///
/// Script content passes the shared raw-value validator before it becomes this
/// type, so every name below is non-empty for a parsed block.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WeaponClips {
    /// Clips of the weapon's own viewmodel, drawn for its local wielder.
    #[serde(default)]
    pub view: WeaponClipSet<ViewClipEntry>,
    /// States of the wielder's `mesh.animations`, drawn on its body.
    #[serde(default)]
    pub body: WeaponClipSet<BodyClipEntry>,
}

/// The pose a weapon rests in while an attack mode is applied, in place of its own
/// `clips` idle. Presentation only, like [`WeaponClips`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttackModeClips {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ModePose<ViewClipEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<ModePose<BodyClipEntry>>,
}

/// One view's pose of a mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModePose<T> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle: Option<T>,
}

/// At most one entry per action. An absent one has no clip for that action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WeaponClipSet<T> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fire: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reload: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draw: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub put_away: Option<T>,
}

/// By hand, because a derive would ask `T` for a default it does not need.
impl<T> Default for WeaponClipSet<T> {
    fn default() -> Self {
        Self {
            idle: None,
            fire: None,
            reload: None,
            draw: None,
            put_away: None,
        }
    }
}

impl<T> WeaponClipSet<T> {
    pub fn get(&self, action: WeaponClipAction) -> Option<&T> {
        match action {
            WeaponClipAction::Idle => self.idle.as_ref(),
            WeaponClipAction::Fire => self.fire.as_ref(),
            WeaponClipAction::Reload => self.reload.as_ref(),
            WeaponClipAction::Draw => self.draw.as_ref(),
            WeaponClipAction::PutAway => self.put_away.as_ref(),
        }
    }

    /// Read each action's entry through `entry`, stopping at the first error.
    pub fn try_from_entries<E>(
        mut entry: impl FnMut(WeaponClipAction) -> Result<Option<T>, E>,
    ) -> Result<Self, E> {
        Ok(Self {
            idle: entry(WeaponClipAction::Idle)?,
            fire: entry(WeaponClipAction::Fire)?,
            reload: entry(WeaponClipAction::Reload)?,
            draw: entry(WeaponClipAction::Draw)?,
            put_away: entry(WeaponClipAction::PutAway)?,
        })
    }
}

/// One action's clip in the weapon's own viewmodel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ViewClipEntry {
    pub clip: String,
    /// Fade into this entry. `None` takes the animation-state default
    /// (`DEFAULT_CROSSFADE_MS`), which the consumer resolves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossfade_ms: Option<f32>,
    /// What each of the clip's events does, by event name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, ViewClipEvent>,
}

/// What a view clip's event does. A parsed one sets at least one field.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ViewClipEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// A named reaction, presented on this player's machine alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emits: Option<String>,
}

/// One action's animation state on the wielder's body. The state owns its clip
/// and fade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BodyClipEntry {
    pub state: String,
    /// What each of the clip's events does, by event name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, BodyClipEvent>,
}

/// What a body clip's event does. It names no reaction: a clip mark's reaction
/// acts on the watching player's own screen and controller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BodyClipEvent {
    pub sound: String,
}
