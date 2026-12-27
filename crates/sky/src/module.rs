// Which file is a mod's sky module: what the compiler and a development engine
// each evaluate.
// See: context/lib/scripting.md §2 (Sky declarations)

use std::path::{Path, PathBuf};

const NAMES: [&str; 2] = ["skies.ts", "skies.luau"];

/// The sky module at `mod_root`, or `None` when the mod has none. The error is
/// why none can be chosen.
pub fn sky_module(mod_root: &Path) -> Result<Option<PathBuf>, String> {
    let [ts, luau] = NAMES.map(|name| mod_root.join(name));
    match (ts.is_file(), luau.is_file()) {
        (true, true) => Err("the mod holds both skies.ts and skies.luau; delete one".to_owned()),
        (true, false) => Ok(Some(ts)),
        (false, true) => Ok(Some(luau)),
        (false, false) => Ok(None),
    }
}
