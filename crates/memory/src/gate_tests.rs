// Source-scan gates for memory accounting: the one new `unsafe`, test-only counting
// allocators, and no trace of the memory spike's tour hook.
// See: context/lib/development_guide.md §3.5 · context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::path::{Path, PathBuf};

/// The workspace root, two levels above this crate.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every file under `dir` with one of `extensions`, build and cache trees skipped.
fn files_under(dir: &Path, extensions: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let skipped = path.file_name().is_some_and(|name| {
                ["target", "node_modules", "__pycache__", ".git"]
                    .iter()
                    .any(|skip| name == *skip)
            });
            if !skipped {
                files_under(&path, extensions, out);
            }
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extensions.contains(&extension))
        {
            out.push(path);
        }
    }
}

fn read(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `path` relative to the workspace root, with forward slashes.
fn relative(path: &Path) -> String {
    let root = workspace_root().canonicalize().expect("the workspace root");
    let path = path.canonicalize().expect("a scanned file");
    path.strip_prefix(&root)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The workspace's Rust sources under `crates/`.
fn crate_sources() -> Vec<(String, String)> {
    let mut files = Vec::new();
    files_under(&workspace_root().join("crates"), &["rs"], &mut files);
    assert!(files.len() > 1000, "the scan reads the workspace's crates");
    files
        .iter()
        .map(|file| (relative(file), read(file)))
        .collect()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `source` with every comment and every string, byte-string and char literal
/// blanked to spaces, one output char per input char, so line numbers hold.
/// Lifetimes stay code.
fn code_only(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let at = |n: usize| chars.get(i + n).copied();
        if c == '/' && at(1) == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        if c == '/' && at(1) == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
            continue;
        }
        let word_start = i == 0 || !is_ident(chars[i - 1]);
        if word_start && matches!(c, 'r' | 'b' | 'c') {
            // `r"…"`, `r#"…"#`, `br"…"`, `cr"…"`: a raw string.
            let mut j = i + usize::from(c != 'r');
            if chars.get(j) == Some(&'r') {
                j += 1;
                let hashes = chars[j..].iter().take_while(|&&h| h == '#').count();
                if chars.get(j + hashes) == Some(&'"') {
                    out.extend(&chars[i..=j + hashes]);
                    i = j + hashes + 1;
                    while i < chars.len() {
                        if chars[i] == '"' && (1..=hashes).all(|n| chars.get(i + n) == Some(&'#')) {
                            out.extend(&chars[i..=i + hashes]);
                            i += hashes + 1;
                            break;
                        }
                        out.push(blank(chars[i]));
                        i += 1;
                    }
                    continue;
                }
            }
            // `b"…"`, `c"…"` and `b'…'`: the prefix is code, the literal follows.
            if c != 'r' && matches!(at(1), Some('"' | '\'')) {
                out.push(c);
                i += 1;
                continue;
            }
        }
        if c == '"' {
            out.push('"');
            i += 1;
            while i < chars.len() {
                match chars[i] {
                    '\\' => {
                        out.push(' ');
                        if let Some(&escaped) = chars.get(i + 1) {
                            out.push(blank(escaped));
                        }
                        i += 2;
                    }
                    '"' => {
                        out.push('"');
                        i += 1;
                        break;
                    }
                    other => {
                        out.push(blank(other));
                        i += 1;
                    }
                }
            }
            continue;
        }
        if c == '\'' && (at(1) == Some('\\') || at(2) == Some('\'')) {
            // A char literal; anything else after `'` is a lifetime.
            out.push('\'');
            i += 1;
            if chars[i] == '\\' {
                out.push(' ');
                i += 1;
                if let Some(&escaped) = chars.get(i) {
                    out.push(blank(escaped));
                    i += 1;
                }
            }
            while i < chars.len() && chars[i] != '\'' {
                out.push(blank(chars[i]));
                i += 1;
            }
            if i < chars.len() {
                out.push('\'');
                i += 1;
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Byte offsets in `code` where `word` stands as a whole identifier.
fn word_offsets(code: &str, word: &str) -> Vec<usize> {
    code.match_indices(word)
        .filter(|(at, _)| {
            !code[..*at].chars().next_back().is_some_and(is_ident)
                && !code[at + word.len()..].chars().next().is_some_and(is_ident)
        })
        .map(|(at, _)| at)
        .collect()
}

fn line_index(code: &str, offset: usize) -> usize {
    code[..offset].matches('\n').count()
}

/// The attribute lines (raw text, trimmed) directly above line `index`,
/// across comment-only lines.
fn attributes_above(raw: &[&str], code: &[&str], index: usize) -> Vec<String> {
    let mut attributes = Vec::new();
    for k in (0..index).rev() {
        if code[k].trim().is_empty() {
            continue;
        }
        if !code[k].trim_start().starts_with("#[") {
            break;
        }
        attributes.push(raw[k].trim().to_owned());
    }
    attributes
}

/// The approved test allocator: four `GlobalAlloc` methods forwarding to
/// `System`, so one `unsafe impl`, four `unsafe fn` and four `unsafe` calls.
const ALLOC_PROBE: (&str, usize) = ("crates/sim/src/alloc_probe.rs", 9);
/// The one approved read this brief adds.
const METAL_READ_FILE: &str = "crates/renderer/src/render/memory_snapshot.rs";
const METAL_READ_FN: &str = "metal_allocated_bytes";
const METAL_READ_CFG: &str = r#"#[cfg(all(target_os = "macos", feature = "dev-tools"))]"#;

// Every `unsafe` under `crates/` is one of the two approved exceptions
// (development_guide.md §3.5): the test-only counting allocator's `System`
// delegation, which predates memory accounting, and the Metal device's
// `currentAllocatedSize` read. That read is the file's only `unsafe`, an
// `as_hal::<Metal>` call with its `// SAFETY:` comment, inside a function
// that compiles only in a macOS `dev-tools` build.
#[test]
fn new_unsafe_is_metal_read_only() {
    let mut offenders = Vec::new();
    let mut probe_sites = 0;
    let mut metal_sites = 0;
    for (path, source) in crate_sources() {
        let code = code_only(&source);
        let sites = word_offsets(&code, "unsafe");
        if sites.is_empty() {
            continue;
        }
        if path == ALLOC_PROBE.0 {
            probe_sites = sites.len();
            continue;
        }
        if path != METAL_READ_FILE {
            for site in sites {
                offenders.push(format!("{path}:{}", line_index(&code, site) + 1));
            }
            continue;
        }
        metal_sites = sites.len();
        let raw: Vec<&str> = source.lines().collect();
        let code_lines: Vec<&str> = code.lines().collect();
        for site in sites {
            let line = line_index(&code, site);
            assert!(
                raw[line].contains("as_hal::<wgpu::hal::api::Metal>()"),
                "{path}:{}: the `unsafe` is the Metal `as_hal` read",
                line + 1
            );
            let fn_at = *word_offsets(&code[..site], "fn")
                .last()
                .expect("the read sits in a function");
            let fn_line = line_index(&code, fn_at);
            assert!(
                raw[fn_line].contains(&format!("fn {METAL_READ_FN}(")),
                "{path}:{}: the `unsafe` sits in `{METAL_READ_FN}`",
                line + 1
            );
            assert!(
                attributes_above(&raw, &code_lines, fn_line).contains(&METAL_READ_CFG.to_owned()),
                "{path}:{}: `{METAL_READ_FN}` compiles only under {METAL_READ_CFG}",
                fn_line + 1
            );
            assert!(
                raw[fn_line..line]
                    .iter()
                    .any(|above| above.trim_start().starts_with("// SAFETY:")),
                "{path}:{}: the read carries its `// SAFETY:` comment",
                line + 1
            );
        }
    }
    assert!(
        offenders.is_empty(),
        "`unsafe` outside the approved exceptions: {offenders:#?}"
    );
    assert_eq!(
        probe_sites, ALLOC_PROBE.1,
        "{}: the test allocator's `System` delegation holds every `unsafe` it is approved for",
        ALLOC_PROBE.0
    );
    assert_eq!(
        metal_sites, 1,
        "{METAL_READ_FILE}: the Metal read is one `unsafe`"
    );
}

// No counting allocator reaches a measured build: every `#[global_allocator]`
// under `crates/` is the `alloc_probe` counting allocator installed behind
// `#[cfg(test)]` at a crate root, the form testing_guide.md §Resource bounds
// gives. A broader gate (`any(test, …)`) or another allocator fails.
#[test]
fn counting_allocator_test_only() {
    let mut installs = Vec::new();
    let mut offenders = Vec::new();
    for (path, source) in crate_sources() {
        let code = code_only(&source);
        if !code.contains("global_allocator") {
            continue;
        }
        let raw: Vec<&str> = source.lines().collect();
        let code_lines: Vec<&str> = code.lines().collect();
        for (index, line) in code_lines.iter().enumerate() {
            if !line.contains("global_allocator") {
                continue;
            }
            let at = format!("{path}:{}", index + 1);
            if line.trim() != "#[global_allocator]" {
                offenders.push(format!("{at}: `{}`", raw[index].trim()));
                continue;
            }
            let mut attributes = attributes_above(&raw, &code_lines, index);
            let mut item = index + 1;
            while item < code_lines.len()
                && (code_lines[item].trim().is_empty()
                    || code_lines[item].trim_start().starts_with("#["))
            {
                if code_lines[item].trim_start().starts_with("#[") {
                    attributes.push(raw[item].trim().to_owned());
                }
                item += 1;
            }
            let end = (item..code_lines.len())
                .find(|&k| code_lines[k].contains(';'))
                .unwrap_or(code_lines.len() - 1);
            let static_item = raw[item..=end].join(" ");
            let cfgs: Vec<&String> = attributes
                .iter()
                .filter(|attribute| attribute.starts_with("#[cfg"))
                .collect();
            if cfgs.len() != 1 || cfgs[0] != "#[cfg(test)]" {
                offenders.push(format!("{at}: gated by {cfgs:?}, not `#[cfg(test)]` alone"));
            } else if !static_item.trim_start().starts_with("static ")
                || !static_item.contains("alloc_probe::CountingAllocator")
            {
                offenders.push(format!("{at}: installs `{}`", static_item.trim()));
            } else {
                installs.push(at);
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "global allocators outside the test-only counting form: {offenders:#?}"
    );
    assert!(
        !installs.is_empty(),
        "the scan finds the test binaries' counting allocators"
    );
}

// The memory spike's frame-loop tour does not land (brief Decisions, "The
// spike does not land"). Its module names come from the tour branches'
// record in `context/plans/done/spatial-residency--lightmap-bounded-pool/
// measurements.md` (the walk, shot and image-diff modules), and the env var
// prefix the tour branches used there. The memory spike's own env var names
// were never recorded in the repository. No file under `crates/` or `tools/`
// is named after a needle, and no text there names one. Needles are
// assembled so this file does not match itself.
#[test]
fn memory_spike_tour_hook_and_env_vars_are_absent() {
    let needles = [
        ["measure", "_tour"].concat(),
        ["spike", "_shot"].concat(),
        ["img", "diff"].concat(),
        ["POSTRETRO_", "MEASURE_"].concat(),
    ];
    let root = workspace_root();
    let mut files = Vec::new();
    for tree in ["crates", "tools"] {
        files_under(
            &root.join(tree),
            &[
                "rs", "wgsl", "toml", "py", "sh", "ps1", "md", "json", "jsonl", "ts", "luau",
                "swift", "txt", "xml",
            ],
            &mut files,
        );
    }
    assert!(files.len() > 1000, "the scan reads crates/ and tools/");
    let mut offenders = Vec::new();
    for file in &files {
        let name = relative(file);
        let text = read(file);
        for needle in &needles {
            if name.contains(needle.as_str()) {
                offenders.push(format!("{name}: file named `{needle}`"));
            }
            if let Some(at) = text.find(needle.as_str()) {
                offenders.push(format!("{name}:{}: `{needle}`", line_index(&text, at) + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "memory spike remnants: {offenders:#?}"
    );
}

#[test]
fn code_only_blanks_comments_strings_and_chars_and_keeps_lines() {
    let source = [
        "fn a<'x>(s: &'x str) { // unsafe here",
        "    let _ = \"unsafe \\\" still\"; /* unsafe { /* nested */ } */",
        "    let _ = r#\"unsafe \"quoted\"\"#; let _ = br\"unsafe\";",
        "    let _ = ('\"', '\\'', b'u', '\\u{75}');",
        "    unsafe_word(); not_unsafe(); real_unsafe",
        "}",
    ]
    .join("\n");
    let code = code_only(&source);
    assert_eq!(code.lines().count(), source.lines().count());
    assert_eq!(code.chars().count(), source.chars().count());
    assert!(word_offsets(&code, "unsafe").is_empty(), "{code}");
    assert!(code.contains("fn a<'x>(s: &'x str)"), "lifetimes stay code");
    let with_block = format!("{source}\nunsafe {{ x() }}");
    let code = code_only(&with_block);
    assert_eq!(
        word_offsets(&code, "unsafe")
            .iter()
            .map(|&at| line_index(&code, at))
            .collect::<Vec<_>>(),
        vec![6]
    );
}
