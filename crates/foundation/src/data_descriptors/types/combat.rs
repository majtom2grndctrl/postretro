// Data-context descriptors: weapon/health/ai descriptors.
// See: context/lib/scripting.md

mod attack_mode;
mod glow;
mod health;
mod projectile_attack;
mod projectile_validation;
mod weapon_speed;
mod weapon_validation;

pub use attack_mode::{
    AttackModeDescriptor, AttackModeRoute, MAX_ATTACK_MODES, MAX_MODE_SWITCH_MS,
};
pub use health::{AuthoredHandle, DefenseLayerEntry, HealthDescriptor, HitboxDescriptor};
pub use projectile_attack::ResolvedProjectileMode;
pub use weapon_speed::{WEAPON_SPEED_RANGE, WeaponSpeedDescriptor};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::data_descriptors::types::light::FalloffKind;
use crate::data_descriptors::types::weapon_resource::{CellResource, HeatResource};
use crate::data_descriptors::{
    DescriptorError, GlowDescriptor, KnockbackDescriptor, SplashKnockbackDescriptor,
    ViewmodelMotionDescriptor, WeaponClips, WeaponGlowDescriptor, WeaponImpactBlock,
    is_portable_content_relative_asset_path, validate_ascii_identifier, validate_sound_key,
};

/// The longest a weapon's lower or raise may take, authored or declared.
pub const MAX_EQUIP_MS: u32 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResolutionMode {
    Hitscan,
    Projectile,
}

/// Descriptor-owned tuning for a straight-line direct-impact projectile.
///
/// This stays in the foundation descriptor because it is pure authored data;
/// the entities crate materializes the flight state and the game layer owns the
/// collision and damage resolution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectileDescriptor {
    /// Straight-line launch speed in metres per second.
    pub speed: f32,
    /// Swept-sphere radius in metres.
    pub radius: f32,
    /// Maximum flight time in milliseconds. Weapon range remains a second cap.
    #[serde(rename = "lifetimeMs")]
    pub lifetime_ms: f32,
    pub visual: ProjectileVisual,
    /// Whether this projectile can ghost through an armed ghost link, whoever
    /// fired it. Each peer reads it from its own descriptor, so it never rides
    /// the tuning payload and is serialized only when set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ghost: bool,
}

/// Descriptor-owned radial damage tuning composed onto a projectile impact.
///
/// This remains a peer of [`ProjectileDescriptor`] so future resolution modes
/// can reuse the authoring shape without nesting blast tuning into travel data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplashDescriptor {
    /// Radius of the blast sphere in metres.
    pub radius: f32,
    /// Fraction of base damage applied at the blast edge.
    #[serde(default)]
    pub min_fraction: f32,
    /// Whether the firing pawn is eligible for its own blast.
    #[serde(default = "default_splash_self_damage")]
    pub self_damage: bool,
    /// Optional blast impulse, independent of damage and self-damage eligibility.
    #[serde(default)]
    pub knockback: Option<SplashKnockbackDescriptor>,
}

const fn default_splash_self_damage() -> bool {
    true
}

/// Presentation attached to a projectile at spawn. It is descriptor data only:
/// rendering never decides whether the projectile hits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectileVisual {
    pub body: ProjectileBodyVisual,
    #[serde(default)]
    pub trail: Option<ProjectileTrailVisual>,
    /// Optional dynamic point light materialized with the projectile body.
    /// Descriptor content is shared between peers; this is never a wire field.
    #[serde(default)]
    pub light: Option<ProjectileLight>,
    /// Optional stationary light flash spawned when the projectile contacts a
    /// surface or target. This is shared descriptor content, never a wire field.
    #[serde(default)]
    pub impact_light: Option<ProjectileImpactLight>,
}

/// Descriptor-owned dynamic point light attached to a travelling projectile.
/// The point shape is fixed by the projectile presentation path; only its
/// radiance and attenuation are author-configurable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectileLight {
    /// Linear RGB colour, each channel in `[0, 1]`. Multiplied by `intensity`
    /// to produce the radiance cast on nearby surfaces.
    pub color: [f32; 3],
    /// Linear multiplier on `color`. Under the default `Linear` falloff the
    /// near-field radiance is roughly `color_channel * intensity` (bounded); a
    /// surface blooms once that exceeds the 1.0 bloom threshold.
    pub intensity: f32,
    /// Distance in metres over which the light attenuates to zero.
    pub falloff_range: f32,
    /// Distance-attenuation model. Defaults to [`FalloffKind::Linear`].
    #[serde(default = "default_projectile_light_falloff_model")]
    pub falloff_model: FalloffKind,
    /// Multiply `intensity` by the strength the body's glow presents each
    /// frame. Legal only beside a `model` body with a glow. Each peer reads it
    /// from its own descriptor, so it is never serialized.
    #[serde(skip)]
    pub follow_glow: bool,
}

/// Descriptor-owned transient point light spawned at a projectile contact.
/// A peak radius turns the fade into an expanding shockwave; omitting it keeps
/// the authored radius static for the whole flash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectileImpactLight {
    /// Linear RGB colour, each channel in `[0, 1]`. Multiplied by `intensity`
    /// to produce the radiance cast on nearby surfaces.
    pub color: [f32; 3],
    /// Linear multiplier on `color`. A surface blooms once the resulting
    /// near-field radiance exceeds the 1.0 bloom threshold.
    pub intensity: f32,
    /// Starting distance in metres over which the flash attenuates to zero.
    pub radius: f32,
    /// Optional final attenuation distance in metres; when present it must be
    /// `>= radius` and the flash expands from `radius` to it while fading.
    #[serde(default)]
    pub peak_radius: Option<f32>,
    /// Fade duration in milliseconds.
    pub fade_ms: f32,
}

const fn default_projectile_light_falloff_model() -> FalloffKind {
    FalloffKind::Linear
}

/// The projectile's visible body. A mesh body is rigid; no animation state is
/// attached to a travelling projectile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProjectileBodyVisual {
    Sprite {
        sprite: String,
        #[serde(default = "default_projectile_sprite_size")]
        size: f32,
        #[serde(default = "default_projectile_sprite_opacity")]
        opacity: f32,
        #[serde(default)]
        rotation: f32,
        #[serde(default = "default_projectile_sprite_tint")]
        tint: [f32; 3],
        /// Additive self-lit strength for this sprite collection. Zero keeps
        /// the billboard output on its existing scene-lit path.
        #[serde(default)]
        emissive: f32,
        /// Uniform hold duration for each numbered collection frame. Omission
        /// keeps the body pinned to frame zero, even for a multi-frame source.
        #[serde(default, rename = "frameDurationMs")]
        frame_duration_ms: Option<f32>,
    },
    Model {
        model: String,
        /// What the model's glowing materials do. Each peer reads it from its
        /// own descriptor, so it is never serialized.
        #[serde(skip)]
        glow: Option<GlowDescriptor>,
    },
}

