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
        (!self.registry.undrawn[index] && !self.registry.withheld.contains(&id)).then_some(index)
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
        let EntityRegistry {
            undrawn, withheld, ..
        } = self.registry;
        self.registry.iter_with_kind(kind).filter(move |(id, _)| {
            kind != ComponentKind::Transform
                && !undrawn[id.index() as usize]
                && !withheld.contains(id)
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

    #[test]
    fn what_is_withheld_from_the_local_view_is_drawn_again_once_it_is_not() {
        let mut registry = EntityRegistry::new();
        let shown = registry.spawn(at(1.0));
        let withheld = registry.spawn(at(2.0));
        let drawn = |registry: &EntityRegistry| -> Vec<EntityId> {
            let surface = registry.presentation();
            let all = surface.iter_with_kind(ComponentKind::EntityState);
            all.map(|(id, _)| id).collect()
        };

        registry.withhold_from_local_view([withheld].into());
        let generation = registry.presentation().drawn_generation();
        assert_eq!(drawn(&registry), [shown]);
        assert!(registry.presentation().transform(withheld).is_err());
        assert!(registry.exists(withheld));
        registry.withhold_from_local_view([withheld].into());
        assert_eq!(registry.presentation().drawn_generation(), generation);

        // Showing an entity that is ready to draw does not hand it over.
        registry.set_drawn(withheld, false).unwrap();
        registry.set_drawn(withheld, true).unwrap();
        assert!(!registry.presentation().draws(withheld));

        registry.withhold_from_local_view(Default::default());
        assert_eq!(drawn(&registry), [shown, withheld]);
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
                "entities/src/registry/slots.rs",
            ],
            "only the registry and its presentation surface read the drawn flag"
        );
    }

    /// `source` with every whitespace character removed, so a call chain split
    /// across lines reads as one token run.
    fn squeezed(source: &str) -> String {
        source.chars().filter(|c| !c.is_whitespace()).collect()
    }

    /// `source` with comments and the contents of string and char literals
    /// removed (line breaks kept), so neither prose nor a literal reads as
    /// code and a brace inside one never counts.
    fn code_only(source: &str) -> String {
        let chars: Vec<char> = source.chars().collect();
        let is_ident = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let mut out = String::with_capacity(source.len());
        let mut index = 0;
        while index < chars.len() {
            let c = chars[index];
            let next = chars.get(index + 1).copied();
            // A raw string's hash count: `r"`, `r#"`, `br##"`, ...
            let raw_hashes = (c == 'r'
                && (!is_ident(index.checked_sub(1).and_then(|at| chars.get(at)))
                    || (chars[index - 1] == 'b'
                        && !is_ident(index.checked_sub(2).and_then(|at| chars.get(at))))))
            .then(|| {
                let hashes = chars[index + 1..].iter().take_while(|&&c| c == '#').count();
                (chars.get(index + 1 + hashes) == Some(&'"')).then_some(hashes)
            })
            .flatten();
            let skip_to = if c == '/' && next == Some('/') {
                chars[index..]
                    .iter()
                    .position(|&c| c == '\n')
                    .map_or(chars.len(), |end| index + end)
            } else if c == '/' && next == Some('*') {
                let mut depth = 0;
                let mut at = index;
                while at < chars.len() {
                    match (chars[at], chars.get(at + 1).copied()) {
                        ('/', Some('*')) => {
                            depth += 1;
                            at += 2;
                        }
                        ('*', Some('/')) => {
                            depth -= 1;
                            at += 2;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => at += 1,
                    }
                }
                at
            } else if let Some(hashes) = raw_hashes {
                let close: Vec<char> = std::iter::once('"')
                    .chain(std::iter::repeat_n('#', hashes))
                    .collect();
                let body = index + 2 + hashes;
                out.push('"');
                (body..chars.len())
                    .find(|&at| chars[at..].starts_with(&close))
                    .map_or(chars.len(), |at| at + close.len())
            } else if c == '"' {
                let mut at = index + 1;
                while at < chars.len() && chars[at] != '"' {
                    at += if chars[at] == '\\' { 2 } else { 1 };
                }
                out.push('"');
                (at + 1).min(chars.len())
            } else if c == '\'' && next == Some('\\') {
                // An escaped char literal: its closing quote follows the
                // escaped character.
                chars[(index + 3).min(chars.len())..]
                    .iter()
                    .position(|&c| c == '\'')
                    .map_or(chars.len(), |end| index + 3 + end + 1)
            } else if c == '\'' && chars.get(index + 2) == Some(&'\'') {
                index + 3
            } else {
                out.push(c);
                index += 1;
                continue;
            };
            out.extend(chars[index..skip_to].iter().filter(|&&c| c == '\n'));
            index = skip_to;
        }
        out
    }

    /// `code` with every inline `#[cfg(test)] mod <name> { ... }` body
    /// removed, so only production code remains. `code` is [`code_only`]
    /// output, so its braces balance.
    fn production_part(code: &str) -> String {
        let squeezed = squeezed(code);
        let marker = "#[cfg(test)]mod";
        let mut production = String::with_capacity(squeezed.len());
        let mut from = 0;
        while let Some(at) = squeezed[from..].find(marker) {
            let start = from + at;
            let rest = &squeezed[start + marker.len()..];
            let name_len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            if !rest[name_len..].starts_with('{') {
                production.push_str(&squeezed[from..start + marker.len()]);
                from = start + marker.len();
                continue;
            }
            production.push_str(&squeezed[from..start]);
            let body = start + marker.len() + name_len;
            let mut depth = 0usize;
            let mut end = squeezed.len();
            for (offset, c) in squeezed[body..].char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = body + offset + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            from = end;
        }
        production.push_str(&squeezed[from..]);
        production
    }

    /// The names a squeezed source binds a presentation surface to:
    /// `let <name> = <expr>.presentation();` and a `<name>: PresentationSurface`
    /// parameter or field, borrowed or not.
    fn surface_bindings(squeezed: &str) -> Vec<String> {
        let is_ident =
            |name: &str| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        let mut names = Vec::new();
        for (at, _) in squeezed.match_indices(".presentation();") {
            let before = &squeezed[..at];
            let statement = &before[before.rfind([';', '{', '}']).map_or(0, |i| i + 1)..];
            let Some(binding) = statement.strip_prefix("let") else {
                continue;
            };
            let Some(name) = binding.split(['=', ':']).next() else {
                continue;
            };
            // Squeezed, `let mut x` reads `letmutx`: keep both readings.
            for name in [Some(name), name.strip_prefix("mut")].into_iter().flatten() {
                if is_ident(name) {
                    names.push(name.to_string());
                }
            }
        }
        for (at, _) in squeezed.match_indices("PresentationSurface") {
            // Back over a lifetime and a borrow: `name:&'aPresentationSurface`.
            let mut before = &squeezed[..at];
            if let Some(tick) = before.rfind('\'')
                && is_ident(&before[tick + 1..])
            {
                before = &before[..tick];
            }
            let before = before.strip_suffix('&').unwrap_or(before);
            // A type path (`registry::PresentationSurface`) binds nothing.
            let Some(before) = before.strip_suffix(':').filter(|b| !b.ends_with(':')) else {
                continue;
            };
            let start = before
                .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
                .map_or(0, |index| index + 1);
            if is_ident(&before[start..]) {
                names.push(before[start..].to_string());
            }
        }
        names
    }

    /// Whether the receiver squeezed just before `at` is a presentation
    /// surface: a `presentation()` call, a binding whose name mentions it, or
    /// one of the source's `bindings`.
    fn receiver_is_surface(squeezed: &str, at: usize, bindings: &[String]) -> bool {
        let before = &squeezed[..at];
        if before.ends_with("presentation()") {
            return true;
        }
        let ident_start = before
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
            .map_or(0, |index| index + 1);
        let receiver = &before[ident_start..];
        receiver.contains("surface") || bindings.iter().any(|name| name == receiver)
    }

    /// Whether `relative`, slash-joined, is a test-only source: a test file,
    /// fixture or harness, or one under a `tests` or `*_tests` directory.
    fn is_test_source(relative: &str) -> bool {
        let mut components: Vec<&str> = relative.split('/').collect();
        let file = components.pop().unwrap_or("");
        let stem = file.strip_suffix(".rs").unwrap_or(file);
        components
            .iter()
            .any(|dir| *dir == "tests" || *dir == "benches" || dir.ends_with("_tests"))
            || stem == "tests"
            || stem.ends_with("_test")
            || stem.ends_with("_tests")
            || ["test_fixture", "test_support", "test_harness"]
                .iter()
                .any(|part| stem.contains(part))
    }

    /// How many times `code` ([`code_only`] output) reads `Transform` through
    /// a presentation surface's generic component read or kind iterator.
    fn surface_transform_reads(code: &str) -> usize {
        let generic_read = ".get_component::<";
        let kind_iter = ".iter_with_kind(";
        let squeezed = squeezed(code);
        let bindings = surface_bindings(&squeezed);
        let names_transform = |path: &str, end: char| {
            path[..path.find(end).unwrap_or(path.len())]
                .rsplit("::")
                .next()
                == Some("Transform")
        };
        let generic = squeezed.match_indices(generic_read).filter(|&(at, _)| {
            names_transform(&squeezed[at + generic_read.len()..], '>')
                && receiver_is_surface(&squeezed, at, &bindings)
        });
        let kind = squeezed.match_indices(kind_iter).filter(|&(at, _)| {
            names_transform(&squeezed[at + kind_iter.len()..], ')')
                && receiver_is_surface(&squeezed, at, &bindings)
        });
        generic.count() + kind.count()
    }

    // The gate below reads source text: a fully qualified kind, a surface bound
    // under any name, a production function after an inline test module, and
    // a non-test crate whose name mentions tests are each read as code; prose,
    // literals and plain registry reads are not.
    #[test]
    fn surface_source_scan_reads_code_not_names_or_prose() {
        let reads = |source: &str| surface_transform_reads(&code_only(source));
        assert_eq!(
            reads(
                r#"let surface = registry.presentation();
                for (id, pose) in surface.iter_with_kind(postretro_entities::ComponentKind::Transform) {}"#
            ),
            1,
            "a fully qualified kind"
        );
        assert_eq!(
            reads(
                r#"let view = registry.presentation();
                let raw = registry.get_component::<Transform>(id);
                let drawn = view.get_component::<postretro_entities::Transform>(id);"#
            ),
            1,
            "a surface bound under another name, beside a registry read"
        );
        assert_eq!(
            reads(
                r#"fn draw(drawn: &'a PresentationSurface<'a>, registry: &EntityRegistry) {
                    drawn.iter_with_kind(ComponentKind::Transform);
                    registry.iter_with_kind(ComponentKind::Transform);
                }"#
            ),
            1,
            "a surface parameter"
        );
        assert_eq!(
            reads(
                r#"// surface.get_component::<Transform>(id)
                let note = "surface.get_component::<Transform>(id)";"#
            ),
            0,
            "prose and literals"
        );
        let production = production_part(&code_only(
            r#"#[cfg(test)]
            mod tests {
                fn inside() { let brace = '{'; let text = "}"; }
            }
            fn after() {}"#,
        ));
        assert!(production.contains("fnafter()"), "{production}");
        assert!(!production.contains("fninside()"), "{production}");
        assert!(!is_test_source("test-log-capture/src/lib.rs"));
        for test in [
            "netcode/src/client/emergence_tests.rs",
            "netcode/src/remote_presentation_emergence_test.rs",
            "netcode/src/predict_reconcile_relay_test_fixtures.rs",
            "postretro/src/level_load/test_support.rs",
            "postretro/src/host_activations/conditioned_tests/late_join.rs",
            "postretro/tests/smoke.rs",
        ] {
            assert!(is_test_source(test), "{test}");
        }
    }

    // AC 17d (coop--remote-presentation-timeline, research O50, O55): every
    // pose a draw path takes from the surface carries the emergence offset, so
    // no source reads `Transform` through the surface's generic component read
    // or its kind iterator; and the offset has one public setter, called in
    // production only from the shared emergence blend's seed, write and end.
    #[test]
    fn surface_pose_reads_and_the_emergence_offset_setter_stay_on_their_seams() {
        let setter_call = "set_emergence_offset(";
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
            let code = code_only(&source);
            if surface_transform_reads(&code) > 0 {
                transform_reads.push(relative.clone());
            }
            if is_test_source(&relative) {
                continue;
            }
            let production = production_part(&code);
            for (at, _) in production.match_indices(setter_call) {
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
