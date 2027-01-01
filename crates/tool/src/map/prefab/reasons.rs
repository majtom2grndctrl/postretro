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
         held `--into` the second, and `extract --overwrite` that; the save leaves out the value \
         of each key it protects, so `set` those in {map} after it",
    /// No file for the prefab named. `close` ends the sentence, with those
    /// like it where there are some; `way` is how there comes to be one.
    NoPrefab { prefab, path, close, way } =>
        "there is no prefab `{prefab}`: no file {path}{close} {way}",
    /// A prefab file that does not read.
    UnreadPrefab { path, why } =>
        "{path} does not read as a map: {why}. Get that file back from git; failing that, only \
         the author can mend it",
    /// A prefab whose faces the map could not hold.
    OtherFormat { path, theirs, map, ours } =>
        "{path} is in format {theirs} and {map} in {ours}, and a prefab and its map share one; \
         only the author can bring them together, since TrenchBroom converts what is pasted from \
         one map into another",
    /// A prefab that holds what no instance may.
    HeldBack { path, why } =>
        "no map can hold an instance of {path}: {why}. `check {path}` lists all that keeps it \
         from use",
    /// `extract` of a group in the file of a prefab.
    FromPrefabFile { group, prefab, map } =>
        "{map} is the file of prefab `{prefab}`, and no verb could save or place an instance in \
         it. `place` `{prefab}` in a map, `ungroup` that instance, and `extract` the counterpart \
         of {group} there",
    /// `extract` of a group in an instance. `outer` is the outermost linked
    /// group around it, or the instance.
    InsideInstance { group, instance, map, outer } =>
        "{group} is inside {instance}, a prefab instance, and no prefab's instance holds one of \
         another. `clone {map} {outer} --by <x,y,z>`, `ungroup` that copy and each group in it \
         around the counterpart of {group}, `extract` that one, and `remove` what is left of the \
         copy",
    /// A name no prefab's file may have, given to a verb or by an instance.
    BadName { name } =>
        "`{name}` names no prefab: a name takes ASCII letters, digits, `_` and `-`, and is not \
         `Unnamed`",
    /// `extract` to a prefab there is.
    NameTaken { prefab, path } =>
        "there is a prefab `{prefab}` already, in {path}. Give another `--name`; `extract <map> \
         <group> --overwrite` saves an instance of `{prefab}` over it",
    /// `extract` to a name instances carry that has no file. `adopt` is the
    /// way to make it from one of them, or blank.
    NameHeld { prefab, path, maps, adopt } =>
        "{maps} holds instances of `{prefab}`, which has no file {path}, and their next update \
         would shift them all to a new prefab's pivot. Get that file back from git{adopt}; or give \
         another `--name`",
    /// `extract` to a name that a map which does not read may hold.
    UnreadMap { prefab, map, why } =>
        "{map} cannot be read: {why}. It may hold instances of `{prefab}`, which a new prefab's \
         pivot would shift at their next update. Run this again once that map reads, or is out \
         of the mod",
    /// `extract` of a group whose corners would leave the grid.
    OffAxes { group, way } =>
        "{group} is turned off the quarter turns, so a prefab's corners would land off the grid: \
         {way}",
    /// Copies whose inner names were typed apart.
    NamesDiffer { group, names, unlink, extract } =>
        "{group} and its copies name a group inside differently, {names}, and a prefab takes one \
         name. `{unlink}` first, to keep the names in {group}; then `{extract}`",
    /// A group inside whose link leads out.
    ReachesOut { group, link, inner, outside, map } =>
        "{inner} inside {group} is on `link:{link}` with {outside}, outside it, which could not \
         follow it once it is inside a prefab instance; `unlink {map} {inner}` first, which \
         changes nothing it holds",
    /// `extract --overwrite` or `--adopt` of a plain group. `lacks` says what
    /// it has none of for that.
    NoInstance { group, lacks, map } =>
        "{group} is no prefab instance, so it {lacks}; `extract {map} {group} --name <name> \
         --pivot <x,y,z>` makes one of it",
    /// `extract --adopt` for a prefab there is.
    HasFile { prefab, path, map } =>
        "prefab `{prefab}` has its file, {path}, and `--adopt` only makes a missing one. \
         `update-prefabs {prefab} {map}` brings the instances there to it, and says how to get \
         past each it leaves alone",
    /// `extract --adopt` where the instance stands as no prefab can be taken
    /// from it. `way` names another that will do, or how to keep this one.
    Unadoptable { group, why, way } =>
        "{group} {why}, so no prefab can be made of it where it stands; {way}",
    /// `extract --adopt` where copies give the prefab other names.
    NamedApart { group, prefab, names, unlink, extract } =>
        "{group} names prefab `{prefab}`, and has copies that do not: {names}. `{unlink}` first, \
         which leaves them the names they have; then `{extract}`",
    /// `extract --adopt` where copies stand as nothing can be rebuilt.
    /// `copies` says how each does.
    CopyMisplaced { group, copies, unlink, extract } =>
        "{group} has copies no prefab can be rebuilt in: {copies}. `{unlink}` first, which changes \
         nothing they hold; then `{extract}`",
    /// `extract --overwrite` where a save would drop the prefab's change.
    ChangedSince { group, prefab, way } =>
        "the name of {group} does not give the version prefab `{prefab}` has now, so a save \
         could drop a change made there since; {way}",
    /// `extract --overwrite` of an instance whose references go by its values
    /// for keys the prefab keeps its own for. `ways` says what each way out
    /// does, and `extract` is this run again.
    Severs { prefab, values, cuts, ways, extract } =>
        "prefab `{prefab}` keeps its own {values}, and these would no longer reach there what they do \
         here: {cuts}. {ways}; then `{extract}`",
    /// `rename-texture` inside instances of a prefab that is not in the run.
    /// `run` is the run with every such prefab's file added.
    KeepsOldName { instances, path, old, run } =>
        "{instances}, and {path} keeps `{old}`, so the next `update-prefabs` would undo the \
         rename there; `{run}` renames in the prefab too",
    /// An instance already where one would go. `holder` is the term for an
    /// entity in it by label.
    Stands { instance, prefab, map, holder } =>
        "{instance} is an instance of `{prefab}` with that pivot and turn already; `set {map} \
         {holder} <key>=<value>` changes a value it protects, and `remove {map} {instance}` takes \
         it away",
    /// Entities of an instance that no label, place or keys tell from each
    /// other, where a guess would decide whose value goes where. `held` says
    /// what each holds, and `settle` which labels to set, and what that keeps.
    Unsettled { labels, instance, why, held, settle } =>
        "nothing tells which of the prefab's {labels} each of these in {instance} is: none has a \
         label, {why}, and a guess could give a value to the wrong one. {held}. {settle}",
    /// Protected values that take references inside their instance from what
    /// they reach. `cuts` says which and from what, `keep` gives values that
    /// do not, and `both` makes the references the instance's to give too.
    CutsReference { instance, values, cuts, keep, both } =>
        "{instance} cannot hold {values}: {cuts}, and a protected value never changes what a \
         reference inside its instance reaches. Either {keep}; or {both}",
    /// As [`Reason::CutsReference`], over the tag of a pool or of its members.
    CutsPool { instance, values, cuts, both } =>
        "{instance} cannot hold {values}: {cuts}, and a protected value never changes what a \
         reference inside its instance reaches. The old tag cannot stay beside the new one, since \
         an attack pool shares its tags and its members with no other: {both}",
    /// Protected values that turn references inside their instance to what
    /// they did not reach, or that no other name would mend.
    TurnsReference { instance, values, cuts, keep } =>
        "{instance} cannot hold {values}: {cuts}, and a protected value never changes what a \
         reference inside its instance reaches; {keep}",
}

