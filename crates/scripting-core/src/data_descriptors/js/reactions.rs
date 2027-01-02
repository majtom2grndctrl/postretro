// Data-context descriptors: JS reaction/crossing converters.
// See: context/lib/scripting.md

use super::super::reaction_args::reaction_args_from_js;
use super::super::*;

pub fn named_reaction_from_js<'js>(
    ctx: &Ctx<'js>,
    value: JsValue<'js>,
) -> Result<NamedReaction, DescriptorError> {
    let obj = Object::from_value(value).map_err(|_| DescriptorError::InvalidShape {
        reason: "reaction entry must be an object".to_string(),
    })?;

    let name: String = get_required_string_js(&obj, "name")?;
    // Equal, not just present: a mark that reaches a named reaction does nothing,
    // whatever it holds.
    let unnamed =
        get_optional_string_js(&obj, "derivedName").is_ok_and(|mark| mark.as_ref() == Some(&name));

    // Discriminator: presence of `progress` / `primitive` / `sequence` keys.
    let has_progress = obj.contains_key("progress").map_err(js_err)?;
    let has_primitive = obj.contains_key("primitive").map_err(js_err)?;
    let has_sequence = obj.contains_key("sequence").map_err(js_err)?;

    let descriptor = if has_progress {
        let progress_obj: Object = obj.get("progress").map_err(js_err)?;
        ReactionDescriptor::Progress(progress_descriptor_from_js(ctx, &progress_obj)?)
    } else if has_sequence {
        let arr: Array =
            obj.get("sequence")
                .map_err(|e| DescriptorError::InvalidSequenceShape {
                    reason: e.to_string(),
                })?;
        ReactionDescriptor::Sequence(sequence_steps_from_js(ctx, &name, &arr)?)
    } else if has_primitive {
        ReactionDescriptor::Primitive(primitive_descriptor_from_js(ctx, &name, &obj)?)
    } else {
        return Err(DescriptorError::UnknownShape);
    };

    Ok(NamedReaction {
        name,
        unnamed,
        descriptor,
    })
}

pub fn progress_descriptor_from_js<'js>(
    _ctx: &Ctx<'js>,
    obj: &Object<'js>,
) -> Result<ProgressDescriptor, DescriptorError> {
    let tag = get_required_string_js(obj, "tag")?;
    let at: f32 = get_required_f32_js(obj, "at")?;
    let at = validate_at(at)?;
    let fire = get_required_string_js(obj, "fire")?;
    Ok(ProgressDescriptor { tag, at, fire })
}

/// Deserialize one crossing entry from a JS object. The discriminator is
/// presence of `predicate` (IR form) versus `slot` (threshold form).
pub fn crossing_descriptor_from_js<'js>(
    ctx: &Ctx<'js>,
    value: &JsValue<'js>,
) -> Result<CrossingDescriptor, DescriptorError> {
    let obj = Object::from_value(value.clone()).map_err(|_| DescriptorError::InvalidShape {
        reason: "crossing entry must be an object".to_string(),
    })?;
    let fire_arr: Array = obj.get("fire").map_err(|_| DescriptorError::InvalidShape {
        reason: "crossing entry `fire` must be an array of event names".to_string(),
    })?;
    let mut fire = Vec::with_capacity(fire_arr.len());
    for i in 0..fire_arr.len() {
        let item: JsValue = fire_arr.get(i).map_err(js_err)?;
        fire.push(String::from_js_value_required(item, "fire")?);
    }
    let edge = crossing_edge_from_js(&obj)?;

    if obj.contains_key("predicate").map_err(js_err)? {
        let raw: JsValue = obj.get("predicate").map_err(js_err)?;
        let predicate = ir_node_from_json(
            conv::js_to_json(ctx, raw).map_err(js_err)?,
            "crossing entry `predicate`",
        )?;
        return Ok(build_predicate_crossing(predicate, edge, fire));
    }

    let slot = get_required_string_js(&obj, "slot")?;
    let below = get_optional_f32_js(&obj, "below")?;
    let above = get_optional_f32_js(&obj, "above")?;
    let max = get_optional_f32_js(&obj, "max")?;
    build_crossing(slot, below, above, max, edge, fire)
}

