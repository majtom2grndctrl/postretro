//! The classes in force for a map: the engine's FGD, embedded at build time,
//! then the FGDs the project above the map lists, in the order its manifest
//! lists them, which is the order `trenchbroom install` includes them in.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use std::cell::OnceCell;
use std::path::PathBuf;
use std::sync::OnceLock;

use super::merge::merge;
use super::reader::{self, Declared};
use super::{Class, ClassKind, Fgd};
use crate::map::document::Entity;
use crate::project::Project;

const ENGINE_FGD: &str = include_str!("../../../../../sdk/TrenchBroom/postretro.fgd");

struct Engine {
    declared: Vec<Declared>,
    fgd: Fgd,
}

/// The engine FGD, parsed once. A shipped FGD that does not parse is a build
/// bug, so this panics rather than letting an edit run unchecked.
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let broken = |fault| panic!("sdk/TrenchBroom/postretro.fgd: {fault}");
        let declared = reader::read(ENGINE_FGD).unwrap_or_else(broken);
        let (fgd, faults) = merge(&[&declared]);
        if let Some(fault) = faults.into_iter().next() {
            broken(format!("line {}: {}", fault.line, fault.reason));
        }
        Engine { declared, fgd }
    })
}

/// The class definitions an edit of one map reads. The project's files are
/// read when first asked for, once.
pub(crate) struct Definitions {
    /// `None` where no project lists any: the engine's alone.
    project: Option<Listed>,
    read: OnceCell<InForce>,
}

struct Listed {
    root: PathBuf,
    /// As the manifest spells them.
    paths: Vec<String>,
}

struct InForce {
    fgd: Fgd,
    faults: Vec<Fault>,
}

/// What of the project's files the tool goes on without.
struct Fault {
    /// The file, the line where there is one, and what is wrong.
    says: String,
    /// The classes left out, the one at fault first; `None` for the whole
    /// file's.
    without: Option<Vec<String>>,
    /// The classes that stand on an earlier declaration of one left out.
    on_earlier: Vec<String>,
}

impl Definitions {
    /// The classes of the engine's FGD and `project`'s.
    pub(crate) fn of(project: Option<&Project>) -> Self {
        let listed = project.map(|project| Listed {
            root: project.root().to_path_buf(),
            paths: project.manifest().trenchbroom.definitions.clone(),
        });
        Self {
            project: listed.filter(|listed| !listed.paths.is_empty()),
            read: OnceCell::new(),
        }
    }

    /// The class `entity` uses: a brush class where it holds brushes, a
    /// point class where it holds none, else the one its name has.
    pub(crate) fn of_entity<'d>(&'d self, entity: &'d Entity) -> ClassUse<'d> {
        let kind = if entity.brushes.is_empty() {
            ClassKind::Point
        } else {
            ClassKind::Solid
        };
        self.class(entity.classname(), kind)
    }

    /// The class of `name` that is of `kind`, else the only one.
    pub(crate) fn class<'d>(&'d self, name: &'d str, kind: ClassKind) -> ClassUse<'d> {
        ClassUse {
            name,
            found: self.fgd().class(name, kind),
            definitions: self,
        }
    }

    /// Whether the engine's own FGD declares the class `name`.
    pub(crate) fn is_engines(&self, name: &str) -> bool {
        engine().fgd.classes.contains_key(name)
    }

    /// Close matches for a class nothing declares, nearest first.
    pub(crate) fn close_classes(&self, name: &str) -> Vec<String> {
        let known = self.fgd().classes.keys().map(String::as_str);
        crate::map::select::suggest::close_matches(name, known)
    }

    /// A warning for each file, and each class, the tool goes on without.
    pub(crate) fn warnings(&self) -> impl Iterator<Item = String> + '_ {
        self.faults().iter().map(|fault| {
            let without = match fault.without.as_deref() {
                None => "its classes".to_string(),
                Some([_, others @ ..]) if !others.is_empty() => format!(
                    "this declaration and those that hang on the same base ({})",
                    first_few(others)
                ),
                Some(_) => "this declaration".to_string(),
            };
            format!(
                "warning: {}; the tool goes on without {without}",
                fault.says
            )
        })
    }

    fn fgd(&self) -> &Fgd {
        match &self.project {
            None => &engine().fgd,
            Some(listed) => &self.in_force(listed).fgd,
        }
    }

    fn faults(&self) -> &[Fault] {
        match &self.project {
            None => &[],
            Some(listed) => &self.in_force(listed).faults,
        }
    }

    fn in_force(&self, listed: &Listed) -> &InForce {
        self.read.get_or_init(|| listed.read())
    }
}