reasons! {
    /// What no prefab may hold: `place` and `extract` refuse it, and `check`
    /// finds it in a prefab file.
    Unfit:

    /// An entity that protects the key the verbs find it by.
    ProtectsLabel { entity, file } =>
        "{entity} protects `label`, the key that `place` and `update-prefabs` find it by; \
         `unprotect {file} {entity} label`",
    /// A protected entity with no label. `protects` says whether it does or
    /// was asked to.
    NoLabel { entity, protects, keys, file } =>
        "{entity} {protects} `{keys}` with no `label`, which `place` and `update-prefabs` find it \
         by; `set {file} {entity} label=<name>` with a name nothing else in the prefab has",
    /// A label a protected entity shares. `first` parts those that would
    /// take a new one together, or is blank.
    SharedLabel { entities, label, first, file } =>
        "{entities} share the `label` `{label}`, and a protected entity needs one of its own; \
         {first}`set {file} <one of them> label=<name>`",
    /// An instance of another prefab.
    HoldsInstance { instance, file } =>
        "{instance} is a prefab instance, and no prefab holds one; `ungroup {file} {instance}` \
         leaves what it holds",
    /// A locked region.
    HoldsLocked { region } =>
        "{region} is a locked region, which no verb copies; only the author can unlock it",
}
