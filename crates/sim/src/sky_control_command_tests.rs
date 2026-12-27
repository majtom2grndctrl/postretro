// The sky control verbs' parsers, and what a bad step costs its reaction.
// See: context/lib/scripting.md §10.4

use postretro_entities::reactions::system_commands::SystemReactionCommand;
use postretro_entities::{
    NamedReaction, ReactionDescriptor, ScriptCtx, SequenceStep, SequenceTarget,
};
use postretro_scripting_core::reaction_dispatch::{
    fire_named_event_with_sequences, validate_sequence_primitives,
};
use postretro_scripting_core::reaction_registry::ReactionPrimitiveRegistry;
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
use postretro_test_log_capture::LogCapture;
use serde_json::json;

use super::*;
use crate::scripting_systems::system_reactions::register_system_reaction_primitives;

fn set(control: &str, value: f32, period_ms: f32) -> SkyControlSet {
    SkyControlSet {
        control: control.to_owned(),
        value,
        period_ms,
    }
}

#[test]
fn a_set_and_a_play_parse_and_an_omitted_period_lands_at_once() {
    assert_eq!(
        parse_set_sky_control(&json!({ "control": "power", "value": 0 })),
        Ok(set("power", 0.0, 0.0))
    );
    assert_eq!(
        parse_set_sky_control(&json!({ "control": "power", "value": 1, "periodMs": 6000 })),
        Ok(set("power", 1.0, 6000.0))
    );
    assert_eq!(
        parse_play_sky_control(&json!({ "control": "strike", "periodMs": 0 })),
        Ok(SkyControlPlay {
            control: "strike".to_owned(),
            period_ms: 0.0,
        })
    );
}

#[test]
fn a_bad_argument_is_refused_with_the_field_named() {
    for (args, field) in [
        (json!({ "control": "a", "value": 1.0000000001 }), "`value`"),
        (json!({ "control": "a", "value": -0.1 }), "`value`"),
        (json!({ "control": "a", "value": "1" }), "`value`"),
        (json!({ "control": "a" }), "`value`"),
        (
            json!({ "control": "a", "value": 0, "periodMs": -1 }),
            "`periodMs`",
        ),
        (
            json!({ "control": "a", "value": 0, "periodMs": 1e300 }),
            "`periodMs`",
        ),
        (json!({ "value": 0 }), "`control`"),
        (json!({ "control": "two words", "value": 0 }), "`control`"),
        (json!({ "control": "a", "value": 0, "ms": 4 }), "`ms`"),
    ] {
        let reason = parse_set_sky_control(&args).expect_err("refused");
        assert!(reason.contains(field), "{args}: {reason}");
    }
    for (args, field) in [
        (json!({ "control": "a" }), "`periodMs`"),
        (json!({ "control": "a", "periodMs": -1 }), "`periodMs`"),
        (json!({ "periodMs": 1 }), "`control`"),
        (
            json!({ "control": "a", "periodMs": 1, "value": 1 }),
            "`value`",
        ),
    ] {
        let reason = parse_play_sky_control(&args).expect_err("refused");
        assert!(reason.contains(field), "{args}: {reason}");
    }
    assert!(parse_set_sky_control(&json!([])).is_err());
}

#[test]
fn a_bad_step_warns_and_drops_alone_and_the_rest_of_the_reaction_runs() {
    let step = |primitive: &str, args: serde_json::Value| SequenceStep {
        id: SequenceTarget::System,
        primitive: primitive.to_owned(),
        args,
    };
    let reaction = NamedReaction {
        name: "r".into(),
        unnamed: false,
        descriptor: ReactionDescriptor::Sequence(vec![
            step("setSkyControl", json!({ "control": "power", "value": 2 })),
            step("setSkyControl", json!({ "control": "power", "value": 0.5 })),
            step(
                "playSkyControl",
                json!({ "control": "strike", "periodMs": -1 }),
            ),
            step(
                "playSkyControl",
                json!({ "control": "strike", "periodMs": 400 }),
            ),
        ]),
    };
    let mut system = SystemReactionRegistry::new();
    register_system_reaction_primitives(&mut system);
    let sequences = SequencedPrimitiveRegistry::new();
    let ctx = ScriptCtx::new();
    let installed = validate_sequence_primitives(vec![reaction], &sequences);
    assert_eq!(installed.len(), 1, "the reaction installs");
    ctx.data_registry
        .borrow_mut()
        .populate_level(installed, Vec::new(), &[]);
    let logs = LogCapture::start();
    let _ = fire_named_event_with_sequences(
        "r",
        &ctx.data_registry.borrow(),
        &sequences,
        &ReactionPrimitiveRegistry::new(),
        &system,
        &ctx,
        None,
    );
    let queued: Vec<_> = ctx
        .system_commands
        .take_ordered()
        .into_iter()
        .map(|(_, command)| command)
        .collect();
    assert_eq!(
        queued,
        [
            SystemReactionCommand::SetSkyControl(set("power", 0.5, 0.0)),
            SystemReactionCommand::PlaySkyControl(SkyControlPlay {
                control: "strike".to_owned(),
                period_ms: 400.0,
            }),
        ]
    );
    for field in ["`value`", "`periodMs`"] {
        logs.assert_logged_once(log::Level::Warn, field);
    }
}
