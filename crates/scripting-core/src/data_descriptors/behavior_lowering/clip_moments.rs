// An attack's authored `at`, one clip event or a list of them, read with its path: serde would
// name none.
// See: context/lib/scripting.md §2 (Attack and stance declarations)

use postretro_foundation::ClipMoments;
use serde_json::Value;

use super::{DescriptorError, declarations::describe, shape};

/// The clip events `value` names at `path`. `or` ends the sentence that says
/// what else the field takes.
pub(super) fn clip_moments(
    value: &Value,
    path: &str,
    or: &str,
) -> Result<ClipMoments, DescriptorError> {
    let moments = match value {
        Value::String(event) => ClipMoments::from(event.as_str()),
        Value::Array(entries) => {
            let events = entries.iter().enumerate().map(|(index, entry)| {
                entry.as_str().map(str::to_string).ok_or_else(|| {
                    shape(format!(
                        "`{path}[{index}]` must name a clip event, found {}",
                        describe(entry)
                    ))
                })
            });
            events.collect::<Result<Vec<_>, _>>()?.into()
        }
        // An empty Luau table cannot say whether it is a list or a map.
        Value::Object(fields) if fields.is_empty() => Vec::new().into(),
        other => {
            return Err(shape(format!(
                "`{path}` must name a clip event or a list of them{or}; found {}",
                describe(other)
            )));
        }
    };
    match moments.problem(path) {
        Some(problem) => Err(shape(problem)),
        None => Ok(moments),
    }
}
