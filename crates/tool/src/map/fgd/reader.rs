//! The FGD text reader: each class a file declares, its bases still names.
//! Stricter than TrenchBroom's parser: what it does not know it refuses, by
//! line, rather than skip.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use super::{ClassKind, KeyDecl, KeyType, Size};

/// Every class `text` declares, in order.
pub(super) fn read(text: &str) -> Result<Vec<Declared>, String> {
    let mut cursor = Cursor::new(text);
    let mut declared = Vec::new();
    while let Some(c) = cursor.peek() {
        if c != '@' {
            return Err(cursor.error("expected `@` to open a class"));
        }
        let line = cursor.line();
        cursor.at += 1;
        let word = cursor.word("a class type after `@`")?;
        let kind = match word.to_ascii_lowercase().as_str() {
            "baseclass" => None,
            "pointclass" => Some(ClassKind::Point),
            "solidclass" => Some(ClassKind::Solid),
            "main" => {
                cursor.skip_main()?;
                continue;
            }
            "include" => {
                return Err(format!(
                    "line {line}: `@include` is not followed here; list the file it names under \
                     `[trenchbroom] definitions` instead"
                ));
            }
            _ => return Err(format!("line {line}: unsupported `@{word}`")),
        };
        declared.push(class_declaration(&mut cursor, kind, line)?);
    }
    Ok(declared)
}

/// A class as declared, before its bases are folded in.
#[derive(Debug)]
pub(super) struct Declared {
    /// `None` for a `@BaseClass`.
    pub(super) kind: Option<ClassKind>,
    /// The line its `@` stands on.
    pub(super) line: usize,
    pub(super) name: String,
    pub(super) bases: Vec<String>,
    pub(super) keys: Vec<KeyDecl>,
    pub(super) size: Option<Size>,
    pub(super) model: Option<String>,
}

