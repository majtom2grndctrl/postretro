//! Verb arguments: positionals in order, `--` before a second selection,
//! and each verb's options, a value apart (`--name value`) or joined
//! (`--name=value`).
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;

/// What a verb accepts besides `--json` and `--help`.
#[derive(Default)]
pub(crate) struct Spec {
    pub(crate) all: bool,
    /// Takes a second selection after `--`.
    pub(crate) second: bool,
    /// Options that take a value: the next argument, or the text after `=`
    /// in the same one.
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

    /// Take the map out of an edit verb's words.
    pub(crate) fn take_map(&mut self, verb: &str) -> Option<String> {
        let place = map_place(verb);
        (place < self.positionals.len()).then(|| self.positionals.remove(place))
    }
}

/// Where a verb's map stands among its words: after `brush`'s shape and
/// `face`'s command, else first.
pub(crate) fn map_place(verb: &str) -> usize {
    usize::from(matches!(verb, "brush" | "face"))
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
                let (typed, joined) = match option.split_once('=') {
                    Some((name, value)) => (name, Some(value.to_string())),
                    None => (option, None),
                };
                let held =
                    |names: &[&'static str]| names.iter().copied().find(|&name| name == typed);
                if let Some(name) = held(spec.valued) {
                    let value = match joined {
                        Some(value) => value,
                        None => args
                            .next()
                            .and_then(|value| value.into_string().ok())
                            .filter(|value| !value.starts_with("--") && value != "-h")
                            .ok_or_else(|| needs_value(verb, name))?,
                    };
                    parsed.valued.push((name, value));
                } else if let Some(name) = held(spec.switches) {
                    if joined.is_some() {
                        return Err(no_value(verb, name));
                    }
                    parsed.switches.push(name);
                } else if joined.is_some()
                    && (["--json", "--help", "-h"].contains(&typed)
                        || (typed == "--all" && spec.all))
                {
                    return Err(no_value(verb, typed));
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

/// `--name --dry-run` is a value left out, not a value: read as one, a dry
/// run would write.
fn needs_value(verb: &str, option: &str) -> String {
    format!("{verb}: {option} needs a value; one that starts with `--` is typed `{option}=<value>`")
}

/// What is wrong with a switch typed as `--name=value`.
pub(in crate::map) fn no_value(verb: &str, switch: &str) -> String {
    format!("{verb}: {switch} takes no value")
}

/// `-x=…`, `-y=…` or `-z=…`: a face's texture by its normal, not an option.
fn is_axis_word(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() > 2 && matches!(bytes[1], b'x' | b'y' | b'z') && bytes[2] == b'='
}
