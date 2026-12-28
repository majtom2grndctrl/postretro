//! Reads which calls of a source file are handed the world, so a test can hold
//! a `hold_steps!` table to the code it answers for.

use super::InHold;

/// A table's row: step, answer, calls.
pub type Row = (&'static str, InHold, Vec<&'static str>);

/// Panic unless `rows` answer for every call of `source` that is handed the
/// world, name no call it does not make, and `source` asks before each step they
/// skip.
///
/// A handle is an argument that is the world whole; one that ends in a dot is
/// what the world's own methods are called on. `table` is the enum's name;
/// `not_steps` are such calls that act on nothing.
pub fn assert_answers(
    table: &str,
    rows: &[Row],
    source: &str,
    handles: &[&str],
    not_steps: &[&str],
) {
    let code = without_comments(source);
    let calls = calls_taking(&code, handles);
    for call in &calls {
        let owners: Vec<&str> = rows
            .iter()
            .filter(|(_, _, names)| names.contains(&call.as_str()))
            .map(|(step, _, _)| *step)
            .collect();
        assert!(
            owners.len() == 1 || (owners.is_empty() && not_steps.contains(&call.as_str())),
            "`{call}` is handed the world and has {} answers in `{table}`: {owners:?}. \
             Say in one row what it does while the level is held.",
            owners.len(),
        );
    }
    for (step, answer, names) in rows {
        for name in names {
            assert!(
                code.contains(&format!("{name}(")),
                "`{table}::{step}` names `{name}`, which the source does not call"
            );
        }
        let asked = code.contains(&format!("runs({table}::{step})"));
        assert_eq!(
            asked,
            *answer == InHold::Skipped,
            "`{table}::{step}`: a skipped step, and no other, is asked for at its call"
        );
    }
}

fn without_comments(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The name of every call with one of `handles` for a whole argument, borrowed
/// or not, or on one that ends in a dot. A name is the path as written, up to a
/// line break.
fn calls_taking(code: &str, handles: &[&str]) -> Vec<String> {
    let named = |byte: u8| byte.is_ascii_alphanumeric() || b"_:.".contains(&byte);
    let bytes = code.as_bytes();
    let mut calls = Vec::new();
    for open in (0..bytes.len()).filter(|&at| bytes[at] == b'(') {
        let start = (0..open)
            .rev()
            .find(|&at| !named(bytes[at]))
            .map_or(0, |at| at + 1);
        let name = code[start..open].trim_start_matches('.');
        // `Some(registry)` calls nothing.
        if name.is_empty() || name == "Some" || code[..start].ends_with("fn ") {
            continue;
        }
        let on_the_world = handles.iter().any(|handle| {
            handle.ends_with('.')
                && name
                    .strip_prefix(handle)
                    .is_some_and(|method| !method.contains(['.', ':']))
        });
        if on_the_world
            || arguments(&code[open + 1..])
                .iter()
                .any(|argument| is_handle(argument, handles))
        {
            calls.push(name.to_string());
        }
    }
    calls
}

/// The arguments of the call whose text begins right after its parenthesis.
fn arguments(text: &str) -> Vec<String> {
    let mut arguments = vec![String::new()];
    let mut depth = 0;
    for byte in text.chars() {
        match byte {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => break,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                arguments.push(String::new());
                continue;
            }
            _ => {}
        }
        arguments.last_mut().expect("begins with one").push(byte);
    }
    arguments
}

fn is_handle(argument: &str, handles: &[&str]) -> bool {
    let bare: String = argument.split_whitespace().collect();
    let bare = bare.strip_prefix('&').unwrap_or(&bare);
    let bare = bare.strip_prefix("mut").unwrap_or(bare);
    let bare = bare
        .strip_suffix(".borrow()")
        .or_else(|| bare.strip_suffix(".borrow_mut()"))
        .or_else(|| bare.strip_suffix(".clone()"))
        .unwrap_or(bare);
    handles.contains(&bare)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_read_with_the_world_in_any_of_its_arguments() {
        let code = without_comments(
            "fn tick(registry: X) {\n  a::b(&registry.borrow(), 1);\n  stage\n    .run(\n      \
             n, &mut registry,\n    );\n  c(d(registry), 2); // e(registry)\n  \
             registry.borrow_mut().advance();\n}",
        );
        assert_eq!(calls_taking(&code, &["registry"]), ["a::b", "run", "d"]);
        let code = "app.tick(); app.camera.turn(); mapp.tick(); app\n.late(app.level());";
        assert_eq!(calls_taking(code, &["app."]), ["app.tick", "app.level"]);
    }

    #[test]
    #[should_panic(expected = "`b` is handed the world and has 0 answers")]
    fn a_call_in_no_row_fails() {
        let rows = vec![("A", InHold::Runs, vec!["a"])];
        assert_answers("T", &rows, "a(registry); b(registry);", &["registry"], &[]);
    }

    #[test]
    #[should_panic(expected = "a skipped step, and no other")]
    fn a_skipped_step_nobody_asks_for_fails() {
        let rows = vec![("A", InHold::Skipped, vec!["a"])];
        assert_answers("T", &rows, "a(registry);", &["registry"], &[]);
    }
}
