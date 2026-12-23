// Data-context descriptors: Lua movement-descriptor converters.
// See: context/lib/scripting.md

use super::super::*;

pub fn movement_descriptor_from_lua(
    table: &Table,
) -> Result<PlayerMovementDescriptor, DescriptorError> {
    let capsule_table = get_required_table_lua(table, "capsule")?;
    let radius = validate_positive_finite(
        get_required_f32_lua(&capsule_table, "radius")?,
        "movement.capsule.radius",
    )?;
    let half_height = validate_positive_finite(
        get_required_f32_lua(&capsule_table, "halfHeight")?,
        "movement.capsule.halfHeight",
    )?;
    let eye_height = validate_in_range_finite_exclusive_min(
        get_required_f32_lua(&capsule_table, "eyeHeight")?,
        0.0,
        half_height + radius,
        "movement.capsule.eyeHeight",
    )?;
    let spacing_radius = get_optional_f32_lua(&capsule_table, "spacingRadius")?
        .map(|reach| validate_positive_finite(reach, "movement.capsule.spacingRadius"))
        .transpose()?;
    let capsule = CapsuleParams {
        radius,
        half_height,
        eye_height,
        spacing_radius,
    };

    let ground_table = get_required_table_lua(table, "ground")?;
    let speed_table = get_required_table_lua(&ground_table, "speed")?;
    let speed = SpeedParams {
        walk: validate_non_negative_finite(
            get_required_f32_lua(&speed_table, "walk")?,
            "movement.ground.speed.walk",
        )?,
        run: validate_non_negative_finite(
            get_required_f32_lua(&speed_table, "run")?,
            "movement.ground.speed.run",
        )?,
        crouch: validate_non_negative_finite(
            get_required_f32_lua(&speed_table, "crouch")?,
            "movement.ground.speed.crouch",
        )?,
    };
    let ground = GroundParams {
        speed,
        accel: validate_non_negative_finite(
            get_required_f32_lua(&ground_table, "accel")?,
            "movement.ground.accel",
        )?,
        step_height: validate_non_negative_finite(
            get_required_f32_lua(&ground_table, "stepHeight")?,
            "movement.ground.stepHeight",
        )?,
        max_slope: validate_in_range_finite(
            get_required_f32_lua(&ground_table, "maxSlope")?,
            0.0,
            90.0,
            "movement.ground.maxSlope",
        )?,
        friction: match get_optional_f32_lua(&ground_table, "friction")? {
            Some(v) => validate_non_negative_finite(v, "movement.ground.friction")?,
            None => GroundParams::DEFAULT_FRICTION,
        },
        stop_speed: match get_optional_f32_lua(&ground_table, "stopSpeed")? {
            Some(v) => validate_non_negative_finite(v, "movement.ground.stopSpeed")?,
            None => GroundParams::DEFAULT_STOP_SPEED,
        },
    };

    let air_table = get_required_table_lua(table, "air")?;
    let jumps = get_required_u32_lua(&air_table, "jumps")?;
    let jump_ceiling_present = air_table.contains_key("jumpCeiling").map_err(lua_err)?;
    if jumps > 0 && !jump_ceiling_present {
        return Err(DescriptorError::MissingField {
            field: "jumpCeiling",
        });
    }
    let jump_velocity = validate_non_negative_finite(
        get_required_f32_lua(&air_table, "jumpVelocity")?,
        "movement.air.jumpVelocity",
    )?;
    let air = AirParams {
        forward_steer: validate_in_range_finite(
            get_required_f32_lua(&air_table, "forwardSteer")?,
            0.0,
            1.0,
            "movement.air.forwardSteer",
        )?,
        accel: validate_non_negative_finite(
            get_required_f32_lua(&air_table, "accel")?,
            "movement.air.accel",
        )?,
        max_control_speed: validate_non_negative_finite(
            get_required_f32_lua(&air_table, "maxControlSpeed")?,
            "movement.air.maxControlSpeed",
        )?,
        bunny_hop: get_required_bool_lua(&air_table, "bunnyHop")?,
        jumps,
        jump_velocity,
        climb_jump_cap: match get_optional_f32_lua(&air_table, "climbJumpCap")? {
            Some(v) => validate_non_negative_finite(v, "movement.air.climbJumpCap")?,
            None => jump_velocity,
        },
        jump_ceiling: if jumps > 0 || jump_ceiling_present {
            get_required_f32_lua(&air_table, "jumpCeiling")?
        } else {
            0.0
        },
    };

    let fall_table = get_required_table_lua(table, "fall")?;
    let fall = FallParams {
        terminal_velocity: validate_positive_finite(
            get_required_f32_lua(&fall_table, "terminalVelocity")?,
            "movement.fall.terminalVelocity",
        )?,
    };

    // Optional at the wire layer; see JS parser for rationale.
    let stuck_stop_enabled = get_optional_bool_lua(table, "stuckStopEnabled")?
        .unwrap_or(PlayerMovementDescriptor::DEFAULT_STUCK_STOP_ENABLED);
    let stuck_stop_threshold = match get_optional_f32_lua(table, "stuckStopThreshold")? {
        Some(v) => validate_non_negative_finite(v, "movement.stuckStopThreshold")?,
        None => PlayerMovementDescriptor::DEFAULT_STUCK_STOP_THRESHOLD,
    };

    // `dash` is optional: absence disables dash. When present, every field is
    // required and validated, mirroring the JS path.
    let dash = if table.contains_key("dash").map_err(lua_err)? {
        let raw: LuaValue = table.get("dash").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::Table(t) => Some(dash_params_from_lua(&t)?),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!("`movement.dash` must be a table, got {}", other.type_name()),
                });
            }
        }
    } else {
        None
    };

    // `forgiveness` is an optional sub-object; mirrors the JS path (absent →
    // engine defaults; each field optional with a 0-disables semantic).
    let forgiveness = if table.contains_key("forgiveness").map_err(lua_err)? {
        let raw: LuaValue = table.get("forgiveness").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::Table(t) => Some(forgiveness_params_from_lua(&t)?),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`movement.forgiveness` must be a table, got {}",
                        other.type_name()
                    ),
                });
            }
        }
    } else {
        None
    };

    // `crouch` is optional: absence disables crouch. When present, every field
    // is required and validated, mirroring the JS path. The crouched `eyeHeight`
    // bound is computed against the crouched capsule extent
    // (`crouch.halfHeight + capsule.radius`).
    let crouch = if table.contains_key("crouch").map_err(lua_err)? {
        let raw: LuaValue = table.get("crouch").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::Table(t) => Some(crouch_params_from_lua(&t, radius)?),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`movement.crouch` must be a table, got {}",
                        other.type_name()
                    ),
                });
            }
        }
    } else {
        None
    };

    // `slide` is optional: absence disables slide. When present, every field
    // is required and validated, mirroring the JS path and `dash`/`crouch`.
    let slide = if table.contains_key("slide").map_err(lua_err)? {
        let raw: LuaValue = table.get("slide").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::Table(t) => Some(slide_params_from_lua(&t)?),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`movement.slide` must be a table, got {}",
                        other.type_name()
                    ),
                });
            }
        }
    } else {
        None
    };

    // `swim` is optional: absence means the pawn cannot swim. A present block
    // that fails parsing or validation is dropped with a warning and the rest
    // of the descriptor loads, mirroring the JS path.
    let raw: LuaValue = table.get("swim").map_err(lua_err)?;
    let swim = match raw {
        LuaValue::Nil => None,
        LuaValue::Table(t) => keep_or_drop_swim_block(swim_params_from_lua(&t)),
        _ => keep_or_drop_swim_block(Err(swim_block_not_an_object())),
    };

    // `vault` is optional: absence means the pawn never vaults. A present block
    // that fails parsing or validation is dropped with a warning, mirroring the
    // JS path.
    let raw: LuaValue = table.get("vault").map_err(lua_err)?;
    let vault = match raw {
        LuaValue::Nil => None,
        LuaValue::Table(t) => {
            keep_or_drop_vault_block(vault_params_from_lua(&t, ground.step_height))
        }
        _ => keep_or_drop_vault_block(Err(vault_block_not_an_object())),
    };

    // Absent viewFeel disables camera effects. Each sub-object is optional;
    // a present block validates its own required tuning fields.
    let view_feel = if table.contains_key("viewFeel").map_err(lua_err)? {
        let raw: LuaValue = table.get("viewFeel").map_err(lua_err)?;
        match raw {
            LuaValue::Nil => None,
            LuaValue::Table(t) => Some(view_feel_params_from_lua(&t)?),
            other => {
                return Err(DescriptorError::InvalidShape {
                    reason: format!(
                        "`movement.viewFeel` must be a table, got {}",
                        other.type_name()
                    ),
                });
            }
        }
    } else {
        None
    };

    let raw: LuaValue = table.get("knockback").map_err(lua_err)?;
    let knockback = if matches!(raw, LuaValue::Nil) {
        KnockbackResponse::default()
    } else {
        let json = conv::lua_to_json(raw).map_err(lua_err)?;
        validate_knockback_object(&json, "movement.knockback")?;
        serde_json::from_value(json).map_err(|e| DescriptorError::InvalidShape {
            reason: format!("`movement.knockback` invalid: {e}"),
        })?
    };
    knockback.validate("movement.knockback")?;

    // `sounds` is optional presentation data: landing and jumping keys.
    let raw: LuaValue = table.get("sounds").map_err(lua_err)?;
    let sounds = if matches!(raw, LuaValue::Nil) {
        None
    } else {
        let json = conv::lua_to_json(raw).map_err(lua_err)?;
        Some(movement_sounds_from_json(json)?)
    };

    Ok(PlayerMovementDescriptor {
        knockback,
        capsule,
        ground,
        air,
        fall,
        stuck_stop_enabled,
        stuck_stop_threshold,
        dash,
        forgiveness,
        crouch,
        slide,
        swim,
        vault,
        view_feel,
        sounds,
    })
}

