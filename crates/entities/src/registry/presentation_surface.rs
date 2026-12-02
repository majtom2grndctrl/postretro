// The registry's one presentation surface: every draw path reads entities here,
// so an undrawn entity is skipped everywhere without a per-reader check.
// See: context/lib/entity_model.md §5 (Per-Entity Transform Interpolation)

use glam::Vec3;

use super::{
    Component, ComponentKind, ComponentValue, EntityId, EntityRegistry, RegistryError, Transform,
};

/// One entity's emergence offset: `current` rides its `Transform`, `previous`
/// its previous-tick transform, blended by the same alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct EmergenceOffset {
    pub(super) previous: Vec3,
    pub(super) current: Vec3,
}

impl EmergenceOffset {
    pub(super) const ZERO: Self = Self {
        previous: Vec3::ZERO,
        current: Vec3::ZERO,
    };

    /// The tick snapshot: previous takes current, as the transform's does.
    pub(super) fn shift(&mut self) {
        self.previous = self.current;
    }
}

/// A read view of the registry for draw paths. Each method answers as the
/// registry does for a drawn entity and as if the entity were absent for an
/// undrawn one, so a reader keeps the pose it reads today: the blended
/// [`Self::interpolated_transform`] (mesh bodies, mesh follow lights) or the
/// raw [`Self::transform`] (sprite bodies, emitters, overlay anchors), which
/// skips the blend on purpose. Both add the entity's emergence offset, so a
/// player's projectile draws from its shooter's launch point on every path.
///
/// The drawn flag itself has no accessor outside this surface. A later draw
/// path inherits hiding by reading here. A pose is read only through the two
/// transform reads: the generic component read and the kind iterator never
/// hand out a `Transform`, which would leave the offset out.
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

    /// The blended presented pose, as [`EntityRegistry::interpolated_transform`],
    /// plus the emergence offset blended by the same `alpha`.
    pub fn interpolated_transform(
        &self,
        id: EntityId,
        alpha: f32,
    ) -> Result<Transform, RegistryError> {
        let index = self
            .drawn_index(id)
            .ok_or(RegistryError::EntityNotFound(id))?;
        let mut pose = self.registry.interpolated_transform(id, alpha)?;
        let offset = self.registry.emergence_offsets[index];
        pose.position += offset.previous.lerp(offset.current, alpha);
        Ok(pose)
    }

    /// The unblended presented pose: the raw `Transform` plus the current
    /// emergence offset. Sprite bodies, emitters and anchors read this.
    pub fn transform(&self, id: EntityId) -> Result<Transform, RegistryError> {
        let index = self
            .drawn_index(id)
            .ok_or(RegistryError::EntityNotFound(id))?;
        let mut pose = *self.registry.get_component::<Transform>(id)?;
        pose.position += self.registry.emergence_offsets[index].current;
        Ok(pose)
    }

    /// A drawn entity's component, as [`EntityRegistry::get_component`]. Not for
    /// `Transform`: a pose comes from [`Self::transform`] or
    /// [`Self::interpolated_transform`], which add the emergence offset, so a
    /// generic `Transform` read finds no component.
    pub fn get_component<T: Component>(&self, id: EntityId) -> Result<&'a T, RegistryError> {
        debug_assert!(
            T::KIND != ComponentKind::Transform,
            "a draw path reads its pose through `transform` or `interpolated_transform`"
        );
        if T::KIND == ComponentKind::Transform {
            return Err(RegistryError::ComponentNotFound { id, kind: T::KIND });
        }
        self.drawn_index(id)
            .ok_or(RegistryError::EntityNotFound(id))?;
        self.registry.get_component::<T>(id)
    }

    /// Every drawn live entity carrying `kind`, in slot-index order, as
    /// [`EntityRegistry::iter_with_kind`]. Not for `Transform`, as
    /// [`Self::get_component`]: a `Transform` iteration yields nothing.
    pub fn iter_with_kind(
        &self,
        kind: ComponentKind,
    ) -> impl Iterator<Item = (EntityId, &'a ComponentValue)> + 'a {
        debug_assert!(
            kind != ComponentKind::Transform,
            "a draw path reads its pose through `transform` or `interpolated_transform`"
        );
        let undrawn = &self.registry.undrawn;
        self.registry.iter_with_kind(kind).filter(move |(id, _)| {
            kind != ComponentKind::Transform && !undrawn[id.index() as usize]
        })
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
        assert!(surface.transform(hidden).is_err());
        let drawn: Vec<_> = surface
            .iter_with_kind(ComponentKind::EntityState)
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
        assert_eq!(surface.transform(hidden).unwrap().position.x, 3.0);
    }

    // AC 17d (coop--remote-presentation-timeline, research O50, O55, O56): both
    // surface pose reads add the emergence offset, the blended one by the same
    // alpha as the transform it rides; the raw `Transform` never carries it.
    #[test]
    fn surface_pose_reads_add_the_emergence_offset_and_raw_transform_keeps_none() {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(at(0.0));
        registry.snapshot_transforms();
        registry.set_component(id, at(4.0)).unwrap();
        let previous = Vec3::new(-1.0, 0.5, 0.0);
        let current = Vec3::new(-0.5, 0.25, 0.0);
        registry
            .set_emergence_offset(id, Some(previous), current)
            .unwrap();

        let surface = registry.presentation();
        assert_eq!(
            surface.transform(id).unwrap().position,
            Vec3::new(4.0, 0.0, 0.0) + current
        );
        for alpha in [0.0, 0.5, 1.0] {
            let blended = registry.interpolated_transform(id, alpha).unwrap().position;
            assert_eq!(
                surface.interpolated_transform(id, alpha).unwrap().position,
                blended + previous.lerp(current, alpha),
                "alpha {alpha}"
            );
        }
        assert_eq!(
            registry.get_component::<Transform>(id).unwrap().position,
            Vec3::new(4.0, 0.0, 0.0),
            "the raw Transform carries no offset"
        );

        // `None` keeps the previous value; the tick snapshot shifts it.
        registry
            .set_emergence_offset(id, None, Vec3::new(-0.2, 0.0, 0.0))
            .unwrap();
        assert_eq!(
            registry
                .presentation()
                .interpolated_transform(id, 0.0)
                .unwrap()
                .position,
            registry.interpolated_transform(id, 0.0).unwrap().position + previous
        );
        registry.snapshot_transforms();
        let surface = registry.presentation();
        for alpha in [0.0, 1.0] {
            assert_eq!(
                surface.interpolated_transform(id, alpha).unwrap().position,
                Vec3::new(3.8, 0.0, 0.0),
                "previous shifted to current with the transform at alpha {alpha}"
            );
        }
    }

    // AC 17g (research O52): a spawn starts at zero offset, despawn zeroes it,
    // and a spawn into the recycled slot starts at zero.
    #[test]
    fn spawn_and_despawn_zero_the_emergence_offset_for_a_recycled_slot() {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(at(1.0));
        assert_eq!(
            registry.presentation().transform(id).unwrap().position.x,
            1.0
        );
        registry
            .set_emergence_offset(id, Some(Vec3::ONE), Vec3::ONE)
            .unwrap();
        registry.despawn(id).unwrap();
        let recycled = registry.spawn(at(2.0));
        assert_eq!(recycled.index(), id.index());
        let surface = registry.presentation();
        assert_eq!(
            surface.transform(recycled).unwrap().position,
            at(2.0).position
        );
        assert_eq!(
            surface
                .interpolated_transform(recycled, 0.0)
                .unwrap()
                .position,
            at(2.0).position
        );
        assert!(registry.set_emergence_offset(id, None, Vec3::ONE).is_err());

        // Level unload despawns every entity, so it zeroes every offset too.
        registry
            .set_emergence_offset(recycled, Some(Vec3::ONE), Vec3::ONE)
            .unwrap();
        registry.clear_for_level_unload();
        let after_unload = registry.spawn(at(3.0));
        assert_eq!(after_unload.index(), recycled.index());
        assert_eq!(
            registry
                .presentation()
                .interpolated_transform(after_unload, 0.5)
                .unwrap()
                .position,
            at(3.0).position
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

    /// `source` with every whitespace character removed, so a call chain split
    /// across lines reads as one token run.
    fn squeezed(source: &str) -> String {
        source.chars().filter(|c| !c.is_whitespace()).collect()
    }

    /// The production part of a squeezed source: everything before its first
    /// inline `#[cfg(test)] mod <name> {` block.
    fn production_part(squeezed: &str) -> &str {
        let marker = "#[cfg(test)]mod";
        let mut from = 0;
        while let Some(at) = squeezed[from..].find(marker) {
            let start = from + at;
            let rest = &squeezed[start + marker.len()..];
            let name_len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            if rest[name_len..].starts_with('{') {
                return &squeezed[..start];
            }
            from = start + marker.len();
        }
        squeezed
    }

    /// Whether the receiver squeezed just before `at` is a presentation
    /// surface: a binding whose name mentions it, or a `presentation()` call.
    fn receiver_is_surface(squeezed: &str, at: usize) -> bool {
        let before = &squeezed[..at];
        if before.ends_with("presentation()") {
            return true;
        }
        let ident_start = before
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
            .map_or(0, |index| index + 1);
        before[ident_start..].contains("surface")
    }

    // AC 17d (coop--remote-presentation-timeline, research O50, O55): every
    // pose a draw path takes from the surface carries the emergence offset, so
    // no source reads `Transform` through the surface's generic component read
    // or its kind iterator; and the offset has one public setter, called in
    // production only from the shared emergence blend's seed, write and end.
    #[test]
    fn surface_pose_reads_and_the_emergence_offset_setter_stay_on_their_seams() {
        // Built from parts so this gate's own source does not match.
        let generic_read = [".get_component::", "<"].concat();
        let kind_iter = [".iter_with_kind(", "ComponentKind::", "Transform)"].concat();
        let setter_call = ["set_emergence", "_offset("].concat();
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        collect_rust_sources(&crates, &mut files);
        let mut transform_reads = Vec::new();
        let mut setter_callers = Vec::new();
        for path in &files {
            let Ok(source) = std::fs::read_to_string(path) else {
                continue;
            };
            let relative = relative_slashed(&crates, path);
            let squeezed = squeezed(&source);
            for (at, _) in squeezed.match_indices(&generic_read) {
                let ty = &squeezed[at + generic_read.len()..];
                let ty = &ty[..ty.find('>').unwrap_or(ty.len())];
                if ty.rsplit("::").next() == Some("Transform") && receiver_is_surface(&squeezed, at)
                {
                    transform_reads.push(relative.clone());
                }
            }
            for (at, _) in squeezed.match_indices(&kind_iter) {
                if receiver_is_surface(&squeezed, at) {
                    transform_reads.push(relative.clone());
                }
            }
            if relative.contains("test") {
                continue;
            }
            let production = production_part(&squeezed);
            for (at, _) in production.match_indices(&setter_call) {
                let before = &production[..at];
                if before.ends_with("fn") {
                    continue; // the definition
                }
                let caller = before
                    .rfind("fn")
                    .map(|fn_at| {
                        let name = &before[fn_at + 2..];
                        name[..name.find(['(', '<']).unwrap_or(name.len())].to_string()
                    })
                    .unwrap_or_default();
                setter_callers.push(format!("{relative}::{caller}"));
            }
        }
        assert!(
            transform_reads.is_empty(),
            "a pose is read through `transform` or `interpolated_transform`, \
             never the generic read or kind iterator: {transform_reads:?}"
        );
        setter_callers.sort();
        setter_callers.dedup();
        assert_eq!(
            setter_callers,
            [
                "netcode/src/emergence_blend.rs::end",
                "netcode/src/emergence_blend.rs::seed",
                "netcode/src/emergence_blend.rs::write",
            ],
            "only the shared emergence blend writes the offset in production"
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
