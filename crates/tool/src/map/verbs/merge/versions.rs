//! The versions a merge joins: read from three files or from git, and then
//! as maps whose lines all end as those of `ours` do.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::path::Path;

use crate::map::dialect::Dialect;
use crate::map::document::Document;
use crate::map::git;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::output::Failure;
use crate::map::query::diff;
use crate::map::query::diff::report::Sizes;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::three_way::Changes;
use crate::map::verbs::refusal::Refusal;
use crate::map::view::containers::Warning;

pub(super) struct Version {
    /// A file as typed, or a commit.
    pub(super) name: String,
    /// `None` for a common version that had no such map.
    text: Option<String>,
}

pub(super) struct Versions {
    /// At least one.
    pub(super) bases: Vec<Version>,
    pub(super) ours: Version,
    pub(super) theirs: Version,
    /// The `ours` git stopped with, where the file changed since.
    stopped_with: Option<String>,
    /// The command that tells git the map is merged.
    pub(super) add: Option<String>,
    /// The command that writes the versions git holds to files.
    write_out: Option<String>,
    /// Whether an error over a version names it as the file.
    are_files: bool,
}

/// The versions as maps.
pub(super) struct Read {
    pub(super) bases: Vec<Option<Held>>,
    pub(super) ours: Held,
    pub(super) theirs: Held,
}

/// A version's map, and what it prints.
pub(super) struct Held {
    pub(super) document: Document,
    pub(super) text: String,
}

impl Held {
    fn of(document: Document) -> Self {
        let text = document.print();
        Self { document, text }
    }
}