/// Preserve every present edge value for the shared validator. A non-string
/// marker is deliberately not a valid edge spelling, so both VM converters
/// reach the same warn-and-degrade path instead of rejecting the descriptor.
fn crossing_edge_from_js<'js>(obj: &Object<'js>) -> Result<Option<String>, DescriptorError> {
    if !obj.contains_key("edge").map_err(js_err)? {
        return Ok(None);
    }
    let raw: JsValue = obj.get("edge").map_err(js_err)?;
    match raw.as_string() {
        Some(value) => value.to_string().map(Some).map_err(js_err),
        None => Ok(Some("<non-string>".to_string())),
    }
}

pub fn primitive_descriptor_from_js<'js>(
    ctx: &Ctx<'js>,
    reaction: &str,
    obj: &Object<'js>,
) -> Result<PrimitiveDescriptor, DescriptorError> {
    let primitive = get_required_string_js(obj, "primitive")?;
    let primitive = validate_primitive_name(primitive)?;
    // `tag` is optional: absent ⇒ system-targeted reaction (no entities).
    let tag = if obj.contains_key("tag").map_err(js_err)? {
        let raw: JsValue = obj.get("tag").map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            None
        } else {
            Some(String::from_js_value_required(raw, "tag")?)
        }
    } else {
        None
    };
    let has_id = {
        let raw: JsValue = obj.get("id").map_err(js_err)?;
        !(raw.is_null() || raw.is_undefined())
    };
    let authored_kind = authored_text_js(obj, "kind")?;
    let token = validate_authored_subject_token(
        reaction,
        "primitive",
        authored_text_js(obj, "target")?,
        has_id,
        !matches!(authored_kind, AuthoredText::Absent),
        tag.is_some(),
    )
    .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    if let Some(token) = token {
        validate_subject_token_primitive(reaction, "primitive", token, &primitive)
            .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    }
    let target = token.map(|token| token.as_wire().to_string());
    let kind = validate_authored_group_kind(
        reaction,
        "primitive",
        authored_kind,
        has_id,
        target.is_some(),
    )
    .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    if let Some(kind) = kind {
        validate_group_kind_primitive(reaction, "primitive", &primitive, kind)
            .map_err(|reason| DescriptorError::InvalidShape { reason })?;
    }
    if primitive == "spawnFromSpawner"
        && (tag.as_deref().is_none() || tag.as_deref().is_some_and(str::is_empty))
    {
        return Err(DescriptorError::InvalidShape {
            reason: "primitive `spawnFromSpawner` requires a non-empty `tag`".to_string(),
        });
    }

    let on_complete = if obj.contains_key("onComplete").map_err(js_err)? {
        let raw: JsValue = obj.get("onComplete").map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            None
        } else {
            Some(String::from_js_value_required(raw, "onComplete")?)
        }
    } else {
        None
    };

    // Preserve the light-animation clear form and legacy no-argument defaults.
    let args = if obj.contains_key("args").map_err(js_err)? {
        let raw: JsValue = obj.get("args").map_err(js_err)?;
        if raw.is_null() || raw.is_undefined() {
            nullish_primitive_args(&primitive)
        } else {
            reaction_args_from_js(ctx, &primitive, raw)?
        }
    } else {
        nullish_primitive_args(&primitive)
    };

    validate_consequential_reaction(
        reaction,
        &primitive,
        kind,
        tag.as_deref(),
        target.as_deref(),
        &args,
    )?;
    validate_save_verb_reaction_args(
        reaction,
        "primitive",
        &primitive,
        &args,
        AuthoredRowBase::Zero,
    )
    .and_then(|()| validate_press_args(reaction, "primitive", &primitive, &args))
    .map_err(|reason| DescriptorError::InvalidShape { reason })?;

    Ok(PrimitiveDescriptor {
        primitive,
        target,
        kind,
        tag,
        on_complete,
        args,
    })
}

