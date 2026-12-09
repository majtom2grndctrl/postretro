// Source-scan gate: no stage key builder serialises a section or the geometry.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs) · context/lib/testing_guide.md §3

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// Calls that serialise a value whole.
const SERIALISERS: &[&str] = &[
    ".to_bytes(",
    ".try_to_bytes(",
    "to_allocvec(",
    "postcard::to_",
    ".write_to(",
    "serialize_with_flavor(",
];

/// What makes a function key-building code: it builds a cache key or feeds a
/// hasher, in its signature or body. Every function of the same file such a
/// function calls is key-building code too.
const KEY_MARKS: &[&str] = &[
    "CacheKey::new(",
    "blake3::Hasher",
    "blake3::hash(",
    "Hasher::new()",
    "&mut Hasher",
    // The reflection-probe cache's domain-separated hasher.
    "Fold::new(",
    "&mut Fold",
];

/// The reviewed serialisations inside key-building code, none of a section
/// or the geometry: (file, function, call, why it stays).
const ALLOWED: &[(&str, &str, &str, &str)] = &[
    (
        "animated_light_weight_maps/entry_memo.rs",
        "new",
        "postcard::to_allocvec(light)",
        "one animated light",
    ),
    (
        "chunk_light_list_bake.rs",
        "chunk_light_list_cache_key_with_version",
        "postcard::to_allocvec(&static_lights)",
        "the compacted static lights' own fields",
    ),
    (
        "delta_sh_cache.rs",
        "encoded_key_light",
        "postcard::to_allocvec(light)",
        "one light",
    ),
    (
        "lightmap_layer/light_keys.rs",
        "geometric_digest",
        "postcard::to_allocvec(&fields)",
        "one light's geometric fields",
    ),
    (
        "mover_light_gate/cache.rs",
        "fold_gate_light",
        "postcard::to_allocvec(light)",
        "one light",
    ),
    (
        "mover_probe_channel/direct_memo.rs",
        "key",
        "postcard::to_allocvec(light)",
        "one light",
    ),
    (
        "navmesh_bake/stage.rs",
        "stage_key",
        "postcard::to_allocvec(params)",
        "the five nav parameters",
    ),
    (
        "pipeline/animated_atlas_stage/weight_map_key.rs",
        "weight_map_cache_key",
        "postcard::to_allocvec(&wm_inputs.lights)",
        "the animated lights' own fields",
    ),
    (
        "pipeline/runtime_cells.rs",
        "log_digest",
        "leaves.to_bytes()",
        "a debug log line's partition digest, never a key",
    ),
    (
        "pipeline/runtime_cells.rs",
        "log_digest",
        "encode_portals(&self.portals)?.to_bytes()",
        "a debug log line's partition digest, never a key",
    ),
    (
        "pipeline/runtime_cells.rs",
        "log_digest",
        "encode_cell_locator(&self.cells.tree)?.to_bytes()",
        "a debug log line's partition digest, never a key",
    ),
    (
        "sdf_bake.rs",
        "cache_key",
        "postcard::to_allocvec(config)",
        "the two SDF sizing parameters",
    ),
    (
        "shadowmask_bake/layer_memo.rs",
        "shadowmask_layer_keys",
        "cut_owners[c].to_bytes()",
        "one cut face's four owner channels",
    ),
];

