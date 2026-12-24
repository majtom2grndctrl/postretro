// Validation of a declared material glow, shared by every place one is legal
// in both runtimes.
// See: context/lib/scripting.md §1 (parser twins) · §7

use postretro_foundation::data_descriptors::{
    GLOW_WHITE, GlowColor, GlowCurve, GlowDescriptor, GlowLevel, ProjectileBodyVisual,
    ProjectileDescriptor, UnchargedGlow, WeaponDescriptor, WeaponGlowDescriptor,
};

use super::DescriptorError;
use super::strict_block::{Fields, Range, RawBlock, RawValue, inherited_key, invalid};

mod heat;

pub(crate) const GLOW_KEY: &str = "glow";
pub(crate) const FOLLOW_GLOW_KEY: &str = "followGlow";

/// How many tables a plain glow nests: the glow, and its list of samples or
/// its colour. A list counts as one.
pub(crate) const GLOW_DEPTH: u8 = 2;
/// A weapon glow nests two more: `byCharge`'s `idle`, and the `overheated` of a
/// `byHeat` there.
pub(crate) const WEAPON_GLOW_DEPTH: u8 = GLOW_DEPTH + 2;

const PLAIN_BUILDERS: &str = "`glow.steady`, `glow.pulse`, `glow.flicker` or `glow.curve`";
const WEAPON_BUILDERS: &str = "`glow.steady`, `glow.pulse`, `glow.flicker`, `glow.curve`, `glow.byHeat`, `glow.byCharge` or `glow.byCell`";
/// What `byCharge` may build on, besides a level.
const UNCHARGED_BUILDERS: &str =
    "`glow.steady`, `glow.pulse`, `glow.flicker`, `glow.curve`, `glow.byHeat` or `glow.byCell`";

/// What one VM read off a projectile's body and light.
#[derive(Debug, Default)]
pub(crate) struct ProjectileGlow {
    pub glow: Option<GlowDescriptor>,
    pub follow_glow: bool,
}

/// Every glow one VM read off a weapon table. Deserializing the weapon never
/// sees them, so each is set on the descriptor here.
#[derive(Debug, Default)]
pub(crate) struct WeaponGlows {
    pub weapon: Option<WeaponGlowDescriptor>,
    pub projectile: ProjectileGlow,
    /// Parallel to the weapon's authored `modes`, whose order lowering keeps.
    pub modes: Vec<ProjectileGlow>,
}

impl WeaponGlows {
    pub fn apply(self, weapon: &mut WeaponDescriptor) -> Result<(), DescriptorError> {
        weapon.glow = self.weapon;
        if let Some(projectile) = &mut weapon.projectile {
            self.projectile.apply(projectile, "components.weapon")?;
        }
        for (index, (mode, declared)) in weapon.modes.iter_mut().zip(self.modes).enumerate() {
            if let Some(projectile) = &mut mode.projectile {
                declared.apply(projectile, &format!("components.weapon.modes[{index}]"))?;
            }
        }
        Ok(())
    }
}

impl ProjectileGlow {
    /// `owner` is the path of the weapon or mode the projectile sits on.
    fn apply(
        self,
        projectile: &mut ProjectileDescriptor,
        owner: &str,
    ) -> Result<(), DescriptorError> {
        match &mut projectile.visual.body {
            ProjectileBodyVisual::Model { glow, .. } => *glow = self.glow,
            ProjectileBodyVisual::Sprite { .. } if self.glow.is_some() => {
                return Err(invalid(format!(
                    "`{owner}.projectile.visual.body.glow` needs a `model` body; a sprite body has no glowing material"
                )));
            }
            ProjectileBodyVisual::Sprite { .. } => {}
        }
        if let Some(light) = &mut projectile.visual.light {
            light.follow_glow = self.follow_glow;
        }
        Ok(())
    }
}

/// The table at `parent` inherits `glow` rather than owning it.
pub(crate) fn inherited_glow(parent: &str) -> DescriptorError {
    inherited_key(parent, GLOW_KEY)
}