/// Optional descriptor-owned billboard-emitter trail. Defaults make the short
/// form `{ sprite: "sprites/trail.png" }` useful while retaining the existing
/// emitter component's complete presentation controls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectileTrailVisual {
    pub sprite: String,
    #[serde(default = "default_projectile_trail_rate")]
    pub rate: f32,
    #[serde(default = "default_projectile_trail_lifetime")]
    pub lifetime: f32,
    #[serde(default)]
    pub burst: Option<u32>,
    #[serde(default)]
    pub spread: f32,
    #[serde(default)]
    pub velocity: [f32; 3],
    #[serde(default)]
    pub buoyancy: f32,
    #[serde(default)]
    pub drag: f32,
    #[serde(default = "default_projectile_trail_size_curve")]
    pub size_over_lifetime: Vec<f32>,
    #[serde(default = "default_projectile_trail_opacity_curve")]
    pub opacity_over_lifetime: Vec<f32>,
    #[serde(default = "default_projectile_sprite_tint")]
    pub color: [f32; 3],
    #[serde(default)]
    pub spin_rate: f32,
    #[serde(default)]
    pub spin_animation: Option<ProjectileTrailSpinAnimation>,
}

/// Optional spin-rate tween for a projectile trail emitter. Projectile
/// descriptors use camelCase authoring while the stored emitter component uses
/// the equivalent engine-side shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectileTrailSpinAnimation {
    pub duration: f32,
    pub rate_curve: Vec<f32>,
}

const fn default_projectile_sprite_size() -> f32 {
    0.35
}

const fn default_projectile_sprite_opacity() -> f32 {
    1.0
}

const fn default_projectile_sprite_tint() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

const fn default_projectile_trail_rate() -> f32 {
    30.0
}

const fn default_projectile_trail_lifetime() -> f32 {
    0.4
}

fn default_projectile_trail_size_curve() -> Vec<f32> {
    vec![0.2, 0.12, 0.0]
}

fn default_projectile_trail_opacity_curve() -> Vec<f32> {
    vec![0.8, 0.45, 0.0]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReloadStyle {
    Magazine,
    PerShell,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WeaponResource {
    Ammo(AmmoResource),
    Heat(HeatResource),
    Cell(CellResource),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmmoResource {
    #[serde(rename = "type")]
    pub ammo_type: String,
    pub magazine: u32,
    #[serde(default = "default_cost_per_shot", rename = "costPerShot")]
    pub cost_per_shot: u32,
    pub reserve: u32,
    #[serde(default = "default_reload_ms", rename = "reloadMs")]
    pub reload_ms: u32,
    #[serde(default = "default_reload_style", rename = "reloadStyle")]
    pub reload_style: ReloadStyle,
}

const fn default_cost_per_shot() -> u32 {
    1
}

const fn default_reload_ms() -> u32 {
    1000
}

const fn default_reload_style() -> ReloadStyle {
    ReloadStyle::Magazine
}

/// Hard upper bound for authored weapon pellets per shell.
pub const MAX_PELLET_COUNT: u32 = 32;

const fn default_pellet_count() -> u32 {
    1
}

/// Lowering duration of a weapon that authors none, for every wielder.
pub const DEFAULT_LOWER_MS: u32 = 150;

/// Raising duration of a weapon that authors none, for every wielder.
pub const DEFAULT_RAISE_MS: u32 = 200;

const fn default_lower_ms() -> u32 {
    DEFAULT_LOWER_MS
}

const fn default_raise_ms() -> u32 {
    DEFAULT_RAISE_MS
}

/// Authored first-person placement relative to the camera's screen center.
///
/// The labels stay author-facing: the render seam maps `right`, `up`, and
/// `forward` to camera-space +X, +Y, and -Z respectively.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WeaponPlacementDescriptor {
    #[serde(default, rename = "positionFromCenter")]
    pub offset: PlacementOffset,
    #[serde(default)]
    pub rotation: PlacementRotation,
}

/// First-person position offset in metres from the screen center.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlacementOffset {
    #[serde(default)]
    pub right: f32,
    #[serde(default)]
    pub up: f32,
    #[serde(default)]
    pub forward: f32,
}

/// First-person orientation offset in degrees about the camera origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlacementRotation {
    #[serde(default)]
    pub yaw: f32,
    #[serde(default)]
    pub pitch: f32,
    #[serde(default)]
    pub roll: f32,
}

/// `[right, up, forward]` metres and `[yaw, pitch, roll]` degrees to camera
/// space. The one place the authored signs and rotation order live, so a
/// placement and a motion delta on top of it always agree.
pub(super) fn author_axes_to_camera_space(
    [right, up, forward]: [f32; 3],
    [yaw, pitch, roll]: [f32; 3],
) -> (Vec3, Quat) {
    let offset = Vec3::new(right, up, -forward);
    let rotation = Quat::from_rotation_y(yaw.to_radians())
        * Quat::from_rotation_x(pitch.to_radians())
        * Quat::from_rotation_z(roll.to_radians());
    (offset, rotation)
}

impl WeaponPlacementDescriptor {
    /// Convert author-facing placement into the viewmodel camera-space frame.
    /// Camera space is right-handed with -Z forward, matching the renderer.
    pub fn camera_space(&self) -> (Vec3, Quat) {
        let PlacementOffset { right, up, forward } = self.offset;
        let PlacementRotation { yaw, pitch, roll } = self.rotation;
        author_axes_to_camera_space([right, up, forward], [yaw, pitch, roll])
    }

    pub fn validate(&self) -> Result<(), DescriptorError> {
        for (field, value) in [
            ("positionFromCenter.right", self.offset.right),
            ("positionFromCenter.up", self.offset.up),
            ("positionFromCenter.forward", self.offset.forward),
            ("rotation.yaw", self.rotation.yaw),
            ("rotation.pitch", self.rotation.pitch),
            ("rotation.roll", self.rotation.roll),
        ] {
            if !value.is_finite() {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`components.weapon.placement.{field}` must be a finite value, got {value}"
                    ),
                });
            }
        }
        Ok(())
    }
}

/// The historical unauthored first-person weapon placement, expressed through
/// the same descriptor shape as authored content. Keeping this below sim and
/// netcode makes both authority paths resolve an omitted placement identically.
pub const LEGACY_WEAPON_PLACEMENT: WeaponPlacementDescriptor = WeaponPlacementDescriptor {
    offset: PlacementOffset {
        right: 0.32,
        up: -0.28,
        forward: 0.62,
    },
    rotation: PlacementRotation {
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
    },
};

/// Resolve authored first-person placement by whole descriptor.
///
/// Future character and per-instance tiers are parameters now so their future
/// storage homes cannot change the stable precedence chain.
pub fn resolve_weapon_placement(
    mod_default: Option<&WeaponPlacementDescriptor>,
    character: Option<&WeaponPlacementDescriptor>,
    weapon: Option<&WeaponPlacementDescriptor>,
    instance: Option<&WeaponPlacementDescriptor>,
) -> WeaponPlacementDescriptor {
    instance
        .or(weapon)
        .or(character)
        .or(mod_default)
        .cloned()
        .unwrap_or_else(|| LEGACY_WEAPON_PLACEMENT.clone())
}

