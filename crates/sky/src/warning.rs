// One warning about a sky: what it is about, by name, and what became of it.
// See: context/lib/resource_management.md §4.8

use std::fmt;

use serde::{Deserialize, Serialize};

/// Names the sky, the layer and the field, each where there is one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkyWarning {
    pub sky: Option<String>,
    pub layer: Option<String>,
    pub field: Option<String>,
    pub message: String,
}

impl fmt::Display for SkyWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(sky) = &self.sky {
            write!(f, "sky '{sky}'")?;
        }
        if let Some(layer) = &self.layer {
            write!(f, ", {layer}")?;
        }
        if let Some(field) = &self.field {
            write!(f, ", `{field}`")?;
        }
        if self.sky.is_some() {
            write!(f, ": ")?;
        }
        write!(f, "{}", self.message)
    }
}

/// What is wrong with one value, and where it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fault {
    pub field: Option<String>,
    pub problem: String,
}

impl Fault {
    pub fn at(field: impl Into<String>, problem: impl Into<String>) -> Self {
        Self {
            field: Some(field.into()),
            problem: problem.into(),
        }
    }

    pub fn warn(self, sky: &str, layer: Option<&str>, outcome: &str) -> SkyWarning {
        SkyWarning {
            sky: Some(sky.to_owned()),
            layer: layer.map(str::to_owned),
            field: self.field,
            message: format!("{}; {outcome}", self.problem),
        }
    }
}

pub(crate) const LAYER_DROPPED: &str = "the layer is dropped";
pub(crate) const SKY_DROPPED: &str =
    "the sky is dropped, and its textures draw their own PNG as walls";
