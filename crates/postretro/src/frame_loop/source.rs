// The frame loop's source text for tests that pin what a frame does and in
// what order: every file once, and the redraw path as one sequence.
// See: context/lib/testing_guide.md

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!($name))),*]
    };
}

/// Every production file of the frame loop.
const FILES: &[(&str, &str)] = files![
    "client_tick.rs",
    "dev_panels.rs",
    "eye.rs",
    "fixed_ticks.rs",
    "frame_end.rs",
    "frame_tail.rs",
    "host_settle.rs",
    "host_tick.rs",
    "input_stage.rs",
    "mirror_content.rs",
    "mod.rs",
    "named_drains.rs",
    "net_view.rs",
    "particles.rs",
    "planar.rs",
    "posed_frame.rs",
    "render_prep.rs",
    "scene_draws.rs",
    "script_drain.rs",
    "sounds.rs",
    "submit.rs",
    "visibility.rs",
];

/// One file's source, named as in this directory.
pub(crate) fn file(name: &str) -> &'static str {
    FILES
        .iter()
        .find(|(file, _)| *file == name)
        .unwrap_or_else(|| panic!("`{name}` is a frame-loop file"))
        .1
}

/// Every file joined: what a prohibition or a once-only count reads.
pub(crate) fn all() -> String {
    FILES.iter().map(|(_, source)| *source).collect()
}

/// `redraw` with each stage function's text spliced in after its call, so an
/// order test reads one frame as one sequence.
pub(crate) fn redraw_in_execution_order() -> String {
    let mut visited = Vec::new();
    expand("mod", function("mod", "redraw").unwrap(), &mut visited)
}

/// A free function's text, signature to closing brace, or `None` when
/// `module` is not a frame-loop file or has no such function.
fn function(module: &str, name: &str) -> Option<&'static str> {
    let source = FILES
        .iter()
        .find(|(file, _)| file.strip_suffix(".rs") == Some(module))?
        .1;
    let start = free_functions(source)
        .find(|(function, _)| *function == name)?
        .1;
    let end = source[start..]
        .find("\n}\n")
        .unwrap_or_else(|| panic!("`{module}::{name}` closes"));
    Some(&source[start..start + end + "\n}\n".len()])
}

/// Each free function's name and the offset of its signature line.
fn free_functions(source: &'static str) -> impl Iterator<Item = (&'static str, usize)> {
    source.match_indices('\n').filter_map(|(at, _)| {
        let line = source[at + 1..].lines().next()?;
        let signature = ["pub(crate) fn ", "pub(super) fn ", "fn "]
            .iter()
            .find_map(|start| line.strip_prefix(start))?;
        let name = signature.split(['(', '<']).next()?;
        Some((name, at + 1))
    })
}

/// `text`, from `module`, with every frame-loop function it calls spliced in
/// after the call. Records each function spliced.
fn expand(module: &str, text: &str, visited: &mut Vec<(String, String)>) -> String {
    let mut out = String::new();
    let mut from = 0;
    while let Some((open, callee, name)) = next_call(module, text, from) {
        let close = open + closing_paren(&text[open..]);
        out.push_str(&text[from..=open]);
        out.push_str(&expand(module, &text[open + 1..close], visited));
        // The call's own `)` and the `;` or `?` after it stay beside it.
        from = close + 1;
        from += text[from..].len() - text[from..].trim_start_matches(['?', ';']).len();
        out.push_str(&text[close..from]);
        out.push('\n');
        assert!(
            visited.len() < 1_000,
            "`{callee}::{name}` calls itself through the frame loop"
        );
        visited.push((callee.to_owned(), name.to_owned()));
        out.push_str(&expand(callee, function(callee, name).unwrap(), visited));
    }
    out.push_str(&text[from..]);
    out
}

/// The next call of a frame-loop function at or after `from`: the offset of
/// its opening parenthesis, its module and its name.
fn next_call<'a>(module: &'a str, text: &'a str, from: usize) -> Option<(usize, &'a str, &'a str)> {
    text[from..].match_indices('(').find_map(|(at, _)| {
        let open = from + at;
        let before = &text[..open];
        let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
        let head = before.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "_:".contains(c));
        if line.contains("//") || head.ends_with("fn ") || head.ends_with('.') {
            return None;
        }
        let path = &before[head.len()..];
        let (callee, name) = path.rsplit_once("::").unwrap_or((module, path));
        function(callee, name).map(|_| (open, callee, name))
    })
}

/// The offset of the parenthesis that closes the one `text` starts with.
fn closing_paren(text: &str) -> usize {
    let mut depth = 0;
    text.char_indices()
        .find(|(_, c)| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth == 0
        })
        .expect("a call closes its parenthesis")
        .0
}

#[test]
fn source_list_names_every_production_file() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/frame_loop");
    let mut on_disk: Vec<String> = std::fs::read_dir(directory)
        .expect("the frame loop's directory")
        .map(|entry| {
            entry
                .expect("a directory entry")
                .file_name()
                .into_string()
                .expect("a UTF-8 file name")
        })
        .filter(|name| name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "source.rs")
        .collect();
    on_disk.sort();
    let listed: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
    assert_eq!(listed, on_disk, "list each production file once, sorted");
}

// An order test finds nothing in a function the splice misses, and a
// once-only count is wrong for one spliced twice.
#[test]
fn redraw_in_execution_order_splices_each_free_function_once() {
    let mut spliced = Vec::new();
    expand("mod", function("mod", "redraw").unwrap(), &mut spliced);
    spliced.push(("mod".to_owned(), "redraw".to_owned()));
    spliced.sort();
    let mut declared: Vec<(String, String)> = FILES
        .iter()
        .flat_map(|(file, source)| {
            let module = file.strip_suffix(".rs").expect("a Rust file");
            free_functions(source).map(move |(name, _)| (module.to_owned(), name.to_owned()))
        })
        .collect();
    declared.sort();
    assert_eq!(spliced, declared);
}