/// Authored weapon component preset. This is descriptor-owned tuning data:
/// maps do not override these params, and the runtime materializes a separate
/// wieldable instance entity from the descriptor at player spawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WeaponDescriptor {
    pub damage: f32,
    /// Optional direct-hit impulse, independent of damage.
    #[serde(default)]
    pub knockback: Option<KnockbackDescriptor>,
    #[serde(default = "default_pellet_count")]
    pub pellet_count: u32,
    #[serde(default)]
    pub spread_degrees: f32,
    #[serde(default)]
    pub bloom_per_shot_degrees: f32,
    #[serde(default)]
    pub bloom_max_degrees: f32,
    #[serde(default)]
    pub bloom_decay_degrees_per_second: f32,
    #[serde(default)]
    pub bloom_decay_delay_ms: f32,
    #[serde(default)]
    pub movement_spread_degrees: f32,
    #[serde(default)]
    pub spread_vertical_bias: f32,
    pub range: f32,
    pub primary: crate::WeaponActivationDescriptor,
    #[serde(default)]
    pub secondary: Option<crate::WeaponActivationDescriptor>,
    /// An alt-fire selection route in place of `secondary`
    /// (`attackMode.cycle()`, `attackMode.select(mode)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_route: Option<AttackModeRoute>,
    pub resolution: ResolutionMode,
    /// Required when `resolution` is `Projectile`; omitted by all other
    /// resolution modes so existing hitscan descriptors remain unchanged.
    #[serde(default)]
    pub projectile: Option<ProjectileDescriptor>,
    /// Optional radial damage applied at a projectile impact point.
    #[serde(default)]
    pub splash: Option<SplashDescriptor>,
    #[serde(default, rename = "creditSource")]
    pub credit_source: Option<String>,
    /// The damage type every hit this weapon deals carries: hitscan,
    /// projectiles and splash. Absent, the mod's default type, if any.
    #[serde(default)]
    pub damage_type: Option<crate::AuthoredHandle>,
    /// Optional content-relative model rendered by the first-person viewmodel pass.
    /// Uses forward slashes and may not be absolute or contain parent traversal.
    #[serde(default)]
    pub viewmodel: Option<String>,
    /// Optional presentation-only sound keys, played on this weapon's events
    /// whoever wields it (`audio.md` §4). Never replicated.
    #[serde(default)]
    pub sounds: Option<WeaponSounds>,
    /// Optional per-weapon first-person placement. Whole-value resolution is
    /// per-instance (future), per-weapon, character (future), mod default, then
    /// the legacy `BASE_OFFSET` with zero rotation. v1 supplies `None` for the
    /// future character and per-instance tiers.
    #[serde(default)]
    pub placement: Option<WeaponPlacementDescriptor>,
    /// Optional first-person motion profile. Unlike placement it resolves per
    /// group and stays local: each peer reads it from its own content, and the
    /// tuning payload never carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewmodel_motion: Option<ViewmodelMotionDescriptor>,
    /// Optional clips per weapon action, for the first-person view and for the
    /// wielder's body. Local like `viewmodel_motion`: the tuning payload never
    /// carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clips: Option<WeaponClips>,
    /// What the weapon model's glowing materials do, held, mounted or lying in
    /// the world. Each peer reads it from its own descriptor, so it is never
    /// serialized; the script readers set it after deserializing the rest.
    #[serde(skip)]
    pub glow: Option<WeaponGlowDescriptor>,
    /// What the weapon does to the effect its target throws, on every contact
    /// it makes. Local and never serialized, like `glow`.
    #[serde(skip)]
    pub impact: Option<WeaponImpactBlock>,
    /// Optional model-local projectile origin in metres. This composes through
    /// the resolved steady first-person placement at fire time.
    #[serde(default)]
    pub muzzle_offset: Option<[f32; 3]>,
    #[serde(default)]
    pub resource: Option<WeaponResource>,
    /// Lowering duration when this weapon leaves the hand, at most
    /// [`MAX_EQUIP_MS`]. A baseline: the wielder's weapon speed divides it. Zero
    /// repoints within the select tick.
    #[serde(default = "default_lower_ms", rename = "lowerMs")]
    pub lower_ms: u32,
    /// Raising duration when this weapon enters the hand, a baseline like
    /// `lower_ms` with the same bound. Zero is ready on the next tick.
    #[serde(default = "default_raise_ms", rename = "raiseMs")]
    pub raise_ms: u32,
    /// Optional override of the mod-global reload-interrupt policy. Resolution
    /// belongs to the commit gate, so the component retains this unresolved.
    #[serde(default, rename = "blockDuringReload")]
    pub block_during_reload: Option<bool>,
    /// Attack modes this weapon offers, in index order; empty offers none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<AttackModeDescriptor>,
    /// The mode a fresh instance starts in; the first listed when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_mode: Option<String>,
    /// Hold on new starts after an applied selection, beside recovery.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub mode_switch_ms: u32,
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// Separates a weapon's canonical name from the mode whose own projectile a
/// presentation shows (`<weapon>#<mode>`). Outside both the canonical-name and
/// the mode-name alphabets, so the split is unambiguous.
pub const PROJECTILE_MODE_SEPARATOR: char = '#';

/// The descriptor name a projectile's presentation resolves: the weapon's
/// canonical name, naming the mode when the projectile is that mode's own.
pub fn projectile_presentation_name(weapon: &str, mode: Option<&str>) -> String {
    match mode {
        Some(mode) => format!("{weapon}{PROJECTILE_MODE_SEPARATOR}{mode}"),
        None => weapon.to_string(),
    }
}

/// Inverse of [`projectile_presentation_name`]: the weapon's canonical name
/// and the mode, if one is named.
pub fn split_projectile_presentation_name(name: &str) -> (&str, Option<&str>) {
    match name.split_once(PROJECTILE_MODE_SEPARATOR) {
        Some((weapon, mode)) => (weapon, Some(mode)),
        None => (name, None),
    }
}

impl WeaponDescriptor {
    /// The projectile a presentation naming `mode` shows: that listed mode's
    /// own, else the weapon's. A mode this weapon no longer lists, or one that
    /// sets no projectile, shows none rather than the weapon's.
    pub fn projectile_for_mode(&self, mode: Option<&str>) -> Option<&ProjectileDescriptor> {
        match mode {
            Some(name) => self
                .modes
                .iter()
                .find(|listed| listed.name == name)?
                .projectile
                .as_ref(),
            None => self.projectile.as_ref(),
        }
    }