impl Versions {
    pub(super) fn of_files(files: [&String; 3]) -> Result<Self, Refusal> {
        let read = |file: &String| {
            let text = std::fs::read(Path::new(file))
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    String::from_utf8(bytes)
                        .map_err(|_| "not UTF-8 text; the compiler refuses it too".to_string())
                })
                .map_err(|message| Refusal::failure(Some(file.clone()), Failure::Input(message)))?;
            Ok(Version {
                name: file.clone(),
                text: Some(text),
            })
        };
        let [base, ours, theirs] = files.map(read);
        Ok(Self {
            bases: vec![base?],
            ours: ours?,
            theirs: theirs?,
            stopped_with: None,
            add: None,
            write_out: None,
            are_files: true,
        })
    }

    /// The versions of the merge git stopped over `map`.
    pub(super) fn of_stop(map: &str) -> Result<Self, Refusal> {
        let stop = git::stop(Path::new(map)).map_err(|message| {
            Refusal::failure(Some(map.to_string()), Failure::Refused(message))
        })?;
        let version = |version: git::Version| Version {
            name: version.name,
            text: Some(version.text),
        };
        let bases = stop.bases.into_iter().map(|base| Version {
            name: base.name,
            text: base.text,
        });
        Ok(Self {
            bases: bases.collect(),
            ours: version(stop.ours),
            theirs: version(stop.theirs),
            stopped_with: stop.stopped_with,
            add: Some(stop.add),
            write_out: Some(stop.write_out),
            are_files: false,
        })
    }

    /// Parse each version, and refuse what no merge can be made of. `target`
    /// is the map the merge writes.
    pub(super) fn read(&self, target: &str) -> Result<Read, Refusal> {
        let failure = |side: &str, version: &Version, failure: fn(String) -> Failure, why: &str| {
            let (file, message) = match self.are_files {
                true => (version.name.clone(), why.to_string()),
                false => (
                    target.to_string(),
                    format!("{side}, {}: {why}", version.name),
                ),
            };
            Refusal::failure(Some(file), failure(message))
        };
        let parse = |side: &str, version: &Version, newline: Option<&str>| {
            let text = version.text.as_deref().unwrap_or_default();
            let text = match newline {
                Some(newline) => with_line_ends(text, newline),
                None => text.to_string(),
            };
            Document::parse(text)
                .map(Held::of)
                .map_err(|error| failure(side, version, Failure::Input, &error.to_string()))
        };
        let side = |side: &str, version: &Version, newline: Option<&str>| {
            let map = parse(side, version, newline)?;
            match shared_ids(&map.document) {
                Some(why) => Err(failure(side, version, Failure::Refused, &why)),
                None => Ok(map),
            }
        };
        let ours = side("ours", &self.ours, None)?;
        // Where git or an editor stored the same lines with other ends, no
        // object differs.
        let theirs = side("theirs", &self.theirs, Some(ours.document.newline))?;
        let bases = self.bases.iter().map(|base| match &base.text {
            Some(_) => parse("the base", base, Some(ours.document.newline)).map(Some),
            None => Ok(None),
        });
        Ok(Read {
            bases: bases.collect::<Result<_, Refusal>>()?,
            ours,
            theirs,
        })
    }

    /// Why no merge can be made of `read`, if its versions state their faces
    /// in more than one format: a file states one for all of them.
    pub(super) fn formats_apart(&self, read: &Read) -> Option<String> {
        let sides = [
            ("ours", &self.ours, &read.ours),
            ("theirs", &self.theirs, &read.theirs),
        ];
        let bases = self.bases.iter().zip(&read.bases);
        let bases = bases.filter_map(|(version, held)| Some(("the base", version, held.as_ref()?)));
        // A base without a face is of either.
        let bases = bases.filter(|(.., held)| has_faces(&held.document));
        let stated = sides.into_iter().chain(bases);
        let stated = stated.filter_map(|(side, version, held)| {
            let format = Dialect::of(&held.document).ok()?;
            Some((format, format!("{side} ({})", version.name)))
        });
        let (valve, standard): (Vec<_>, Vec<_>) =
            stated.partition(|(format, _)| *format == Dialect::Valve);
        if valve.is_empty() || standard.is_empty() {
            return None;
        }
        let named = |versions: Vec<(Dialect, String)>| {
            let verb = if versions.len() == 1 { "is" } else { "are" };
            let format = versions[0].0.header_name();
            let names: Vec<String> = versions.into_iter().map(|(_, name)| name).collect();
            format!("{} {verb} in format {format}", names.join(" and "))
        };
        let files = match &self.write_out {
            Some(command) => format!(
                " `{command}` writes the versions to files, in the top folder of the repository. \
                 Merge those by name, then stage the map."
            ),
            None => String::new(),
        };
        Some(format!(
            "{}, and {}, and a map holds one format; nothing written. Bring them into one format \
             first, worldspawn's keys with them, then merge again. Only the author can, since \
             TrenchBroom converts what is pasted from one map into another.{files}",
            named(standard),
            named(valve)
        ))
    }

    /// The three files as typed, for a merge of files.
    pub(super) fn files(&self) -> Option<Vec<String>> {
        let files = self.bases.iter().chain([&self.ours, &self.theirs]);
        let files = files.map(|version| shell_word(&version.name).into_owned());
        self.are_files.then(|| files.collect())
    }

    /// What the file holds otherwise than the `ours` git stopped with.
    pub(super) fn since_stop(&self, map: &Path, read: &Read) -> Option<Changes> {
        let text = with_line_ends(self.stopped_with.as_deref()?, read.ours.document.newline);
        let stopped = Document::parse(text).ok()?;
        let sizes = TextureSizes::for_map(map);
        let (old, new) = (Index::build(&stopped), Index::build(&read.ours.document));
        let sizes = Sizes {
            old: &sizes,
            new: &sizes,
        };
        Some(Changes::between(
            &old,
            &new,
            &diff::diff(&old, &new, &sizes),
        ))
    }
}

fn with_line_ends(text: &str, newline: &str) -> String {
    let text = text.replace("\r\n", "\n");
    match newline {
        "\n" => text,
        newline => text.replace('\n', newline),
    }
}

fn has_faces(map: &Document) -> bool {
    let brushes = map.entities.iter().flat_map(|entity| &entity.brushes);
    brushes.flat_map(|brush| &brush.faces).next().is_some()
}

/// Why `map` cannot be a side of a merge, if two of its groups or layers
/// share an id: nothing in it says which holds what.
fn shared_ids(map: &Document) -> Option<String> {
    let index = Index::build(map);
    let shared = index
        .view
        .warnings
        .iter()
        .filter_map(|warning| match warning {
            Warning::SharedId { id, entities } => {
                let names = entities.iter().map(|&entity| {
                    let entity = &map.entities[entity];
                    format!("\"{}\"", entity.property("_tb_name").unwrap_or_default())
                });
                let names: Vec<String> = names.collect();
                Some(format!("{} share the id {id}", names.join(" and ")))
            }
            Warning::Dropped { .. } => None,
        });
    let shared: Vec<String> = shared.collect();
    (!shared.is_empty()).then(|| {
        format!(
            "{}, so nothing says which of them holds what; nothing written. `check` reports it as \
             shared-id, and says what mends it",
            shared.join("; "),
        )
    })
}
