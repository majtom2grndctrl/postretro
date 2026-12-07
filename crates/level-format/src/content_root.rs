//! The content root a map belongs to: the folder its model handles,
//! textures and materials resolve from. Shared by the compiler, the runtime
//! and map tooling so the three agree.
//!
//! See: context/lib/build_pipeline.md §PNG Texture Pipeline

use std::path::{Path, PathBuf};

/// The map's grandparent folder: `content/<mod>/maps/x.map` →
/// `content/<mod>`. A map whose folder has no parent (`maps/x.map`,
/// `x.map`) belongs to `.`, never to an empty path.
pub fn content_root_for_map(map: &Path) -> PathBuf {
    map.parent()
        .and_then(Path::parent)
        .filter(|root| !root.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_in_a_mods_maps_folder_belongs_to_the_mod() {
        assert_eq!(
            content_root_for_map(Path::new("content/example/maps/e1m1.map")),
            PathBuf::from("content/example")
        );
        assert_eq!(
            content_root_for_map(Path::new("/work/content/dev/maps/x.prl")),
            PathBuf::from("/work/content/dev")
        );
    }

    #[test]
    fn a_map_with_no_grandparent_belongs_to_the_working_folder() {
        assert_eq!(
            content_root_for_map(Path::new("maps/x.map")),
            PathBuf::from(".")
        );
        assert_eq!(content_root_for_map(Path::new("x.map")), PathBuf::from("."));
    }
}
