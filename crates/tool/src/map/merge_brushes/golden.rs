//! `merge-brushes` output recorded from the byte-splice path before the
//! edit-model move, so the move can prove it writes the same bytes.
//!
//! Every `merge` a test runs is looked up by its input and flag; a recorded
//! case must produce the recorded output, byte for byte. To record, run the
//! tool's tests with `POSTRETRO_MERGE_GOLDEN_RECORD` naming a file each case
//! is appended to, then sort it, deduplicated, into `merge-golden.tsv`.
//! A dev map added since the move has no splice-path output: its cases pin what
//! `merge` wrote when it was added.
//!
//! An input with no recorded entry is unchecked; the dev-map sweep test pins
//! that coverage.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::OnceLock;

const RECORDED: &str = include_str!("../../../tests/fixtures/map/merge-golden.tsv");

/// One line per case: input hash, flag, then the output's hash or the
/// refusal's.
fn line(input: &str, linked_groups: bool, result: &Result<String, String>) -> (String, String) {
    let key = format!(
        "{}\t{}",
        blake3::hash(input.as_bytes()),
        u8::from(linked_groups)
    );
    let value = match result {
        Ok(text) => format!("ok:{}", blake3::hash(text.as_bytes())),
        Err(message) => format!("err:{}", blake3::hash(message.as_bytes())),
    };
    (key, value)
}

fn recorded() -> &'static HashMap<String, String> {
    static CASES: OnceLock<HashMap<String, String>> = OnceLock::new();
    CASES.get_or_init(|| {
        RECORDED
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| {
                let (key, value) = line.rsplit_once('\t').expect("a recorded case has a value");
                (key.to_string(), value.to_string())
            })
            .collect()
    })
}

/// How many cases the record holds.
pub(super) fn recorded_cases() -> usize {
    recorded().len()
}

/// Record or check one merge.
pub(super) fn observe(input: &str, linked_groups: bool, result: &Result<String, String>) {
    let (key, value) = line(input, linked_groups, result);
    if let Some(path) = std::env::var_os("POSTRETRO_MERGE_GOLDEN_RECORD") {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("the golden record opens");
        // One write per line: appends from parallel tests do not interleave.
        file.write_all(format!("{key}\t{value}\n").as_bytes())
            .expect("the golden record writes");
        return;
    }
    if let Some(expected) = recorded().get(&key) {
        assert_eq!(
            &value, expected,
            "merge output differs from the splice path's recorded output ({key})"
        );
    }
}