pub fn forgiveness_params_from_lua(table: &Table) -> Result<ForgivenessParams, DescriptorError> {
    let coyote_ms = match get_optional_f32_lua(table, "coyoteMs")? {
        Some(v) => validate_non_negative_finite(v, "movement.forgiveness.coyoteMs")?,
        None => ForgivenessParams::DEFAULT_COYOTE_MS,
    };
    let jump_buffer_ms = match get_optional_f32_lua(table, "jumpBufferMs")? {
        Some(v) => validate_non_negative_finite(v, "movement.forgiveness.jumpBufferMs")?,
        None => ForgivenessParams::DEFAULT_JUMP_BUFFER_MS,
    };
    Ok(ForgivenessParams {
        coyote_ms,
        jump_buffer_ms,
    })
}

pub fn dash_params_from_lua(table: &Table) -> Result<DashParams, DescriptorError> {
    let boost_speed = read_dash_number_lua(table, "boostSpeed", "movement.dash.boostSpeed", |v| {
        validate_positive_finite(v, "movement.dash.boostSpeed")
    })?;
    let momentum_retention = read_dash_number_lua(
        table,
        "momentumRetention",
        "movement.dash.momentumRetention",
        |v| validate_in_range_finite(v, 0.0, 1.0, "movement.dash.momentumRetention"),
    )?;
    let steer_control =
        read_dash_number_lua(table, "steerControl", "movement.dash.steerControl", |v| {
            validate_in_range_finite(v, 0.0, 1.0, "movement.dash.steerControl")
        })?;
    let dash_drag = read_dash_number_lua(table, "dashDrag", "movement.dash.dashDrag", |v| {
        validate_non_negative_finite(v, "movement.dash.dashDrag")
    })?;
    let cooldown_ms = read_dash_number_lua(table, "cooldownMs", "movement.dash.cooldownMs", |v| {
        validate_non_negative_finite(v, "movement.dash.cooldownMs")
    })?;
    let air_dashes = get_required_u32_lua(table, "airDashes")?;
    let preserve_vertical = read_dash_bool_lua(table, "preserveVertical")?;
    Ok(DashParams {
        boost_speed,
        momentum_retention,
        steer_control,
        dash_drag,
        cooldown_ms,
        air_dashes,
        preserve_vertical,
    })
}

