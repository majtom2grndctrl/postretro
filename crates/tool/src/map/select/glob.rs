//! Globs for selection terms: `*` matches any run, `?` one character,
//! nothing else is special, case-sensitive, matched against the whole
//! value.
//!
//! See: context/lib/build_pipeline.md §Map editing

/// Whether a glob reads any character of `text` as a wildcard.
pub(crate) fn holds_wildcard(text: &str) -> bool {
    text.contains(['*', '?'])
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Glob {
    pattern: Vec<char>,
}

impl Glob {
    pub(crate) fn new(pattern: &str) -> Self {
        Self {
            pattern: pattern.chars().collect(),
        }
    }

    pub(crate) fn text(&self) -> String {
        self.pattern.iter().collect()
    }

    pub(crate) fn matches(&self, value: &str) -> bool {
        let value: Vec<char> = value.chars().collect();
        // Iterative match with one backtrack point for the last `*`.
        let (mut p, mut v) = (0, 0);
        let mut star: Option<(usize, usize)> = None;
        while v < value.len() {
            match self.pattern.get(p) {
                Some('*') => {
                    star = Some((p, v));
                    p += 1;
                }
                Some('?') => {
                    p += 1;
                    v += 1;
                }
                Some(&c) if c == value[v] => {
                    p += 1;
                    v += 1;
                }
                _ => match star {
                    Some((star_p, star_v)) => {
                        p = star_p + 1;
                        v = star_v + 1;
                        star = Some((star_p, star_v + 1));
                    }
                    None => return false,
                },
            }
        }
        self.pattern[p..].iter().all(|&c| c == '*')
    }
}
