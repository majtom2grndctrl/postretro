//! Descriptor text: what a read verb prints for an object and accepts back.
//! The grammar is in docs/map-agent-guide.md (Descriptors) and
//! context/lib/build_pipeline.md (Map editing); selection filters (`class:`
//! and the rest) extend it in `select`.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::borrow::Cow;

use super::number;

/// A group named by id or by its members' bounds, then any path steps.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GroupPath {
    pub(crate) base: GroupBase,
    pub(crate) steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum GroupBase {
    Id(u64),
    /// `group[…]` in canonical text, and its `~N`.
    Shape {
        text: String,
        tie: Option<usize>,
    },
}

/// A parsed descriptor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Address {
    Worldspawn,
    Label(String),
    Name(String),
    Region(String),
    Group(GroupPath),
    LayerId(u64),
    DefaultLayer,
    /// `<class>@x,y,z`, `<class>[…]` or `brush[…]` in canonical text, and
    /// its `~N`.
    Shape {
        text: String,
        tie: Option<usize>,
    },
    /// A brush's face by outward normal, in canonical text.
    Face {
        brush: Box<Address>,
        normal: String,
        tie: Option<usize>,
    },
    /// `<group>/<descriptor>`: the descriptor's objects inside the group.
    Scoped {
        scope: GroupPath,
        inner: Box<Address>,
    },
}

/// Why a word is not a descriptor; exit status 2.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Malformed(pub(crate) String);

fn malformed(word: &str) -> Malformed {
    Malformed(format!("`{word}` is not a descriptor or selection term"))
}

/// Characters after which a word segment is a term, never a path step.
const NOT_IN_STEP: [char; 5] = [':', '@', '[', '#', '~'];

/// Whether a segment after a group descriptor and `/` is a path step.
pub(crate) fn is_step(segment: &str) -> bool {
    !segment.is_empty() && !segment.contains(NOT_IN_STEP) && segment != "worldspawn"
}

/// Whether a group name prints as a path step.
pub(crate) fn prints_as_step(name: &str) -> bool {
    is_step(name) && !name.contains('/') && name.trim() == name
}

/// A label or `name` value that prints as `label:`/`name:`/`region:`.
pub(crate) fn prints_as_identity(value: &str) -> bool {
    !value.is_empty() && !value.contains('/') && split_tie(value).1.is_none()
}

/// `text` without a trailing `~N`, and N.
fn split_tie(text: &str) -> (&str, Option<usize>) {
    if let Some((head, digits)) = text.rsplit_once('~')
        && !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && let Ok(tie) = digits.parse::<usize>()
    {
        return (head, Some(tie));
    }
    (text, None)
}

/// A trailing `~N`, which must be at least 1.
fn take_tie<'a>(word: &str, text: &'a str) -> Result<(&'a str, Option<usize>), Malformed> {
    let (head, tie) = split_tie(text);
    if tie == Some(0) || (tie.is_none() && text.contains('~')) {
        return Err(malformed(word));
    }
    Ok((head, tie))
}

/// A word that starts with a group descriptor: the group, its path steps,
/// and the term that follows them, if any. `Ok(None)` when the word does
/// not start with one.
pub(crate) fn split_group_path(word: &str) -> Result<Option<(GroupPath, Option<&str>)>, Malformed> {
    split_group_path_where(word, &|_| false)
}

/// [`split_group_path`], where text after a `/` that `is_term` accepts (a
/// descriptor the map prints) is the term, whatever it holds.
pub(crate) fn split_group_path_where<'w>(
    word: &'w str,
    is_term: &dyn Fn(&str) -> bool,
) -> Result<Option<(GroupPath, Option<&'w str>)>, Malformed> {
    let (base, mut rest) = if let Some(after) = word.strip_prefix("group#") {
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let id: u64 = after[..digits].parse().map_err(|_| malformed(word))?;
        (GroupBase::Id(id), &after[digits..])
    } else if let Some(after) = word.strip_prefix("group[") {
        let close = after.find(']').ok_or_else(|| malformed(word))?;
        let bounds = &after[..close];
        let text = if bounds.is_empty() {
            "group[]".to_string()
        } else {
            let bounds = number::parse_bounds(bounds).ok_or_else(|| malformed(word))?;
            format!("group[{}]", number::bounds(&bounds))
        };
        let after = &after[close + 1..];
        let end = after.find('/').unwrap_or(after.len());
        let (head, tie) = take_tie(word, &after[..end])?;
        if !head.is_empty() {
            return Err(malformed(word));
        }
        (GroupBase::Shape { text, tie }, &after[end..])
    } else {
        return Ok(None);
    };
    let mut steps = Vec::new();
    loop {
        if rest.is_empty() {
            return Ok(Some((GroupPath { base, steps }, None)));
        }
        let Some(tail) = rest.strip_prefix('/') else {
            return Err(malformed(word));
        };
        if is_term(tail) {
            return Ok(Some((GroupPath { base, steps }, Some(tail))));
        }
        let segment = tail.split('/').next().unwrap_or_default();
        if is_step(segment) {
            steps.push(segment.to_string());
            rest = &tail[segment.len()..];
        } else {
            // The first term takes the rest of the word, `/` included.
            return Ok(Some((GroupPath { base, steps }, Some(tail))));
        }
    }
}