pub fn sequence_steps_from_js<'js>(
    ctx: &Ctx<'js>,
    reaction: &str,
    arr: &Array<'js>,
) -> Result<Vec<SequenceStep>, DescriptorError> {
    let mut out = Vec::with_capacity(arr.len());
    for i in 0..arr.len() {
        let item: JsValue = arr.get(i).map_err(js_err)?;
        let obj = Object::from_value(item).map_err(|_| DescriptorError::InvalidSequenceShape {
            reason: format!("step {i} must be an object"),
        })?;
        let site = format!("sequence step {i}");
        let id_value: JsValue = obj.get("id").map_err(js_err)?;
        let has_id = !(id_value.is_null() || id_value.is_undefined());
        let authored_kind = authored_text_js(&obj, "kind")?;
        let has_tag = !matches!(authored_text_js(&obj, "tag")?, AuthoredText::Absent);
        // A subject-token verb's `{ primitive, target, args }` is the same
        // descriptor as its reaction body, so the entry shares that check.
        let token = validate_authored_subject_token(
            reaction,
            &site,
            authored_text_js(&obj, "target")?,
            has_id,
            !matches!(authored_kind, AuthoredText::Absent),
            has_tag,
        )
        .map_err(|reason| DescriptorError::InvalidSequenceStep { reason })?;
        let kind =
            validate_authored_group_kind(reaction, &site, authored_kind, has_id, token.is_some())
                .map_err(|reason| DescriptorError::InvalidSequenceStep { reason })?;
        let id = if let Some(kind) = kind {
            SequenceTarget::Group(GroupTarget {
                kind,
                tag: optional_string_js(&obj, "tag")?,
            })
        } else if let Some(token) = token {
            token.sequence_target()
        } else if let Some(value) = id_value.as_string() {
            match value.to_string().map_err(js_err)?.as_str() {
                "@activators" => SequenceTarget::Activators,
                "@trigger" => SequenceTarget::FiredTrigger,
                "@teleporter" => SequenceTarget::FiredTeleporter,
                "@seam" => SequenceTarget::FiredSeam,
                "@itemSpawn" => SequenceTarget::FiredItemSpawn,
                "@player" => SequenceTarget::EventPlayer,
                "@wait" => SequenceTarget::Wait,
                "@fire" => SequenceTarget::Fire,
                spelling => {
                    return Err(DescriptorError::InvalidSequenceStep {
                        reason: format!(
                            "reaction `{reaction}` {site}: illegal sentinel `{spelling}`"
                        ),
                    });
                }
            }
        } else if !has_id {
            let on_complete: JsValue = obj.get("onComplete").map_err(js_err)?;
            validate_system_step(
                reaction,
                &site,
                &get_required_string_js(&obj, "primitive")?,
                has_tag,
                !(on_complete.is_null() || on_complete.is_undefined()),
            )
            .map_err(|reason| DescriptorError::InvalidSequenceStep { reason })?
        } else {
            SequenceTarget::Entity(EntityId::from_raw(get_required_u32_js(&obj, "id")?))
        };
        let primitive = get_required_string_js(&obj, "primitive")?;
        let primitive = validate_primitive_name(primitive)?;
        validate_control_step_pair(reaction, &site, &id, &primitive)?;
        if let Some(token) = SubjectToken::of_sequence_target(&id) {
            validate_subject_token_primitive(reaction, &site, token, &primitive)
                .map_err(|reason| DescriptorError::InvalidSequenceStep { reason })?;
        }
        if let SequenceTarget::Group(group) = &id {
            validate_group_kind_primitive(reaction, &site, &primitive, group.kind)
                .map_err(|reason| DescriptorError::InvalidSequenceStep { reason })?;
        }
        let args = if obj.contains_key("args").map_err(js_err)? {
            let raw: JsValue = obj.get("args").map_err(js_err)?;
            reaction_args_from_js(ctx, &primitive, raw)?
        } else {
            serde_json::Value::Null
        };
        // A step's grant payload is the body's payload; the same load-time
        // check guards the grant handlers. A failure skips the reaction in a
        // level script's drain and rejects the mod manifest in a mod-global
        // drain.
        validate_consequential_args(reaction, &site, &primitive, &args)
            .map_err(|reason| DescriptorError::InvalidSequenceStep { reason })?;
        validate_save_verb_reaction_args(reaction, &site, &primitive, &args, AuthoredRowBase::Zero)
            .and_then(|()| validate_press_args(reaction, &site, &primitive, &args))
            .map_err(|reason| DescriptorError::InvalidSequenceStep { reason })?;
        out.push(SequenceStep {
            id,
            primitive,
            args,
        });
    }
    Ok(out)
}

