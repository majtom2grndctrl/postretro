//! Groups and layers as TrenchBroom loads them, and the warnings a reader
//! owes the author where TrenchBroom or the compiler reads the file
//! differently from how it was written.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashMap;
use std::fmt;

use crate::map::document::{Document, Entity};

pub(crate) const GROUP_CLASS: &str = "func_group";
pub(crate) const TYPE_KEY: &str = "_tb_type";
pub(crate) const ID_KEY: &str = "_tb_id";
pub(crate) const TB_NAME_KEY: &str = "_tb_name";
pub(crate) const GROUP_KEY: &str = "_tb_group";
pub(crate) const LAYER_KEY: &str = "_tb_layer";
pub(crate) const LINK_KEY: &str = "_tb_linked_group_id";
/// What TrenchBroom calls the layer worldspawn stands for.
pub(crate) const DEFAULT_LAYER_NAME: &str = "Default Layer";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContainerKind {
    Group,
    Layer,
}

impl ContainerKind {
    fn noun(self) -> &'static str {
        match self {
            Self::Group => "group",
            Self::Layer => "layer",
        }
    }
}

/// Whether `entity` is written as a TrenchBroom group or layer.
pub(crate) fn container_kind(entity: &Entity) -> Option<ContainerKind> {
    if entity.classname() != GROUP_CLASS {
        return None;
    }
    match entity.property(TYPE_KEY) {
        Some("_tb_group") => Some(ContainerKind::Group),
        Some("_tb_layer") => Some(ContainerKind::Layer),
        _ => None,
    }
}

/// A container id as TrenchBroom parses it: leading spaces and one `+`
/// skipped, then digits, any trailing text ignored. `None` unless the
/// number is positive, which TrenchBroom requires.
pub(crate) fn parse_id(text: &str) -> Option<u64> {
    let rest = text.trim_start();
    let rest = rest.strip_prefix('+').unwrap_or(rest);
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    rest[..digits].parse().ok().filter(|&id| id > 0)
}

/// Why TrenchBroom will not load a group or layer the file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DropReason {
    BlankName,
    BadId,
    /// An earlier container of the same kind holds this id.
    DuplicateId(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Warning {
    /// TrenchBroom drops this group or layer on its next save; its own
    /// brushes fall to the default layer.
    Dropped {
        kind: ContainerKind,
        /// Document entity index.
        entity: usize,
        name: String,
        id: String,
        reason: DropReason,
    },
    /// The compiler reads groups and layers as one id space, by trimmed
    /// text, and attaches no member to any container holding a shared id.
    SharedId {
        id: String,
        /// Document entity indices, file order.
        entities: Vec<usize>,
    },
}

impl fmt::Display for Warning {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dropped {
                kind,
                name,
                id,
                reason,
                ..
            } => {
                let noun = kind.noun();
                write!(formatter, "{noun} \"{name}\" (_tb_id \"{id}\"): ")?;
                match reason {
                    DropReason::BlankName => write!(formatter, "its name is blank")?,
                    DropReason::BadId => write!(formatter, "its id is not a positive number")?,
                    DropReason::DuplicateId(number) => {
                        write!(formatter, "an earlier {noun} holds id {number}")?
                    }
                }
                write!(
                    formatter,
                    "; TrenchBroom drops it on its next save, and its brushes are read in the default layer"
                )
            }
            Self::SharedId { id, entities } => write!(
                formatter,
                "{} groups and layers share _tb_id \"{id}\"; the compiler attaches no member to any of them",
                entities.len()
            ),
        }
    }
}

/// Every group and layer the file writes, sorted into those TrenchBroom
/// loads and those it drops.
#[derive(Debug, Default)]
pub(crate) struct ContainerTable {
    /// Document entity indices of the groups TrenchBroom loads, file order.
    pub(crate) groups: Vec<usize>,
    /// Likewise for layers.
    pub(crate) layers: Vec<usize>,
    group_ids: HashMap<u64, usize>,
    layer_ids: HashMap<u64, usize>,
    /// Every group the file writes with a positive id, loaded or not, by
    /// id: two entries under one id are a claim nothing should guess at.
    pub(crate) group_claims: HashMap<u64, Vec<usize>>,
    pub(crate) warnings: Vec<Warning>,
}

impl ContainerTable {
    pub(crate) fn of(document: &Document) -> Self {
        let mut table = Self::default();
        let mut compiler_ids: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut compiler_order: Vec<&str> = Vec::new();
        for (index, entity) in document.entities.iter().enumerate() {
            if entity.classname() == GROUP_CLASS
                && let Some(text) = entity.property(ID_KEY).map(str::trim)
                && !text.is_empty()
            {
                let holders = compiler_ids.entry(text).or_default();
                if holders.is_empty() {
                    compiler_order.push(text);
                }
                holders.push(index);
            }
            let Some(kind) = container_kind(entity) else {
                continue;
            };
            let id_text = entity.property(ID_KEY).unwrap_or_default();
            let name = entity.property(TB_NAME_KEY).unwrap_or_default();
            let id = parse_id(id_text);
            if kind == ContainerKind::Group
                && let Some(id) = id
            {
                table.group_claims.entry(id).or_default().push(index);
            }
            let reason = if name.trim().is_empty() {
                Some(DropReason::BlankName)
            } else if let Some(id) = id {
                let taken = match kind {
                    ContainerKind::Group => table.group_ids.contains_key(&id),
                    ContainerKind::Layer => table.layer_ids.contains_key(&id),
                };
                taken.then_some(DropReason::DuplicateId(id))
            } else {
                Some(DropReason::BadId)
            };
            if let Some(reason) = reason {
                table.warnings.push(Warning::Dropped {
                    kind,
                    entity: index,
                    name: name.to_string(),
                    id: id_text.to_string(),
                    reason,
                });
                continue;
            }
            let id = id.expect("a kept container has an id");
            match kind {
                ContainerKind::Group => {
                    table.group_ids.insert(id, index);
                    table.groups.push(index);
                }
                ContainerKind::Layer => {
                    table.layer_ids.insert(id, index);
                    table.layers.push(index);
                }
            }
        }
        for text in compiler_order {
            let holders = &compiler_ids[text];
            if holders.len() > 1 {
                table.warnings.push(Warning::SharedId {
                    id: text.to_string(),
                    entities: holders.clone(),
                });
            }
        }
        table
    }

    /// The loaded group a member's `_tb_group` text names.
    pub(crate) fn group_named(&self, text: &str) -> Option<usize> {
        parse_id(text).and_then(|id| self.group_ids.get(&id).copied())
    }

    /// The loaded layer a member's `_tb_layer` text names.
    pub(crate) fn layer_named(&self, text: &str) -> Option<usize> {
        parse_id(text).and_then(|id| self.layer_ids.get(&id).copied())
    }
}