impl Listed {
    fn read(&self) -> InForce {
        let mut faults = Vec::new();
        let mut names = vec!["the engine FGD"];
        let mut read = Vec::new();
        for (at, path) in self.paths.iter().enumerate() {
            // Listed twice, the later place is the one that counts.
            if self.paths[at + 1..].contains(path) {
                continue;
            }
            match self.declared(path) {
                Ok(declared) => {
                    names.push(path);
                    read.push(declared);
                }
                Err(reason) => faults.push(Fault {
                    says: format!("{path}: {reason}"),
                    without: None,
                    on_earlier: Vec::new(),
                }),
            }
        }
        let engine = engine().declared.as_slice();
        let files: Vec<&[Declared]> = std::iter::once(engine)
            .chain(read.iter().map(Vec::as_slice))
            .collect();
        let (fgd, left_out) = merge(&files);
        faults.extend(left_out.into_iter().map(|fault| Fault {
            says: format!(
                "{}: line {}: {}",
                names[fault.file], fault.line, fault.reason
            ),
            without: Some([vec![fault.name], fault.others].concat()),
            on_earlier: fault.on_earlier,
        }));
        InForce { fgd, faults }
    }

    /// The classes the file at `path` declares, or why it does not read.
    fn declared(&self, path: &str) -> Result<Vec<Declared>, String> {
        let bytes = std::fs::read(self.root.join(path)).map_err(|error| {
            format!("cannot read this file, which `[trenchbroom] definitions` lists: {error}")
        })?;
        let text = String::from_utf8(bytes).map_err(|error| {
            let read = &error.as_bytes()[..error.utf8_error().valid_up_to()];
            let line = read.iter().filter(|&&byte| byte == b'\n').count() + 1;
            format!("line {line}: not UTF-8 text")
        })?;
        reader::read(&text)
    }
}

/// `names` in backquotes, the first few.
fn first_few(names: &[String]) -> String {
    const MOST: usize = 8;
    let listed: Vec<String> = names
        .iter()
        .take(MOST)
        .map(|name| format!("`{name}`"))
        .collect();
    let rest = match names.len().saturating_sub(MOST) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!("{}{rest}", listed.join(", "))
}

/// A class by the name an entity gives it, declared or not.
#[derive(Clone, Copy)]
pub(crate) struct ClassUse<'d> {
    pub(crate) name: &'d str,
    pub(crate) found: Option<&'d Class>,
    definitions: &'d Definitions,
}

impl ClassUse<'_> {
    /// That no FGD in force declares the class.
    pub(crate) fn undeclared(&self) -> String {
        let project = match self.definitions.project {
            None => "",
            Some(_) => " or the project's",
        };
        format!("class `{}` is not in the engine FGD{project}", self.name)
    }

    /// [`ClassUse::undeclared`] for a refusal.
    pub(crate) fn undeclared_since(&self) -> String {
        format!("{}{}", self.undeclared(), self.unread())
    }

    /// What the tool goes on without that may declare the class, or declare
    /// it otherwise, in parentheses; empty when nothing. A refusal about the
    /// class says it, since a refused run prints no warnings.
    pub(crate) fn unread(&self) -> String {
        let faults = self.definitions.faults().iter();
        let near: Vec<&str> = faults
            .filter(|fault| match &fault.without {
                None => true,
                Some(names) => names
                    .iter()
                    .chain(&fault.on_earlier)
                    .any(|name| name == self.name),
            })
            .map(|fault| fault.says.as_str())
            .collect();
        if near.is_empty() {
            return String::new();
        }
        format!(" ({})", near.join("; "))
    }
}
