// Declared surfaces: the textures each one covers and how it answers a hit.
// See: context/lib/resource_management.md §3

use std::sync::LazyLock;

use super::impact::ImpactBlock;
use super::named_declarations::keep_named;
use super::particles::{ENGINE_CHIPS, ENGINE_DUST, ENGINE_SPARKS};
use crate::data_descriptors::DescriptorError;

/// A declared surface. It covers every texture whose name starts with one of
/// `textures`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceDescriptor {
    pub name: String,
    pub textures: Vec<String>,
    pub impact: ImpactBlock,
}

impl SurfaceDescriptor {
    fn validate(&self) -> Result<(), String> {
        if self.textures.is_empty() {
            return Err("textures must hold at least one texture name's start".to_owned());
        }
        match self
            .textures
            .iter()
            .position(|entry| bare_name(entry).is_empty())
        {
            None => Ok(()),
            Some(entry) => Err(format!(
                "textures[{entry}] must be how a texture's name starts, got {:?}",
                self.textures[entry]
            )),
        }
    }
}

/// The engine's own surfaces, by the names its shading already knows.
static ENGINE_SURFACES: LazyLock<[SurfaceDescriptor; 4]> = LazyLock::new(|| {
    [
        engine_surface("metal", &["metal", "grate"], ENGINE_SPARKS),
        engine_surface("concrete", &["concrete", "stone", "brick"], ENGINE_CHIPS),
        engine_surface("wood", &["wood"], ENGINE_CHIPS),
        engine_surface("earth", &["dirt", "sand", "plaster"], ENGINE_DUST),
    ]
});

fn engine_surface(name: &str, textures: &[&str], effect: &str) -> SurfaceDescriptor {
    SurfaceDescriptor {
        name: format!("{}{name}", super::particles::ENGINE_NAME_PREFIX),
        textures: textures.iter().map(|&entry| entry.to_owned()).collect(),
        impact: ImpactBlock::throwing(effect),
    }
}

/// A declared surface's place in the [`SurfaceRegistry`] that claimed a texture
/// for it. A reload may give the place to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceId(u32);

/// The surfaces this machine knows: the mod's own and the engine's. Each peer
/// resolves them from its own content: they never ride the wire and stay out
/// of every digest.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SurfaceRegistry {
    surfaces: Vec<SurfaceDescriptor>,
}

impl SurfaceRegistry {
    pub fn new(surfaces: Vec<SurfaceDescriptor>) -> Self {
        Self { surfaces }
    }

    /// Keep a manifest's `surfaces` in authored order, by the rule of
    /// [`ParticleEffectRegistry::from_declarations`](super::ParticleEffectRegistry::from_declarations).
    /// The textures of a dropped one throw as if it were never declared.
    pub fn from_declarations(
        scope: &str,
        entries: impl IntoIterator<Item = Result<SurfaceDescriptor, DescriptorError>>,
    ) -> Self {
        Self::new(keep_named(
            scope,
            "surfaces",
            "surface",
            entries,
            |surface| &surface.name,
            SurfaceDescriptor::validate,
        ))
    }

    /// The surface that claims `texture`: the one whose entry is the longest
    /// start of its name, a mod's before the engine's at equal length. The
    /// collection folder is dropped and letter case ignored, on both sides.
    pub fn claim(&self, texture: &str) -> Option<SurfaceId> {
        let texture = bare_name(texture);
        let mut longest = 0;
        let mut claiming = None;
        for (index, surface) in self.all().enumerate() {
            for entry in &surface.textures {
                let entry = bare_name(entry);
                // The first of equal length stands. An empty entry claims nothing.
                if entry.len() > longest && starts_with_ignoring_case(texture, entry) {
                    longest = entry.len();
                    claiming = Some(SurfaceId(index as u32));
                }
            }
        }
        claiming
    }

    /// `None` for an id another registry gave out, past the end of this one.
    pub fn get(&self, id: SurfaceId) -> Option<&SurfaceDescriptor> {
        let index = id.0 as usize;
        self.surfaces
            .get(index)
            .or_else(|| ENGINE_SURFACES.get(index.checked_sub(self.surfaces.len())?))
    }

    /// What [`Self::claim`] finds, as it was declared.
    pub fn claiming(&self, texture: &str) -> Option<&SurfaceDescriptor> {
        self.get(self.claim(texture)?)
    }

    /// The mod's surfaces and then the engine's: the order ids count in.
    fn all(&self) -> impl Iterator<Item = &SurfaceDescriptor> {
        self.surfaces.iter().chain(ENGINE_SURFACES.iter())
    }

