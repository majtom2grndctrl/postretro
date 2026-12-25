// Reading one JSON object's fields, each against its bound, faults named by path.
// See: context/lib/resource_management.md §4.8

use postretro_level_format::sky::bounds::SkyBound;
use serde_json::{Map, Value};

use crate::warning::Fault;

pub(crate) type Read<T> = Result<T, Fault>;

/// One object, and the path that leads to it.
pub(crate) struct Fields<'a> {
    object: &'a Map<String, Value>,
    path: String,
}

impl<'a> Fields<'a> {
    /// `value` as an object found at `path`; empty for the outermost.
    pub fn new(value: &'a Value, path: &str) -> Read<Self> {
        let object = value.as_object().ok_or_else(|| Fault {
            field: (!path.is_empty()).then(|| path.to_owned()),
            problem: format!("{} is not an object", shown(value)),
        })?;
        Ok(Self {
            object,
            path: path.to_owned(),
        })
    }

    pub fn path(&self, field: &str) -> String {
        match self.path.as_str() {
            "" => field.to_owned(),
            path => format!("{path}.{field}"),
        }
    }

    /// The path to this object itself.
    pub fn here(&self) -> &str {
        &self.path
    }

    pub fn get(&self, field: &str) -> Option<&'a Value> {
        self.object.get(field)
    }

    pub fn need(&self, field: &str) -> Read<&'a Value> {
        self.get(field)
            .ok_or_else(|| Fault::at(self.path(field), "it is missing"))
    }

    /// A field whose value names a shape: `kind`, `bind`.
    pub fn tag(&self, field: &str) -> Option<&'a str> {
        self.get(field).and_then(Value::as_str)
    }

    pub fn text(&self, field: &str) -> Read<&'a str> {
        let value = self.need(field)?;
        value.as_str().ok_or_else(|| {
            Fault::at(
                self.path(field),
                format!("{} is not a string", shown(value)),
            )
        })
    }

    pub fn number(&self, field: &str, bound: SkyBound) -> Read<f32> {
        number(self.need(field)?, bound, &self.path(field))
    }

    pub fn optional(&self, field: &str, bound: SkyBound) -> Read<Option<f32>> {
        self.get(field)
            .map(|value| number(value, bound, &self.path(field)))
            .transpose()
    }

    pub fn triple(&self, field: &str, bound: SkyBound) -> Read<[f32; 3]> {
        let (value, path) = (self.need(field)?, self.path(field));
        let three: &[Value; 3] = value
            .as_array()
            .and_then(|list| list.as_slice().try_into().ok())
            .ok_or_else(|| Fault::at(&path, format!("{} is not three numbers", shown(value))))?;
        let [a, b, c] = three;
        Ok([
            number(a, bound, &path)?,
            number(b, bound, &path)?,
            number(c, bound, &path)?,
        ])
    }

    /// The fields this build does not know, by path.
    pub fn strangers(&self, known: &[&str]) -> Vec<String> {
        self.object
            .keys()
            .filter(|field| !known.contains(&field.as_str()))
            .map(|field| self.path(field))
            .collect()
    }
}

/// A script writes null for a number JSON cannot hold: an infinity, or none at
/// all.
pub(crate) fn number(value: &Value, bound: SkyBound, path: &str) -> Read<f32> {
    let fault = |problem| Err(Fault::at(path, problem));
    let number = match value {
        Value::Null => f64::NAN,
        value => match value.as_f64() {
            Some(number) => number,
            None => return fault(format!("{} is not a number", shown(value))),
        },
    };
    let narrow = number as f32;
    if !narrow.is_finite() {
        return fault("it is not a finite number".to_owned());
    }
    if !bound.accepts(narrow) {
        return fault(format!(
            "{number} is out of range; it must be {}",
            bound.words
        ));
    }
    // `-0` holds every bound 0 does; adding 0 bakes it as 0.
    Ok(narrow + 0.0)
}

/// A value short enough for a warning.
pub(crate) fn shown(value: &Value) -> String {
    match value {
        Value::Object(_) => "an object".to_owned(),
        Value::Array(list) => format!("a list of {}", list.len()),
        Value::String(text) => {
            const SHOWN: usize = 64;
            match text.char_indices().nth(SHOWN) {
                Some((end, _)) => format!("{:?} and more", &text[..end]),
                None => format!("{text:?}"),
            }
        }
        value => value.to_string(),
    }
}
