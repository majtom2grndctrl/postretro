// Collapse of equal unnamed reactions while a level's reaction set is composed.
// See: context/lib/scripting.md §2 (Reaction composition)

use std::collections::HashMap;

use crate::data_descriptors::{NamedReaction, ReactionDescriptor};

/// Copy a composed set, keeping the first of each set of unnamed reactions with
/// the same name and an equal body. Bodies are compared because two of them can
/// derive one name. Named reactions all stay.
pub(super) fn collapse<'a>(
    composed: impl Iterator<Item = &'a NamedReaction>,
) -> Vec<NamedReaction> {
    let mut seen: HashMap<&'a str, Vec<&'a ReactionDescriptor>> = HashMap::new();
    let mut kept = Vec::new();
    for reaction in composed {
        if reaction.unnamed {
            let bodies = seen.entry(&reaction.name).or_default();
            if bodies.contains(&&reaction.descriptor) {
                continue;
            }
            bodies.push(&reaction.descriptor);
        }
        kept.push(reaction.clone());
    }
    kept
}

#[cfg(test)]
mod tests {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    use super::*;
    use crate::data_descriptors::PrimitiveDescriptor;
    use crate::data_registry::{DataRegistry, ScopedReaction};

    const DUPLICATE_NAME: &str = "duplicate active reaction name";

    fn play_sound(name: &str, unnamed: bool, sound: &str) -> NamedReaction {
        NamedReaction {
            name: name.to_string(),
            unnamed,
            descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                primitive: "playSound".to_string(),
                target: None,
                kind: None,
                tag: None,
                on_complete: None,
                args: serde_json::json!({ "sound": sound }),
            }),
        }
    }

    fn unnamed(derived: &str, sound: &str) -> NamedReaction {
        play_sound(derived, true, sound)
    }

    fn named(name: &str, sound: &str) -> NamedReaction {
        play_sound(name, false, sound)
    }

    fn scoped(reaction: NamedReaction, levels: &[&str]) -> ScopedReaction {
        ScopedReaction {
            reaction,
            levels: strings(levels),
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn level_with(reactions: Vec<NamedReaction>) -> DataRegistry {
        let mut registry = DataRegistry::new();
        registry.populate_level(reactions, Vec::new(), &[]);
        registry
    }

    #[test]
    fn unnamed_reactions_with_one_body_compose_to_one_without_a_warning() {
        let capture = LogCapture::start();
        let ding = unnamed("auto_1", "ding");
        let registry = level_with(vec![ding.clone(), named("open", "door"), ding.clone()]);

        assert_eq!(registry.reactions, vec![ding, named("open", "door")]);
        capture.assert_not_logged(Level::Warn, DUPLICATE_NAME);
    }

    #[test]
    fn unnamed_reactions_with_different_bodies_all_stay() {
        let reactions = vec![unnamed("auto_1", "ding"), unnamed("auto_2", "dong")];
        assert_eq!(level_with(reactions.clone()).reactions, reactions);
    }

    #[test]
    fn unnamed_reactions_deriving_one_name_from_two_bodies_both_stay() {
        let once = vec![unnamed("auto_1", "ding"), unnamed("auto_1", "dong")];
        let twice = [once.clone(), once.clone()].concat();
        assert_eq!(level_with(twice).reactions, once);
    }

    // TypeScript and Luau derive different names from one body, and each
    // script's triggers fire the name its own language derived.
    #[test]
    fn unnamed_reactions_with_one_body_under_two_names_both_stay() {
        let reactions = vec![unnamed("auto_1", "ding"), unnamed("auto_2", "ding")];
        assert_eq!(level_with(reactions.clone()).reactions, reactions);
    }

    #[test]
    fn named_reactions_alike_all_stay_with_a_warning() {
        let capture = LogCapture::start();
        let reactions = vec![named("ding", "ding"), named("ding", "ding")];
        assert_eq!(level_with(reactions.clone()).reactions, reactions);
        capture.assert_logged_once(Level::Warn, DUPLICATE_NAME);
    }

    #[test]
    fn a_named_reaction_sharing_an_unnamed_ones_name_and_body_stays() {
        let reactions = vec![
            named("auto_1", "ding"),
            unnamed("auto_1", "ding"),
            named("auto_1", "ding"),
        ];
        assert_eq!(level_with(reactions.clone()).reactions, reactions);
    }

    // The collapse follows the tag match and leaves the retained lists
    // whole, so a reload that drops the mod's copies leaves the level's own.
    #[test]
    fn unnamed_reaction_in_two_scopes_and_the_level_composes_to_one_across_a_reload() {
        for tag in ["crypt", "foundry"] {
            let capture = LogCapture::start();
            let ding = unnamed("auto_1", "ding");
            let tags = strings(&[tag]);
            let mut registry = DataRegistry::new();
            registry.replace_global_reactions(vec![
                scoped(ding.clone(), &["crypt"]),
                scoped(ding.clone(), &["foundry"]),
            ]);

            registry.populate_level(vec![ding.clone()], Vec::new(), &tags);
            assert_eq!(registry.reactions, vec![ding.clone()], "level `{tag}`");
            assert_eq!(registry.global_reactions.len(), 2);

            registry.replace_global_reactions(Vec::new());
            registry.recompose_active_sets(&tags);
            assert_eq!(registry.reactions, vec![ding], "`{tag}` after the reload");
            capture.assert_not_logged(Level::Warn, DUPLICATE_NAME);
        }
    }

    #[test]
    fn unnamed_reaction_in_two_scopes_reaches_a_level_of_either_alone() {
        let ding = unnamed("auto_1", "ding");
        let mut registry = DataRegistry::new();
        registry.replace_global_reactions(vec![
            scoped(ding.clone(), &["crypt"]),
            scoped(ding.clone(), &["foundry"]),
        ]);
        for tag in ["crypt", "foundry"] {
            registry.recompose_active_sets(&strings(&[tag]));
            assert_eq!(registry.reactions, vec![ding.clone()], "level `{tag}`");
        }
        registry.recompose_active_sets(&strings(&["docks"]));
        assert!(registry.reactions.is_empty());
    }
}
