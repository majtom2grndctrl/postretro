//! `check`: report what is wrong or doubtful in a map before it is handed
//! back, from the tool's own rules and from the compiler, run in its
//! leak-only mode.
//!
//! See: context/lib/build_pipeline.md §Read surface

mod brushes;
mod compiler;
#[cfg(test)]
mod compiler_tests;
mod containers;
mod entities;
mod finding;
mod prefabs;
#[cfg(test)]
mod prefabs_tests;
mod references;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::args::Args;
use super::edit::Seams;
use super::input::{Loaded, loaded, path_and_terms};
use super::json::{Fields, Json};
use super::printed;
use super::prl_build::{self, Run};
use super::refusal::{Refusal, usage};
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::output::{Failure, Output};
use crate::map::prefab::prefab_of_file;
use crate::map::view::View;
use crate::project::Project;
use finding::{Finding, Findings, Rule, Severity};

/// What no run of `check` tests.
const NOT_TESTED: &str = "lighting, texture bake and script errors";

/// Objects a finding names in text; `--json` names them all.
const SHOWN: usize = 4;

/// One finding as it prints.
struct Row {
    /// The map, or the project file for what is wrong with it.
    file: String,
    rule: Rule,
    objects: Vec<String>,
    count: usize,
    message: String,
}

/// One map's line of the summary.
struct Summary {
    file: String,
    errors: usize,
    warnings: usize,
    /// Groups that share a link id with another, and how many ids they share.
    linked_groups: usize,
    links: usize,
    leaks_tested: bool,
    /// The compiler reads no prefab file.
    prefab: bool,
}

pub(super) fn check(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, rest) = path_and_terms(args, "check", false)?;
    if !rest.is_empty() {
        return Err(usage("check takes a map or a directory and no selection"));
    }
    let input = loaded(&path, true)?;
    // Nothing checked must not read as nothing wrong.
    if input.maps.is_empty() {
        return Err(Refusal::failure(
            Some(path),
            Failure::Input("no map in this directory".to_string()),
        ));
    }
    let compiler = prl_build::resolve(args, seams);
    let ask = |map: &Loaded, view: &View<'_>| match &compiler {
        Ok(prl_build) => prl_build::run(prl_build, map, view, &[], "check")
            .map_err(|message| (Some(map.file.clone()), message)),
        Err(message) => Err((None, message.clone())),
    };
    let checked = Checked::of(&input.maps, &ask)?;
    let stderr = match &checked.unasked {
        Some((file, message)) => {
            Output::failure(file.as_deref(), &Failure::Input(message.clone()), false).stderr
        }
        None => String::new(),
    };
    let stdout = if args.json {
        checked.to_json()
    } else {
        checked.to_text()
    };
    Ok(printed(checked.code(), stdout, stderr))
}

/// The map a failure is about, where it is about one, and what failed.
type Unasked = (Option<String>, String);

/// Everything one run found.
struct Checked {
    rows: Vec<Row>,
    summaries: Vec<Summary>,
    /// What first kept the compiler from being asked. The tool's findings
    /// stand, and the run still fails.
    unasked: Option<Unasked>,
}

