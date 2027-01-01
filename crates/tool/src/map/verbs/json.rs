//! Read-verb results as one value, written as compact JSON for `--json` or
//! as indented text for people. Keys keep the order they are built in, so
//! golden files pin it. A descriptor prints unquoted in JSON and as one
//! shell word in text.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write;

use crate::map::index::descriptor::shell_word;
use crate::map::index::number;
use crate::map::output::json_string;
use crate::map::view::Bounds;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Int(i64),
    /// A coordinate or measure in canonical text.
    Number(String),
    Str(String),
    Descriptor(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

/// An object built field by field.
#[derive(Clone, Default)]
pub(crate) struct Fields(Vec<(String, Json)>);

impl Fields {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with(mut self, key: &str, value: impl Into<Json>) -> Self {
        self.0.push((key.to_string(), value.into()));
        self
    }

    pub(crate) fn push(&mut self, key: &str, value: impl Into<Json>) {
        self.0.push((key.to_string(), value.into()));
    }

    pub(crate) fn build(self) -> Json {
        Json::Object(self.0)
    }
}

impl From<Fields> for Json {
    fn from(fields: Fields) -> Self {
        fields.build()
    }
}

impl From<bool> for Json {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<usize> for Json {
    fn from(value: usize) -> Self {
        Self::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl From<&str> for Json {
    fn from(value: &str) -> Self {
        Self::Str(value.to_string())
    }
}

impl From<String> for Json {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

impl<T: Into<Json>> From<Vec<T>> for Json {
    fn from(values: Vec<T>) -> Self {
        Self::Array(values.into_iter().map(Into::into).collect())
    }
}

/// A list of messages or names.
pub(crate) fn strings(list: &[String]) -> Json {
    Json::Array(list.iter().cloned().map(Json::Str).collect())
}

impl Json {
    pub(crate) fn descriptor(text: &str) -> Self {
        Self::Descriptor(text.to_string())
    }

    /// A measure to the nearest thousandth.
    pub(crate) fn measure(value: f64) -> Self {
        Self::Number(number::coordinate(value))
    }

    pub(crate) fn point(at: glam::DVec3) -> Self {
        Self::Array(vec![
            Self::measure(at.x),
            Self::measure(at.y),
            Self::measure(at.z),
        ])
    }

    pub(crate) fn bounds(of: &Bounds) -> Self {
        Fields::new()
            .with("min", Self::point(of.min))
            .with("max", Self::point(of.max))
            .build()
    }

    /// Compact JSON, one line, newline-terminated.
    pub(crate) fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out.push('\n');
        out
    }

    fn write_json(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Int(value) => {
                let _ = write!(out, "{value}");
            }
            Self::Number(text) => out.push_str(text),
            Self::Str(text) | Self::Descriptor(text) => out.push_str(&json_string(text)),
            Self::Array(values) => {
                out.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    value.write_json(out);
                }
                out.push(']');
            }
            Self::Object(fields) => {
                out.push('{');
                for (index, (key, value)) in fields.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str(&json_string(key));
                    out.push(':');
                    value.write_json(out);
                }
                out.push('}');
            }
        }
    }

    fn is_scalar(&self) -> bool {
        !matches!(self, Self::Array(_) | Self::Object(_))
    }

    /// A scalar as text prints it.
    fn scalar_text(&self) -> String {
        match self {
            Self::Null => "none".to_string(),
            Self::Bool(value) => (if *value { "yes" } else { "no" }).to_string(),
            Self::Int(value) => value.to_string(),
            Self::Number(text) | Self::Str(text) => text.clone(),
            Self::Descriptor(text) => shell_word(text).into_owned(),
            Self::Array(_) | Self::Object(_) => String::new(),
        }
    }

    /// Indented `key: value` lines; arrays of scalars on one line, comma
    /// separated; a point as `x,y,z`.
    pub(crate) fn to_text(&self) -> String {
        let mut out = String::new();
        self.write_text(&mut out, 0);
        out
    }

    fn inline(&self) -> Option<String> {
        match self {
            Self::Array(values) if values.is_empty() => Some("none".to_string()),
            Self::Array(values) if values.iter().all(|value| matches!(value, Self::Number(_))) => {
                Some(
                    values
                        .iter()
                        .map(Self::scalar_text)
                        .collect::<Vec<_>>()
                        .join(","),
                )
            }
            Self::Array(values) if values.iter().all(Self::is_scalar) => Some(
                values
                    .iter()
                    .map(Self::scalar_text)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            Self::Object(fields)
                if fields.len() == 2
                    && fields[0].0 == "min"
                    && fields[1].0 == "max"
                    && fields.iter().all(|(_, value)| value.inline().is_some()) =>
            {
                Some(format!(
                    "{}..{}",
                    fields[0].1.inline().unwrap_or_default(),
                    fields[1].1.inline().unwrap_or_default()
                ))
            }
            value if value.is_scalar() => Some(value.scalar_text()),
            _ => None,
        }
    }

    fn write_text(&self, out: &mut String, indent: usize) {
        let pad = " ".repeat(indent);
        match self {
            Self::Object(fields) => {
                for (key, value) in fields {
                    match value.inline() {
                        Some(text) => {
                            let _ = writeln!(out, "{pad}{key}: {text}");
                        }
                        None => {
                            let _ = writeln!(out, "{pad}{key}:");
                            value.write_text(out, indent + 2);
                        }
                    }
                }
            }
            Self::Array(values) => {
                for value in values {
                    match value.inline() {
                        Some(text) => {
                            let _ = writeln!(out, "{pad}- {text}");
                        }
                        None => {
                            let _ = writeln!(out, "{pad}-");
                            value.write_text(out, indent + 2);
                        }
                    }
                }
            }
            scalar => {
                let _ = writeln!(out, "{pad}{}", scalar.scalar_text());
            }
        }
    }
}
