// The skies a mod defines, as the one document the compiler reads them from.
// See: context/lib/resource_management.md §4.8

use std::path::Path;

use postretro_sky::SkyDocument;

/// The mod's evaluated skies, under its root. Written by tests and tools: a mod
/// authors skies in script, never here.
const SKIES_JSON: &str = "skies.json";

/// This mod's skies, or `None` when it defines none or they cannot be read. A
/// file that cannot be read warns here; what is wrong with a sky in it is
/// [`SkyDocument::check`]'s to say. Neither stops a build.
pub(crate) fn mod_skies(content_root: &Path) -> Option<SkyDocument> {
    let path = content_root.join(SKIES_JSON);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            warn_unread(&path, &error);
            return None;
        }
    };
    SkyDocument::from_json(&text)
        .inspect_err(|error| warn_unread(&path, error))
        .ok()
}

fn warn_unread(path: &Path, error: &dyn std::fmt::Display) {
    log::warn!(
        "[prl-build] {}: cannot read the mod's skies: {error}; every sky texture draws its own \
         PNG as a wall",
        path.display()
    );
}