/// Read a dash numeric field (Luau): a table value converts through the conv
/// bridge to JSON, deserializes to an [`IrNode`], and is validated as a
/// `Number`-typed expression; a plain number takes the literal path with its
/// existing range validator. Mirror of [`read_dash_number_js`] — the
/// missing-Luau-arm parity trap is avoided by keeping the two symmetric.
pub fn read_dash_number_lua(
    table: &Table,
    field: &'static str,
    path: &str,
    validate: impl FnOnce(f32) -> Result<f32, DescriptorError>,
) -> Result<NumberOrIr, DescriptorError> {
    if !table.contains_key(field).map_err(lua_err)? {
        return Err(DescriptorError::MissingField { field });
    }
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    match raw {
        LuaValue::Nil => Err(DescriptorError::MissingField { field }),
        LuaValue::Integer(i) => Ok(NumberOrIr::Literal(validate(i as f32)?)),
        LuaValue::Number(f) => Ok(NumberOrIr::Literal(validate(f as f32)?)),
        LuaValue::Table(_) => {
            let json = conv::lua_to_json(raw).map_err(lua_err)?;
            let node = ir_node_from_json(json, path)?;
            Ok(NumberOrIr::Ir(validate_dash_expr(
                node,
                IrType::Number,
                path,
            )?))
        }
        other => Err(DescriptorError::InvalidShape {
            reason: format!(
                "'{field}' must be a number or a runtime expression, got {}",
                other.type_name()
            ),
        }),
    }
}