    /// Every projectile this weapon or one of its modes can fly, with the
    /// presentation name each resolves under.
    pub fn presentation_projectiles<'a>(
        &'a self,
        weapon: &'a str,
    ) -> impl Iterator<Item = (String, &'a ProjectileDescriptor)> + 'a {
        self.projectile
            .iter()
            .map(move |projectile| (weapon.to_string(), projectile))
            .chain(self.modes.iter().filter_map(move |mode| {
                mode.projectile.as_ref().map(|projectile| {
                    (
                        projectile_presentation_name(weapon, Some(&mode.name)),
                        projectile,
                    )
                })
            }))
    }

    /// Index of the mode a fresh instance starts in, or `None` without modes.
    pub fn default_mode_index(&self) -> Option<u8> {
        if self.modes.is_empty() {
            return None;
        }
        let index = self
            .default_mode
            .as_deref()
            .and_then(|name| self.modes.iter().position(|mode| mode.name == name))
            .unwrap_or(0);
        Some(index as u8)
    }

    /// Index of the listed mode named `name`.
    pub fn mode_index(&self, name: &str) -> Option<u8> {
        self.modes
            .iter()
            .position(|mode| mode.name == name)
            .map(|index| index as u8)
    }
}

/// Sound keys for a weapon's events. Every field is optional; an absent one
/// plays nothing. Unknown keys are rejected so a misspelled event is loud.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WeaponSounds {
    /// Played at the firing pawn on `activate`.
    #[serde(default)]
    pub fire: Option<String>,
    /// Played at the firing pawn on `dry_fire`.
    #[serde(default)]
    pub dry_fire: Option<String>,
    /// Played once per shot per tick, at the contact nearest the listener.
    #[serde(default)]
    pub impact: Option<String>,
    #[serde(default)]
    pub reload_start: Option<String>,
    /// Played per shell of a per-shell reload.
    #[serde(default)]
    pub reload_shell: Option<String>,
    #[serde(default)]
    pub reload_complete: Option<String>,
    /// Played at the firing pawn on `overheat`, once per latch.
    #[serde(default)]
    pub overheat: Option<String>,
    /// Played for the owner, at its pawn, once per applied attack-mode change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode_select: Option<String>,
}

impl WeaponSounds {
    /// Every key named, with its authored field name.
    pub fn keys(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("fire", self.fire.as_deref()),
            ("dryFire", self.dry_fire.as_deref()),
            ("impact", self.impact.as_deref()),
            ("reloadStart", self.reload_start.as_deref()),
            ("reloadShell", self.reload_shell.as_deref()),
            ("reloadComplete", self.reload_complete.as_deref()),
            ("overheat", self.overheat.as_deref()),
            ("modeSelect", self.mode_select.as_deref()),
        ]
        .into_iter()
        .filter_map(|(field, key)| key.map(|key| (field, key)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TouchMode {
    Auto,
    Press,
}

const fn default_touch_mode() -> TouchMode {
    TouchMode::Auto
}

const fn default_touch_radius() -> f32 {
    40.0
}

/// Authored touch interaction preset for a world-placeable descriptor.
/// Both fields are descriptor-owned gameplay tuning; maps provide placement,
/// never interaction tuning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TouchableDescriptor {
    #[serde(default = "default_touch_mode")]
    pub mode: TouchMode,
    #[serde(default = "default_touch_radius")]
    pub radius: f32,
}

impl TouchableDescriptor {
    pub fn validate(self) -> Result<Self, DescriptorError> {
        if !self.radius.is_finite() || self.radius <= 0.0 {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`components.touchable.radius` must be a finite value > 0.0, got {}",
                    self.radius
                ),
            });
        }
        Ok(self)
    }
}

