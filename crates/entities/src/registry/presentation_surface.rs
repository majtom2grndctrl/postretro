// The registry's one presentation surface: every draw path reads entities here,
// so an undrawn entity is skipped everywhere without a per-reader check.
// See: context/lib/entity_model.md §5 (Per-Entity Transform Interpolation)

use super::{
    Component, ComponentKind, ComponentValue, EntityId, EntityRegistry, RegistryError, Transform,
};

/// A read view of the registry for draw paths. Each method answers as the
/// registry does for a drawn entity and as if the entity were absent for an
/// undrawn one, so a reader keeps the pose it reads today: the blended
/// [`EntityRegistry::interpolated_transform`] (mesh bodies, mesh follow lights)
/// or the raw `Transform` (sprite bodies, emitters, overlay anchors), which
/// skips the blend on purpose.
///
/// The drawn flag itself has no accessor outside this surface. A later draw
/// path inherits hiding by reading here.
#[derive(Clone, Copy)]
pub struct PresentationSurface<'a> {
    registry: &'a EntityRegistry,
}

impl<'a> PresentationSurface<'a> {
    pub(super) fn new(registry: &'a EntityRegistry) -> Self {
        Self { registry }
    }

    fn drawn_index(&self, id: EntityId) -> Option<usize> {
        let index = self.registry.validate(id).ok()?;
        (!self.registry.undrawn[index]).then_some(index)
    }

    /// Whether `id` is live and drawn this frame.
    pub fn draws(&self, id: EntityId) -> bool {
        self.drawn_index(id).is_some()
    }

    /// The blended presented pose, as [`EntityRegistry::interpolated_transform`].
    pub fn interpolated_transform(
        &self,
        id: EntityId,
        alpha: f32,
    ) -> Result<Transform, RegistryError> {
        self.drawn_index(id)
            .ok_or(RegistryError::EntityNotFound(id))?;
        self.registry.interpolated_transform(id, alpha)
    }

    /// A drawn entity's component, as [`EntityRegistry::get_component`]. The
    /// raw `Transform` read through here is the unblended pose.
    pub fn get_component<T: Component>(&self, id: EntityId) -> Result<&'a T, RegistryError> {
        self.drawn_index(id)
            .ok_or(RegistryError::EntityNotFound(id))?;
        self.registry.get_component::<T>(id)
    }

    /// Every drawn live entity carrying `kind`, in slot-index order, as
    /// [`EntityRegistry::iter_with_kind`].
    pub fn iter_with_kind(
        &self,
        kind: ComponentKind,
    ) -> impl Iterator<Item = (EntityId, &'a ComponentValue)> + 'a {
        let undrawn = &self.registry.undrawn;
        self.registry
            .iter_with_kind(kind)
            .filter(move |(id, _)| !undrawn[id.index() as usize])
    }

    /// Changes whenever any entity's drawn flag flips or an undrawn entity
    /// despawns. A draw bridge that keeps state across frames (the light
    /// bridge's packed buffer) re-packs when it moves.
    pub fn drawn_generation(&self) -> u64 {
        self.registry.drawn_generation
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    fn at(x: f32) -> Transform {
        Transform {
            position: Vec3::new(x, 0.0, 0.0),
            ..Transform::default()
        }
    }

    #[test]
    fn surface_skips_undrawn_entity_on_every_read_and_keeps_each_pose() {
        let mut registry = EntityRegistry::new();
        let shown = registry.spawn(at(1.0));
        let hidden = registry.spawn(at(2.0));
        registry.set_component(hidden, at(3.0)).unwrap();
        let generation = registry.presentation().drawn_generation();
        registry.set_drawn(hidden, false).unwrap();
        assert_ne!(registry.presentation().drawn_generation(), generation);

        let surface = registry.presentation();
        assert!(surface.draws(shown));
        assert!(!surface.draws(hidden));
        assert!(surface.interpolated_transform(hidden, 0.5).is_err());
        assert!(surface.get_component::<Transform>(hidden).is_err());
        let drawn: Vec<_> = surface
            .iter_with_kind(ComponentKind::Transform)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(drawn, [shown]);
        // Non-draw readers still see the hidden entity.
        assert!(registry.exists(hidden));
        assert_eq!(
            registry
                .get_component::<Transform>(hidden)
                .unwrap()
                .position
                .x,
            3.0
        );

        // Shown again, each read returns the pose it would without the surface:
        // blended for interpolated readers, raw for the rest.
        registry.set_drawn(hidden, true).unwrap();
        let surface = registry.presentation();
        assert_eq!(
            surface
                .interpolated_transform(hidden, 0.5)
                .unwrap()
                .position,
            registry
                .interpolated_transform(hidden, 0.5)
                .unwrap()
                .position
        );
        assert_eq!(
            surface
                .get_component::<Transform>(hidden)
                .unwrap()
                .position
                .x,
            3.0
        );
    }

    /// `path` relative to `root`, its components joined by `/`.
    fn relative_slashed(root: &std::path::Path, path: &std::path::Path) -> String {
        path.strip_prefix(root)
            .unwrap()
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    fn collect_rust_sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if entry.file_name() != "target" {
                    collect_rust_sources(&path, out);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    /// Whether `line`, with its `//` comment dropped, reads the registry's
    /// drawn-flag column as a field (`<expr>.<column>`).
    fn reads_column(line: &str, column: &str) -> bool {
        let code = line.split("//").next().unwrap_or("");
        let field = format!(".{column}");
        code.match_indices(&field).any(|(at, _)| {
            !code[at + field.len()..]
                .chars()
                .next()
                .is_some_and(|next| next.is_alphanumeric() || next == '_')
        })
    }

    // AC 16 (coop--remote-presentation-timeline): the drawn flag has no
    // accessor outside the presentation surface. Its column is read only where
    // the registry sets and clears it and here, so every draw path must hide
    // through the surface.
    #[test]
    fn drawn_flag_column_is_read_only_in_the_registry_and_its_surface() {
        // Built from parts so this gate's own source does not match.
        let column = ["un", "drawn"].concat();
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        collect_rust_sources(&crates, &mut files);
        let mut readers: Vec<String> = files
            .iter()
            .filter(|path| {
                std::fs::read_to_string(path)
                    .is_ok_and(|source| source.lines().any(|line| reads_column(line, &column)))
            })
            .map(|path| relative_slashed(&crates, path))
            .collect();
        readers.sort();
        assert_eq!(
            readers,
            [
                "entities/src/registry.rs",
                "entities/src/registry/presentation_surface.rs",
            ],
            "only the registry and its presentation surface read the drawn flag"
        );
    }

    #[test]
    fn despawn_clears_undrawn_flag_for_the_recycled_slot() {
        let mut registry = EntityRegistry::new();
        let hidden = registry.spawn(at(0.0));
        registry.set_drawn(hidden, false).unwrap();
        let generation = registry.presentation().drawn_generation();
        registry.despawn(hidden).unwrap();
        assert_ne!(registry.presentation().drawn_generation(), generation);
        let recycled = registry.spawn(at(0.0));
        assert_eq!(recycled.index(), hidden.index());
        assert!(registry.presentation().draws(recycled));
    }
}
