//! The engine FGD, embedded at build time and read with `base()` inheritance,
//! and the type check an edit runs on a declared key's value.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use std::collections::HashMap;
use std::sync::OnceLock;

const ENGINE_FGD: &str = include_str!("../../../../sdk/TrenchBroom/postretro.fgd");

/// The engine FGD, parsed once. A shipped FGD that does not parse is a build
/// bug, so this panics rather than letting an edit run unchecked.
pub(crate) fn engine() -> &'static Fgd {
    static ENGINE: OnceLock<Fgd> = OnceLock::new();
    ENGINE.get_or_init(|| {
        Fgd::parse(ENGINE_FGD)
            .unwrap_or_else(|error| panic!("sdk/TrenchBroom/postretro.fgd does not parse: {error}"))
    })
}

/// The point and brush classes of an FGD, each with its bases folded in.
#[derive(Debug)]
pub(crate) struct Fgd {
    classes: HashMap<String, Class>,
}

#[derive(Debug, Clone)]
pub(crate) struct Class {
    pub(crate) kind: ClassKind,
    /// Bases in `base()` order, each resolved the same way, then the class's
    /// own keys. A later declaration of a key replaces the earlier one in
    /// place.
    pub(crate) keys: Vec<KeyDecl>,
    /// `size(min, max)`: the class's own, else the first base's that has one.
    pub(crate) size: Option<([f64; 3], [f64; 3])>,
    /// The raw text inside `model( … )`, inherited like `size`.
    pub(crate) model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClassKind {
    Point,
    Solid,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeyDecl {
    pub(crate) name: String,
    pub(crate) ty: KeyType,
    /// The default as written, quotes stripped; `None` when absent or empty.
    pub(crate) default: Option<String>,
    /// For `choices`: each choice's value as written, quotes stripped.
    pub(crate) choices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyType {
    Integer,
    Float,
    Color255,
    String,
    Choices,
    Flags,
    /// Any other type word, as written: `angles`, `origin`, `target_source`…
    Other(String),
}

impl KeyType {
    fn from_word(word: &str) -> Self {
        match word.to_ascii_lowercase().as_str() {
            "integer" => Self::Integer,
            "float" => Self::Float,
            "color255" => Self::Color255,
            "string" => Self::String,
            "choices" => Self::Choices,
            "flags" => Self::Flags,
            _ => Self::Other(word.to_string()),
        }
    }
}

impl Fgd {
    pub(crate) fn parse(text: &str) -> Result<Fgd, String> {
        let mut cursor = Cursor::new(text);
        let mut declared = Vec::new();
        while let Some(c) = cursor.peek() {
            if c != '@' {
                return Err(cursor.error("expected `@` to open a class"));
            }
            cursor.at += 1;
            let line = cursor.line();
            let word = cursor.word("a class type after `@`")?;
            let kind = match word.to_ascii_lowercase().as_str() {
                "baseclass" => None,
                "pointclass" => Some(ClassKind::Point),
                "solidclass" => Some(ClassKind::Solid),
                _ => return Err(format!("line {line}: unsupported `@{word}`")),
            };
            declared.push(class_declaration(&mut cursor, kind)?);
        }
        resolve(&declared)
    }

    /// A `@PointClass` or `@SolidClass` by classname, its bases folded in.
    /// Base classes are not returned.
    pub(crate) fn class(&self, classname: &str) -> Option<&Class> {
        self.classes.get(classname)
    }

    /// Close matches for a classname the FGD does not declare, nearest
    /// first.
    pub(crate) fn close_classes(&self, classname: &str) -> Vec<String> {
        super::select::suggest::close_matches(classname, self.classes.keys().map(String::as_str))
    }
}

impl Class {
    pub(crate) fn key(&self, name: &str) -> Option<&KeyDecl> {
        self.keys.iter().find(|key| key.name == name)
    }
}

/// What the FGD check makes of one value: written silently, written with a
/// warning, or refused. Messages carry no object and no prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ValueCheck {
    Fine,
    Warn(String),
    Refuse(String),
}

const WHOLE_NUMBER: &str = "a whole number (digits with an optional leading minus)";
const NUMBER: &str = "a number (for example 1.5 or -2)";
const COLOR255: &str = "three whole numbers 0–255";

/// The FGD check for one value of one declared key. `integer` and `color255`
/// keys take only the plain form every PostRetro reader accepts (integers
/// must also fit `i32`); `float` keys take any finite number; a value off a
/// `choices` list warns, since the engine's readers accept more than the
/// lists say. String values are not checked here.
pub(crate) fn check_value(decl: &KeyDecl, value: &str) -> ValueCheck {
    let name = &decl.name;
    match decl.ty {
        KeyType::Integer => {
            // The compiler reads integers as `i32`; a wider value saturates.
            if is_plain_integer(value) && value.parse::<i32>().is_ok() {
                return ValueCheck::Fine;
            }
            let form = format!("{name} takes {WHOLE_NUMBER}");
            ValueCheck::Refuse(match plain_form(value) {
                Some(plain) if plain.parse::<i32>().is_ok() => format!("{form}; write {plain}"),
                _ => form,
            })
        }
        KeyType::Float => {
            // Whatever the compiler's `f32` parse reads, minus non-finite values.
            if value.trim().parse::<f32>().is_ok_and(f32::is_finite) {
                ValueCheck::Fine
            } else {
                ValueCheck::Refuse(format!("{name} takes {NUMBER}"))
            }
        }
        KeyType::Color255 => {
            let tokens: Vec<&str> = value.split_whitespace().collect();
            if tokens.len() == 3
                && tokens
                    .iter()
                    .all(|token| is_plain_integer(token) && in_color_range(token))
            {
                return ValueCheck::Fine;
            }
            let form = format!("{name} takes {COLOR255}");
            let plain: Option<Vec<String>> = (tokens.len() == 3)
                .then(|| {
                    tokens
                        .iter()
                        .map(|token| plain_form(token).filter(|plain| in_color_range(plain)))
                        .collect::<Option<Vec<String>>>()
                })
                .flatten();
            ValueCheck::Refuse(match plain {
                Some(plain) => format!("{form}; write {}", plain.join(" ")),
                None => form,
            })
        }
        KeyType::Choices => {
            if decl.choices.iter().any(|choice| choice == value) {
                ValueCheck::Fine
            } else {
                ValueCheck::Warn(format!(
                    "{value:?} is not among {name}'s choices ({})",
                    decl.choices.join(", ")
                ))
            }
        }
        _ => ValueCheck::Fine,
    }
}

/// Close matches for a key the class does not declare, nearest first.
pub(crate) fn close_keys(class: &Class, key: &str) -> Vec<String> {
    super::select::suggest::close_matches(key, class.keys.iter().map(|decl| decl.name.as_str()))
}

/// The "did you mean `a`, `b`" text for close matches; `None` when empty.
pub(crate) fn did_you_mean(matches: &[String]) -> Option<String> {
    if matches.is_empty() {
        return None;
    }
    let quoted: Vec<String> = matches.iter().map(|m| format!("`{m}`")).collect();
    Some(format!("did you mean {}", quoted.join(", ")))
}

/// Digits with an optional leading minus, and nothing else.
fn is_plain_integer(value: &str) -> bool {
    let digits = value.strip_prefix('-').unwrap_or(value);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

fn in_color_range(plain: &str) -> bool {
    plain
        .parse::<i64>()
        .is_ok_and(|channel| (0..=255).contains(&channel))
}

/// The plain form of a finite decimal whose fraction is zero (`30.0` → `30`,
/// `+7` → `7`, `-0.0` → `0`); `None` for anything else.
fn plain_form(value: &str) -> Option<String> {
    let text = value.trim();
    let (negative, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if (whole.is_empty() && fraction.is_empty())
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte == b'0')
    {
        return None;
    }
    let digits = whole.trim_start_matches('0');
    Some(match digits {
        "" => "0".to_string(),
        digits if negative => format!("-{digits}"),
        digits => digits.to_string(),
    })
}

/// A class as declared, before its bases are folded in.
struct Declared {
    /// `None` for a `@BaseClass`.
    kind: Option<ClassKind>,
    name: String,
    bases: Vec<String>,
    keys: Vec<KeyDecl>,
    size: Option<([f64; 3], [f64; 3])>,
    model: Option<String>,
}

/// `@…Class <attributes> = name : "Title" [ keys ]`, the `@` and type word
/// already read. Header attributes come in any order; only `base`, `size` and
/// `model` matter here.
fn class_declaration(cursor: &mut Cursor, kind: Option<ClassKind>) -> Result<Declared, String> {
    let mut class = Declared {
        kind,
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
            "model" => class.model = Some(arguments),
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
        class.keys.push(key_declaration(cursor)?);
    }
    Ok(class)
}

/// `size(x y z, x y z)`.
fn size(arguments: &str) -> Result<([f64; 3], [f64; 3]), String> {
    let malformed = || format!("size({arguments}) is not two corners `x y z, x y z`");
    let corner = |text: &str| -> Option<[f64; 3]> {
        let numbers: Vec<f64> = text
            .split_whitespace()
            .map(str::parse::<f64>)
            .collect::<Result<_, _>>()
            .ok()?;
        <[f64; 3]>::try_from(numbers).ok()
    };
    let (min, max) = arguments.split_once(',').ok_or_else(malformed)?;
    match (corner(min), corner(max)) {
        (Some(min), Some(max)) => Ok((min, max)),
        _ => Err(malformed()),
    }
}

/// `name(type) [readonly] : "Display" : default : "Description"`, every part
/// after the type optional, then `= [ value : "label" … ]` for `choices` and
/// `flags`.
fn key_declaration(cursor: &mut Cursor) -> Result<KeyDecl, String> {
    let name = cursor.word("a key name or `]`")?;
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
    Ok(KeyDecl {
        name,
        ty,
        default,
        choices,
    })
}

fn resolve(declared: &[Declared]) -> Result<Fgd, String> {
    let mut by_name = HashMap::new();
    for class in declared {
        if by_name.insert(class.name.as_str(), class).is_some() {
            return Err(format!("`{}` is declared twice", class.name));
        }
    }
    let mut classes = HashMap::new();
    for class in declared {
        let Some(kind) = class.kind else {
            continue;
        };
        let inherited = inherit(&by_name, class, &mut Vec::new())?;
        classes.insert(
            class.name.clone(),
            Class {
                kind,
                keys: inherited.keys,
                size: inherited.size,
                model: inherited.model,
            },
        );
    }
    Ok(Fgd { classes })
}

struct Inherited {
    keys: Vec<KeyDecl>,
    size: Option<([f64; 3], [f64; 3])>,
    model: Option<String>,
}

/// `class` with its bases folded in. `chain` holds the classes being folded
/// above this one, to refuse a cycle.
fn inherit<'a>(
    by_name: &HashMap<&'a str, &'a Declared>,
    class: &'a Declared,
    chain: &mut Vec<&'a str>,
) -> Result<Inherited, String> {
    if chain.contains(&class.name.as_str()) {
        return Err(format!("`{}` inherits from itself", class.name));
    }
    chain.push(class.name.as_str());
    let mut inherited = Inherited {
        keys: Vec::new(),
        size: class.size,
        model: class.model.clone(),
    };
    for base_name in &class.bases {
        let Some(&base) = by_name.get(base_name.as_str()) else {
            return Err(format!(
                "`{}` names an undeclared base `{base_name}`",
                class.name
            ));
        };
        let from_base = inherit(by_name, base, chain)?;
        for key in from_base.keys {
            declare(&mut inherited.keys, key);
        }
        inherited.size = inherited.size.or(from_base.size);
        if inherited.model.is_none() {
            inherited.model = from_base.model;
        }
    }
    for key in &class.keys {
        declare(&mut inherited.keys, key.clone());
    }
    chain.pop();
    Ok(inherited)
}

/// Adds `key`, replacing an earlier declaration of the same name in place.
fn declare(keys: &mut Vec<KeyDecl>, key: KeyDecl) {
    match keys.iter_mut().find(|earlier| earlier.name == key.name) {
        Some(earlier) => *earlier = key,
        None => keys.push(key),
    }
}

/// Characters that end a bare token.
const DELIMITERS: [char; 8] = [':', '[', ']', '=', '(', ')', ',', '"'];

/// A position in the FGD text. Every read skips whitespace and `//` comments
/// before the token it reads.
struct Cursor {
    chars: Vec<char>,
    at: usize,
}

impl Cursor {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            at: 0,
        }
    }

