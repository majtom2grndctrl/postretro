use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) fn normalize_map_texture_name(name: &str) -> String {
    let lowered = name.to_lowercase().replace('\\', "/");
    lowered
        .strip_prefix("textures/")
        .map(str::to_owned)
        .unwrap_or(lowered)
}

/// Every texture file under one texture root, by the key a normalized map
/// name reads. Listing the root warns about each fault in it, so a build
/// lists it once and hands this to every reader.
pub(crate) struct TextureIndex {
    name_to_path: HashMap<String, PathBuf>,
}

impl TextureIndex {
    pub(crate) fn of_root(texture_root: &Path) -> Self {
        Self {
            name_to_path: build_name_to_path_map(texture_root),
        }
    }

    /// The bundle of `normalized`, a [`normalize_map_texture_name`] result.
    pub(super) fn bundle(&self, normalized: &str) -> TextureBundlePaths {
        resolve_texture_bundle_paths(&self.name_to_path, normalized)
    }

    /// The diffuse file of `normalized`, when the root holds one.
    // The library target classes no texture.
    #[allow(dead_code)]
    pub(crate) fn diffuse(&self, normalized: &str) -> Option<PathBuf> {
        self.bundle(normalized).diffuse
    }

    /// Whether a map texture name's bundle has an `_e` map, by the directory
    /// listing alone: nothing is read or decoded. Area-light exposure runs
    /// before the material stage, so this is how it tells an emitting face.
    // The library target resolves no area light.
    #[allow(dead_code)]
    pub(crate) fn has_emissive_map(&self, name: &str) -> bool {
        self.bundle(&normalize_map_texture_name(name))
            .emissive
            .is_some()
    }
}

pub(super) struct TextureBundlePaths {
    pub diffuse: Option<PathBuf>,
    pub specular: Option<PathBuf>,
    pub normal: Option<PathBuf>,
    pub emissive: Option<PathBuf>,
    /// `{name}_h.png` — the authored height map (white = raised). It is not a
    /// `.prm` slot of its own: the baker inverts it to depth and packs it into
    /// the specular slot's G channel. See `context/lib/resource_management.md`
    /// §4.6.
    pub height: Option<PathBuf>,
    /// `{name}_p.png` — the authored smoothness map. Like height it rides the
    /// specular slot (in B), widening it to four channels. See
    /// `context/lib/resource_management.md` §4.7.
    pub smoothness: Option<PathBuf>,
    /// `{name}_t.png` — the authored specular tint map, in the specular
    /// slot's A. Same section.
    pub tint: Option<PathBuf>,
}

/// Every slot of the bundle a map name names: `{normalized}{suffix}` for each
/// sibling suffix. Keys are `collection/stem` only, so a bare stem, or a
/// collection that has no such file, resolves nothing: there is no fallback to
/// another collection. Each non-empty suffix must also appear in
/// `materials.excludes` of `sdk/TrenchBroom/GameConfig.cfg`, or TrenchBroom
/// lists that sibling as a texture.
pub(super) fn resolve_texture_bundle_paths(
    name_to_path: &HashMap<String, PathBuf>,
    normalized: &str,
) -> TextureBundlePaths {
    let slot = |suffix: &str| name_to_path.get(&format!("{normalized}{suffix}")).cloned();
    TextureBundlePaths {
        diffuse: slot(""),
        specular: slot("_s"),
        normal: slot("_n"),
        emissive: slot("_e"),
        height: slot("_h"),
        smoothness: slot("_p"),
        tint: slot("_t"),
    }
}

/// Index every `{collection}/{stem}.png` under `texture_root` by its
/// lowercased `collection/stem`, the key TrenchBroom shows. A bare stem is
/// never a key.
pub(super) fn build_name_to_path_map(texture_root: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let collections = match std::fs::read_dir(texture_root) {
        Ok(entries) => entries,
        Err(err) => {
            log::warn!(
                "[prl-build] cannot read texture root {}: {err}",
                texture_root.display()
            );
            return map;
        }
    };
    let mut collection_dirs: Vec<PathBuf> = collections
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    collection_dirs.sort();
    for collection_path in collection_dirs {
        let Some(collection_name) = collection_path
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_lowercase)
        else {
            continue;
        };
        let Ok(files) = std::fs::read_dir(&collection_path) else {
            continue;
        };
        let mut file_paths: Vec<PathBuf> = files.flatten().map(|e| e.path()).collect();
        file_paths.sort();
        for file_path in file_paths {
            if !file_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .eq_ignore_ascii_case("png")
            {
                continue;
            }
            let Some(stem) = file_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_lowercase)
            else {
                continue;
            };
            let rel_key = format!("{collection_name}/{stem}");
            if let Some(existing) = map.get(&rel_key) {
                log::warn!(
                    "[prl-build] duplicate texture path '{rel_key}': found in {} and {}, using first found",
                    existing.display(),
                    file_path.display()
                );
            } else {
                map.insert(rel_key, file_path);
            }
        }
    }
    map
}
