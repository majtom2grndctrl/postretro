// What a run's dump says of its entities and its ticks.

use serde_json::Value;

/// The `kind` component of the one entity in `document` tagged `tag`, or `None`.
pub(crate) fn component<'a>(document: &'a Value, tag: &str, kind: &str) -> Option<&'a Value> {
    let mut found = components(document, kind).filter(|(tags, _)| {
        tags.as_array()
            .is_some_and(|tags| tags.iter().any(|entry| entry == tag))
    });
    let first = found.next().map(|(_, component)| component);
    assert!(found.next().is_none(), "two `{tag}` entities have a {kind}");
    first
}

/// The player's `kind` component in `document`.
pub(crate) fn of_player<'a>(document: &'a Value, kind: &str) -> &'a Value {
    document["entities"]
        .as_array()
        .expect("entities is a list")
        .iter()
        .find(|record| {
            record["entity"] == document["player"]["entity"] && record["component"]["kind"] == kind
        })
        .map(|record| &record["component"])
        .unwrap_or_else(|| panic!("the player has no {kind}"))
}

/// Every `kind` component in `document`, with its entity's tags.
pub(crate) fn components<'a>(
    document: &'a Value,
    kind: &str,
) -> impl Iterator<Item = (&'a Value, &'a Value)> {
    document["entities"]
        .as_array()
        .expect("entities is a list")
        .iter()
        .filter(move |record| record["component"]["kind"] == kind)
        .map(|record| (&record["tags"], &record["component"]))
}

/// The first tick on which something the player fired hits.
pub(crate) fn first_hit(document: &Value) -> u32 {
    let hits = |tick: &Value| {
        let mut events = tick["weapon"].as_array().expect("a list").iter();
        events.any(|event| event == "impact")
    };
    let ticks = document["events"].as_array().expect("events is a list");
    ticks.iter().position(hits).expect("a shot hits") as u32
}
