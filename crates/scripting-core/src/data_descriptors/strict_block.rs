// Strict descriptor blocks, shared by the QuickJS and Luau parsers: each VM
// reads its value into one `RawValue` tree, and one validator judges the tree,
// so both runtimes accept and reject alike with the same diagnostics.
// See: context/lib/scripting.md §1 (parser twins)

use std::collections::{BTreeMap, BTreeSet};

use super::DescriptorError;

/// How many prototypes (JS) or `__index` tables (Luau) a reader walks looking
/// for inherited entries. A chain still going past it is reported unnamed.
pub(crate) const MAX_INHERITANCE_WALK: usize = 16;

/// A present, non-nil value as one VM read it. Absent, `null`, `undefined` and
/// `nil` entries are never recorded, because Luau cannot hold a nil entry and
/// both runtimes must see the same keys.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RawValue {
    /// Kept as `f64` so a range check sees the authored value before f32
    /// narrowing can round it onto a bound.
    Number(f64),
    Bool(bool),
    Text(String),
    /// A JS array or a Luau `1..n` table with no holes. An empty Luau table
    /// could be either; it reads as an empty block.
    List(Vec<RawValue>),
    Block(RawBlock),
    /// None of these: a function, text that is not UTF-8, an array with holes,
    /// a Luau table that mixes array entries with other keys, or a table nested
    /// past the depth the reader was given.
    Other,
}

/// A block of named fields: a JS object, or a Luau table holding only string
/// keys.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RawBlock {
    /// Own entries: JS own string-keyed properties, or Luau raw entries.
    pub fields: BTreeMap<String, RawValue>,
    /// Keys the block would inherit: enumerable string keys on the JS
    /// prototype chain, or string keys of Luau `__index` tables.
    pub inherited: BTreeSet<String>,
    /// The block inherits entries no key can name: a Luau `__index` function,
    /// a non-string `__index` key, or a chain longer than
    /// [`MAX_INHERITANCE_WALK`].
    pub inherits_unnamed: bool,
}

impl RawValue {
    /// An empty Luau table reads as a block, so a reader that wants a block
    /// takes an empty JS array as one too.
    pub fn empty_list_as_block(self) -> Self {
        match self {
            Self::List(list) if list.is_empty() => Self::Block(RawBlock::default()),
            value => value,
        }
    }
}

impl RawBlock {
    /// Refuse a block at `path` that inherits anything, naming the smallest
    /// inherited key.
    pub fn refuse_inherited(&self, path: &str) -> Result<(), DescriptorError> {
        if let Some(key) = self.inherited.first() {
            return Err(inherited_key(path, key));
        }
        if self.inherits_unnamed {
            return Err(invalid(format!(
                "`{path}` inherits fields through its prototype or `__index`; author them directly on `{path}`"
            )));
        }
        Ok(())
    }
}

pub(crate) fn invalid(reason: String) -> DescriptorError {
    DescriptorError::InvalidShape { reason }
}

pub(crate) fn inherited_key(block: &str, key: &str) -> DescriptorError {
    invalid(format!(
        "`{block}.{key}` is inherited; author it directly on `{block}`"
    ))
}