/// `@…Class <attributes> = name : "Title" [ keys ]`, the `@` and type word
/// already read. Header attributes come in any order; only `base`, `size` and
/// the model's matter here.
fn class_declaration(
    cursor: &mut Cursor,
    kind: Option<ClassKind>,
    line: usize,
) -> Result<Declared, String> {
    let mut class = Declared {
        kind,
        line,
        name: String::new(),
        bases: Vec::new(),
        keys: Vec::new(),
        size: None,
        model: None,
    };
    while !cursor.eat('=') {
        let attribute = cursor.word("a class attribute or `=`")?;
        let arguments = if cursor.peek() == Some('(') {
            cursor.parenthesised()?
        } else {
            String::new()
        };
        match attribute.to_ascii_lowercase().as_str() {
            "base" => {
                class.bases = arguments
                    .split(',')
                    .map(str::trim)
                    .filter(|base| !base.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "size" => class.size = Some(size(&arguments).map_err(|error| cursor.error(&error))?),
            // TrenchBroom reads each as the model's definition.
            "model" | "studio" | "studioprop" | "sprite" | "iconsprite" => {
                class.model = Some(arguments);
            }
            _ => {}
        }
    }
    class.name = cursor.word("a class name after `=`")?;
    // The title, and any further header strings.
    while cursor.eat(':') {
        cursor.value()?;
    }
    cursor.expect('[')?;
    while !cursor.eat(']') {
        let Some(key) = key_declaration(cursor)? else {
            continue;
        };
        // TrenchBroom skips a key the class declares again.
        if class.keys.iter().all(|held| held.name != key.name) {
            class.keys.push(key);
        }
    }
    Ok(class)
}

/// `size(x y z, x y z)`, corners in either order, or `size(x y z)`, a box of
/// those lengths about the origin.
fn size(arguments: &str) -> Result<Size, String> {
    let vector = |text: &str| -> Option<[f64; 3]> {
        let numbers: Vec<f64> = text
            .split_whitespace()
            .map(|word| word.parse().ok().filter(|number: &f64| number.is_finite()))
            .collect::<Option<_>>()?;
        numbers.try_into().ok()
    };
    let corners = match arguments.split_once(',') {
        Some((a, b)) => vector(a).zip(vector(b)),
        None => vector(arguments).map(|lengths| {
            (
                lengths.map(|length| -length / 2.0),
                lengths.map(|length| length / 2.0),
            )
        }),
    };
    let (a, b) =
        corners.ok_or_else(|| format!("size({arguments}) is not two corners `x y z, x y z`"))?;
    Ok((
        std::array::from_fn(|axis| a[axis].min(b[axis])),
        std::array::from_fn(|axis| a[axis].max(b[axis])),
    ))
}

/// `name(type) [readonly] : "Display" : default : "Description"`, every part
/// after the type optional, then `= [ value : "label" … ]` for `choices` and
/// `flags`. `None` for an `input` or `output` line, which declares no key an
/// entity holds.
fn key_declaration(cursor: &mut Cursor) -> Result<Option<KeyDecl>, String> {
    let mut name = cursor.word("a key name or `]`")?;
    let word = name.to_ascii_lowercase();
    let is_signal = matches!(word.as_str(), "input" | "output") && cursor.peek() != Some('(');
    if is_signal {
        name = cursor.word("a name")?;
    }
    cursor.expect('(')?;
    let ty = KeyType::from_word(&cursor.word("a key type")?);
    cursor.expect(')')?;
    let after_type = cursor.at;
    if cursor.bare() != "readonly" {
        cursor.at = after_type;
    }
    let mut slots = Vec::new();
    while cursor.eat(':') {
        let slot = match cursor.peek() {
            Some(':' | '=' | ']' | '[') => String::new(),
            _ => cursor.value()?,
        };
        slots.push(slot);
    }
    let default = slots.get(1).filter(|default| !default.is_empty()).cloned();
    let mut choices = Vec::new();
    if cursor.eat('=') {
        cursor.expect('[')?;
        while !cursor.eat(']') {
            let value = cursor.value()?;
            // The label, and a flag's default.
            while cursor.eat(':') {
                cursor.value()?;
            }
            if ty == KeyType::Choices {
                choices.push(value);
            }
        }
    }
    Ok((!is_signal).then_some(KeyDecl {
        name,
        ty,
        default,
        choices,
    }))
}

/// Characters that end a bare token.
const DELIMITERS: [char; 8] = [':', '[', ']', '=', '(', ')', ',', '"'];

/// A position in the FGD text. Every read skips whitespace and `//` comments
/// before the token it reads.
struct Cursor {
    chars: Vec<char>,
    at: usize,
    /// Where each line after the first starts. A line ends in `\n`, `\r\n`
    /// or `\r`, as TrenchBroom's do.
    lines: Vec<usize>,
}

impl Cursor {
    fn new(text: &str) -> Self {
        let chars: Vec<char> = text.chars().collect();
        let ends = |at: &usize| {
            chars[*at] == '\n' || chars[*at] == '\r' && chars.get(at + 1) != Some(&'\n')
        };
        let lines = (0..chars.len()).filter(ends).map(|at| at + 1).collect();
        Self {
            chars,
            at: 0,
            lines,
        }
    }

    fn line(&self) -> usize {
        self.lines.partition_point(|&start| start <= self.at) + 1
    }

    fn error(&self, what: &str) -> String {
        format!("line {}: {what}", self.line())
    }

    fn skip_space(&mut self) {
        loop {
            match self.chars.get(self.at) {
                Some(c) if c.is_whitespace() => self.at += 1,
                Some('/') if self.at_comment() => self.skip_comment(),
                _ => return,
            }
        }
    }

    fn at_comment(&self) -> bool {
        self.chars[self.at..].starts_with(&['/', '/'])
    }

    /// On to the end of the line, which stays unread.
    fn skip_comment(&mut self) {
        let rest = self.chars[self.at..].iter();
        self.at += rest.take_while(|&&c| c != '\n' && c != '\r').count();
    }

    /// The next character after whitespace and comments.
    fn peek(&mut self) -> Option<char> {
        self.skip_space();
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.at += 1;
        }
        found
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(self.error(&format!("expected `{c}`")))
        }
    }

    /// An unquoted token, up to whitespace or a delimiter; empty when the
    /// next character is one.
    fn bare(&mut self) -> String {
        self.skip_space();
        let start = self.at;
        while self
            .chars
            .get(self.at)
            .is_some_and(|c| !c.is_whitespace() && !DELIMITERS.contains(c))
        {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }

    fn word(&mut self, what: &str) -> Result<String, String> {
        let word = self.bare();
        if word.is_empty() {
            Err(self.error(&format!("expected {what}")))
        } else {
            Ok(word)
        }
    }

    /// Skips `@Main`'s ` = [ … ]`, settings no class reads.
    fn skip_main(&mut self) -> Result<(), String> {
        self.expect('=')?;
        self.expect('[')?;
        while !self.eat(']') {
            match self.peek() {
                None => return Err(self.error("expected `]`")),
                Some('"') => drop(self.quoted()?),
                Some(_) => self.at += 1,
            }
        }
        Ok(())
    }

    /// A string, quotes stripped, or a bare token. `"a" + "b"` is one string.
    fn value(&mut self) -> Result<String, String> {
        if self.peek() != Some('"') {
            return self.word("a value");
        }
        let mut text = self.quoted()?;
        while self.eat('+') {
            if self.peek() != Some('"') {
                return Err(self.error("expected a string after `+`"));
            }
            text.push_str(&self.quoted()?);
        }
        Ok(text)
    }

    /// The string whose `"` is next. A backslash escapes nothing, as in
    /// TrenchBroom's FGD parser.
    fn quoted(&mut self) -> Result<String, String> {
        let start = self.at + 1;
        let Some(length) = self.chars[start..].iter().position(|&c| c == '"') else {
            return Err(self.error("unterminated string"));
        };
        self.at = start + length + 1;
        Ok(self.chars[start..start + length].iter().collect())
    }

    /// The text inside balanced parentheses, trimmed, less its comments.
    /// Quoted text may hold parentheses and `//`; braces and brackets pass
    /// through (`model({ … [a, b] })`).
    fn parenthesised(&mut self) -> Result<String, String> {
        self.expect('(')?;
        let start = self.at;
        let mut inner = String::new();
        let mut depth = 1usize;
        let mut quoted = false;
        loop {
            if !quoted && self.at_comment() {
                self.skip_comment();
            }
            let Some(&c) = self.chars.get(self.at) else {
                self.at = start;
                return Err(self.error("unclosed `(`"));
            };
            self.at += 1;
            match c {
                '"' => quoted = !quoted,
                '(' if !quoted => depth += 1,
                ')' if !quoted => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(inner.trim().to_string());
                    }
                }
                _ => {}
            }
            inner.push(c);
        }
    }
}
