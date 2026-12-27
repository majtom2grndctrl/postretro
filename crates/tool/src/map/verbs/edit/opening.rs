//! The map an edit reads: a file, or what a recipe's lines so far left.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::OnceCell;
use std::path::Path;
use std::rc::Rc;

use super::refs::Settled;
use crate::map::document::Document;
use crate::map::edit::new_face::{NewFaces, ProjectDefaults, Resolved};
use crate::map::fgd::Definitions;
use crate::map::output::Failure;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::references::References;
use crate::map::save::{self, Opened};
use crate::map::select::bound::Bound;
use crate::map::verbs::input::Input;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::project::Project;

/// The one map a verb edits, read when the verb asks, so a bad argument
/// answers before a file that does not read.
pub(super) struct Map<'m> {
    source: MapSource<'m>,
    read: OnceCell<(Opened, Opening)>,
}

pub(super) enum MapSource<'m> {
    /// The path typed, if any.
    File(Option<String>),
    /// The map as the recipe's lines so far left it.
    Standing(&'m Opening),
}

impl<'m> Map<'m> {
    pub(super) fn named(path: Option<String>) -> Self {
        Self::of(MapSource::File(path))
    }

    pub(super) fn of(source: MapSource<'m>) -> Self {
        Self {
            source,
            read: OnceCell::new(),
        }
    }

    /// Refuse a run of `verb` that names no map.
    pub(super) fn needed_by(&self, verb: &str) -> Result<(), Refusal> {
        match self.source {
            MapSource::File(None) => Err(usage(format!("{verb} needs a map"))),
            _ => Ok(()),
        }
    }

    pub(super) fn open(&self) -> Result<&Opening, Refusal> {
        let path = match &self.source {
            MapSource::Standing(opening) => return Ok(opening),
            MapSource::File(path) => path.as_deref().expect("a verb names its map first"),
        };
        if self.read.get().is_none() {
            let _ = self.read.set(open(path)?);
        }
        let (_, opening) = self.read.get().expect("just read");
        Ok(opening)
    }

    /// The file and the map in it, once a verb read them.
    pub(super) fn read(&self) -> Option<&(Opened, Opening)> {
        self.read.get()
    }
}

/// One map as an edit reads it: an [`Input`], so the read surface's
/// selection runs on it unchanged, with the new-face rule and the entity
/// classes of the project above it.
pub(super) struct Opening {
    pub(super) input: Input,
    pub(super) new_faces: NewFaces,
    pub(super) definitions: Rc<Definitions>,
    /// What the recipe's lines so far named; `None` outside a recipe.
    pub(super) names: Option<Bound>,
    /// [`Opening::blank`]: stands for a map not read yet.
    pub(super) unread: bool,
    sizes: Rc<OnceCell<TextureSizes>>,
    /// The map's references, looked up when first asked for.
    references: OnceCell<Rc<References>>,
    /// In a run, what each reference reached in its first map; `None` while
    /// no edit could have turned one.
    pub(super) settled: Option<Settled>,
}

/// A map that holds nothing.
const BLANK: &str = "\
// Game: Postretro
// Format: Valve
// entity 0
{
\"classname\" \"worldspawn\"
}
";

impl Opening {
    /// A map with no object in it, for a recipe's lines to be read against
    /// before any runs: a verb gets as far as its words take it.
    pub(super) fn blank() -> Self {
        let document = Document::parse(BLANK.to_string()).expect("the blank map parses");
        Self {
            input: Input::of("", document),
            new_faces: NewFaces::new(None),
            definitions: Rc::new(Definitions::of(None)),
            names: Some(Bound::default()),
            unread: true,
            sizes: Rc::default(),
            references: OnceCell::new(),
            settled: None,
        }
    }

    /// The same map as one edit left it, for the next to read. New faces
    /// count the textures afresh, as a run on the written file would.
    pub(super) fn next(&self, document: Document, names: Option<Bound>) -> Self {
        Self {
            input: Input::of(&self.input.typed, document),
            new_faces: self.new_faces.afresh(),
            definitions: Rc::clone(&self.definitions),
            names,
            unread: false,
            sizes: Rc::clone(&self.sizes),
            references: OnceCell::new(),
            settled: None,
        }
    }

    /// The same map, read for a recipe: its lines bind and select names.
    pub(super) fn for_recipe(mut self) -> Self {
        self.names = Some(Bound::default());
        self
    }

    /// The alignment a new face of `texture` takes in this map as read.
    pub(super) fn new_face(&self, texture: &str) -> Resolved {
        self.new_faces.resolve(self.document(), texture)
    }

    pub(super) fn document(&self) -> &Document {
        &self.input.maps[0].document
    }

    /// Every reference of the map, and what it reaches.
    pub(super) fn references(&self) -> Rc<References> {
        let look_up = || Rc::new(References::of(self.document(), &self.definitions));
        Rc::clone(self.references.get_or_init(look_up))
    }

    /// The references, where something asked for them already.
    pub(super) fn known_references(&self) -> Option<Rc<References>> {
        self.references.get().cloned()
    }

    /// Hold `references`, which an edit that led here looked up.
    pub(super) fn knows(self, references: Option<Rc<References>>) -> Self {
        let references = references.map_or_else(OnceCell::new, OnceCell::from);
        Self { references, ..self }
    }

    /// The textures the map's faces name, listed on first use.
    pub(super) fn sizes(&self) -> &TextureSizes {
        self.sizes
            .get_or_init(|| TextureSizes::for_map(Path::new(&self.input.typed)))
    }
}

/// Open `path` for an edit: read and parse the map, then read the
/// `postretro.toml` above it, every edit verb's one manifest read, before
/// any planning. No manifest found means TrenchBroom's built-in face
/// defaults and the engine's classes alone; one the shared reader refuses
/// stops the edit, exit status 1.
pub(super) fn open(path: &str) -> Result<(Opened, Opening), Refusal> {
    let typed = path.to_string();
    let fail = |failure| Refusal::failure(Some(typed.clone()), failure);
    if Path::new(path).is_dir() {
        return Err(fail(Failure::Input(
            "an edit takes one map, not a directory".to_string(),
        )));
    }
    let opened = save::open(Path::new(path)).map_err(|message| fail(Failure::Input(message)))?;
    let document = Document::parse(opened.text.clone())
        .map_err(|error| fail(Failure::Input(error.to_string())))?;
    let project =
        Project::above(Path::new(path)).map_err(|message| fail(Failure::Refused(message)))?;
    let opening = Opening {
        input: Input::of(&typed, document),
        new_faces: NewFaces::new(project.as_ref().map(ProjectDefaults::of)),
        definitions: Rc::new(Definitions::of(project.as_ref())),
        names: None,
        unread: false,
        sizes: Rc::default(),
        references: OnceCell::new(),
        settled: None,
    };
    Ok((opened, opening))
}