/// Read a dash boolean field (Luau): a table value parses as a `Bool`-typed
/// expression; a plain boolean takes the literal path. Mirror of
/// [`read_dash_bool_js`].
pub fn read_dash_bool_lua(table: &Table, field: &'static str) -> Result<BoolOrIr, DescriptorError> {
    let path = "movement.dash.preserveVertical";
    if !table.contains_key(field).map_err(lua_err)? {
        return Err(DescriptorError::MissingField { field });
    }
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    match raw {
        LuaValue::Nil => Err(DescriptorError::MissingField { field }),
        LuaValue::Boolean(b) => Ok(BoolOrIr::Literal(b)),
        LuaValue::Table(_) => {
            let json = conv::lua_to_json(raw).map_err(lua_err)?;
            let node = ir_node_from_json(json, path)?;
            Ok(BoolOrIr::Ir(validate_dash_expr(node, IrType::Bool, path)?))
        }
        other => Err(DescriptorError::InvalidShape {
            reason: format!(
                "'{field}' must be a boolean or a runtime expression, got {}",
                other.type_name()
            ),
        }),
    }
}

/// Mirror of [`crouch_params_from_js`] for Luau tables. `radius` is the standing
/// capsule radius, used to bound the crouched `eyeHeight` against the crouched
/// capsule extent (`half_height + radius`).
pub fn crouch_params_from_lua(table: &Table, radius: f32) -> Result<CrouchParams, DescriptorError> {
    let half_height = validate_positive_finite(
        get_required_f32_lua(table, "halfHeight")?,
        "movement.crouch.halfHeight",
    )?;
    let eye_height = validate_in_range_finite_exclusive_min(
        get_required_f32_lua(table, "eyeHeight")?,
        0.0,
        half_height + radius,
        "movement.crouch.eyeHeight",
    )?;
    let transition_rate = validate_positive_finite(
        get_required_f32_lua(table, "transitionRate")?,
        "movement.crouch.transitionRate",
    )?;
    Ok(CrouchParams {
        half_height,
        eye_height,
        transition_rate,
    })
}

