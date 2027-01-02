//! What every edit verb's `--help` shares, and the page built around one
//! verb's own text. That text lives in its family's `entry`: `keys`, `rigid`,
//! `containers`, `texture` or `geometry`. A verb with a whole page of its own
//! is matched first.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::{SELECTION, apply, containers, geometry, keys, merge, new, rigid, texture, update};

/// One verb's own text: its usage, what it does, and the options only it
/// takes.
pub(super) type Entry = (&'static str, &'static str, &'static str);

const EDIT_OPTIONS: &str = "\
OPTIONS:
  --all      edit every object the selection matches, each once; descriptors
             that each name one object need no --all
  --dry-run  print the report and write nothing
  --resolve <note>
             remove that map_note in the same write, once, even when the
             run also removes or changes it; a note inside a linked
             instance goes from every instance. Anything but a map_note
             refuses. A --resolve or --into that names nothing or several
             objects refuses along with the run's other refusals
  --force-lock
             edit objects inside a locked region, flagging each; a locked
             region's own entities, brushes and name stay out of reach.
             Pass it only when the author asks for it
  --with-refs
             rewrite the map references that reached what a rename
             renames, each found as a build finds it. A removal that
             would leave one always refuses
  --json     print one JSON object on stdout: the report, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help";

const EDIT_EXIT: &str = "\
EXIT STATUS:
  0  done, or nothing to change
  1  refused, and nothing written: nothing matches; the selection names
     more than one object without --all, other than by descriptors that
     each name one; a not: names a class, key, region or the like that
     the map lacks; a key, value or object the edit
     cannot take, for any object; a locked region; a map reference
     that a rename or removal would take from what it reached; a light the
     compiler would refuse; a linked group that cannot be edited alike; a
     vertex taken off the grid; a copy that exactly duplicates another
     object; the file changed on disk or is read-only; a postretro.toml
     above the map that does not read
  2  bad arguments, a malformed term, or a map that cannot be read";

const EDIT_AFTER: &str = "\
The report lists every object the edit changed with its old and new
descriptor, and every untouched object whose ~N descriptor the write shifted
(readdressed). The file is replaced atomically; untouched objects stay byte
for byte, and a changed one prints as TrenchBroom prints it. An entity's
// brush N comments renumber, and // entity N comments too when the file's
were TrenchBroom's exact 0..n sequence (a remove, add or clone shifts them).
TrenchBroom does not reload a map changed on disk: reopen
it there before saving, or that save undoes the edit. The next run warns if
a later save dropped the edit. An edit inside a TrenchBroom linked group
lands in every instance of its link, each in its own frame.";

/// The help text for one edit verb, or `None` for a read verb.
pub(super) fn verb(name: &str) -> Option<String> {
    match name {
        "apply" => return Some(apply::APPLY.to_string()),
        "merge" => return Some(merge::MERGE.to_string()),
        "new" => return Some(new::NEW.to_string()),
        "rename-texture" => return Some(texture::RENAME_TEXTURE.to_string()),
        "update-prefabs" => return Some(update::UPDATE_PREFABS.to_string()),
        "brush" => return Some(format!("{}\n\n{EDIT_AFTER}", geometry::BRUSH)),
        "face" => return Some(texture::FACE.to_string()),
        "layer" => return Some(format!("{}\n\n{EDIT_AFTER}", containers::LAYER)),
        _ => {}
    }
    let (usage, about, extra) = keys::entry(name)
        .or_else(|| containers::entry(name))
        .or_else(|| rigid::entry(name))
        .or_else(|| texture::entry(name))
        .or_else(|| geometry::entry(name))?;
    let about = match name {
        "rotate" | "mirror" => format!("{about}\n\n{}", rigid::TURNED),
        _ if name.starts_with("face ") => format!("{about}\n\n{}", texture::FACE_SELECTION),
        _ => about.to_string(),
    };
    let mut text = format!("{about}\n\n{EDIT_AFTER}\n\nUSAGE:\n  {usage}\n\n");
    // `place` names a prefab where the others select, and `extract` takes one
    // group.
    let exit = match name {
        "place" => containers::PLACE_EXIT,
        "extract" => containers::EXTRACT_EXIT,
        _ => EDIT_EXIT,
    };
    if name != "place" {
        text.push_str(SELECTION);
        text.push_str("\n\n");
    }
    let options = if !matches!(name, "place" | "extract") {
        EDIT_OPTIONS.to_string()
    } else {
        let (head, tail) = EDIT_OPTIONS
            .split_once("  --all ")
            .expect("EDIT_OPTIONS lists --all");
        let (_, tail) = tail
            .split_once("  --dry-run ")
            .expect("EDIT_OPTIONS lists --dry-run after --all");
        format!("{head}  --dry-run {tail}")
    };
    if matches!(
        name,
        "rotate"
            | "mirror"
            | "clone"
            | "retexture"
            | "face set"
            | "face align"
            | "face copy"
            | "push"
            | "clip"
            | "carve"
            | "intersect"
            | "group"
            | "put"
            | "ungroup"
            | "unlink"
            | "place"
            | "extract"
            | "protect"
            | "unprotect"
    ) {
        // These verbs take no --with-refs: they rename nothing, and what they
        // remove is brushes and groups, which no key references.
        let (head, tail) = options
            .split_once("  --with-refs\n")
            .expect("EDIT_OPTIONS lists --with-refs");
        let (_, tail) = tail
            .split_once("  --json ")
            .expect("EDIT_OPTIONS lists --json after --with-refs");
        text.push_str(head);
        text.push_str("  --json ");
        text.push_str(tail);
    } else {
        text.push_str(&options);
    }
    if !extra.is_empty() {
        text.push('\n');
        text.push_str(extra);
    }
    text.push_str("\n\n");
    text.push_str(exit);
    Some(text)
}
