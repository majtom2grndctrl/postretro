//! Reads which calls of a source file are handed the world, so a test can hold
//! a `hold_steps!` table to the code it answers for.

use std::ops::Range;

use super::InHold;

/// A table's row: step, answer, calls.
pub type Row = (&'static str, InHold, Vec<&'static str>);

/// Panic unless `rows` answer for every call of `source` that is handed the
/// world, name no call it does not make, and every call of a step they skip
/// stands in a block that asks for that step first.
///
/// A handle is an argument that is the world whole; one that ends in a dot is
/// what the world's own methods are called on. `table` is the enum's name;
/// `not_steps` are such calls that act on nothing. A call is named by the path
/// as written, less any line break, borrow or turbofish in it.
///
/// It reads names, not types: a world held under a name no handle has goes
/// unseen, and one row answers for a method wherever the source calls it.
pub fn assert_answers(
    table: &str,
    rows: &[Row],
    source: &str,
    handles: &[&str],
    not_steps: &[&str],
) {
    let code = joined(source);
    let calls = calls(&code);
    for (open, call) in &calls {
        if !takes_the_world(&code, *open, call, handles) {
            continue;
        }
        let owners: Vec<&str> = rows
            .iter()
            .filter(|(_, _, names)| names.contains(call))
            .map(|(step, _, _)| *step)
            .collect();
        assert!(
            owners.len() == 1 || (owners.is_empty() && not_steps.contains(call)),
            "`{call}` is handed the world and has {} answers in `{table}`: {owners:?}. \
             Say in one row what it does while the level is held.",
            owners.len(),
        );
    }
    for (step, answer, names) in rows {
        let skipped = *answer == InHold::Skipped;
        let asked = format!("runs({table}::{step})");
        assert_eq!(
            code.contains(&asked),
            skipped,
            "`{table}::{step}`: a skipped step, and no other, is asked for at its call"
        );
        let blocks = blocks_asked_for(&code, &asked);
        for name in names {
            let made: Vec<usize> = calls
                .iter()
                .filter(|(_, call)| call == name)
                .map(|(open, _)| *open)
                .collect();
            assert!(
                !made.is_empty(),
                "`{table}::{step}` names `{name}`, which the source does not call"
            );
            assert!(
                !skipped
                    || made
                        .iter()
                        .all(|open| blocks.iter().any(|block| block.contains(open))),
                "`{table}::{step}` is skipped, and a call of `{name}` stands outside every \
                 block that asks for it"
            );
        }
    }
}