/// Mirror of [`slide_params_from_js`] for Luau tables. All six fields are
/// required when `movement.slide` is present.
pub fn slide_params_from_lua(table: &Table) -> Result<SlideParams, DescriptorError> {
    let min_speed = validate_positive_finite(
        get_required_f32_lua(table, "minSpeed")?,
        "movement.slide.minSpeed",
    )?;
    let slide_drag = validate_non_negative_finite(
        get_required_f32_lua(table, "slideDrag")?,
        "movement.slide.slideDrag",
    )?;
    let slope_assist = validate_non_negative_finite(
        get_required_f32_lua(table, "slopeAssist")?,
        "movement.slide.slopeAssist",
    )?;
    let steer_rate = validate_non_negative_finite(
        get_required_f32_lua(table, "steerRate")?,
        "movement.slide.steerRate",
    )?;
    let entry_boost = validate_non_negative_finite(
        get_required_f32_lua(table, "entryBoost")?,
        "movement.slide.entryBoost",
    )?;
    let min_duration_ms = validate_non_negative_finite(
        get_required_f32_lua(table, "minDurationMs")?,
        "movement.slide.minDurationMs",
    )?;
    Ok(SlideParams {
        min_speed,
        slide_drag,
        slope_assist,
        steer_rate,
        entry_boost,
        min_duration_ms,
    })
}

/// Mirror of [`swim_params_from_js`] for Luau tables. Every field but
/// `fluidJumpVelocity` is required when `movement.swim` is present; errors are
/// worded identically.
pub fn swim_params_from_lua(table: &Table) -> Result<SwimParams, DescriptorError> {
    swim_params_from_fields(|field| {
        let raw: LuaValue = table.get(field).map_err(lua_err)?;
        match raw {
            LuaValue::Nil => Ok(None),
            LuaValue::Integer(i) => Ok(Some(i as f32)),
            LuaValue::Number(f) => Ok(Some(f as f32)),
            _ => Err(swim_field_not_a_number(field)),
        }
    })
}

/// Mirror of [`vault_params_from_js`] for Luau tables; errors are worded
/// identically.
pub fn vault_params_from_lua(
    table: &Table,
    step_height: f32,
) -> Result<VaultParams, DescriptorError> {
    vault_params_from_fields(
        |field| raw_vault_lua(table.get(field).map_err(lua_err)?, true),
        step_height,
    )
}

fn raw_vault_lua(value: LuaValue, nest: bool) -> Result<RawVaultValue, DescriptorError> {
    Ok(match value {
        LuaValue::Nil => RawVaultValue::Absent,
        LuaValue::Integer(i) => RawVaultValue::Number(i as f32),
        LuaValue::Number(f) => RawVaultValue::Number(f as f32),
        LuaValue::Boolean(b) => RawVaultValue::Bool(b),
        LuaValue::String(s) => RawVaultValue::Str(s.to_str().map_err(lua_err)?.to_string()),
        LuaValue::Table(t) if nest => {
            let mut entries = Vec::new();
            for pair in t.pairs::<LuaValue, LuaValue>() {
                let (key, value) = pair.map_err(lua_err)?;
                // A non-string key makes an array-like table, which QuickJS
                // reads as an array and so as no object; match it.
                let LuaValue::String(key) = key else {
                    return Ok(RawVaultValue::Other);
                };
                let key = key.to_str().map_err(lua_err)?.to_string();
                entries.push((key, raw_vault_lua(value, false)?));
            }
            RawVaultValue::Object(entries)
        }
        _ => RawVaultValue::Other,
    })
}