/// Key builders the scan must find, so a scanner that stops seeing key code
/// fails rather than passing vacuously: (file, function).
const KNOWN_KEY_BUILDERS: &[(&str, &str)] = &[
    ("navmesh_bake/stage.rs", "stage_key"),
    (
        "pipeline/animated_atlas_stage/weight_map_key.rs",
        "weight_map_cache_key",
    ),
    (
        "chunk_light_list_bake.rs",
        "chunk_light_list_cache_key_with_version",
    ),
    ("sdf_bake.rs", "cache_key"),
    ("sdf_bake.rs", "solidity_bytes"),
    ("pipeline/mover_light_stage.rs", "animated_key_prefix"),
    ("cell_residency_bake.rs", "cell_residency_set_cache_key"),
    ("cell_residency_bake.rs", "walk_cell_bytes"),
    ("surface_radiance/layer.rs", "layer_geometry_digest"),
    ("surface_radiance/volume.rs", "volume_key"),
    ("reflection_probes/probe_cache/identity.rs", "ray_key"),
    ("reflection_probes/probe_cache/identity.rs", "identity"),
    (
        "reflection_probes/probe_records/snapshot.rs",
        "snapshot_key",
    ),
    ("reflection_probes/probe_cache/derived.rs", "derive"),
    ("reflection_probes/probe_cache/lookup.rs", "entry_key"),
    ("reflection_probes/placement_memo.rs", "placement_prefix"),
    ("cell_visibility_bake.rs", "cell_visibility_cache_key"),
    ("pack/cluster_sh_payloads/gathered.rs", "digest"),
    ("pipeline/lightmap_stage/block_memo.rs", "block_key_input"),
    (
        "surface_radiance/ray_record/chunk_memo/key.rs",
        "patch_bucket_base",
    ),
    (
        "surface_radiance/ray_record/chunk_memo/key.rs",
        "probe_brick_base",
    ),
    ("surface_radiance/ray_record/chunk_memo/key.rs", "pass_key"),
    ("pipeline/sh_analysis_span/memo/key.rs", "analysis_key"),
    ("direct_sh_bake/section_memo.rs", "section_key"),
];

/// One scanned file: its path below `src/`, components joined by `/`.
struct Source {
    path: String,
    /// Comments blanked, strings kept: where module paths are read.
    code: Vec<u8>,
    /// Comments, string contents and char literals blanked, `#[cfg(test)]`
    /// items removed: what the scan reads.
    blank: Vec<u8>,
}

fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether a literal may start at `at`: no identifier runs into it, or only
/// a lone `b` prefix does.
fn literal_may_start(text: &[u8], at: usize) -> bool {
    match at.checked_sub(1).map(|before| text[before]) {
        None => true,
        Some(b'b') => at < 2 || !is_ident(text[at - 2]),
        Some(before) => !is_ident(before),
    }
}

/// `text` with comments blanked in both outputs and string contents and
/// char literals blanked in the second; newlines and lengths kept.
fn lex(text: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut code = text.to_vec();
    let mut blank = text.to_vec();
    let blot = |out: &mut Vec<u8>, from: usize, to: usize| {
        for byte in &mut out[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|&b| b == b'\n')
                .map_or(text.len(), |n| at + n);
            blot(&mut code, at, end);
            blot(&mut blank, at, end);
            at = end;
        } else if rest.starts_with(b"/*") {
            let mut depth = 0;
            let mut end = at;
            while end < text.len() {
                if text[end..].starts_with(b"/*") {
                    depth += 1;
                    end += 2;
                } else if text[end..].starts_with(b"*/") {
                    depth -= 1;
                    end += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    end += 1;
                }
            }
            blot(&mut code, at, end);
            blot(&mut blank, at, end);
            at = end;
        } else if rest[0] == b'r'
            && literal_may_start(text, at)
            && rest[1..].iter().find(|&&b| b != b'#') == Some(&b'"')
        {
            let hashes = rest[1..].iter().take_while(|&&b| b == b'#').count();
            let open = at + 1 + hashes + 1;
            let mut close = vec![b'"'];
            close.extend(std::iter::repeat_n(b'#', hashes));
            let end = text[open..]
                .windows(close.len())
                .position(|window| window == close.as_slice())
                .map_or(text.len(), |n| open + n + close.len());
            blot(&mut blank, open, end.saturating_sub(close.len()).max(open));
            at = end;
        } else if rest[0] == b'"' {
            let mut end = at + 1;
            while end < text.len() && text[end] != b'"' {
                end += if text[end] == b'\\' { 2 } else { 1 };
            }
            blot(&mut blank, at + 1, end.min(text.len()));
            at = end + 1;
        } else if rest[0] == b'\'' && literal_may_start(text, at) {
            // A char literal, or a lifetime, which is left alone.
            let len = if rest.get(1) == Some(&b'\\') {
                rest[2..].iter().position(|&b| b == b'\'').map(|n| n + 3)
            } else {
                let width = rest.get(1).map_or(1, |&lead| match lead {
                    0..=0x7f => 1,
                    0xc0..=0xdf => 2,
                    0xe0..=0xef => 3,
                    _ => 4,
                });
                (rest.get(1 + width) == Some(&b'\'')).then_some(width + 2)
            };
            match len {
                Some(len) => {
                    blot(&mut blank, at, at + len);
                    at += len;
                }
                None => at += 1,
            }
        } else {
            at += 1;
        }
    }
    (code, blank)
}