/// Parse one descriptor word.
pub(crate) fn parse(word: &str) -> Result<Address, Malformed> {
    if let Some((path, term)) = split_group_path(word)? {
        return Ok(match term {
            None => Address::Group(path),
            Some(term) => Address::Scoped {
                scope: path,
                // The error names the word as typed, scope and all.
                inner: Box::new(parse(term).map_err(|_| malformed(word))?),
            },
        });
    }
    parse_leaf(word)
}

/// A descriptor that does not start with a group.
pub(crate) fn parse_leaf(word: &str) -> Result<Address, Malformed> {
    if word == "worldspawn" {
        return Ok(Address::Worldspawn);
    }
    // An empty label or name counts as absent, so it names nothing.
    let value = |value: &str| {
        (!value.is_empty())
            .then(|| value.to_string())
            .ok_or_else(|| malformed(word))
    };
    if let Some(label) = word.strip_prefix("label:") {
        return value(label).map(Address::Label);
    }
    if let Some(name) = word.strip_prefix("name:") {
        return value(name).map(Address::Name);
    }
    if let Some(name) = word.strip_prefix("region:") {
        return value(name).map(Address::Region);
    }
    if let Some(id) = word.strip_prefix("layer#") {
        if id == "default" {
            return Ok(Address::DefaultLayer);
        }
        if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) {
            return id
                .parse()
                .map(Address::LayerId)
                .map_err(|_| malformed(word));
        }
        return Err(malformed(word));
    }
    parse_shape(word)
}

/// `<class>@x,y,z`, `<class>[…]`, `brush[…]` and a brush's face.
fn parse_shape(word: &str) -> Result<Address, Malformed> {
    let split = word.find(['@', '[', ':']).ok_or_else(|| malformed(word))?;
    let class = &word[..split];
    if class.is_empty() || class.contains(['/', '#', '~', ']', '(', ')']) {
        return Err(malformed(word));
    }
    let rest = &word[split..];
    if let Some(at) = rest.strip_prefix('@') {
        let (point, tie) = take_tie(word, at)?;
        let point = number::parse_point(point).ok_or_else(|| malformed(word))?;
        return Ok(Address::Shape {
            text: format!("{class}@{}", number::point(point)),
            tie,
        });
    }
    let Some(inside) = rest.strip_prefix('[') else {
        // `<word>:` with a prefix the grammar does not know.
        return Err(malformed(word));
    };
    let close = inside.find(']').ok_or_else(|| malformed(word))?;
    let bounds = number::parse_bounds(&inside[..close]).ok_or_else(|| malformed(word))?;
    let text = format!("{class}[{}]", number::bounds(&bounds));
    let after = &inside[close + 1..];
    let (shape_part, face_part) = match after.split_once(':') {
        Some((shape, face)) => (shape, Some(face)),
        None => (after, None),
    };
    let (empty, tie) = take_tie(word, shape_part)?;
    if !empty.is_empty() {
        return Err(malformed(word));
    }
    let shape = Address::Shape { text, tie };
    let Some(face) = face_part else {
        return Ok(shape);
    };
    if class != "brush" {
        return Err(malformed(word));
    }
    let (normal, tie) = read_face(word, face)?;
    Ok(Address::Face {
        brush: Box::new(shape),
        normal,
        tie,
    })
}

/// `face`, what follows the `:` of `word`: a face's normal in canonical
/// text, and its `~N`.
pub(crate) fn read_face(word: &str, face: &str) -> Result<(String, Option<usize>), Malformed> {
    let (normal, tie) = take_tie(word, face)?;
    let normal = number::parse_normal(normal).ok_or_else(|| malformed(word))?;
    Ok((normal, tie))
}

/// Whether an entity of some class could print `word`, though the grammar
/// cannot read it: `<class>@x,y,z` or `<class>[…]`, with or without `~N`. A
/// map may hold any text as a class.
pub(crate) fn may_be_printed(word: &str) -> bool {
    let (text, _) = split_tie(word);
    let point = text.rsplit_once('@').map(|(_, at)| at);
    let bounds = text
        .strip_suffix(']')
        .and_then(|open| open.rsplit_once('['));
    point.is_some_and(|point| number::parse_point(point).is_some())
        || bounds.is_some_and(|(_, inside)| number::parse_bounds(inside).is_some())
}

/// Characters a shell reads as plain in any position of a word that does
/// not start with `-`, in sh, bash and zsh (zsh's extended glob included).
fn shell_plain(character: char) -> bool {
    character.is_ascii_alphanumeric() || "_@%+=:,./-".contains(character)
}

/// `text` as one shell word: unchanged when every character is plain,
/// otherwise single-quoted.
pub(crate) fn shell_word(text: &str) -> Cow<'_, str> {
    if !text.is_empty() && text.chars().all(shell_plain) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(format!("'{}'", text.replace('\'', r"'\''")))
}