    fn line(&self) -> usize {
        let end = self.at.min(self.chars.len());
        self.chars[..end].iter().filter(|&&c| c == '\n').count() + 1
    }

    fn error(&self, what: &str) -> String {
        format!("line {}: {what}", self.line())
    }

    fn skip_space(&mut self) {
        loop {
            match self.chars.get(self.at) {
                Some(c) if c.is_whitespace() => self.at += 1,
                Some('/') if self.chars.get(self.at + 1) == Some(&'/') => {
                    while self.chars.get(self.at).is_some_and(|&c| c != '\n') {
                        self.at += 1;
                    }
                }
                _ => return,
            }
        }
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

    /// A quoted string, quotes stripped, or a bare token. The `\"` and `\\`
    /// escapes are deliberate leniency for the embedded FGD, not the shipped
    /// dialect (TrenchBroom's FGD parser has no backslash escapes).
    fn value(&mut self) -> Result<String, String> {
        if self.peek() != Some('"') {
            return self.word("a value");
        }
        self.at += 1;
        let mut text = String::new();
        loop {
            match self.chars.get(self.at) {
                None => return Err(self.error("unterminated string")),
                Some('"') => {
                    self.at += 1;
                    return Ok(text);
                }
                Some('\\') if matches!(self.chars.get(self.at + 1), Some('"' | '\\')) => {
                    text.push(self.chars[self.at + 1]);
                    self.at += 2;
                }
                Some(&c) => {
                    text.push(c);
                    self.at += 1;
                }
            }
        }
    }

    /// The text inside balanced parentheses, trimmed. Quoted text may hold
    /// parentheses; braces and brackets pass through (`model({ … [a, b] })`).
    fn parenthesised(&mut self) -> Result<String, String> {
        self.expect('(')?;
        let start = self.at;
        let mut depth = 1usize;
        let mut quoted = false;
        loop {
            let Some(&c) = self.chars.get(self.at) else {
                return Err(self.error("unclosed `(`"));
            };
            self.at += 1;
            match c {
                '\\' if quoted => self.at += 1,
                '"' => quoted = !quoted,
                '(' if !quoted => depth += 1,
                ')' if !quoted => {
                    depth -= 1;
                    if depth == 0 {
                        let inner: String = self.chars[start..self.at - 1].iter().collect();
                        return Ok(inner.trim().to_string());
                    }
                }
                _ => {}
            }
        }
    }
}