/// Where the item starting at `from` ends: after its `;` or `,`, after the
/// `}` matching its first `{`, or before the `}` closing what holds it.
fn item_end(text: &[u8], from: usize) -> usize {
    let mut depth = 0i32;
    let mut at = from;
    while at < text.len() {
        match text[at] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b';' | b',' if depth == 0 => return at + 1,
            b'}' if depth == 0 => return at,
            b'{' if depth == 0 => return block_end(text, at),
            _ => {}
        }
        at += 1;
    }
    text.len()
}

/// The index after the `}` matching the `{` at `open`.
fn block_end(text: &[u8], open: usize) -> usize {
    let mut depth = 0;
    for (at, &byte) in text.iter().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// Blank every `#[cfg(test)]` item in both texts.
fn strip_test_items(code: &mut [u8], blank: &mut [u8]) {
    const ATTRIBUTE: &[u8] = b"#[cfg(test)]";
    let mut from = 0;
    while let Some(found) = find(blank, ATTRIBUTE, from) {
        let end = item_end(blank, found + ATTRIBUTE.len());
        for text in [&mut *code, &mut *blank] {
            for byte in &mut text[found..end] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        }
        from = end;
    }
}

fn find(text: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    text.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| from + at)
}

/// The identifier starting at `at`.
fn ident_at(text: &[u8], at: usize) -> &str {
    let len = text[at..].iter().take_while(|&&b| is_ident(b)).count();
    std::str::from_utf8(&text[at..at + len]).expect("an ASCII identifier")
}

/// Each keyword `word` in `text`, with the identifier after it and where
/// that identifier ends.
fn keyword_items<'t>(text: &'t [u8], word: &str) -> Vec<(usize, &'t str, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = find(text, word.as_bytes(), from) {
        from = at + word.len();
        let before_ok = at == 0 || !is_ident(text[at - 1]);
        let gap = text[from..]
            .iter()
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        if !before_ok || gap == 0 || !text.get(from + gap).is_some_and(|&b| is_ident(b)) {
            continue;
        }
        let name = ident_at(text, from + gap);
        out.push((at, name, from + gap + name.len()));
    }
    out
}

/// The production module files `path` declares: `mod name;` outside
/// `#[cfg(test)]`, through inline modules and `#[path]` attributes.
fn child_modules(src: &Path, path: &Path, source: &Source) -> Vec<PathBuf> {
    let dir = path.parent().expect("a source file's directory");
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .expect("a file stem");
    let child_dir = if matches!(stem, "main" | "lib" | "mod") {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    };
    // Inline modules nest the directory their file modules resolve in.
    let inline: Vec<(usize, usize, &str)> = keyword_items(&source.blank, "mod")
        .into_iter()
        .filter_map(|(_, name, after)| {
            let open = after
                + source.blank[after..]
                    .iter()
                    .take_while(|b| b.is_ascii_whitespace())
                    .count();
            (source.blank.get(open) == Some(&b'{'))
                .then(|| (open, block_end(&source.blank, open), name))
        })
        .collect();
    let mut children = Vec::new();
    for (at, name, after) in keyword_items(&source.blank, "mod") {
        let next = source.blank[after..]
            .iter()
            .find(|b| !b.is_ascii_whitespace());
        if next != Some(&b';') {
            continue;
        }
        let mut module_dir = child_dir.clone();
        for &(open, close, inline_name) in &inline {
            if open < at && at < close {
                module_dir.push(inline_name);
            }
        }
        let item_start = source.code[..at]
            .iter()
            .rposition(|&b| matches!(b, b';' | b'{' | b'}'))
            .map_or(0, |n| n + 1);
        let attributes = std::str::from_utf8(&source.code[item_start..at]).expect("UTF-8 source");
        let file = match attributes.find("#[path") {
            Some(path_at) => {
                let quoted = &attributes[path_at..];
                let start = quoted.find('"').expect("a quoted #[path]") + 1;
                let len = quoted[start..].find('"').expect("a closed #[path]");
                dir.join(&quoted[start..start + len])
            }
            None => {
                let file = module_dir.join(format!("{name}.rs"));
                if file.exists() {
                    file
                } else {
                    module_dir.join(name).join("mod.rs")
                }
            }
        };
        assert!(
            file.exists(),
            "{}: module `{name}` resolves to no file ({})",
            relative(src, path),
            file.display()
        );
        children.push(file);
    }
    children
}