/// The light at `light` inherits `followGlow` rather than owning it.
pub(crate) fn inherited_follow_glow(light: &str) -> DescriptorError {
    inherited_key(light, FOLLOW_GLOW_KEY)
}

/// `light.followGlow` as one VM read it; `None` is absent or nil.
pub(crate) fn follow_glow_from_value(
    value: Option<RawValue>,
    light: &str,
) -> Result<bool, DescriptorError> {
    match value {
        None => Ok(false),
        Some(RawValue::Bool(follow)) => Ok(follow),
        Some(_) => Err(invalid(format!(
            "`{light}.{FOLLOW_GLOW_KEY}` must be a boolean"
        ))),
    }
}

/// Validate a glow at `path` that no weapon state may drive.
pub(crate) fn glow_from_value(
    value: Option<RawValue>,
    path: &str,
) -> Result<Option<GlowDescriptor>, DescriptorError> {
    value
        .map(|value| {
            let (kind, value) = glow_kind(value, path, PLAIN_BUILDERS)?;
            plain_glow(&kind, value, path, PLAIN_BUILDERS)
        })
        .transpose()
}

/// Validate a weapon's glow. The descriptor's own validation judges the state
/// a form follows, once the rest of the weapon is known.
pub(crate) fn weapon_glow_from_value(
    value: Option<RawValue>,
    path: &str,
) -> Result<Option<WeaponGlowDescriptor>, DescriptorError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let (kind, value) = glow_kind(value, path, WEAPON_BUILDERS)?;
    if kind != "byCharge" {
        return Ok(Some(
            uncharged_glow(&kind, value, path, WEAPON_BUILDERS)?.into(),
        ));
    }
    let mut form = open_form(value, path, &kind, &["idle", "full"], &[])?;
    Ok(Some(WeaponGlowDescriptor {
        uncharged: idle(&mut form)?,
        full: Some(level(&mut form, "full")?),
    }))
}

/// Any weapon glow but `byCharge`, which holds one of these and never itself.
fn uncharged_glow(
    kind: &str,
    value: RawValue,
    path: &str,
    builders: &str,
) -> Result<UnchargedGlow, DescriptorError> {
    match kind {
        "byHeat" => heat::by_heat(value, path),
        "byCell" => {
            let mut form = open_form(value, path, kind, &["empty", "full"], &[])?;
            Ok(UnchargedGlow::ByCell {
                empty: level(&mut form, "empty")?,
                full: level(&mut form, "full")?,
            })
        }
        _ => Ok(UnchargedGlow::Plain(plain_glow(
            kind, value, path, builders,
        )?)),
    }
}

/// `byCharge`'s `idle`: a glow if a builder wrote its `kind`, else a level.
fn idle(form: &mut Fields) -> Result<UnchargedGlow, DescriptorError> {
    let Some((value, path)) = form.take("idle") else {
        return Err(missing(form, "idle"));
    };
    let built = matches!(&value, RawValue::Block(block)
        if matches!(block.fields.get("kind"), Some(RawValue::Text(_))));
    if !built {
        let level = level_from_value(value, path)?;
        return Ok(UnchargedGlow::Plain(GlowDescriptor::Steady(level)));
    }
    let (kind, value) = glow_kind(value, &path, UNCHARGED_BUILDERS)?;
    if kind == "byCharge" {
        return Err(invalid(format!(
            "`{path}` is `glow.byCharge`, but the glow it sits in already follows the charge; use a level, or a glow built with {UNCHARGED_BUILDERS}"
        )));
    }
    uncharged_glow(&kind, value, &path, UNCHARGED_BUILDERS)
}

