// The declared surface each of a level's textures belongs to.
// See: context/lib/resource_management.md §3

use postretro_foundation::{SurfaceId, SurfaceRegistry};

/// Which surface claims each texture of the installed level, worked out once at
/// install and again when a reload changes the surfaces: a hit looks a texture
/// up by index, never by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LevelSurfaces {
    by_texture: Vec<Option<SurfaceId>>,
}

impl LevelSurfaces {
    /// `texture_names` are the level's, in its own order.
    pub fn resolve<'a>(
        texture_names: impl IntoIterator<Item = &'a str>,
        surfaces: &SurfaceRegistry,
    ) -> Self {
        Self {
            by_texture: texture_names
                .into_iter()
                .map(|name| surfaces.claim(name))
                .collect(),
        }
    }

    /// `texture` as `CollisionWorld::texture_name` takes it. `None` where no
    /// surface claims it.
    pub fn of_texture(&self, texture: u16) -> Option<SurfaceId> {
        self.by_texture.get(usize::from(texture)).copied().flatten()
    }
}