/// `path` below `src`, its components joined by `/` on every host.
fn relative(src: &Path, path: &Path) -> String {
    path.strip_prefix(src)
        .expect("a path under src/")
        .components()
        .map(|component| match component {
            Component::Normal(part) => part.to_str().expect("a UTF-8 path"),
            other => panic!("unexpected path component {other:?}"),
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn read_source(src: &Path, path: &Path) -> Source {
    let text = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (mut code, mut blank) = lex(&text);
    strip_test_items(&mut code, &mut blank);
    Source {
        path: relative(src, path),
        code,
        blank,
    }
}

/// Every production source file of the crate, from both roots.
fn production_sources(src: &Path) -> Vec<Source> {
    let mut seen = BTreeSet::new();
    let mut pending = vec![src.join("main.rs"), src.join("lib.rs")];
    let mut sources = Vec::new();
    while let Some(path) = pending.pop() {
        let path = path
            .components()
            .fold(PathBuf::new(), |mut out, component| {
                match component {
                    Component::ParentDir => {
                        out.pop();
                    }
                    Component::CurDir => {}
                    other => out.push(other),
                }
                out
            });
        if !seen.insert(path.clone()) {
            continue;
        }
        let source = read_source(src, &path);
        pending.extend(child_modules(src, &path, &source));
        sources.push(source);
    }
    sources
}

/// One function: its name, where its signature starts and its body's span.
struct Function<'s> {
    name: &'s str,
    start: usize,
    body: (usize, usize),
}

fn functions(text: &[u8]) -> Vec<Function<'_>> {
    keyword_items(text, "fn")
        .into_iter()
        .filter_map(|(start, name, after)| {
            let mut depth = 0i32;
            for (at, &byte) in text.iter().enumerate().skip(after) {
                match byte {
                    b'(' | b'[' => depth += 1,
                    b')' | b']' => depth -= 1,
                    b';' if depth == 0 => return None,
                    b'{' if depth == 0 => {
                        return Some(Function {
                            name,
                            start,
                            body: (at, block_end(text, at)),
                        });
                    }
                    _ => {}
                }
            }
            None
        })
        .collect()
}

fn contains(text: &[u8], needle: &str) -> bool {
    find(text, needle.as_bytes(), 0).is_some()
}

/// The key-building functions of `text`, by name.
fn key_functions<'s>(text: &[u8], functions: &[Function<'s>]) -> BTreeSet<&'s str> {
    let defined: BTreeSet<&str> = functions.iter().map(|f| f.name).collect();
    let mut keyed: BTreeSet<&str> = functions
        .iter()
        .filter(|f| {
            let span = &text[f.start..f.body.1];
            KEY_MARKS.iter().any(|mark| contains(span, mark))
        })
        .map(|f| f.name)
        .collect();
    loop {
        let mut called = BTreeSet::new();
        for function in functions.iter().filter(|f| keyed.contains(f.name)) {
            let body = &text[function.body.0..function.body.1];
            for (at, _) in body.iter().enumerate().filter(|&(_, &b)| b == b'(') {
                let start = body[..at]
                    .iter()
                    .rposition(|&b| !is_ident(b))
                    .map_or(0, |n| n + 1);
                let callee = std::str::from_utf8(&body[start..at]).unwrap_or("");
                if let Some(&name) = defined.get(callee) {
                    called.insert(name);
                }
            }
        }
        let before = keyed.len();
        keyed.extend(called);
        if keyed.len() == before {
            return keyed;
        }
    }
}

/// A serialisation inside key-building code: (file, function, line, text).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Finding {
    path: String,
    function: String,
    line: usize,
    text: String,
}