fn validate_credit_source(value: &str) -> Result<(), DescriptorError> {
    validate_ascii_identifier("components.weapon.creditSource", value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weapon_descriptor(credit_source: Option<&str>) -> WeaponDescriptor {
        WeaponDescriptor {
            secondary_route: None,
            sounds: None,
            knockback: None,
            damage: 10.0,
            pellet_count: 1,
            spread_degrees: 0.0,
            bloom_per_shot_degrees: 0.0,
            bloom_max_degrees: 0.0,
            bloom_decay_degrees_per_second: 0.0,
            bloom_decay_delay_ms: 0.0,
            movement_spread_degrees: 0.0,
            spread_vertical_bias: 0.0,
            range: 64.0,
            primary: crate::WeaponActivationDescriptor::single(
                crate::ActivationTrigger::Press,
                180.0,
            ),
            secondary: None,
            resolution: ResolutionMode::Hitscan,
            projectile: None,
            splash: None,
            credit_source: credit_source.map(str::to_string),
            viewmodel: None,
            placement: None,
            viewmodel_motion: None,
            clips: None,
            glow: None,
            impact: None,
            muzzle_offset: None,
            resource: None,
            lower_ms: 0,
            raise_ms: 0,
            block_during_reload: None,
            damage_type: None,
            modes: Vec::new(),
            default_mode: None,
            mode_switch_ms: 0,
        }
    }

    fn projectile_descriptor() -> ProjectileDescriptor {
        ProjectileDescriptor {
            ghost: false,
            speed: 24.0,
            radius: 0.1,
            lifetime_ms: 1_500.0,
            visual: ProjectileVisual {
                body: ProjectileBodyVisual::Sprite {
                    sprite: "sprites/projectiles/bolt.png".to_string(),
                    size: 0.35,
                    opacity: 1.0,
                    rotation: 0.0,
                    tint: [1.0, 1.0, 1.0],
                    emissive: 0.0,
                    frame_duration_ms: None,
                },
                trail: None,
                light: None,
                impact_light: None,
            },
        }
    }

    #[test]
    fn projectile_resolution_requires_finite_travel_tuning_and_a_visual() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());
        assert!(descriptor.clone().validate().is_ok());

        for field in ["speed", "radius", "lifetimeMs"] {
            let mut invalid = descriptor.clone();
            let projectile = invalid.projectile.as_mut().unwrap();
            match field {
                "speed" => projectile.speed = f32::NAN,
                "radius" => projectile.radius = -0.01,
                "lifetimeMs" => projectile.lifetime_ms = 0.0,
                _ => unreachable!(),
            }
            let error = invalid.validate().unwrap_err();
            let DescriptorError::InvalidShape { reason } = error else {
                panic!("expected InvalidShape");
            };
            assert!(reason.contains(field), "{reason}");
        }

        descriptor.projectile = None;
        let error = descriptor.validate().unwrap_err();
        let DescriptorError::InvalidShape { reason } = error else {
            panic!("expected InvalidShape");
        };
        assert!(reason.contains("components.weapon.projectile"), "{reason}");
    }

    #[test]
    fn splash_descriptor_uses_camel_case_defaults_and_validates_falloff_inputs() {
        let parsed: SplashDescriptor = serde_json::from_value(serde_json::json!({
            "radius": 12.0,
        }))
        .expect("minimal splash descriptor deserializes");
        assert_eq!(parsed.radius, 12.0);
        assert_eq!(parsed.min_fraction, 0.0);
        assert!(parsed.self_damage);

        let authored: SplashDescriptor = serde_json::from_value(serde_json::json!({
            "radius": 12.0,
            "minFraction": 0.25,
            "selfDamage": false,
        }))
        .expect("camel-case splash fields deserialize");
        assert_eq!(authored.min_fraction, 0.25);
        assert!(!authored.self_damage);

        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());
        descriptor.splash = Some(parsed.clone());
        assert!(descriptor.clone().validate().is_ok());

        for (field, radius, min_fraction) in [
            ("radius", 0.0, 0.0),
            ("radius", f32::NAN, 0.0),
            ("radius", f32::INFINITY, 0.0),
            ("minFraction", 12.0, -0.01),
            ("minFraction", 12.0, 1.01),
            ("minFraction", 12.0, f32::INFINITY),
        ] {
            let mut invalid = descriptor.clone();
            invalid.splash = Some(SplashDescriptor {
                knockback: None,
                radius,
                min_fraction,
                self_damage: true,
            });
            let error = invalid.validate().expect_err("invalid splash rejects");
            assert!(error.to_string().contains(field), "{error}");
        }
    }

    #[test]
    fn hitscan_resolution_rejects_splash_block() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 12.0,
            min_fraction: 0.25,
            self_damage: true,
        });

        let error = descriptor
            .validate()
            .expect_err("hitscan splash must reject at descriptor load");
        let DescriptorError::InvalidShape { reason } = error else {
            panic!("expected InvalidShape");
        };
        assert!(reason.contains("components.weapon.splash"), "{reason}");
        assert!(reason.contains("projectile"), "{reason}");
        assert!(reason.contains("hitscan"), "{reason}");
    }

    #[test]
    fn muzzle_offset_requires_finite_components() {
        for muzzle_offset in [
            [f32::NAN, 0.0, 0.0],
            [0.0, f32::INFINITY, 0.0],
            [0.0, 0.0, f32::NEG_INFINITY],
        ] {
            let mut descriptor = weapon_descriptor(None);
            descriptor.muzzle_offset = Some(muzzle_offset);

            let error = descriptor
                .validate()
                .expect_err("non-finite muzzle rejects");
            let DescriptorError::InvalidShape { reason } = error else {
                panic!("expected InvalidShape");
            };
            assert!(
                reason.contains("components.weapon.muzzleOffset"),
                "{reason}"
            );
        }
    }

    #[test]
    fn projectile_resolution_requires_exactly_one_pellet() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());
        descriptor.pellet_count = 2;

        let error = descriptor
            .validate()
            .expect_err("projectiles resolve one direct impact");
        let DescriptorError::InvalidShape { reason } = error else {
            panic!("expected InvalidShape");
        };
        assert!(reason.contains("pelletCount"), "{reason}");
        assert!(reason.contains("exactly 1"), "{reason}");
    }

    #[test]
    fn hitscan_resolution_rejects_projectile_settings() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.projectile = Some(projectile_descriptor());

        let error = descriptor
            .validate()
            .expect_err("hitscan must not retain projectile-only settings");
        let DescriptorError::InvalidShape { reason } = error else {
            panic!("expected InvalidShape");
        };
        assert!(reason.contains("components.weapon.projectile"), "{reason}");
        assert!(reason.contains("omitted"), "{reason}");
    }

    #[test]
    fn projectile_visual_and_trail_validation_name_the_invalid_field() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());

        type InvalidShapeCase = (&'static str, fn(&mut ProjectileDescriptor));
        let invalid_shapes: [InvalidShapeCase; 9] = [
            ("body.sprite", |projectile| {
                let ProjectileBodyVisual::Sprite { sprite, .. } = &mut projectile.visual.body
                else {
                    unreachable!();
                };
                *sprite = "../outside.png".to_string();
            }),
            ("body.model", |projectile| {
                projectile.visual.body = ProjectileBodyVisual::Model {
                    model: "C:/outside.gltf".to_string(),
                    glow: None,
                };
            }),
            ("trail.sprite", |projectile| {
                projectile.visual.trail = Some(ProjectileTrailVisual {
                    sprite: "../outside.png".to_string(),
                    ..valid_projectile_trail()
                });
            }),
            ("trail.rate", |projectile| {
                projectile.visual.trail = Some(ProjectileTrailVisual {
                    rate: -1.0,
                    ..valid_projectile_trail()
                });
            }),
            ("trail.lifetime", |projectile| {
                projectile.visual.trail = Some(ProjectileTrailVisual {
                    lifetime: 0.0,
                    ..valid_projectile_trail()
                });
            }),
            ("trail.sizeOverLifetime", |projectile| {
                projectile.visual.trail = Some(ProjectileTrailVisual {
                    size_over_lifetime: vec![],
                    ..valid_projectile_trail()
                });
            }),
            ("trail.velocity", |projectile| {
                projectile.visual.trail = Some(ProjectileTrailVisual {
                    velocity: [f32::NAN, 0.0, 0.0],
                    ..valid_projectile_trail()
                });
            }),
            ("spinAnimation.duration", |projectile| {
                projectile.visual.trail = Some(ProjectileTrailVisual {
                    spin_animation: Some(ProjectileTrailSpinAnimation {
                        duration: 0.0,
                        rate_curve: vec![0.0, 1.0],
                    }),
                    ..valid_projectile_trail()
                });
            }),
            ("spinAnimation.rateCurve", |projectile| {
                projectile.visual.trail = Some(ProjectileTrailVisual {
                    spin_animation: Some(ProjectileTrailSpinAnimation {
                        duration: 1.0,
                        rate_curve: Vec::new(),
                    }),
                    ..valid_projectile_trail()
                });
            }),
        ];

        for (field, mutate) in invalid_shapes {
            let mut invalid = descriptor.clone();
            mutate(invalid.projectile.as_mut().expect("projectile is present"));
            let error = invalid.validate().expect_err("projectile must be rejected");
            let DescriptorError::InvalidShape { reason } = error else {
                panic!("expected InvalidShape");
            };
            assert!(reason.contains(field), "expected {field:?} in {reason:?}");
        }
    }

    #[test]
    fn projectile_impact_light_validation_names_every_invalid_field() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());

        let valid = ProjectileImpactLight {
            color: [0.5, 0.8, 1.0],
            intensity: 3.0,
            radius: 4.0,
            peak_radius: Some(8.0),
            fade_ms: 160.0,
        };
        descriptor
            .projectile
            .as_mut()
            .expect("projectile is present")
            .visual
            .impact_light = Some(valid.clone());
        assert!(descriptor.clone().validate().is_ok());

        for (field, impact_light) in [
            (
                "color",
                ProjectileImpactLight {
                    color: [f32::NAN, 0.8, 1.0],
                    ..valid.clone()
                },
            ),
            (
                "intensity",
                ProjectileImpactLight {
                    intensity: -0.01,
                    ..valid.clone()
                },
            ),
            (
                "radius",
                ProjectileImpactLight {
                    radius: 0.0,
                    ..valid.clone()
                },
            ),
            (
                "peakRadius",
                ProjectileImpactLight {
                    peak_radius: Some(3.0),
                    ..valid.clone()
                },
            ),
            (
                "fadeMs",
                ProjectileImpactLight {
                    fade_ms: 0.0,
                    ..valid.clone()
                },
            ),
        ] {
            let mut invalid = descriptor.clone();
            invalid
                .projectile
                .as_mut()
                .expect("projectile is present")
                .visual
                .impact_light = Some(impact_light);
            let error = invalid
                .validate()
                .expect_err("invalid impact light rejects");
            let DescriptorError::InvalidShape { reason } = error else {
                panic!("expected InvalidShape");
            };
            assert!(reason.contains(&format!("impactLight.{field}")), "{reason}");
        }
    }

    #[test]
    fn projectile_sprite_emissive_requires_finite_nonnegative_strength() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());

        for emissive in [f32::NAN, -0.01] {
            let mut invalid = descriptor.clone();
            let ProjectileBodyVisual::Sprite {
                emissive: strength, ..
            } = &mut invalid
                .projectile
                .as_mut()
                .expect("projectile is present")
                .visual
                .body
            else {
                unreachable!();
            };
            *strength = emissive;

            let error = invalid
                .validate()
                .expect_err("invalid emissive must be rejected");
            let DescriptorError::InvalidShape { reason } = error else {
                panic!("expected InvalidShape");
            };
            assert!(reason.contains("body.emissive"), "{reason}");
        }

        let ProjectileBodyVisual::Sprite { emissive, .. } = &mut descriptor
            .projectile
            .as_mut()
            .expect("projectile is present")
            .visual
            .body
        else {
            unreachable!();
        };
        *emissive = 3.0;
        assert!(
            descriptor.validate().is_ok(),
            "HDR emissive must be accepted"
        );
    }

    #[test]
    fn projectile_sprite_emissive_omission_defaults_to_zero() {
        let body: ProjectileBodyVisual = serde_json::from_value(serde_json::json!({
            "kind": "sprite",
            "sprite": "sprites/projectiles/bolt.png",
        }))
        .expect("sprite body should deserialize with defaults");
        let ProjectileBodyVisual::Sprite {
            emissive,
            frame_duration_ms,
            ..
        } = body
        else {
            unreachable!();
        };

        assert!(emissive.abs() < f32::EPSILON);
        assert!(frame_duration_ms.is_none());
    }

    #[test]
    fn projectile_sprite_frame_duration_deserializes_from_camel_case_authoring_key() {
        let body: ProjectileBodyVisual = serde_json::from_value(serde_json::json!({
            "kind": "sprite",
            "sprite": "sprites/projectiles/bolt.png",
            "frameDurationMs": 60.0,
        }))
        .expect("sprite body should deserialize authored cadence");
        let ProjectileBodyVisual::Sprite {
            frame_duration_ms, ..
        } = body
        else {
            unreachable!();
        };

        assert_eq!(frame_duration_ms, Some(60.0));
    }

    #[test]
    fn projectile_sprite_frame_duration_requires_finite_positive_value_when_present() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());

        for frame_duration_ms in [f32::NAN, 0.0, -0.01] {
            let mut invalid = descriptor.clone();
            let ProjectileBodyVisual::Sprite {
                frame_duration_ms: cadence,
                ..
            } = &mut invalid
                .projectile
                .as_mut()
                .expect("projectile is present")
                .visual
                .body
            else {
                unreachable!();
            };
            *cadence = Some(frame_duration_ms);

            let error = invalid
                .validate()
                .expect_err("invalid sprite cadence must be rejected");
            let DescriptorError::InvalidShape { reason } = error else {
                panic!("expected InvalidShape");
            };
            assert!(reason.contains("frameDurationMs"), "{reason}");
        }

        let ProjectileBodyVisual::Sprite {
            frame_duration_ms, ..
        } = &mut descriptor
            .projectile
            .as_mut()
            .expect("projectile is present")
            .visual
            .body
        else {
            unreachable!();
        };
        *frame_duration_ms = Some(60.0);
        assert!(descriptor.validate().is_ok());
    }

    #[test]
    fn projectile_trail_keeps_signed_emitter_controls_valid() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());
        let projectile = descriptor
            .projectile
            .as_mut()
            .expect("projectile is present");
        projectile.visual.body = ProjectileBodyVisual::Model {
            model: "models/projectiles/rocket.gltf".to_string(),
            glow: None,
        };
        projectile.visual.trail = Some(ProjectileTrailVisual {
            buoyancy: -1.0,
            spin_rate: -2.5,
            ..valid_projectile_trail()
        });

        assert!(descriptor.validate().is_ok());
    }

    #[test]
    fn projectile_trail_accepts_spin_animation_shape() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resolution = ResolutionMode::Projectile;
        descriptor.projectile = Some(projectile_descriptor());
        descriptor.projectile.as_mut().unwrap().visual.trail = Some(ProjectileTrailVisual {
            spin_animation: Some(ProjectileTrailSpinAnimation {
                duration: 0.75,
                rate_curve: vec![0.0, 2.0, -1.0],
            }),
            ..valid_projectile_trail()
        });

        assert!(descriptor.validate().is_ok());
    }

    fn valid_projectile_trail() -> ProjectileTrailVisual {
        ProjectileTrailVisual {
            sprite: "sprites/projectiles/trail.png".to_string(),
            rate: 30.0,
            lifetime: 0.4,
            burst: None,
            spread: 0.0,
            velocity: [0.0, 0.0, 0.0],
            buoyancy: 0.0,
            drag: 0.0,
            size_over_lifetime: vec![0.2, 0.0],
            opacity_over_lifetime: vec![0.8, 0.0],
            color: [1.0, 1.0, 1.0],
            spin_rate: 0.0,
            spin_animation: None,
        }
    }

    #[test]
    fn weapon_credit_source_accepts_allowed_ascii_identifier_and_omission() {
        let valid = "Alpha_09.source:primary-alt";

        let parsed = weapon_descriptor(Some(valid)).validate().unwrap();
        assert_eq!(parsed.credit_source.as_deref(), Some(valid));

        let omitted = weapon_descriptor(None).validate().unwrap();
        assert_eq!(omitted.credit_source, None);
    }

    #[test]
    fn weapon_credit_source_rejects_empty_overlength_and_disallowed_bytes() {
        for invalid in ["", "bad source", "rocket/primary", "plasma.\u{00e9}"] {
            let err = weapon_descriptor(Some(invalid)).validate().unwrap_err();
            assert!(
                err.to_string().contains("creditSource"),
                "unexpected error for {invalid:?}: {err}"
            );
        }

        let too_long = "a".repeat(65);
        let err = weapon_descriptor(Some(&too_long)).validate().unwrap_err();
        assert!(
            err.to_string().contains("64 bytes"),
            "unexpected overlength error: {err}"
        );
    }

    #[test]
    fn weapon_pellet_stats_validate_their_authored_bounds() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.pellet_count = MAX_PELLET_COUNT;
        descriptor.spread_degrees = 45.0;
        descriptor.bloom_per_shot_degrees = 45.0;
        descriptor.bloom_max_degrees = 45.0;
        descriptor.bloom_decay_degrees_per_second = 1.0;
        descriptor.bloom_decay_delay_ms = 1.0;
        descriptor.movement_spread_degrees = 45.0;
        descriptor.spread_vertical_bias = 1.0;
        assert!(descriptor.clone().validate().is_ok());

        for pellet_count in [0, MAX_PELLET_COUNT + 1] {
            let mut invalid = descriptor.clone();
            invalid.pellet_count = pellet_count;
            let error = invalid.validate().unwrap_err();
            assert!(error.to_string().contains("pelletCount"), "{error}");
        }

        for spread_degrees in [-0.1, 45.1, f32::NAN, f32::INFINITY] {
            let mut invalid = descriptor.clone();
            invalid.spread_degrees = spread_degrees;
            let error = invalid.validate().unwrap_err();
            assert!(error.to_string().contains("spreadDegrees"), "{error}");
        }

        for (field, value) in [
            ("bloomPerShotDegrees", -0.1),
            ("bloomPerShotDegrees", 45.1),
            ("bloomPerShotDegrees", f32::NAN),
            ("bloomMaxDegrees", -0.1),
            ("bloomMaxDegrees", 45.1),
            ("bloomMaxDegrees", f32::INFINITY),
            ("movementSpreadDegrees", -0.1),
            ("movementSpreadDegrees", 45.1),
            ("movementSpreadDegrees", f32::NAN),
            ("bloomDecayDegreesPerSecond", -0.1),
            ("bloomDecayDegreesPerSecond", f32::NAN),
            ("bloomDecayDelayMs", -0.1),
            ("bloomDecayDelayMs", f32::INFINITY),
            ("spreadVerticalBias", -0.1),
            ("spreadVerticalBias", 1.1),
            ("spreadVerticalBias", f32::NAN),
        ] {
            let mut invalid = descriptor.clone();
            match field {
                "bloomPerShotDegrees" => invalid.bloom_per_shot_degrees = value,
                "bloomMaxDegrees" => invalid.bloom_max_degrees = value,
                "bloomDecayDegreesPerSecond" => {
                    invalid.bloom_decay_degrees_per_second = value;
                }
                "bloomDecayDelayMs" => invalid.bloom_decay_delay_ms = value,
                "movementSpreadDegrees" => invalid.movement_spread_degrees = value,
                "spreadVerticalBias" => invalid.spread_vertical_bias = value,
                _ => unreachable!(),
            }
            let error = invalid.validate().unwrap_err();
            assert!(error.to_string().contains(field), "{error}");
        }
    }

    #[test]
    fn weapon_dynamic_spread_tuning_defaults_to_zero_when_omitted() {
        let mut authored = serde_json::to_value(weapon_descriptor(None)).unwrap();
        let fields = authored
            .as_object_mut()
            .expect("weapon descriptor serializes as an object");
        for field in [
            "bloomPerShotDegrees",
            "bloomMaxDegrees",
            "bloomDecayDegreesPerSecond",
            "bloomDecayDelayMs",
            "movementSpreadDegrees",
            "spreadVerticalBias",
        ] {
            fields.remove(field);
        }

        let parsed: WeaponDescriptor = serde_json::from_value(authored).unwrap();
        assert_eq!(parsed.bloom_per_shot_degrees, 0.0);
        assert_eq!(parsed.bloom_max_degrees, 0.0);
        assert_eq!(parsed.bloom_decay_degrees_per_second, 0.0);
        assert_eq!(parsed.bloom_decay_delay_ms, 0.0);
        assert_eq!(parsed.movement_spread_degrees, 0.0);
        assert_eq!(parsed.spread_vertical_bias, 0.0);
    }

    #[test]
    fn weapon_placement_uses_authored_labels_defaults_and_finite_validation() {
        let placement: WeaponPlacementDescriptor = serde_json::from_value(serde_json::json!({
            "positionFromCenter": { "right": 0.32, "forward": 0.62 },
            "rotation": { "yaw": 15.0 },
        }))
        .expect("placement shape deserializes");
        assert_eq!(placement.offset.right, 0.32);
        assert_eq!(placement.offset.up, 0.0);
        assert_eq!(placement.offset.forward, 0.62);
        assert_eq!(placement.rotation.yaw, 15.0);
        assert_eq!(placement.rotation.pitch, 0.0);
        assert_eq!(placement.rotation.roll, 0.0);

        let mut descriptor = weapon_descriptor(None);
        descriptor.placement = Some(placement);
        assert!(descriptor.clone().validate().is_ok());

        for (field, placement) in [
            (
                "positionFromCenter.right",
                WeaponPlacementDescriptor {
                    offset: PlacementOffset {
                        right: f32::NAN,
                        ..PlacementOffset::default()
                    },
                    rotation: PlacementRotation::default(),
                },
            ),
            (
                "rotation.roll",
                WeaponPlacementDescriptor {
                    offset: PlacementOffset::default(),
                    rotation: PlacementRotation {
                        roll: f32::INFINITY,
                        ..PlacementRotation::default()
                    },
                },
            ),
        ] {
            let mut invalid = weapon_descriptor(None);
            invalid.placement = Some(placement);
            let error = invalid
                .validate()
                .expect_err("non-finite placement rejects");
            assert!(error.to_string().contains(field), "{error}");
        }
    }

    #[test]
    fn weapon_placement_resolution_uses_instance_to_mod_precedence_then_legacy() {
        let placement = |right| WeaponPlacementDescriptor {
            offset: PlacementOffset {
                right,
                ..PlacementOffset::default()
            },
            rotation: PlacementRotation::default(),
        };
        let mod_default = placement(1.0);
        let character = placement(2.0);
        let weapon = placement(3.0);
        let instance = placement(4.0);

        assert_eq!(
            resolve_weapon_placement(
                Some(&mod_default),
                Some(&character),
                Some(&weapon),
                Some(&instance),
            ),
            instance
        );
        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), Some(&character), Some(&weapon), None),
            weapon
        );
        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), Some(&character), None, None),
            character
        );
        assert_eq!(
            resolve_weapon_placement(Some(&mod_default), None, None, None),
            mod_default
        );
        assert_eq!(
            resolve_weapon_placement(None, None, None, None),
            LEGACY_WEAPON_PLACEMENT
        );
    }

    #[test]
    fn weapon_ammo_resource_defaults_and_validates() {
        let mut descriptor = weapon_descriptor(None);
        descriptor.resource = Some(WeaponResource::Ammo(AmmoResource {
            ammo_type: "shells.primary".to_string(),
            magazine: 8,
            cost_per_shot: 1,
            reserve: 0,
            reload_ms: 1000,
            reload_style: ReloadStyle::Magazine,
        }));
        assert!(descriptor.validate().is_ok());

        let parsed: WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 10.0,
            "range": 64.0,
            "primary": { "trigger": "press", "recoveryMs": 180.0, "steps": [{ "kind": "shot" }] },

            "resolution": "hitscan",
            "resource": {
                "kind": "ammo",
                "type": "shells",
                "magazine": 8,
                "reserve": 32
            }
        }))
        .unwrap();
        let Some(WeaponResource::Ammo(ammo)) = parsed.resource else {
            panic!("expected ammo resource");
        };
        assert_eq!(ammo.cost_per_shot, 1);
        assert_eq!(ammo.reload_ms, 1000);
        assert_eq!(ammo.reload_style, ReloadStyle::Magazine);
    }

    #[test]
    fn weapon_ammo_resource_reload_style_serde_accepts_known_values_and_rejects_unknown() {
        for (value, expected) in [
            ("magazine", ReloadStyle::Magazine),
            ("perShell", ReloadStyle::PerShell),
        ] {
            let resource: WeaponResource = serde_json::from_value(serde_json::json!({
                "kind": "ammo",
                "type": "shells",
                "magazine": 8,
                "reserve": 32,
                "reloadStyle": value,
            }))
            .unwrap();
            let WeaponResource::Ammo(ammo) = resource else {
                panic!("expected ammo resource");
            };
            assert_eq!(ammo.reload_style, expected);
        }

        let error = serde_json::from_value::<WeaponResource>(serde_json::json!({
            "kind": "ammo",
            "type": "shells",
            "magazine": 8,
            "reserve": 32,
            "reloadStyle": "belt",
        }))
        .unwrap_err();
        assert!(error.to_string().contains("unknown variant"), "{error}");
    }

    #[test]
    fn optional_weapon_model_paths_must_be_contained_content_relative_paths() {
        for invalid in [
            "",
            "/tmp/model.gltf",
            "../model.gltf",
            "models/../model.gltf",
            r"..\model.gltf",
            r"C:\models\model.gltf",
            "C:/models/model.gltf",
            "C:models/model.gltf",
            r"\\server\share\model.gltf",
        ] {
            let mut descriptor = weapon_descriptor(None);
            descriptor.viewmodel = Some(invalid.to_string());
            let error = descriptor.validate().unwrap_err().to_string();
            assert!(
                error.contains("viewmodel"),
                "unexpected error for {invalid:?}: {error}"
            );
            assert!(
                error.contains("content-relative"),
                "unexpected error for {invalid:?}: {error}"
            );
        }

        let mut valid = weapon_descriptor(None);
        valid.viewmodel = Some("./models/smg/view.gltf".to_string());
        assert!(valid.validate().is_ok());
    }

    #[test]
    fn weapon_ammo_resource_rejects_semantically_invalid_values() {
        for (field, value) in [
            ("type", serde_json::json!("bad ammo")),
            ("magazine", serde_json::json!(0)),
            ("costPerShot", serde_json::json!(0)),
            ("reloadMs", serde_json::json!(0)),
        ] {
            let mut ammo = serde_json::json!({
                "kind": "ammo",
                "type": "shells",
                "magazine": 8,
                "costPerShot": 1,
                "reserve": 32,
                "reloadMs": 1000
            });
            ammo[field] = value;
            let mut descriptor = weapon_descriptor(None);
            descriptor.resource = Some(serde_json::from_value(ammo).unwrap());
            let err = descriptor.validate().unwrap_err();
            assert!(err.to_string().contains(field), "unexpected error: {err}");
        }

        for invalid_type in ["", "rocket/primary", "plasma.\u{00e9}"] {
            let mut descriptor = weapon_descriptor(None);
            descriptor.resource = Some(WeaponResource::Ammo(AmmoResource {
                ammo_type: invalid_type.to_string(),
                magazine: 8,
                cost_per_shot: 1,
                reserve: 32,
                reload_ms: 1000,
                reload_style: ReloadStyle::Magazine,
            }));
            assert!(descriptor.validate().is_err(), "accepted {invalid_type:?}");
        }

        let mut descriptor = weapon_descriptor(None);
        descriptor.resource = Some(WeaponResource::Ammo(AmmoResource {
            ammo_type: "a".repeat(65),
            magazine: 8,
            cost_per_shot: 1,
            reserve: 32,
            reload_ms: 1000,
            reload_style: ReloadStyle::Magazine,
        }));
        let err = descriptor.validate().unwrap_err();
        assert!(err.to_string().contains("64 bytes"));
    }

    #[test]
    fn weapon_ammo_resource_rejects_invalid_serde_shapes() {
        for resource in [
            serde_json::json!({"kind": "cell", "type": "cells", "magazine": 8, "reserve": 32}),
            serde_json::json!({"kind": "ammo", "type": "cells", "magazine": -1, "reserve": 32}),
            serde_json::json!({"kind": "ammo", "type": "cells", "magazine": 8, "reserve": -1}),
            serde_json::json!({"kind": "ammo", "type": "cells", "magazine": "8", "reserve": 32}),
        ] {
            assert!(serde_json::from_value::<WeaponResource>(resource).is_err());
        }
    }

    #[test]
    fn touchable_descriptor_defaults_and_rejects_nonpositive_or_nonfinite_radius() {
        let defaults: TouchableDescriptor = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(defaults.mode, TouchMode::Auto);
        assert!((defaults.radius - 40.0).abs() <= f32::EPSILON);

        let press_only: TouchableDescriptor =
            serde_json::from_value(serde_json::json!({ "mode": "press" })).unwrap();
        assert_eq!(press_only.mode, TouchMode::Press);
        assert!((press_only.radius - 40.0).abs() <= f32::EPSILON);

        for radius in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            let error = TouchableDescriptor {
                mode: TouchMode::Auto,
                radius,
            }
            .validate()
            .expect_err("non-positive and non-finite touch radii must reject");
            assert!(error.to_string().contains("components.touchable.radius"));
        }
    }

    // N5: a mode's own projectile presents under `<weapon>#<mode>`, the
    // weapon's under its bare name, and a name a weapon no longer lists shows
    // nothing rather than the weapon's projectile.
    #[test]
    fn mode_projectiles_present_under_the_weapon_and_mode_name() {
        let mut weapon = weapon_descriptor(None);
        weapon.projectile = Some(projectile_descriptor());
        let mut rocket: crate::AttackModeDescriptor =
            serde_json::from_value(serde_json::json!({ "name": "rocket" })).unwrap();
        let mut grenade = projectile_descriptor();
        grenade.speed *= 0.5;
        rocket.projectile = Some(grenade.clone());
        let semi: crate::AttackModeDescriptor =
            serde_json::from_value(serde_json::json!({ "name": "semi" })).unwrap();
        weapon.modes = vec![semi, rocket];

        assert_eq!(projectile_presentation_name("launcher", None), "launcher");
        let class = projectile_presentation_name("launcher", Some("rocket"));
        assert_eq!(class, "launcher#rocket");
        assert_eq!(
            split_projectile_presentation_name(&class),
            ("launcher", Some("rocket"))
        );
        assert_eq!(
            split_projectile_presentation_name("launcher"),
            ("launcher", None)
        );

        assert_eq!(weapon.projectile_for_mode(None), weapon.projectile.as_ref());
        assert_eq!(weapon.projectile_for_mode(Some("rocket")), Some(&grenade));
        assert_eq!(
            weapon.projectile_for_mode(Some("semi")),
            None,
            "a listed mode without its own projectile names no mode class"
        );
        assert_eq!(weapon.projectile_for_mode(Some("gone")), None);

        let classes: Vec<_> = weapon
            .presentation_projectiles("launcher")
            .map(|(name, _)| name)
            .collect();
        assert_eq!(classes, ["launcher", "launcher#rocket"]);
    }
}