/// The builder that made `value`, by the `kind` it wrote.
fn glow_kind(
    value: RawValue,
    path: &str,
    builders: &str,
) -> Result<(String, RawValue), DescriptorError> {
    let value = value.empty_list_as_block();
    let RawValue::Block(block) = &value else {
        return Err(invalid(format!(
            "`{path}` must be a glow built with {builders}"
        )));
    };
    // Inheritance is named before anything else about the block.
    block.refuse_inherited(path)?;
    match block.fields.get("kind") {
        Some(RawValue::Text(kind)) => Ok((kind.clone(), value)),
        _ => Err(invalid(format!(
            "`{path}` must be a glow built with {builders}; it has no `kind`"
        ))),
    }
}

/// `builders` names what is legal at `path`, for a `kind` that is none of them.
fn plain_glow(
    kind: &str,
    value: RawValue,
    path: &str,
    builders: &str,
) -> Result<GlowDescriptor, DescriptorError> {
    match kind {
        "steady" => {
            let mut form = open_form(value, path, kind, &["strength", "color"], &[])?;
            Ok(GlowDescriptor::Steady(level_fields(&mut form)?))
        }
        "pulse" => {
            let authored = ["min", "max", "periodMs", "color"];
            let mut form = open_form(value, path, kind, &authored, &["samples"])?;
            bounds(&mut form)?;
            let period_ms = positive(required(&mut form, "periodMs", Range::above_zero())?);
            shaped(form, path, kind, period_ms)
        }
        "flicker" => {
            let authored = ["min", "max", "rate", "color"];
            let mut form = open_form(value, path, kind, &authored, &["samples"])?;
            bounds(&mut form)?;
            let rate = required(&mut form, "rate", Range::above_zero())?;
            shaped(form, path, kind, positive(1000.0 / rate))
        }
        "curve" => {
            let authored = ["periodMs", "strength", "playCount", "color"];
            let mut form = open_form(value, path, kind, &authored, &[])?;
            let period_ms = positive(required(&mut form, "periodMs", Range::above_zero())?);
            let strength = match form.take("strength") {
                None => return Err(missing(&form, "strength")),
                Some((value, path)) => samples(value, &path)?,
            };
            let play_count = play_count(&mut form)?;
            Ok(GlowDescriptor::Curve(GlowCurve {
                period_ms,
                strength: strength.into(),
                play_count,
                color: color(&mut form)?,
            }))
        }
        "byHeat" | "byCharge" | "byCell" => Err(invalid(format!(
            "`{path}` is `glow.{kind}`, which follows a weapon's own state and is legal only as `components.weapon.glow`; use {PLAIN_BUILDERS}"
        ))),
        _ => Err(invalid(format!(
            "`{path}.kind` names no glow, got \"{kind}\"; build it with {builders}"
        ))),
    }
}

/// Open the fields of `glow.{kind}`. `written` are the ones its builder adds:
/// legal, but never suggested to an author.
fn open_form(
    value: RawValue,
    path: &str,
    kind: &str,
    authored: &[&str],
    written: &[&str],
) -> Result<Fields, DescriptorError> {
    let allowed: Vec<&str> = authored
        .iter()
        .chain(written)
        .chain(&["kind"])
        .copied()
        .collect();
    let unknown = |key: &str| {
        format!(
            "`{path}.{key}` is not a `glow.{kind}` field; expected {}",
            one_of(authored)
        )
    };
    Fields::open(value, path.to_string(), unknown, &allowed)
}