    /// Drop every damage-type row that names a type `is_registered` refuses.
    pub fn drop_unregistered_types(&mut self, scope: &str, is_registered: impl Fn(&str) -> bool) {
        for surface in &mut self.surfaces {
            let at = format!("surface '{}' impact", surface.name);
            surface
                .impact
                .drop_unregistered_types(scope, &at, &is_registered);
        }
    }

    /// Whether the mod declares none. The engine's are always there.
    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }
}

/// A texture's name without its collection folder.
fn bare_name(texture: &str) -> &str {
    texture.rsplit('/').next().unwrap_or(texture)
}

fn starts_with_ignoring_case(name: &str, entry: &str) -> bool {
    name.get(..entry.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(name: &str, textures: &[&str]) -> SurfaceDescriptor {
        SurfaceDescriptor {
            name: name.to_string(),
            textures: textures.iter().map(|entry| entry.to_string()).collect(),
            impact: ImpactBlock::throwing(name),
        }
    }

    fn claimed(registry: &SurfaceRegistry, texture: &str) -> Option<String> {
        registry
            .claiming(texture)
            .map(|surface| surface.name.clone())
    }

    #[test]
    fn the_longest_entry_that_starts_the_name_claims_it_in_either_order() {
        let metal = surface("metal", &["metal"]);
        let panel = surface("panel", &["Metal-Panel"]);
        for surfaces in [
            vec![metal.clone(), panel.clone()],
            vec![panel.clone(), metal.clone()],
        ] {
            let registry = SurfaceRegistry::new(surfaces);
            assert_eq!(
                claimed(&registry, "metal-panel-004_Section-003").as_deref(),
                Some("panel")
            );
            assert_eq!(claimed(&registry, "metal_grate").as_deref(), Some("metal"));
        }
    }

    #[test]
    fn the_collection_folder_and_letter_case_change_nothing() {
        let registry = SurfaceRegistry::new(vec![surface("concrete", &["concrete"])]);
        for texture in ["concrete_01", "CONCRETE_02", "city/walls/Concrete_wet_03"] {
            assert_eq!(claimed(&registry, texture).as_deref(), Some("concrete"));
        }
        assert_eq!(claimed(&registry, "concrete/tile_01"), None);
    }

    #[test]
    fn a_name_that_only_contains_an_entry_is_unclaimed() {
        let registry = SurfaceRegistry::new(vec![surface("metal", &["metal", ""])]);
        for texture in ["rusty_metal", "met", "", "é"] {
            assert_eq!(claimed(&registry, texture), None, "{texture}");
        }
    }

    #[test]
    fn a_mods_entry_beats_the_engines_at_equal_length() {
        assert_eq!(
            claimed(&SurfaceRegistry::default(), "metal_01").as_deref(),
            Some("@postretro.metal")
        );
        let registry = SurfaceRegistry::new(vec![surface("hull", &["METAL"])]);
        assert_eq!(claimed(&registry, "metal_01").as_deref(), Some("hull"));
        assert_eq!(
            claimed(&registry, "wood_01").as_deref(),
            Some("@postretro.wood")
        );
    }

    #[test]
    fn a_malformed_surface_drops_alone() {
        let registry = SurfaceRegistry::from_declarations(
            "test",
            [
                Ok(surface("nothing", &[])),
                Ok(surface("folder", &["tile", "walls/"])),
                Ok(surface("@postretro.metal", &["tile"])),
                Ok(surface("carpet", &["carpet"])),
            ],
        );
        assert_eq!(claimed(&registry, "tile_01"), None);
        assert_eq!(claimed(&registry, "carpet_01").as_deref(), Some("carpet"));
    }

    #[test]
    fn an_unregistered_damage_type_drops_its_row_alone() {
        let mut metal = surface("metal", &["metal"]);
        for name in ["fire", "typo"] {
            metal.impact.by_damage_type.insert(
                name.to_owned(),
                super::super::ImpactResponse { particles: None },
            );
        }
        let mut registry = SurfaceRegistry::new(vec![metal]);
        registry.drop_unregistered_types("test", |name| name == "fire");
        let impact = &registry.claiming("metal").unwrap().impact;
        assert_eq!(impact.response(Some("fire")).particles, None);
        for any in [Some("typo"), Some("ice"), None] {
            assert_eq!(impact.response(any).particles.as_deref(), Some("metal"));
        }
    }
}
