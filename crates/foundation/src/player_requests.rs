// What a player may ask for from a menu besides a sale: `definePlayerRequest()`
// declarations registered in `defineMod({ playerRequests })`.
// See: context/lib/items.md §5 · context/lib/scripting.md §2

use serde_json::Value;

use crate::defense::{declaration_entry, list_entries};

/// Maximum number of player requests a mod may register.
pub const MAX_DECLARED_PLAYER_REQUESTS: usize = 256;

/// A mod's registered player requests, in registration order. A request is its
/// name: what it does is whatever subscribes to it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerRequestVocabulary {
    pub requests: Vec<String>,
}

impl PlayerRequestVocabulary {
    pub fn contains(&self, name: &str) -> bool {
        self.requests.iter().any(|request| request == name)
    }

    /// Check that `name`, written at `path`, is registered.
    pub fn check_name(&self, path: &str, name: &str) -> Result<(), String> {
        if self.contains(name) {
            return Ok(());
        }
        Err(format!(
            "`{path}`: player request `{name}` is not registered in `defineMod({{ playerRequests }})`"
        ))
    }

    /// Parse the manifest's `playerRequests` array (absent when `None`). Every
    /// failure names its key path.
    pub fn from_manifest(requests: Option<&Value>) -> Result<Self, String> {
        let entries = list_entries("playerRequests", requests)?;
        let mut vocabulary = PlayerRequestVocabulary::default();
        for (index, entry) in entries.iter().enumerate() {
            let path = format!("playerRequests[{index}]");
            if index >= MAX_DECLARED_PLAYER_REQUESTS {
                return Err(format!(
                    "`{path}`: at most {MAX_DECLARED_PLAYER_REQUESTS} player requests may be registered"
                ));
            }
            let (name, object) = declaration_entry(&path, entry, "playerRequest")?;
            if let Some(key) = object
                .keys()
                .find(|key| !matches!(key.as_str(), "kind" | "name"))
            {
                return Err(format!(
                    "`{path}.{key}`: `definePlayerRequest` takes no options"
                ));
            }
            if vocabulary.contains(&name) {
                return Err(format!(
                    "`{path}`: player request `{name}` is registered twice"
                ));
            }
            vocabulary.requests.push(name);
        }
        Ok(vocabulary)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn declared(name: &str) -> Value {
        json!({ "kind": "playerRequest", "name": name })
    }

    #[test]
    fn a_name_registers_once() {
        let error = PlayerRequestVocabulary::from_manifest(Some(&json!([
            declared("respawnMe"),
            declared("respawnMe"),
        ])))
        .unwrap_err();
        assert!(
            error.contains("playerRequests[1]") && error.contains("respawnMe"),
            "{error}"
        );
    }

    #[test]
    fn a_request_past_the_bound_is_refused_by_its_index() {
        let list = |count: usize| {
            let entries: Vec<Value> = (0..count).map(|i| declared(&format!("r{i}"))).collect();
            PlayerRequestVocabulary::from_manifest(Some(&Value::Array(entries)))
        };
        assert!(list(MAX_DECLARED_PLAYER_REQUESTS).is_ok());
        let error = list(MAX_DECLARED_PLAYER_REQUESTS + 1).unwrap_err();
        assert!(error.contains("playerRequests[256]"), "{error}");
    }
}