fn scan(source: &Source) -> (Vec<Finding>, BTreeSet<String>) {
    let text = &source.blank;
    let functions = functions(text);
    let keyed = key_functions(text, &functions);
    let original = std::str::from_utf8(&source.code).expect("UTF-8 source");
    let lines: Vec<&str> = original.lines().collect();
    let mut findings = Vec::new();
    for serialiser in SERIALISERS {
        let mut from = 0;
        while let Some(at) = find(text, serialiser.as_bytes(), from) {
            from = at + serialiser.len();
            // The innermost function holding the call answers for it.
            let Some(owner) = functions
                .iter()
                .filter(|f| f.body.0 < at && at < f.body.1)
                .min_by_key(|f| f.body.1 - f.body.0)
            else {
                continue;
            };
            if !keyed.contains(owner.name) {
                continue;
            }
            let line = text[..at].iter().filter(|&&b| b == b'\n').count();
            findings.push(Finding {
                path: source.path.clone(),
                function: owner.name.to_owned(),
                line: line + 1,
                text: lines.get(line).map_or("", |l| l.trim()).to_owned(),
            });
        }
    }
    findings.sort();
    findings.dedup();
    (findings, keyed.into_iter().map(str::to_owned).collect())
}

fn allowed(finding: &Finding) -> Option<usize> {
    ALLOWED.iter().position(|&(path, function, call, _)| {
        finding.path == path && finding.function == function && finding.text.contains(call)
    })
}

// AC Y1: no stage key builder serialises a whole section or the geometry;
// each folds the digests the build takes once (`crate::digest`). The
// allowlist holds per-light and per-entry values only, each reviewed.
#[test]
fn no_stage_key_builder_serialises_a_section_or_the_geometry() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let sources = production_sources(&src);
    assert!(
        sources.len() > 300,
        "the module tree was walked: {}",
        sources.len()
    );
    let mut offences = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    let mut builders = BTreeSet::new();
    for source in sources
        .iter()
        .filter(|s| s.path != "digest.rs" && !s.path.starts_with("digest/"))
    {
        let (findings, keyed) = scan(source);
        builders.extend(keyed.into_iter().map(|name| (source.path.clone(), name)));
        for finding in findings {
            match allowed(&finding) {
                Some(entry) => used[entry] = true,
                None => offences.push(finding),
            }
        }
    }
    for &(path, function) in KNOWN_KEY_BUILDERS {
        assert!(
            builders.contains(&(path.to_owned(), function.to_owned())),
            "the scan no longer sees {path}::{function} as key code"
        );
    }
    let stale: Vec<_> = ALLOWED
        .iter()
        .zip(&used)
        .filter(|(_, used)| !**used)
        .map(|(entry, _)| entry)
        .collect();
    assert!(
        stale.is_empty(),
        "allowlist entries that match nothing: {stale:#?}"
    );
    assert!(
        offences.is_empty(),
        "key code serialises a value whole; fold its digest (`crate::digest`) or, for a \
         per-light or per-entry value, allowlist the call with a reason:\n{offences:#?}"
    );
}

// The scan flags a whole serialisation in a key builder and in a helper it
// calls, and passes one in a comment, a string, a test item or code that
// builds no key.
#[test]
fn the_key_scan_finds_whole_serialisation_only_in_key_code() {
    let text = br#"
fn stage_key(geometry: &GeometryResult) -> CacheKey {
    let bytes = postcard::to_allocvec(geometry).unwrap();
    let more = section_bytes(section);
    // a comment: section.to_bytes()
    let label = "write_to(";
    CacheKey::new("x", 1, &bytes)
}

fn section_bytes(section: &Section) -> Vec<u8> {
    section.to_bytes()
}

fn pack(section: &Section) -> Vec<u8> {
    section.to_bytes()
}

#[cfg(test)]
mod tests {
    fn key() -> CacheKey {
        CacheKey::new("x", 1, &section.to_bytes())
    }
}
"#;
    let (code, mut blank) = lex(text);
    let mut code = code;
    strip_test_items(&mut code, &mut blank);
    let source = Source {
        path: "fixture.rs".to_owned(),
        code,
        blank,
    };
    let (findings, keyed) = scan(&source);
    let found: Vec<(&str, usize)> = findings
        .iter()
        .map(|f| (f.function.as_str(), f.line))
        .collect();
    assert_eq!(found, [("section_bytes", 11), ("stage_key", 3)]);
    assert_eq!(
        keyed,
        BTreeSet::from(["section_bytes".to_owned(), "stage_key".to_owned()])
    );
}
