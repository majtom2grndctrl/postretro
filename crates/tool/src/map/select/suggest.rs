//! Close matches for a term that names nothing in the map.
//!
//! See: context/lib/build_pipeline.md §Map editing

/// At most this many suggestions.
const LIMIT: usize = 3;

fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, &ca) in a.iter().enumerate() {
        let mut current = vec![i + 1; b.len() + 1];
        for (j, &cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        previous = current;
    }
    previous[b.len()]
}

/// The known values closest to `typed`, nearest first, ties by text.
/// Wildcards in `typed` are left out of the comparison. A value holding `/`
/// also compares by the part after its last `/`, so `wall` finds a texture
/// `concrete/wall`.
pub(crate) fn close_matches<'a>(
    typed: &str,
    known: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let typed: String = typed.chars().filter(|&c| c != '*' && c != '?').collect();
    let reach = (typed.chars().count() / 3).max(2);
    let mut scored: Vec<(usize, &str)> = known
        .into_iter()
        .map(|value| {
            let whole = distance(&typed, value);
            let tail = value
                .rsplit_once('/')
                .map_or(whole, |(_, tail)| distance(&typed, tail));
            (whole.min(tail), value)
        })
        .filter(|&(score, _)| score <= reach)
        .collect();
    scored.sort_unstable();
    scored.dedup();
    scored
        .into_iter()
        .take(LIMIT)
        .map(|(_, value)| value.to_string())
        .collect()
}
