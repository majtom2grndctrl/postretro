//! The type check an edit runs on a declared key's value.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use super::{KeyDecl, KeyType};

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
