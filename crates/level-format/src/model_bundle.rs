// A model texture's material bundle: the sibling files beside its base-color PNG.
// See: context/lib/build_pipeline.md §Baked texture mips · context/lib/resource_management.md §4

use std::path::{Path, PathBuf};

use crate::bundle_key::{
    BUNDLE_SIBLING_SUFFIXES, BundleSources, bundle_hash_for, filename_key_for,
};
use crate::surface_class::SurfaceClass;

/// Where a model texture's bundle inputs live. A sibling sits in the base-color
/// PNG's directory, named the base file's stem plus its suffix plus `.png`,
/// matched ASCII case-insensitively as world lookup matches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelBundlePaths {
    pub diffuse: PathBuf,
    /// One entry per [`BUNDLE_SIBLING_SUFFIXES`] suffix, in that order.
    pub siblings: [Option<PathBuf>; 6],
}

/// Resolve the siblings beside `base_color` from its directory listing. Two
/// files matching one suffix (only possible on a case-sensitive filesystem):
/// the first in sorted order wins, with a warning. An unreadable directory
/// resolves no sibling, with a warning.
pub fn model_bundle_paths(base_color: &Path) -> ModelBundlePaths {
    let mut paths = ModelBundlePaths {
        diffuse: base_color.to_path_buf(),
        siblings: Default::default(),
    };
    let Some(stem) = base_color.file_stem().and_then(|stem| stem.to_str()) else {
        return paths;
    };
    let directory = base_color.parent().unwrap_or_else(|| Path::new(""));
    let listing = if directory.as_os_str().is_empty() {
        std::fs::read_dir(".")
    } else {
        std::fs::read_dir(directory)
    };
    let entries = match listing {
        Ok(entries) => entries,
        Err(error) => {
            log::warn!(
                "[materials] cannot list {} for the siblings of {}: {error}; \
                 the texture bakes and loads diffuse-only",
                directory.display(),
                base_color.display()
            );
            return paths;
        }
    };
    let names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    for (slot, name) in pick_siblings(stem, names, base_color)
        .into_iter()
        .enumerate()
    {
        paths.siblings[slot] = name.map(|name| directory.join(name));
    }
    paths
}

/// Per suffix, the file name `stem{suffix}.png` matches among `names`,
/// ASCII case-insensitively; sorted-first wins and a second match warns.
fn pick_siblings(stem: &str, mut names: Vec<String>, base_color: &Path) -> [Option<String>; 6] {
    names.sort();
    std::array::from_fn(|slot| {
        let wanted = format!("{stem}{}.png", BUNDLE_SIBLING_SUFFIXES[slot]);
        let mut matches = names
            .iter()
            .filter(|name| name.eq_ignore_ascii_case(&wanted));
        let first = matches.next()?;
        for other in matches {
            log::warn!(
                "[materials] {first} and {other} both name the {} sibling of {}; using {first}",
                BUNDLE_SIBLING_SUFFIXES[slot],
                base_color.display()
            );
        }
        Some(first.clone())
    })
}

/// A model bundle input that could not be read.
#[derive(Debug, thiserror::Error)]
#[error("failed to read {}: {source}", path.display())]
pub struct ModelBundleReadError {
    pub path: PathBuf,
    #[source]
    pub source: std::io::Error,
}

/// A model texture's bundle, every present input read: what its key and its
/// bake are derived from.
#[derive(Clone, Debug)]
pub struct ModelBundle {
    paths: ModelBundlePaths,
    diffuse: Vec<u8>,
    siblings: [Option<Vec<u8>>; 6],
}

impl ModelBundle {
    /// Resolve and read the bundle whose base color is `base_color`. Fails
    /// when the base color or a resolved sibling cannot be read.
    pub fn read(base_color: &Path) -> Result<Self, ModelBundleReadError> {
        Self::read_paths(model_bundle_paths(base_color))
    }

    /// Read the bundle at already resolved `paths`.
    pub fn read_paths(paths: ModelBundlePaths) -> Result<Self, ModelBundleReadError> {
        let read = |path: &Path| {
            std::fs::read(path).map_err(|source| ModelBundleReadError {
                path: path.to_path_buf(),
                source,
            })
        };
        let diffuse = read(&paths.diffuse)?;
        let mut siblings: [Option<Vec<u8>>; 6] = Default::default();
        for (slot, path) in paths.siblings.iter().enumerate() {
            if let Some(path) = path {
                siblings[slot] = Some(read(path)?);
            }
        }
        Ok(Self {
            paths,
            diffuse,
            siblings,
        })
    }

    pub fn paths(&self) -> &ModelBundlePaths {
        &self.paths
    }