/// A bound or authored value as a message shows it: plain decimals, and
/// exponent notation for magnitudes whose decimal expansion runs long.
fn show(value: f64) -> String {
    let magnitude = value.abs();
    if value.is_finite() && magnitude != 0.0 && !(1.0e-6..1.0e9).contains(&magnitude) {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

/// The f64 an f32 bound was written as: `0.1f32` widens to 0.10000000149…,
/// which would reject an authored `0.1`.
fn decimal(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

/// An accepted closed or half-open range, checked on the authored f64.
#[derive(Clone, Copy)]
pub(crate) struct Range {
    min: f64,
    max: f64,
    min_exclusive: bool,
}

impl Range {
    pub fn closed(min: f32, max: f32) -> Self {
        Self {
            min: decimal(min),
            max: decimal(max),
            min_exclusive: false,
        }
    }

    /// Above zero, up to `max`.
    pub fn positive(max: f32) -> Self {
        Self {
            min_exclusive: true,
            ..Self::closed(0.0, max)
        }
    }

    /// Zero and up, capped at the f32 ceiling so a huge authored value cannot
    /// narrow to infinity. The exact widened ceiling, not its decimal text,
    /// which rounds past it.
    pub fn non_negative() -> Self {
        Self {
            min: 0.0,
            ..Self::finite()
        }
    }

    /// Above zero, capped like [`Self::non_negative`].
    pub fn above_zero() -> Self {
        Self {
            min_exclusive: true,
            ..Self::non_negative()
        }
    }

    /// Everything that stays finite as an f32.
    pub fn finite() -> Self {
        Self {
            min: -f64::from(f32::MAX),
            max: f64::from(f32::MAX),
            min_exclusive: false,
        }
    }

    pub fn unit() -> Self {
        Self::closed(0.0, 1.0)
    }

    pub fn check(self, path: &str, value: f64) -> Result<f64, DescriptorError> {
        let above_min = if self.min_exclusive {
            value > self.min
        } else {
            value >= self.min
        };
        if !value.is_finite() || !above_min || value > self.max {
            let open = if self.min_exclusive { '(' } else { '[' };
            return Err(invalid(format!(
                "`{path}` must be finite in {open}{}, {}], got {}",
                show(self.min),
                show(self.max),
                show(value)
            )));
        }
        Ok(value)
    }
}

/// Open a block whose unknown keys are reported as not a `kind`, listing what
/// it takes.
pub(crate) fn open_listed(
    value: RawValue,
    path: String,
    kind: &str,
    allowed: &[&str],
) -> Result<Fields, DescriptorError> {
    let at = path.clone();
    let unknown = |key: &str| {
        let expected = match allowed {
            [rest @ .., last] if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
            _ => allowed.concat(),
        };
        format!("`{at}.{key}` is not a {kind}; expected {expected}")
    };
    Fields::open(value, path, unknown, allowed)
}

/// [`open_listed`], taking an empty JS array as the empty block that the same
/// Luau spelling, `{}`, reads as.
pub(crate) fn open_listed_or_empty(
    value: RawValue,
    path: String,
    kind: &str,
    allowed: &[&str],
) -> Result<Fields, DescriptorError> {
    open_listed(value.empty_list_as_block(), path, kind, allowed)
}

/// `value` at `path` as a number whose range is not checked yet.
pub(crate) fn unchecked_number(value: RawValue, path: &str) -> Result<f32, DescriptorError> {
    match value {
        RawValue::Number(value) => Ok(value as f32),
        _ => Err(invalid(format!("`{path}` must be a number"))),
    }
}

/// One block's own fields, after its shape, inheritance and key set passed.
pub(crate) struct Fields {
    path: String,
    fields: BTreeMap<String, RawValue>,
}

impl Fields {
    /// Accept `value` as a block at `path` whose keys are all in `allowed`.
    /// A block that inherits anything is rejected before its keys are read,
    /// and an unknown key is reported through `unknown`, smallest first, so
    /// both runtimes name the same one.
    pub fn open(
        value: RawValue,
        path: String,
        unknown: impl Fn(&str) -> String,
        allowed: &[&str],
    ) -> Result<Self, DescriptorError> {
        let RawValue::Block(block) = value else {
            return Err(invalid(format!("`{path}` must be an object")));
        };
        block.refuse_inherited(&path)?;
        if let Some(key) = block
            .fields
            .keys()
            .find(|key| !allowed.contains(&key.as_str()))
        {
            return Err(invalid(unknown(key)));
        }
        Ok(Self {
            path,
            fields: block.fields,
        })
    }

    pub fn path_of(&self, key: &str) -> String {
        format!("{}.{key}", self.path)
    }

    /// The field's value and full path, for a nested block to open.
    pub fn take(&mut self, key: &str) -> Option<(RawValue, String)> {
        let path = self.path_of(key);
        self.fields.remove(key).map(|value| (value, path))
    }

    pub fn number(&mut self, key: &str, range: Range) -> Result<Option<f64>, DescriptorError> {
        match self.take(key) {
            None => Ok(None),
            Some((RawValue::Number(value), path)) => range.check(&path, value).map(Some),
            Some((_, path)) => Err(invalid(format!("`{path}` must be a number"))),
        }
    }

    /// A number the caller range-checks with the descriptor it belongs to.
    pub fn unchecked(&mut self, key: &str) -> Result<Option<f32>, DescriptorError> {
        match self.take(key) {
            None => Ok(None),
            Some((value, path)) => unchecked_number(value, &path).map(Some),
        }
    }

    pub fn required_unchecked(&mut self, key: &str) -> Result<f32, DescriptorError> {
        self.unchecked(key)?
            .ok_or_else(|| invalid(format!("`{}` is required", self.path_of(key))))
    }

    pub fn required(&mut self, key: &str, range: Range) -> Result<f32, DescriptorError> {
        self.number(key, range)?
            .map(|value| value as f32)
            .ok_or_else(|| invalid(format!("`{}` is required", self.path_of(key))))
    }

    /// Text that names something: a string of only whitespace is refused.
    pub fn name(&mut self, key: &str) -> Result<Option<String>, DescriptorError> {
        match self.take(key) {
            None => Ok(None),
            Some((RawValue::Text(text), path)) if text.trim().is_empty() => {
                Err(invalid(format!("`{path}` must not be empty")))
            }
            Some((RawValue::Text(text), _)) => Ok(Some(text)),
            Some((_, path)) => Err(invalid(format!("`{path}` must be a string"))),
        }
    }

    pub fn required_name(&mut self, key: &str) -> Result<String, DescriptorError> {
        self.name(key)?
            .ok_or_else(|| invalid(format!("`{}` is required", self.path_of(key))))
    }

    /// A missing channel holds nothing.
    pub fn channel(&mut self, key: &str, range: Range) -> Result<f32, DescriptorError> {
        Ok(self.number(key, range)?.map_or(0.0, |value| value as f32))
    }

    /// The block's `easeIn` and `easeOut`, each a share of one whole that a
    /// missing one takes from its default.
    pub fn ease_shares(
        &mut self,
        default_in: f32,
        default_out: f32,
    ) -> Result<(f32, f32), DescriptorError> {
        let ease_in = self
            .number("easeIn", Range::unit())?
            .unwrap_or(f64::from(default_in));
        let ease_out = self
            .number("easeOut", Range::unit())?
            .unwrap_or(f64::from(default_out));
        let shares = ease_in + ease_out;
        // A default share is a widened f32 (0.2 reads 0.2000000003), so allow
        // that much over 1: an authored 0.8 with the default 0.2 still fits.
        if shares > 1.0 + 1.0e-6 {
            let path = &self.path;
            return Err(invalid(format!(
                "`{path}.easeIn` plus `{path}.easeOut` must be at most 1, got {}",
                show(shares)
            )));
        }
        Ok((ease_in as f32, ease_out as f32))
    }
}