/// Control targets and primitive names form one canonical wire pair. Checking
/// both directions prevents a sentinel from selecting an arbitrary handler and
/// prevents an entity-targeted `wait`/`fire` from reaching an inert handler.
fn validate_control_step_pair(
    reaction: &str,
    site: &str,
    target: &SequenceTarget,
    primitive: &str,
) -> Result<(), DescriptorError> {
    let mismatch = match (target, primitive) {
        (SequenceTarget::Wait, "wait") | (SequenceTarget::Fire, "fire") => None,
        (SequenceTarget::Wait, _) => Some(format!(
            "reaction `{reaction}` {site}: sentinel `@wait` requires primitive `wait`, got `{primitive}`"
        )),
        (SequenceTarget::Fire, _) => Some(format!(
            "reaction `{reaction}` {site}: sentinel `@fire` requires primitive `fire`, got `{primitive}`"
        )),
        (_, "wait") => Some(format!(
            "reaction `{reaction}` {site}: control primitive `wait` requires sentinel `@wait`; it cannot be entity-targeted"
        )),
        (_, "fire") => Some(format!(
            "reaction `{reaction}` {site}: control primitive `fire` requires sentinel `@fire`; it cannot be entity-targeted"
        )),
        _ => None,
    };
    match mismatch {
        Some(reason) => Err(DescriptorError::InvalidSequenceStep { reason }),
        None => Ok(()),
    }
}

/// Lower an authored optional string field (`kind`, `target`, `tag`) for the
/// shared addressing validators. `null` and `undefined` read as absent,
/// matching the other optional descriptor fields.
fn authored_text_js<'js>(
    obj: &Object<'js>,
    field: &'static str,
) -> Result<AuthoredText, DescriptorError> {
    let raw: JsValue = obj.get(field).map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(AuthoredText::Absent);
    }
    match raw.as_string() {
        Some(value) => Ok(AuthoredText::Text(value.to_string().map_err(js_err)?)),
        None => Ok(AuthoredText::NonString(raw.type_name().to_string())),
    }
}

/// An optional string field: absent, `null` or `undefined` read as `None`.
fn optional_string_js<'js>(
    obj: &Object<'js>,
    field: &'static str,
) -> Result<Option<String>, DescriptorError> {
    let raw: JsValue = obj.get(field).map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Ok(None);
    }
    Ok(Some(String::from_js_value_required(raw, field)?))
}

pub fn get_required_u32_js<'js>(
    obj: &Object<'js>,
    field: &'static str,
) -> Result<u32, DescriptorError> {
    if !obj.contains_key(field).map_err(js_err)? {
        return Err(DescriptorError::MissingField { field });
    }
    let raw: JsValue = obj.get(field).map_err(js_err)?;
    if raw.is_null() || raw.is_undefined() {
        return Err(DescriptorError::MissingField { field });
    }
    if let Some(i) = raw.as_int() {
        if i < 0 {
            return Err(DescriptorError::InvalidShape {
                reason: format!("'{field}' must be a non-negative integer"),
            });
        }
        return Ok(i as u32);
    }
    // Entity IDs are safe as f64: they use `index << 16 | generation`, keeping
    // the high bits clear and well within the 2^53 integer-exact range of f64.
    if let Some(f) = raw.as_float() {
        if !f.is_finite() || f < 0.0 || f > u32::MAX as f64 || f.fract() != 0.0 {
            return Err(DescriptorError::InvalidShape {
                reason: format!("'{field}' must be an integer in u32 range"),
            });
        }
        return Ok(f as u32);
    }
    Err(DescriptorError::InvalidShape {
        reason: format!("'{field}' must be a number"),
    })
}
