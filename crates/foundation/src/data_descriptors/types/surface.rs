// Declared surfaces: the textures each one covers and what a hit on it throws.
// See: context/lib/resource_management.md §3

/// A declared surface. It covers every texture whose name starts with one of
/// `textures`.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceDescriptor {
    pub name: String,
    pub textures: Vec<String>,
    /// The effect a hit throws, by name; `None` throws nothing.
    pub particles: Option<String>,
}

/// The surfaces this machine knows. Each peer resolves them from its own
/// content: they never ride the wire and stay out of every digest.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SurfaceRegistry {
    surfaces: Vec<SurfaceDescriptor>,
}

impl SurfaceRegistry {
    pub fn new(surfaces: Vec<SurfaceDescriptor>) -> Self {
        Self { surfaces }
    }

    /// The surface that claims `texture`: the one whose entry is the longest
    /// start of its name. The collection folder is dropped and letter case
    /// ignored, on both sides.
    pub fn claiming(&self, texture: &str) -> Option<&SurfaceDescriptor> {
        let texture = bare_name(texture);
        let mut longest = 0;
        let mut claiming = None;
        for surface in &self.surfaces {
            for entry in &surface.textures {
                // The first of equal length stands. An empty entry claims nothing.
                if entry.len() > longest && starts_with_ignoring_case(texture, entry) {
                    longest = entry.len();
                    claiming = Some(surface);
                }
            }
        }
        claiming
    }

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
            particles: None,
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
        assert_eq!(claimed(&registry, "concrete/brick_01"), None);
    }

    #[test]
    fn a_name_that_only_contains_an_entry_is_unclaimed() {
        let registry = SurfaceRegistry::new(vec![surface("metal", &["metal", ""])]);
        for texture in ["rusty_metal", "met", "", "é"] {
            assert_eq!(claimed(&registry, texture), None, "{texture}");
        }
    }
}