impl Checked {
    /// The tool's own rules on each of `maps`, and what `ask` hears from the
    /// compiler.
    fn of(
        maps: &[Loaded],
        ask: &dyn Fn(&Loaded, &View<'_>) -> Result<Run, Unasked>,
    ) -> Result<Self, Refusal> {
        let mut checked = Self {
            rows: Vec::new(),
            summaries: Vec::new(),
            unasked: None,
        };
        let mut projects = Projects::default();
        for map in maps {
            let definitions = projects
                .definitions(map, &mut checked.rows)
                .map_err(|message| {
                    Refusal::failure(Some(map.file.clone()), Failure::Refused(message))
                })?;
            let index = Index::build(&map.document);
            let mut findings = Findings::default();
            own_rules(&index, Path::new(&map.file), &definitions, &mut findings);
            let mut leaks_tested = false;
            let prefab = prefab_of_file(Path::new(&map.file)).is_some();
            if prefab {
                prefabs::unusable(&index, &map.file, &mut findings);
            } else {
                match ask(map, &index.view) {
                    Ok(run) => leaks_tested = compiler::relay(&index.view, &run, &mut findings),
                    Err(unasked) => {
                        checked.unasked.get_or_insert(unasked);
                    }
                }
            }
            let findings = findings.sorted();
            checked.summaries.push(Summary {
                leaks_tested,
                prefab,
                ..summary(&index, map, &findings)
            });
            checked.rows.extend(findings.into_iter().map(|finding| {
                Row {
                    file: map.file.clone(),
                    rule: finding.rule,
                    objects: finding
                        .objects
                        .iter()
                        .map(|&object| index.descriptor(object).to_string())
                        .collect(),
                    count: finding.count,
                    message: finding.message,
                }
            }));
        }
        Ok(checked)
    }

    fn code(&self) -> i32 {
        let is_error = |row: &Row| row.rule.severity() == Severity::Error;
        match &self.unasked {
            Some(_) => 2,
            None => i32::from(self.rows.iter().any(is_error)),
        }
    }

    fn to_json(&self) -> String {
        let findings = self.rows.iter().map(|row| {
            let objects = row.objects.iter().map(|object| Json::descriptor(object));
            Fields::new()
                .with("file", row.file.as_str())
                .with("rule", row.rule.id())
                .with("severity", row.rule.severity().noun())
                .with("objects", Json::Array(objects.collect()))
                .with("count", row.count)
                .with("message", row.message.as_str())
                .build()
        });
        let maps = self.summaries.iter().map(|map| {
            Fields::new()
                .with("file", map.file.as_str())
                .with("errors", map.errors)
                .with("warnings", map.warnings)
                .with("linked_groups", map.linked_groups)
                .with("links", map.links)
                .with("leaks_tested", map.leaks_tested)
                .with("prefab", map.prefab)
                .build()
        });
        let mut out = Fields::new()
            .with("findings", Json::Array(findings.collect()))
            .with("maps", Json::Array(maps.collect()))
            .with("not_tested", self.not_tested());
        if let Some((file, message)) = &self.unasked {
            out.push("file", file.clone());
            let error = Fields::new().with("kind", "input");
            out.push("error", error.with("message", message.as_str()));
        }
        out.build().to_json()
    }

    fn to_text(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            let _ = write!(
                out,
                "{}: {} [{}]",
                row.file,
                row.rule.severity().noun(),
                row.rule.id()
            );
            let shown = row.objects.iter().take(SHOWN);
            let shown: Vec<_> = shown.map(|object| shell_word(object)).collect();
            if !shown.is_empty() {
                let _ = write!(out, " {}", shown.join(" "));
            }
            if row.objects.len() > SHOWN {
                let more = row.objects.len() - SHOWN;
                let _ = write!(out, " and {more} more (--json names all)");
            }
            // The objects say how many where there is one for each.
            let times = if row.count > 1 && row.count != row.objects.len() {
                format!(" ({} times)", row.count)
            } else {
                String::new()
            };
            let _ = writeln!(out, "{times}: {}", row.message);
        }
        if !self.rows.is_empty() {
            out.push('\n');
        }
        for map in &self.summaries {
            let _ = write!(
                out,
                "{}: {}, {}",
                map.file,
                counted(map.errors, "error"),
                counted(map.warnings, "warning")
            );
            if map.linked_groups > 0 {
                let _ = write!(
                    out,
                    "; {} on {}",
                    counted(map.linked_groups, "linked group"),
                    counted(map.links, "link")
                );
            }
            if map.prefab {
                out.push_str("; a prefab, which the compiler does not read");
            }
            out.push('\n');
        }
        let not_tested = self.not_tested();
        let _ = writeln!(
            out,
            "Not tested: {not_tested}, which only a full build finds."
        );
        out
    }

    fn not_tested(&self) -> String {
        let compiler = if self.unasked.is_some() {
            "what the compiler finds, leaks among it; and "
        } else if self.summaries.iter().any(|map| map.prefab) {
            "what the compiler would find in a prefab, which it finds where one is placed; and "
        } else {
            ""
        };
        format!("{compiler}{NOT_TESTED}")
    }
}

fn own_rules(
    index: &Index<'_>,
    file: &Path,
    definitions: &Rc<Definitions>,
    findings: &mut Findings,
) {
    let view = &index.view;
    entities::definitions(view, definitions, findings);
    entities::needed_keys(view, findings);
    entities::fog_cap(view, findings);
    references::dangling(view, definitions, findings);
    brushes::solids(view, findings);
    brushes::textures(index, file, findings);
    brushes::buried_lights(index, findings);
    containers::containers(view, definitions, findings);
    containers::linked_copies(view, definitions, findings);
    prefabs::instances(index, file, definitions, findings);
}

/// The class definitions of each project the maps lie in, read once.
#[derive(Default)]
struct Projects {
    read: HashMap<Option<PathBuf>, Rc<Definitions>>,
}

impl Projects {
    /// The classes in force for `map`. The first map of a project adds a row
    /// for each of its files that does not read.
    fn definitions(
        &mut self,
        map: &Loaded,
        rows: &mut Vec<Row>,
    ) -> Result<Rc<Definitions>, String> {
        let project = Project::above(Path::new(&map.file))?;
        let root = project.as_ref().map(|project| project.root().to_path_buf());
        if let Some(read) = self.read.get(&root) {
            return Ok(Rc::clone(read));
        }
        let definitions = Rc::new(Definitions::of(project.as_ref()));
        if let Some(project) = &project {
            rows.extend(definitions.warnings().map(|warning| Row {
                file: project.manifest_path().display().to_string(),
                rule: Rule::UnreadDefinitions,
                objects: Vec::new(),
                count: 1,
                message: warning.trim_start_matches("warning: ").to_string(),
            }));
        }
        self.read.insert(root, Rc::clone(&definitions));
        Ok(definitions)
    }
}

fn summary(index: &Index<'_>, map: &Loaded, findings: &[Finding]) -> Summary {
    let of = |severity| {
        findings
            .iter()
            .filter(|finding| finding.rule.severity() == severity)
            .count()
    };
    let linked = || index.view.groups.iter().filter(|group| group.linked);
    let links: BTreeSet<_> = linked().map(|group| group.link_id.as_deref()).collect();
    Summary {
        file: map.file.clone(),
        errors: of(Severity::Error),
        warnings: of(Severity::Warning),
        linked_groups: linked().count(),
        links: links.len(),
        leaks_tested: false,
        prefab: false,
    }
}

fn counted(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{plural}")
}