pub fn get_required_table_lua(
    table: &Table,
    field: &'static str,
) -> Result<Table, DescriptorError> {
    if !table.contains_key(field).map_err(lua_err)? {
        return Err(DescriptorError::MissingField { field });
    }
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    match raw {
        LuaValue::Nil => Err(DescriptorError::MissingField { field }),
        LuaValue::Table(t) => Ok(t),
        other => Err(DescriptorError::InvalidShape {
            reason: format!("'{field}' must be a table, got {}", other.type_name()),
        }),
    }
}

pub fn get_required_bool_lua(table: &Table, field: &'static str) -> Result<bool, DescriptorError> {
    if !table.contains_key(field).map_err(lua_err)? {
        return Err(DescriptorError::MissingField { field });
    }
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    match raw {
        LuaValue::Nil => Err(DescriptorError::MissingField { field }),
        LuaValue::Boolean(b) => Ok(b),
        other => Err(DescriptorError::InvalidShape {
            reason: format!("'{field}' must be a boolean, got {}", other.type_name()),
        }),
    }
}

pub fn get_required_string_lua(
    table: &Table,
    field: &'static str,
) -> Result<String, DescriptorError> {
    if !table.contains_key(field).map_err(lua_err)? {
        return Err(DescriptorError::MissingField { field });
    }
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    match raw {
        LuaValue::Nil => Err(DescriptorError::MissingField { field }),
        LuaValue::String(s) => Ok(s.to_str().map_err(lua_err)?.to_string()),
        other => Err(DescriptorError::InvalidShape {
            reason: format!("'{field}' must be a string, got {}", other.type_name()),
        }),
    }
}

pub fn get_required_f32_lua(table: &Table, field: &'static str) -> Result<f32, DescriptorError> {
    if !table.contains_key(field).map_err(lua_err)? {
        return Err(DescriptorError::MissingField { field });
    }
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    match raw {
        LuaValue::Nil => Err(DescriptorError::MissingField { field }),
        LuaValue::Integer(i) => Ok(i as f32),
        LuaValue::Number(f) => Ok(f as f32),
        other => Err(DescriptorError::InvalidShape {
            reason: format!("'{field}' must be a number, got {}", other.type_name()),
        }),
    }
}

/// Optional boolean read for the Luau path: absent/nil → `None`, present
/// non-boolean → `Err`. Mirrors `get_optional_bool_js`.
pub fn get_optional_bool_lua(
    table: &Table,
    field: &'static str,
) -> Result<Option<bool>, DescriptorError> {
    if !table.contains_key(field).map_err(lua_err)? {
        return Ok(None);
    }
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    match raw {
        LuaValue::Nil => Ok(None),
        LuaValue::Boolean(b) => Ok(Some(b)),
        other => Err(DescriptorError::InvalidShape {
            reason: format!("'{field}' must be a boolean, got {}", other.type_name()),
        }),
    }
}

/// Optional f32 read for the Luau path: absent/nil → `None`, present
/// non-numeric → `Err`. Range validation is the caller's responsibility.
pub fn get_optional_f32_lua(
    table: &Table,
    field: &'static str,
) -> Result<Option<f32>, DescriptorError> {
    if !table.contains_key(field).map_err(lua_err)? {
        return Ok(None);
    }
    let raw: LuaValue = table.get(field).map_err(lua_err)?;
    match raw {
        LuaValue::Nil => Ok(None),
        LuaValue::Integer(i) => Ok(Some(i as f32)),
        LuaValue::Number(f) => Ok(Some(f as f32)),
        other => Err(DescriptorError::InvalidShape {
            reason: format!("'{field}' must be a number, got {}", other.type_name()),
        }),
    }
}