    /// Input `index` in digest order (0 diffuse, then each sibling suffix in
    /// [`BUNDLE_SIBLING_SUFFIXES`] order), with the file it came from.
    pub fn input(&self, index: usize) -> Option<(&Path, &[u8])> {
        match index {
            0 => Some((self.paths.diffuse.as_path(), self.diffuse.as_slice())),
            _ => {
                let slot = index - 1;
                Some((
                    self.paths.siblings.get(slot)?.as_deref()?,
                    self.siblings[slot].as_deref()?,
                ))
            }
        }
    }

    /// Whether any sibling resolved beside the base color.
    pub fn has_siblings(&self) -> bool {
        self.siblings.iter().any(Option::is_some)
    }

    /// Whether the bundle carries an `_e` map.
    pub fn has_emissive(&self) -> bool {
        self.siblings[2].is_some()
    }

    pub fn sources(&self) -> BundleSources<'_> {
        let [specular, normal, emissive, height, smoothness, tint] =
            std::array::from_fn(|slot| self.siblings[slot].as_deref());
        BundleSources {
            diffuse: Some(&self.diffuse),
            specular,
            normal,
            emissive,
            height,
            smoothness,
            tint,
            // The class table covers world and mover brushes, never a model.
            class: SurfaceClass::Opaque,
        }
    }

    /// The `.prm` filename key: the address the baker writes this bundle to.
    pub fn key(&self) -> [u8; 32] {
        filename_key_for(&self.sources())
    }

    /// The bundle hash a sidecar's header repeats for cache validation.
    pub fn bundle_hash(&self) -> [u8; 32] {
        bundle_hash_for(&self.sources())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Level;
    use postretro_test_log_capture::LogCapture;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "postretro_model_bundle_{label}_{}_{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn model_bundle_siblings_match_stem_and_suffix_ascii_case_insensitively() {
        let picked = pick_siblings(
            "Rifle",
            names(&[
                "Rifle.png",
                "RIFLE_S.PNG",
                "rifle_n.png",
                "rifle_e.Png",
                "rifle_sx.png",
                "rifle_h.jpg",
                "other_p.png",
                "rifle_t.png.bak",
            ]),
            Path::new("Rifle.png"),
        );
        assert_eq!(
            picked,
            [
                Some("RIFLE_S.PNG".to_string()),
                Some("rifle_n.png".to_string()),
                Some("rifle_e.Png".to_string()),
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn model_bundle_two_files_on_one_slot_take_the_sorted_first_and_warn() {
        let capture = LogCapture::start();
        let picked = pick_siblings(
            "rifle",
            names(&["rifle_n.png", "Rifle_N.png", "rifle.png"]),
            Path::new("rifle.png"),
        );
        // Byte order sorts uppercase first.
        assert_eq!(picked[1], Some("Rifle_N.png".to_string()));
        capture.assert_logged_once(Level::Warn, "both name the _n sibling");
    }

    #[test]
    fn model_bundle_without_siblings_keeps_the_diffuse_only_address() {
        let dir = temp_dir("diffuse_only");
        let base = dir.join("rifle.png");
        std::fs::write(&base, b"rifle-png").unwrap();
        // A sibling of another texture, and a directory spelled like a sibling.
        std::fs::write(dir.join("stock_n.png"), b"stock-normal").unwrap();
        std::fs::create_dir_all(dir.join("rifle_s.png")).unwrap();

        let bundle = ModelBundle::read(&base).unwrap();
        assert!(!bundle.has_siblings());
        assert_eq!(bundle.key(), *blake3::hash(b"rifle-png").as_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn model_bundle_with_every_sibling_keys_the_complete_bundle() {
        let dir = temp_dir("full");
        let base = dir.join("rifle.png");
        std::fs::write(&base, b"rifle-png").unwrap();
        for suffix in BUNDLE_SIBLING_SUFFIXES {
            std::fs::write(dir.join(format!("rifle{suffix}.png")), suffix.as_bytes()).unwrap();
        }

        let bundle = ModelBundle::read(&base).unwrap();
        assert!(bundle.has_siblings());
        assert!(bundle.has_emissive());
        let expected = bundle_hash_for(&BundleSources {
            diffuse: Some(b"rifle-png"),
            specular: Some(b"_s"),
            normal: Some(b"_n"),
            emissive: Some(b"_e"),
            height: Some(b"_h"),
            smoothness: Some(b"_p"),
            tint: Some(b"_t"),
            class: SurfaceClass::Opaque,
        });
        assert_eq!(bundle.key(), expected);
        assert_ne!(bundle.key(), *blake3::hash(b"rifle-png").as_bytes());
        for index in 0..7 {
            assert!(bundle.input(index).is_some(), "input {index} resolved");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn model_bundle_read_fails_on_a_missing_base_color() {
        let dir = temp_dir("missing");
        let error = ModelBundle::read(&dir.join("absent.png")).unwrap_err();
        assert_eq!(error.path, dir.join("absent.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
