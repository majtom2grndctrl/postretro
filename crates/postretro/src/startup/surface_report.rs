//! The installed level's textures against the declared surfaces: which claims
//! each one, kept for the hits on it, and the report that tells an author.
//! See: context/lib/resource_management.md §3 · context/lib/development_guide.md §6.5

use std::fmt;

use postretro_entities::DataRegistry;
use postretro_foundation::{ImpactDefaults, SurfaceRegistry};
use postretro_level_format::surface_class::TextureSurface;
use postretro_level_loader::LevelWorld;
use postretro_telemetry::Kind;
use serde::Serialize;

use crate::App;
use crate::weapon::LevelSurfaces;

/// The level's textures resolved to surfaces, with the content they were
/// resolved from. Empty with no level.
#[derive(Clone, Default)]
pub(crate) struct InstalledSurfaces {
    by_texture: LevelSurfaces,
    surfaces: SurfaceRegistry,
    defaults: ImpactDefaults,
}

impl InstalledSurfaces {
    pub(crate) fn install(level: &LevelWorld, data: &DataRegistry) -> Self {
        Self::of_textures(&level.texture_names, data)
    }

    pub(crate) fn of_textures(names: &[String], data: &DataRegistry) -> Self {
        Self {
            by_texture: LevelSurfaces::resolve(names.iter().map(String::as_str), &data.surfaces),
            surfaces: data.surfaces.clone(),
            defaults: data.impact_defaults.clone(),
        }
    }

    pub(crate) fn by_texture(&self) -> &LevelSurfaces {
        &self.by_texture
    }

    /// Whether `data` still holds what these were resolved from.
    fn stands(&self, data: &DataRegistry) -> bool {
        self.surfaces == data.surfaces && self.defaults == data.impact_defaults
    }
}

/// `texture_surfaces`: every texture of the level but its skies, which no hit
/// reaches, by name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct TextureSurfacesEvent {
    pub(crate) claimed: Vec<ClaimedTexture>,
    /// The textures no surface claims.
    pub(crate) unclaimed: Vec<String>,
    /// What a hit on those throws, any damage type's own row aside. `None`
    /// throws nothing.
    pub(crate) unclaimed_throws: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct ClaimedTexture {
    pub(crate) texture: String,
    pub(crate) surface: String,
    /// As [`TextureSurfacesEvent::unclaimed_throws`], for the surface.
    pub(crate) throws: Option<String>,
}

impl TextureSurfacesEvent {
    fn of(level: &LevelWorld, data: &DataRegistry) -> Self {
        let mut names: Vec<&str> = level
            .texture_names
            .iter()
            .enumerate()
            .filter(|&(index, _)| level.surface_classes.texture(index) != TextureSurface::Sky)
            .map(|(_, name)| name.as_str())
            .collect();
        names.sort_unstable();
        let mut event = Self {
            claimed: Vec::new(),
            unclaimed: Vec::new(),
            unclaimed_throws: data.impact_defaults.surface().any.particles.clone(),
        };
        for name in names {
            match data.surfaces.claiming(name) {
                Some(surface) => event.claimed.push(ClaimedTexture {
                    texture: name.to_owned(),
                    surface: surface.name.clone(),
                    throws: surface.impact.any.particles.clone(),
                }),
                None => event.unclaimed.push(name.to_owned()),
            }
        }
        event
    }
}

/// The log's block: a heading, then a line for each texture.
impl fmt::Display for TextureSurfacesEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let effect = |throws: &Option<String>| match throws {
            Some(effect) => format!("throws `{effect}`"),
            None => "throws nothing".to_owned(),
        };
        write!(
            f,
            "[Surfaces] textures a surface claims: {}, textures none claims: {}",
            self.claimed.len(),
            self.unclaimed.len()
        )?;
        for claimed in &self.claimed {
            let ClaimedTexture {
                texture,
                surface,
                throws,
            } = claimed;
            write!(f, "\n  {texture}: `{surface}`, {}", effect(throws))?;
        }
        for texture in &self.unclaimed {
            let throws = effect(&self.unclaimed_throws);
            write!(f, "\n  {texture}: no surface, {throws}")?;
        }
        Ok(())
    }
}

/// Report what each of the level's textures throws: one log record and one
/// event.
pub(crate) fn report(level: &LevelWorld, data: &DataRegistry) {
    let event = TextureSurfacesEvent::of(level, data);
    log::info!("{event}");
    postretro_telemetry::emit_with(Kind::TextureSurfaces, || event);
}

impl App {
    pub(super) fn install_level_surfaces(&mut self) {
        let (Some(level), Some(session)) = (self.level.as_ref(), self.session.as_ref()) else {
            return;
        };
        let data = session.scripting.script_ctx.data_registry.borrow();
        self.presentation.surfaces = InstalledSurfaces::install(level, &data);
    }

    /// Runs once the telemetry envelope names the level it reports.
    pub(super) fn report_level_surfaces(&self) {
        let (Some(level), Some(session)) = (self.level.as_ref(), self.session.as_ref()) else {
            return;
        };
        report(level, &session.scripting.script_ctx.data_registry.borrow());
    }

    /// A committed staged reload may have replaced the surfaces or the impact
    /// defaults: resolve the installed level's textures again and report them.
    pub(super) fn refresh_level_surfaces(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let stands = self
            .presentation
            .surfaces
            .stands(&session.scripting.script_ctx.data_registry.borrow());
        if !stands {
            self.install_level_surfaces();
            self.report_level_surfaces();
        }
    }
}
