//! Every reason a prefab verb refuses or skips over a prefab or an instance.
//! Each message names the command that gets past it, or says that only the
//! author can, as `map::blocked`'s do.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use crate::map::blocked::reasons;

reasons! {
    /// What blocks a prefab verb.
    Reason:

    /// `place` into the file of a prefab.
    InPrefabFile { prefab, map } =>
        "{map} is the file of prefab `{prefab}`, and no prefab holds an instance of another. To \
         put one's contents in another, `place` both in a map, `ungroup` the first, `put` what it \
         held `--into` the second, and `extract --overwrite` that",
    /// No file for the prefab named. `close` names those like it, or is
    /// blank.
    NoPrefab { prefab, path, close } =>
        "there is no prefab `{prefab}`: no file {path}{close}. `extract <map> <group> --name \
         {prefab} --pivot <x,y,z>` makes one from a group",
    /// A prefab file that does not read.
    UnreadPrefab { path, why } =>
        "{path} does not read as a map: {why}. Mend that file, or get it back from git",
    /// A prefab whose faces the map could not hold.
    OtherFormat { path, theirs, map, ours } =>
        "{path} is in format {theirs} and {map} in {ours}, and a prefab and its map share one; \
         only the author can bring them together, since TrenchBroom converts what is pasted from \
         one map into another",
    /// A prefab that holds what no instance may.
    HeldBack { path, why } =>
        "no map can hold an instance of {path}: {why}. `check {path}` lists all that keeps it \
         from use",
    /// An instance already where one would go. `holder` is the term for an
    /// entity in it by label.
    Stands { instance, prefab, map, holder } =>
        "{instance} is an instance of `{prefab}` with that pivot and turn already; `set {map} \
         {holder} <key>=<value>` changes a value it protects, and `remove` takes \
         it away",
}
