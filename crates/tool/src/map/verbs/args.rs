//! Read-verb arguments: positionals in order, `--` before a second
//! selection, and each verb's flags.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;

/// What a verb accepts besides `--json` and `--help`.
#[derive(Default)]
pub(crate) struct Spec {
    pub(crate) all: bool,
    /// Takes a second selection after `--`.
    pub(crate) second: bool,
    /// Options that take the next argument as their value.
    pub(crate) valued: &'static [&'static str],
    /// Options that stand alone.
    pub(crate) switches: &'static [&'static str],
}

#[derive(Debug, Default)]
pub(crate) struct Args {
    pub(crate) positionals: Vec<String>,
    pub(crate) second: Option<Vec<String>>,
    pub(crate) json: bool,
    pub(crate) all: bool,
    pub(crate) help: bool,
    pub(crate) valued: Vec<(&'static str, String)>,
    pub(crate) switches: Vec<&'static str>,
}

impl Args {
    pub(crate) fn value(&self, option: &str) -> Option<&str> {
        self.valued
            .iter()
            .rev()
            .find(|(name, _)| *name == option)
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn switch(&self, option: &str) -> bool {
        self.switches.contains(&option)
    }
}

pub(crate) fn parse(verb: &str, args: Vec<OsString>, spec: &Spec) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg
            .into_string()
            .map_err(|arg| format!("{verb}: argument {arg:?} is not UTF-8"))?;
        // `--` starts the second selection; no term starts with `-`, so the
        // verb's own options still read after it.
        match arg.as_str() {
            "--json" => parsed.json = true,
            "--help" | "-h" => parsed.help = true,
            "--all" if spec.all => parsed.all = true,
            "--" if spec.second && parsed.second.is_none() => parsed.second = Some(Vec::new()),
            // A negative number, such as `move`'s `-64,0,0`, is a word; so
            // is a texture word for a negative axis, `-z=<name>`.
            option
                if option.starts_with('-')
                    && option.len() > 1
                    && !option[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.')
                    && !is_axis_word(option) =>
            {
                if let Some(&name) = spec.valued.iter().find(|&&name| name == option) {
                    let value = args
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or_else(|| format!("{verb}: {name} needs a value"))?;
                    parsed.valued.push((name, value));
                } else if let Some(&name) = spec.switches.iter().find(|&&name| name == option) {
                    parsed.switches.push(name);
                } else {
                    return Err(format!("unknown {verb} option {option:?}"));
                }
            }
            _ => match parsed.second.as_mut() {
                Some(second) => second.push(arg),
                None => parsed.positionals.push(arg),
            },
        }
    }
    Ok(parsed)
}

/// `-x=…`, `-y=…` or `-z=…`: a face's texture by its normal, not an option.
fn is_axis_word(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() > 2 && matches!(bytes[1], b'x' | b'y' | b'z') && bytes[2] == b'='
}