fn one_of(names: &[&str]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// A required `{ strength, color? }` field of a weapon-state form.
fn level(form: &mut Fields, key: &str) -> Result<GlowLevel, DescriptorError> {
    match form.take(key) {
        Some((value, path)) => level_from_value(value, path),
        None => Err(missing(form, key)),
    }
}

fn missing(form: &Fields, key: &str) -> DescriptorError {
    invalid(format!("`{}` is required", form.path_of(key)))
}

fn level_from_value(value: RawValue, path: String) -> Result<GlowLevel, DescriptorError> {
    let value = value.empty_list_as_block();
    let authored = ["strength", "color"];
    let unknown = |key: &str| {
        format!(
            "`{path}.{key}` is not a glow level field; expected {}",
            one_of(&authored)
        )
    };
    level_fields(&mut Fields::open(value, path.clone(), unknown, &authored)?)
}

fn level_fields(form: &mut Fields) -> Result<GlowLevel, DescriptorError> {
    Ok(GlowLevel {
        strength: form.required("strength", Range::non_negative())?,
        color: color(form)?,
    })
}

/// Kept as authored, unlike [`Fields::required`], so a rate divides in f64.
fn required(form: &mut Fields, key: &str, range: Range) -> Result<f64, DescriptorError> {
    form.number(key, range)?.ok_or_else(|| missing(form, key))
}

/// Judge the authored bounds. The builder samples between them; hand-written
/// `samples` are judged as strengths alone.
fn bounds(form: &mut Fields) -> Result<(), DescriptorError> {
    for key in ["min", "max"] {
        required(form, key, Range::non_negative())?;
    }
    Ok(())
}

/// A positive number that f32 narrowing cannot round to zero or infinity.
fn positive(value: f64) -> f32 {
    value.clamp(f64::from(f32::MIN_POSITIVE), f64::from(f32::MAX)) as f32
}

/// A looping form whose builder sampled a shape it shares with emissive
/// volumes. The engine owns no copy of either shape.
fn shaped(
    mut form: Fields,
    path: &str,
    kind: &str,
    period_ms: f32,
) -> Result<GlowDescriptor, DescriptorError> {
    let color = color(&mut form)?;
    let Some((value, at)) = form.take("samples") else {
        return Err(invalid(format!(
            "`{path}` must be built with `glow.{kind}`, which samples its shape"
        )));
    };
    Ok(GlowDescriptor::Curve(GlowCurve {
        period_ms,
        strength: samples(value, &at)?.into(),
        play_count: None,
        color,
    }))
}

fn samples(value: RawValue, path: &str) -> Result<Vec<f32>, DescriptorError> {
    let numbers = match value {
        RawValue::List(list) => list,
        RawValue::Block(block) if block == RawBlock::default() => Vec::new(),
        _ => return Err(invalid(format!("`{path}` must be a list of numbers"))),
    };
    if numbers.is_empty() {
        return Err(invalid(format!("`{path}` must hold at least one number")));
    }
    list_numbers(numbers, path, Range::non_negative())
}

/// Each entry's path counts from 0 in both runtimes.
fn list_numbers(
    list: Vec<RawValue>,
    path: &str,
    range: Range,
) -> Result<Vec<f32>, DescriptorError> {
    list.into_iter()
        .enumerate()
        .map(|(index, entry)| {
            let path = format!("{path}[{index}]");
            match entry {
                RawValue::Number(value) => Ok(range.check(&path, value)? as f32),
                _ => Err(invalid(format!("`{path}` must be a number"))),
            }
        })
        .collect()
}

fn color(form: &mut Fields) -> Result<GlowColor, DescriptorError> {
    let Some((value, path)) = form.take("color") else {
        return Ok(GLOW_WHITE);
    };
    let shape = || {
        invalid(format!(
            "`{path}` must be three linear channels: red, green, blue"
        ))
    };
    let RawValue::List(channels) = value else {
        return Err(shape());
    };
    if channels.len() != 3 {
        return Err(shape());
    }
    let channels = list_numbers(channels, &path, Range::unit())?;
    Ok([channels[0], channels[1], channels[2]])
}

/// Absent loops. A count of 0 would never show the curve, so it is refused.
fn play_count(form: &mut Fields) -> Result<Option<u32>, DescriptorError> {
    let path = form.path_of("playCount");
    let Some(count) = form.number("playCount", Range::finite())? else {
        return Ok(None);
    };
    if count.fract() != 0.0 || !(1.0..=f64::from(u32::MAX)).contains(&count) {
        return Err(invalid(format!(
            "`{path}` must be a whole number from 1 to {}, got {count}; omit it to loop",
            u32::MAX
        )));
    }
    Ok(Some(count as u32))
}
