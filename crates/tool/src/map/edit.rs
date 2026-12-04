//! Byte-range edits over a document's text. Every byte outside an edit is
//! copied through untouched.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ops::Range;

/// Replace `range` of the original text with `replacement`. An empty range
/// inserts; an empty replacement deletes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Edit {
    pub(crate) range: Range<usize>,
    pub(crate) replacement: String,
}

impl Edit {
    pub(crate) fn delete(range: Range<usize>) -> Self {
        Self {
            range,
            replacement: String::new(),
        }
    }

    pub(crate) fn insert(at: usize, text: String) -> Self {
        Self {
            range: at..at,
            replacement: text,
        }
    }
}

/// `text` with `edits` applied. Edits may arrive in any order; an insertion
/// at the end of a deleted range lands after it. Overlapping edits are a bug
/// in the caller and are refused rather than guessed at.
pub(crate) fn apply(text: &str, mut edits: Vec<Edit>) -> Result<String, String> {
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let mut result = String::with_capacity(text.len());
    let mut cursor = 0;
    for edit in &edits {
        if edit.range.start < cursor || edit.range.end < edit.range.start {
            return Err(format!(
                "internal error: overlapping edits at byte {}",
                edit.range.start
            ));
        }
        let untouched = text
            .get(cursor..edit.range.start)
            .ok_or("internal error: an edit splits a character or runs past the file")?;
        result.push_str(untouched);
        result.push_str(&edit.replacement);
        cursor = edit.range.end;
    }
    result.push_str(
        text.get(cursor..)
            .ok_or("internal error: an edit splits a character or runs past the file")?,
    );
    Ok(result)
}
