// Grep gate: reflection-probe records, hit-face summaries and re-shade types stay in the compiler's
// probe stage. No PRL writer, level-format module, engine or renderer source names them.
// See: context/lib/build_pipeline.md §Compiler pipeline step 14

use std::fs;
use std::path::{Path, PathBuf};

/// The record, summary and re-shade names, each with the file that defines it. The probe stage's
/// `Recorded`, `Recording`, `Snapshots` and `Stamp` are left out: the gate matches whole words in
/// comments too, and those words appear unrelated elsewhere in the engine crates.
const FENCED: &[(&str, &str)] = &[
    (
        "ProbeRecordSet",
        "reflection_probes/probe_records/record.rs",
    ),
    ("RecordWord", "reflection_probes/probe_records/record.rs"),
    ("RecordKind", "reflection_probes/probe_records/record.rs"),
    ("RowRecords", "reflection_probes/probe_records/record.rs"),
    ("RecordRow", "reflection_probes/probe_records/record.rs"),
    ("FillSides", "reflection_probes/probe_records/record.rs"),
    ("HitFaceSummary", "reflection_probes/probe_cache/summary.rs"),
    (
        "CurrentGeometry",
        "reflection_probes/probe_records/snapshot.rs",
    ),
    ("StampDiff", "reflection_probes/probe_records/snapshot.rs"),
    (
        "ProbeResolver",
        "reflection_probes/probe_records/resolve.rs",
    ),
    ("Judgement", "reflection_probes/probe_records/judge.rs"),
    ("judge_row", "reflection_probes/probe_records/judge.rs"),
    (
        "RecordAdmission",
        "reflection_probes/probe_records/price.rs",
    ),
    ("RecordedProbe", "reflection_probes/probe_records/plan.rs"),
    ("fill_of_record", "reflection_probes/capture_fill.rs"),
    ("fill_from_record", "reflection_probes/capture_exclusion.rs"),
];

/// The compiler's PRL writers, relative to `level-compiler/src`: each entry is a file, or a
/// directory scanned whole. `write_finalized_prl` lives in `finalized_publication.rs` and is called
/// from `packing_stage.rs`; the rest of `pipeline/` is not a writer.
const PRL_WRITERS: &[&str] = &[
    "pack.rs",
    "pack",
    "pack_output.rs",
    "pack_output",
    "pack_sections.rs",
    "pipeline/finalized_publication.rs",
    "pipeline/packing_stage.rs",
];

fn crates_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .to_path_buf()
}

/// Every `.rs` file at `path`: the file itself, or every file under the directory.
fn rust_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        out.push(path.to_path_buf());
        return;
    }
    for entry in fs::read_dir(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Whether `text` names `name` as a whole identifier.
fn names(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !ident(before) && !ident(after)
    })
}

/// Files at `paths` naming any fenced name, as `path: name`. Test code counts too.
fn offenders(paths: &[PathBuf]) -> Vec<String> {
    let mut files = Vec::new();
    for path in paths {
        rust_files(path, &mut files);
    }
    let mut found = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).unwrap();
        let relative = file
            .strip_prefix(crates_root())
            .unwrap()
            .display()
            .to_string();
        for (name, _) in FENCED {
            if names(&source, name) {
                found.push(format!("{relative}: {name}"));
            }
        }
    }
    found
}

#[test]
fn every_fenced_name_is_defined_where_the_gate_expects() {
    // The positive control: a renamed type would pass the gates below vacuously.
    let src = crates_root().join("level-compiler/src");
    for (name, file) in FENCED {
        let source = fs::read_to_string(src.join(file)).unwrap();
        assert!(names(&source, name), "{file} no longer names {name}");
    }
}

#[test]
fn no_prl_writer_names_a_record_summary_or_reshade_type() {
    let src = crates_root().join("level-compiler/src");
    let writers: Vec<PathBuf> = PRL_WRITERS.iter().map(|path| src.join(path)).collect();
    for writer in &writers {
        assert!(writer.exists(), "PRL writer moved: {}", writer.display());
    }
    let found = offenders(&writers);
    assert!(
        found.is_empty(),
        "a PRL writer names a fenced type: {found:#?}"
    );
}

#[test]
fn no_level_format_engine_or_renderer_source_names_a_record_summary_or_reshade_type() {
    let mut sources = Vec::new();
    for entry in fs::read_dir(crates_root()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        // The compiler is gated above; xtask only drives builds.
        if ["level-compiler", "xtask"].contains(&name.as_str()) || !path.join("src").is_dir() {
            continue;
        }
        sources.push(path.join("src"));
    }
    for required in ["level-format", "postretro", "renderer"] {
        assert!(
            sources
                .iter()
                .any(|src| src.starts_with(crates_root().join(required))),
            "the gate no longer scans {required}"
        );
    }
    let found = offenders(&sources);
    assert!(
        found.is_empty(),
        "a crate outside the compiler names a fenced type: {found:#?}"
    );
}