/// `source` with each call's path in one piece.
fn joined(source: &str) -> String {
    let code = without_comments(source);
    let mut joined = String::with_capacity(code.len());
    let mut rest = code.as_str();
    while let Some(next) = rest.chars().next() {
        if next.is_whitespace() {
            let after = rest.trim_start();
            if !after.starts_with('.') || after.starts_with("..") {
                joined.push_str(&rest[..rest.len() - after.len()]);
            }
            rest = after;
        } else if let Some(after) = rest
            .strip_prefix(".borrow_mut()")
            .or_else(|| rest.strip_prefix(".borrow()"))
        {
            rest = after;
        } else if let Some(after) = rest.strip_prefix("::<") {
            rest = after_generics(after);
        } else {
            joined.push(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    joined
}

fn without_comments(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

/// What follows the generic arguments `text` begins inside.
fn after_generics(text: &str) -> &str {
    let mut depth = 1;
    let close = text.char_indices().find(|(_, next)| {
        match next {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ => {}
        }
        depth == 0
    });
    close.map_or("", |(at, _)| &text[at + 1..])
}

/// Every call's name, with where its arguments open.
fn calls(code: &str) -> Vec<(usize, &str)> {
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
        calls.push((open, name));
    }
    calls
}

/// Whether the call `name`, whose arguments open at `open`, has one of
/// `handles` for a whole argument, borrowed or not, or is a method of one that
/// ends in a dot.
fn takes_the_world(code: &str, open: usize, name: &str, handles: &[&str]) -> bool {
    let method_of_the_world = handles.iter().any(|handle| {
        handle.ends_with('.')
            && name
                .strip_prefix(handle)
                .is_some_and(|method| method != "clone" && !method.contains(['.', ':']))
    });
    method_of_the_world
        || arguments(enclosed(&code[open + 1..]))
            .iter()
            .any(|argument| is_handle(argument, handles))
}

/// `text` up to the bracket that closes the one it begins right after.
fn enclosed(text: &str) -> &str {
    let mut depth = 0;
    for (at, next) in text.char_indices() {
        match next {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return &text[..at],
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    text
}

fn arguments(list: &str) -> Vec<String> {
    let mut arguments = vec![String::new()];
    let mut depth = 0;
    for next in list.chars() {
        match next {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                arguments.push(String::new());
                continue;
            }
            _ => {}
        }
        arguments.last_mut().expect("begins with one").push(next);
    }
    arguments
}

fn is_handle(argument: &str, handles: &[&str]) -> bool {
    let bare: String = argument.split_whitespace().collect();
    let bare = bare.strip_prefix('&').unwrap_or(&bare);
    let bare = bare.strip_prefix("mut").unwrap_or(bare);
    let bare = bare.strip_suffix(".clone()").unwrap_or(bare);
    handles.contains(&bare)
}

/// The blocks that run only where `asked` says yes, one for each condition it
/// is asked in. An answer that is turned round, has an alternative or is kept
/// for later opens none.
fn blocks_asked_for(code: &str, asked: &str) -> Vec<Range<usize>> {
    code.match_indices(asked)
        .filter(|(at, _)| !is_turned_round(&code[..*at]))
        .filter_map(|(at, _)| {
            let condition = &code[at + asked.len()..];
            let open = opening_of_its_block(condition)?;
            if condition[..open].contains("||") {
                return None;
            }
            let begin = at + asked.len() + open + 1;
            Some(begin..begin + enclosed(&code[begin..]).len())
        })
        .collect()
}

/// Where the block opens that the condition `rest` is the end of.
fn opening_of_its_block(rest: &str) -> Option<usize> {
    let mut depth = 0;
    for (at, next) in rest.char_indices() {
        match next {
            '{' if depth <= 0 => return Some(at),
            ';' if depth <= 0 => return None,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Whether a `!` stands before the receiver `before` ends with.
fn is_turned_round(before: &str) -> bool {
    let mut depth = 0;
    let first_outside = before.chars().rev().find(|&next| {
        match next {
            ')' => depth += 1,
            '(' if depth > 0 => {
                depth -= 1;
                return false;
            }
            _ => {}
        }
        depth == 0 && !next.is_ascii_alphanumeric() && !"_:.".contains(next)
    });
    first_outside == Some('!')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handed_the_world(source: &str, handles: &[&str]) -> Vec<String> {
        let code = joined(source);
        calls(&code)
            .into_iter()
            .filter(|(open, name)| takes_the_world(&code, *open, name, handles))
            .map(|(_, name)| name.to_string())
            .collect()
    }

    #[test]
    fn a_call_is_read_with_the_world_in_any_of_its_arguments() {
        let source = "fn tick(registry: X) {\n  a::b(&registry.borrow(), 1);\n  stage\n    \
             .run(\n      n, &mut registry,\n    );\n  c(d(registry), 2); // e(registry)\n}";
        assert_eq!(
            handed_the_world(source, &["registry"]),
            ["a::b", "stage.run", "d"]
        );
    }

    #[test]
    fn a_method_of_the_world_is_read_through_borrows_line_breaks_and_generics() {
        let source = "app.tick(); app.camera.turn(); mapp.tick(); app\n.late(app.level());";
        assert_eq!(
            handed_the_world(source, &["app."]),
            ["app.tick", "app.late", "app.level"]
        );
        let source = "registry\n  .borrow_mut()\n  .advance(true); old_registry.advance();\n\
             registry.read::<Vec<X>>(id); f(registry.clone());";
        assert_eq!(
            handed_the_world(source, &["registry."]),
            ["registry.advance", "registry.read"]
        );
    }

    #[test]
    #[should_panic(expected = "`b` is handed the world and has 0 answers")]
    fn a_call_in_no_row_fails() {
        let rows = vec![("A", InHold::Runs, vec!["a"])];
        assert_answers("T", &rows, "a(registry); b(registry);", &["registry"], &[]);
    }

    #[test]
    #[should_panic(expected = "`registry.wipe` is handed the world and has 0 answers")]
    fn a_method_of_the_world_in_no_row_fails() {
        let rows = vec![("A", InHold::Runs, vec!["a"])];
        let source = "a(registry); registry.borrow_mut().wipe();";
        assert_answers("T", &rows, source, &["registry", "registry."], &[]);
    }

    #[test]
    #[should_panic(expected = "a skipped step, and no other")]
    fn a_skipped_step_nobody_asks_for_fails() {
        let rows = vec![("A", InHold::Skipped, vec!["a"])];
        assert_answers("T", &rows, "a(registry);", &["registry"], &[]);
    }

    fn assert_skipped(source: &str) {
        let rows = vec![("A", InHold::Skipped, vec!["a"])];
        assert_answers("T", &rows, source, &["registry"], &["Held::of"]);
    }

    #[test]
    fn a_skipped_step_stands_in_every_block_that_asks_for_it() {
        assert_skipped(
            "if hold.runs(T::A) { if n { a(registry); } }
             if let Some(x) = x && Held::of(&registry).runs(T::A) && let Some(y) = y(|_| { 1 }) {
                 a(registry);
             }
             if let Some(x) = x.filter(|_| hold.runs(T::A)) { a(registry); }",
        );
    }

    #[test]
    fn a_skipped_step_outside_the_block_that_asks_for_it_fails() {
        for source in [
            "if hold.runs(T::A) { a(registry); } a(registry);",
            "if hold.runs(T::A) { n(); } else { a(registry); }",
            "if !hold.runs(T::A) { a(registry); }",
            "if !Held::of(&registry).runs(T::A) { a(registry); }",
            "if hold.runs(T::A) || n { a(registry); }",
            "let runs = hold.runs(T::A); if n { a(registry); }",
        ] {
            let failed = std::panic::catch_unwind(|| assert_skipped(source))
                .expect_err("a call no gate stops");
            let message = failed.downcast_ref::<String>().expect("a message");
            assert!(
                message.contains("stands outside every"),
                "{source}: {message}"
            );
        }
    }
}
