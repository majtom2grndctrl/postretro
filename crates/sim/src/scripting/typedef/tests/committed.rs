use super::*;

/// Guard against drift between the registry-driven type generator and the
/// committed SDK type files. Runs unconditionally so CI catches a missed
/// `gen-script-types` regeneration. Paths are resolved relative to
/// `CARGO_MANIFEST_DIR` so the test works from any CWD.
#[test]
fn committed_sdk_types_match_current_registry() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    let ts_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    );
    let luau_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    );

    let committed_ts = fs::read_to_string(ts_path).expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(luau_path).expect("read committed postretro.d.luau");

    assert_eq!(
        committed_ts, ts,
        "sdk/types/postretro.d.ts is out of date — re-run `cargo run -p postretro-sim --bin gen-script-types` and commit the result"
    );
    assert_eq!(
        committed_luau, luau,
        "sdk/types/postretro.d.luau is out of date — re-run `cargo run -p postretro-sim --bin gen-script-types` and commit the result"
    );
}

#[test]
fn committed_sdk_types_contain_mod_bloom_render_profile() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let generated_ts = generate_typescript(&registry);
    let generated_luau = generate_luau(&registry);
    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");

    for output in [&generated_ts, &committed_ts] {
        assert!(output.contains("export type BloomResolution ="));
        assert!(output.contains("\"half\""));
        assert!(output.contains("| \"quarter\""));
        assert!(output.contains("| \"eighth\""));
        assert!(output.contains("export type BloomRenderProfile = {"));
        assert!(output.contains("resolution?: BloomResolution;"));
        assert!(output.contains("pixelated?: boolean;"));
        assert!(output.contains("export type RenderProfile = {"));
        assert!(output.contains("bloom?: BloomRenderProfile;"));
        assert!(output.contains("render?: RenderProfile;"));
        assert!(output.contains("export type MoverDefaults = {"));
        assert!(output.contains("autoCloseMs?: number;"));
        assert!(output.contains("movers?: MoverDefaults;"));
    }
    for output in [&generated_luau, &committed_luau] {
        assert!(output.contains("export type BloomResolution ="));
        assert!(output.contains("\"half\""));
        assert!(output.contains("| \"quarter\""));
        assert!(output.contains("| \"eighth\""));
        assert!(output.contains("export type BloomRenderProfile = {"));
        assert!(output.contains("resolution: BloomResolution?,"));
        assert!(output.contains("pixelated: boolean?,"));
        assert!(output.contains("export type RenderProfile = {"));
        assert!(output.contains("bloom: BloomRenderProfile?,"));
        assert!(output.contains("render: RenderProfile?,"));
        assert!(output.contains("export type MoverDefaults = {"));
        assert!(output.contains("autoCloseMs: number?,"));
        assert!(output.contains("movers: MoverDefaults?,"));
    }
}

// Acceptance row 29: the reflection-probes author surface reaches both
// committed SDK type files and the generator alike.
#[test]
fn committed_sdk_types_contain_reflection_style_and_surface_reflectivity() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let generated_ts = generate_typescript(&registry);
    let generated_luau = generate_luau(&registry);
    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");

    for output in [&generated_ts, &committed_ts] {
        assert!(output.contains("export type ReflectionStyle ="));
        assert!(output.contains("| \"pixel\""));
        assert!(output.contains("| \"smooth\";"));
        assert!(output.contains("export type ReflectionRenderProfile = {"));
        assert!(output.contains("style?: ReflectionStyle;"));
        assert!(output.contains("reflections?: ReflectionRenderProfile;"));
        assert!(output.contains("surfaceReflectivity?: number;"));
    }
    for output in [&generated_luau, &committed_luau] {
        assert!(output.contains("export type ReflectionStyle ="));
        assert!(output.contains("\"pixel\""));
        assert!(output.contains("| \"smooth\""));
        assert!(output.contains("export type ReflectionRenderProfile = {"));
        assert!(output.contains("style: ReflectionStyle?,"));
        assert!(output.contains("reflections: ReflectionRenderProfile?,"));
        assert!(output.contains("surfaceReflectivity: number?,"));
    }
}

// `render.specular.style` reaches both committed SDK type files and the
// generator alike, typed beside `reflections`.
#[test]
fn committed_sdk_types_contain_the_specular_render_profile() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let generated_ts = generate_typescript(&registry);
    let generated_luau = generate_luau(&registry);
    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");

    for output in [&generated_ts, &committed_ts] {
        assert!(output.contains("export type SpecularStyle ="));
        assert!(output.contains("export type SpecularRenderProfile = {"));
        assert!(output.contains("style?: SpecularStyle;"));
        let reflections = output
            .find("reflections?: ReflectionRenderProfile;")
            .expect("reflections typed");
        let specular = output
            .find("specular?: SpecularRenderProfile;")
            .expect("specular typed");
        assert!(reflections < specular, "specular sits beside reflections");
    }
    for output in [&generated_luau, &committed_luau] {
        assert!(output.contains("export type SpecularStyle ="));
        assert!(output.contains("export type SpecularRenderProfile = {"));
        assert!(output.contains("style: SpecularStyle?,"));
        let reflections = output
            .find("reflections: ReflectionRenderProfile?,")
            .expect("reflections typed");
        let specular = output
            .find("specular: SpecularRenderProfile?,")
            .expect("specular typed");
        assert!(reflections < specular, "specular sits beside reflections");
    }
}

// Ghost styles and `render.ghosts` reach both committed SDK type files and
// the generator alike.
#[test]
fn committed_sdk_types_contain_ghost_styles_and_ghost_transparency() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let generated_ts = generate_typescript(&registry);
    let generated_luau = generate_luau(&registry);
    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");

    for output in [&generated_ts, &committed_ts] {
        assert!(output.contains("export type GhostTransparency ="));
        assert!(output.contains("| \"blend\""));
        assert!(output.contains("| \"dither\";"));
        assert!(output.contains("ghosts?: GhostTransparency;"));
        assert!(output.contains("export type GhostStyleDescriptor = {"));
        assert!(output.contains("tint?: readonly [number, number, number];"));
        assert!(output.contains("impactAudio?: boolean;"));
        assert!(output.contains("ghostStyles?: ReadonlyArray<GhostStyleDescriptor>;"));
        assert!(output.contains(
            "export function defineGhostStyle(desc: GhostStyleDescriptor): GhostStyleDescriptor;"
        ));
    }
    for output in [&generated_luau, &committed_luau] {
        assert!(output.contains("export type GhostTransparency ="));
        assert!(output.contains("\"blend\""));
        assert!(output.contains("| \"dither\""));
        assert!(output.contains("ghosts: GhostTransparency?,"));
        assert!(output.contains("export type GhostStyleDescriptor = {"));
        assert!(output.contains("impactAudio: boolean?,"));
        assert!(output.contains("ghostStyles: {GhostStyleDescriptor}?,"));
        assert!(output.contains(
            "declare function defineGhostStyle(desc: GhostStyleDescriptor): GhostStyleDescriptor"
        ));
        assert!(output.contains("defineGhostStyle: typeof(defineGhostStyle),"));
    }
}

#[test]
fn committed_sdk_types_contain_mod_audio_profile() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let generated_ts = generate_typescript(&registry);
    let generated_luau = generate_luau(&registry);
    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");

    for output in [&generated_ts, &committed_ts] {
        assert!(output.contains("export type AttenuationCurve ="));
        assert!(output.contains("| \"quadratic\""));
        assert!(output.contains("export type AudioAttenuation = {"));
        assert!(output.contains("minDistance?: number;"));
        assert!(output.contains("maxDistance?: number;"));
        assert!(output.contains("curve?: AttenuationCurve;"));
        assert!(output.contains("export type AudioProfile = {"));
        assert!(output.contains("attenuation?: AudioAttenuation;"));
        assert!(output.contains("export type AudioGhostProfile = {"));
        assert!(output.contains("highPassHz?: number;"));
        assert!(output.contains("ghost?: AudioGhostProfile;"));
        assert!(output.contains("audio?: AudioProfile;"));
    }
    for output in [&generated_luau, &committed_luau] {
        assert!(output.contains("export type AttenuationCurve ="));
        assert!(output.contains("| \"quadratic\""));
        assert!(output.contains("export type AudioAttenuation = {"));
        assert!(output.contains("minDistance: number?,"));
        assert!(output.contains("maxDistance: number?,"));
        assert!(output.contains("curve: AttenuationCurve?,"));
        assert!(output.contains("export type AudioProfile = {"));
        assert!(output.contains("attenuation: AudioAttenuation?,"));
        assert!(output.contains("export type AudioGhostProfile = {"));
        assert!(output.contains("highPassHz: number?,"));
        assert!(output.contains("ghost: AudioGhostProfile?,"));
        assert!(output.contains("audio: AudioProfile?,"));
    }
}

#[test]
fn committed_sdk_types_contain_weapon_ammo_resource() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let generated_ts = generate_typescript(&registry);
    let generated_luau = generate_luau(&registry);
    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");

    for output in [&generated_ts, &committed_ts] {
        assert!(output.contains("export type AmmoResource = {"));
        assert!(output.contains("resource: Resource;"));
        assert!(output.contains("magazine?: number;"));
        assert!(output.contains("ammo?: AmmoResource;"));
        assert!(output.contains("costPerShot?: number;"));
        assert!(output.contains("reloadMs?: number;"));
        assert!(output.contains("export type ReloadStyle ="));
        assert!(output.contains("\"magazine\""));
        assert!(output.contains("| \"perShell\""));
        assert!(output.contains("reloadStyle?: ReloadStyle;"));
    }
    for output in [&generated_luau, &committed_luau] {
        assert!(output.contains("export type AmmoResource = {"));
        assert!(output.contains("resource: Resource,"));
        assert!(output.contains("magazine: number?,"));
        assert!(output.contains("ammo: AmmoResource?,"));
        assert!(output.contains("costPerShot: number?,"));
        assert!(output.contains("reloadMs: number?,"));
        assert!(output.contains("export type ReloadStyle ="));
        assert!(output.contains("\"magazine\""));
        assert!(output.contains("| \"perShell\""));
        assert!(output.contains("reloadStyle: ReloadStyle?,"));
    }
}

/// What the next press would do reads the same from both languages. It is for
/// display, so none of it can be read for a player of the author's choice.
#[test]
fn committed_sdk_types_contain_the_press_prompts() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
    use std::fs;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let committed = |file: &str| {
        fs::read_to_string(format!(
            "{}/../../sdk/types/{file}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("read committed SDK types")
    };

    for output in [generate_typescript(&registry), committed("postretro.d.ts")] {
        assert!(output.contains("readonly kind: ComputedRef<\"none\" | \"item\" | \"use\">;"));
        assert!(output.contains("readonly trades: ComputedRef<boolean>;"));
        for price in [
            "readonly price: ComputedRef<number>;",
            "readonly priceResource: ComputedRef<string>;",
        ] {
            assert_eq!(
                output.matches(price).count(),
                2,
                "{price}: action and trade"
            );
        }
        assert!(output.contains("readonly available: ComputedRef<boolean>;"));
        assert!(output.contains("readonly assistAvailable: ComputedRef<boolean>;"));
    }
    for output in [generate_luau(&registry), committed("postretro.d.luau")] {
        assert!(output.contains("kind: ComputedRef<\"none\" | \"item\" | \"use\">,"));
        assert!(output.contains("trades: ComputedRef<boolean>,"));
        for price in [
            " price: ComputedRef<number>,",
            " priceResource: ComputedRef<string>,",
        ] {
            assert_eq!(
                output.matches(price).count(),
                2,
                "{price}: action and trade"
            );
        }
        assert!(output.contains("available: ComputedRef<boolean>,"));
        assert!(output.contains("assistAvailable: ComputedRef<boolean>,"));
    }
}

/// Guard the weapon ammo and heat surface and its HUD slots in both the
/// generator and the committed files.
#[test]
fn committed_sdk_types_contain_weapon_ammo_and_heat() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
    use std::fs;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let committed = |file: &str| {
        fs::read_to_string(format!(
            "{}/../../sdk/types/{file}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("read committed SDK types")
    };

    for output in [generate_typescript(&registry), committed("postretro.d.ts")] {
        assert!(output.contains("ammo?: AmmoResource;"));
        assert!(output.contains("heat?: HeatResource;"));
        assert!(output.contains("perShot: number;"));
        assert!(output.contains("overheatBehavior?: OverheatBehavior;"));
        assert!(output.contains("overheat?: string;"));
        assert!(output.contains("readonly overheated: PlayerComputedRef<boolean>;"));
        assert!(output.contains(
            "readonly weaponFeed: ComputedRef<\"none\" | \"magazine\" | \"direct\" | \"heat\">;"
        ));
        assert!(output.contains("readonly ammoReserveMax: PlayerComputedRef<number>;"));
    }
    for output in [generate_luau(&registry), committed("postretro.d.luau")] {
        assert!(output.contains("ammo: AmmoResource?,"));
        assert!(output.contains("heat: HeatResource?,"));
        assert!(output.contains("perShot: number,"));
        assert!(output.contains("coolDelayMs: number?,"));
        assert!(output.contains("overheat: string?,"));
        assert!(output.contains("ammoReserveMax: PlayerComputedRef<number>,"));
    }
}

/// Guard the sole behavior-graph SDK surface against both registration loss and
/// legacy vocabulary reappearing. The drift test
/// (`committed_sdk_types_match_current_registry`) only proves that committed
/// files MATCH the generator; it cannot prove which surface either contains.
#[test]
fn committed_sdk_types_contain_behavior_graph_without_legacy_ai() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");

    for (label, generated, committed) in
        [("ts", &ts, &committed_ts), ("luau", &luau, &committed_luau)]
    {
        for needle in [
            "BehaviorGraphDescriptor",
            "candidateFilter",
            "RetaliationDescriptor",
            "retaliation",
            "PatrolDescriptor",
            "PatrolMode",
            "moveToAnchor",
            "moveToLastKnown",
            "pingPong",
            "BehaviorGraphEnvelope",
            "BehaviorActivityDescriptor",
            "BehaviorLayers",
            "GuardedRow",
        ] {
            assert!(
                generated.contains(needle),
                "{label} generator output missing `{needle}` — behavior graph not registered?"
            );
            assert!(
                committed.contains(needle),
                "committed {label} typedefs missing `{needle}` — regenerate and commit"
            );
        }
        for legacy in [
            "AiDescriptor",
            "AiStateNames",
            "leashRange",
            "components.ai",
            "BehaviorStateDescriptor",
            "TransitionDescriptor",
            "interrupts",
        ] {
            assert!(
                !generated.contains(legacy),
                "{label} generator output still advertises retired `{legacy}`"
            );
            assert!(
                !committed.contains(legacy),
                "committed {label} typedefs still advertise retired `{legacy}`"
            );
        }
    }

    // EntityTypeComponents exposes the behavior graph and no retired `ai` slot.
    // TypeScript has a block per kind of descriptor; Luau has one for both.
    assert!(
        committed_ts.contains("behavior: BehaviorGraphDescriptor;"),
        "committed TS typedefs missing the behavior component slot"
    );
    assert!(
        committed_luau.contains("behavior: BehaviorGraphDescriptor?, movement:"),
        "committed Luau typedefs missing the behavior component slot"
    );
    assert!(
        !committed_ts.contains("ai?:"),
        "committed TS typedefs still contain an `ai` component slot"
    );
    assert!(
        !committed_luau.contains("ai:"),
        "committed Luau typedefs still contain an `ai` component slot"
    );
}

#[test]
fn sdk_attack_params_discriminate_strike_and_weapon_entries() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let generated_ts = generate_typescript(&registry);
    let generated_luau = generate_luau(&registry);
    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");

    let ts_attack_union = "export type AttackParams = { strike: Strike; cooldownMs: number; weapon?: never; mode?: never; queueRange?: number; engagementRadius?: number; standoffDistance?: number; sound?: string; draws?: (AttackToken | AttackTokenRef)[] } | { strike?: never; weapon: WeaponEntityDescriptor; mode?: AttackMode; queueRange?: number; cooldownMs?: never; engagementRadius?: number; standoffDistance?: number; sound?: string; draws?: (AttackToken | AttackTokenRef)[] };";
    let luau_attack_union = "export type AttackParams = { strike: Strike, cooldownMs: number, weapon: never?, mode: never?, queueRange: number?, engagementRadius: number?, standoffDistance: number?, sound: string?, draws: {AttackToken | AttackTokenRef}? } | { strike: never?, weapon: WeaponEntityDescriptor, mode: AttackMode?, queueRange: number?, cooldownMs: never?, engagementRadius: number?, standoffDistance: number?, sound: string?, draws: {AttackToken | AttackTokenRef}? }";

    assert!(
        generated_ts.contains(ts_attack_union) && committed_ts.contains(ts_attack_union),
        "TypeScript must expose mutually exclusive strike and weapon attack entries, the weapon a `defineEntity` value"
    );
    assert!(
        generated_luau.contains(luau_attack_union) && committed_luau.contains(luau_attack_union),
        "Luau must expose mutually exclusive strike and weapon attack entries"
    );
}

// E16 melee: strikes are handles an action's `steps` list, and attack speed
// and a push's direction sit on the blocks they belong to.
#[test]
fn committed_sdk_types_contain_the_melee_surface() {
    for (file, needles) in [
        (
            "postretro.d.ts",
            [
                "| \"melee\"",
                "steps: WeaponSteps;",
                "export type WeaponSteps = ReadonlyArray<ActivationStepDescriptor> | ReadonlyArray<Strike>;",
                "window?: StrikeSpan;",
                "scale?: StrikeScale;",
                "direction?: KnockbackDirection;",
                "attack?: NumberValue;",
                "export function defineStrike(options: StrikeOptions): Strike;",
                "export function defineStrike(name: string, options: StrikeOptions): Strike;",
                "export type AttackParams = { strike: Strike; cooldownMs: number;",
            ]
            .as_slice(),
        ),
        (
            "postretro.d.luau",
            [
                "| \"melee\"",
                "steps: WeaponSteps,",
                "export type WeaponSteps = {ActivationStepDescriptor | Strike}",
                "window: StrikeSpan?,",
                "scale: StrikeScale?,",
                "direction: KnockbackDirection?,",
                "attack: NumberValue?,",
                "declare function defineStrike(name: string, options: StrikeOptions): Strike",
                "defineStrike: typeof(defineStrike),",
                "export type AttackParams = { strike: Strike, cooldownMs: number,",
            ]
            .as_slice(),
        ),
    ] {
        let path = format!("{}/../../sdk/types/{file}", env!("CARGO_MANIFEST_DIR"));
        let committed = fs::read_to_string(&path).expect("read committed types");
        for needle in needles {
            assert!(committed.contains(needle), "{file} lacks `{needle}`");
        }
    }
}

// E16 attack modes: a weapon lists `defineAttackMode` handles, names its
// default by handle, takes a route as its secondary, and keys `modeSelect`;
// both SDKs declare the definer and the `attackMode` routes.
#[test]
fn committed_sdk_types_contain_the_attack_mode_surface() {
    let committed_ts = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.ts"
    ))
    .expect("read committed postretro.d.ts");
    let committed_luau = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/types/postretro.d.luau"
    ))
    .expect("read committed postretro.d.luau");
    for needle in [
        "modes?: ReadonlyArray<AttackMode>;",
        "defaultMode?: AttackMode;",
        "modeSwitchMs?: number;",
        "secondary?: WeaponSecondary;",
        "export type WeaponSecondary = WeaponActivationDescriptor | AttackModeRoute;",
        "modeSelect?: string;",
        "export const attackMode: AttackModeRoutes;",
        "export function defineAttackMode(declaration: AttackModeDeclaration): AttackMode;",
        "export function defineAttackMode(name: string, declaration: AttackModeDeclaration): AttackMode;",
    ] {
        assert!(
            committed_ts.contains(needle),
            "postretro.d.ts lacks `{needle}`"
        );
    }
    for needle in [
        "modes: {AttackMode}?,",
        "defaultMode: AttackMode?,",
        "modeSwitchMs: number?,",
        "secondary: WeaponSecondary?,",
        "modeSelect: string?,",
        "declare attackMode: AttackModeRoutes",
        "declare function defineAttackMode(name: string, declaration: AttackModeDeclaration): AttackMode",
        "defineAttackMode: typeof(defineAttackMode),",
    ] {
        assert!(
            committed_luau.contains(needle),
            "postretro.d.luau lacks `{needle}`"
        );
    }
    // The mode condition landed with its interning.
    assert!(
        committed_ts.contains("is(mode: AttackMode): BoolRef;"),
        "postretro.d.ts lacks `attackMode.is`"
    );
    assert!(
        committed_luau.contains("is: (mode: AttackMode) -> BoolRef,"),
        "postretro.d.luau lacks `attackMode.is`"
    );
}

// Row A8 (TypeScript typo clause): a draw is a token handle or a reference
// built from one, never a string, so a misspelled token is an unresolved
// name in TypeScript rather than a string that only load catches.
#[test]
fn sdk_attack_draws_admit_token_handles_and_never_strings() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    for (generated, draws) in [
        (
            generate_typescript(&registry),
            "draws?: (AttackToken | AttackTokenRef)[]",
        ),
        (
            generate_luau(&registry),
            "draws: {AttackToken | AttackTokenRef}?",
        ),
    ] {
        let attack_params = generated
            .lines()
            .find(|line| line.contains("export type AttackParams ="))
            .expect("AttackParams is emitted");
        assert_eq!(
            attack_params.matches(draws).count(),
            2,
            "both attack shapes declare `{draws}`"
        );
        for clause in attack_params.split("draws").skip(1) {
            let element = clause.split(['}', ';', ',']).next().unwrap_or_default();
            assert!(
                !element.contains("string"),
                "`draws` admits no string: {element}"
            );
        }
        for token_type in ["type AttackToken =", "type AttackTokenRef ="] {
            assert!(generated.contains(token_type), "`{token_type}` is declared");
        }
    }
}

/// Map members reach authors only through `getMapEntities`, whose kind union
/// selects each member handle. The raw `worldQuery` primitive stays out of both
/// author-facing typedefs: its kindless component spelling is what
/// `getMapEntities` replaces, and its JSON never carries the handle methods.
#[test]
fn raw_world_query_is_hidden_and_get_map_entities_selects_member_handles() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    assert!(
        !ts.contains("worldQuery") && !luau.contains("worldQuery"),
        "the raw worldQuery primitive must not appear in author-facing typedefs"
    );
    assert!(
        !ts.contains("worldGroupQuery") && !luau.contains("worldGroupQuery"),
        "the raw worldGroupQuery primitive must not appear in author-facing typedefs"
    );
    assert!(ts.contains("export function getMapGroups(name: string): MapGroupHandle[];"));
    assert!(luau.contains("declare getMapGroups: (name: string) -> {MapGroupHandle}"));
    assert!(luau.contains("getMapGroups: typeof(getMapGroups)"));
    assert!(
        ts.contains(
            "export function getMapEntities<K extends MapEntityKind>(kind: K, filter?: MapEntityFilter): MapEntityForKind<K>[];"
        ) && ts.contains("K extends \"mover\" ? MoverEntityHandle :")
            && ts.contains("K extends \"trigger\" ? TriggerVolumeHandle :")
            && ts.contains("K extends \"teleporter\" ? TeleporterHandle :")
            && ts.contains("K extends \"ghostLink\" ? GhostLinkHandle :")
            && ts.contains("K extends \"spawner\" ? SpawnerEntityHandle :")
            && ts.contains("K extends \"trap\" ? TrapEntityHandle :")
            && ts.contains("K extends \"attackPool\" ? AttackPoolEntityHandle :")
            && ts.contains("K extends \"emissive\" ? EmissiveVolumeHandle :")
            && ts.contains("K extends \"seam\" ? SeamHandle :")
            && ts.contains("K extends \"itemSpawn\" ? ItemSpawnHandle :")
            && ts.contains(
                "export type MapEntityKind = \"mover\" | \"trigger\" | \"teleporter\" | \"ghostLink\" | \"light\" | \"fog\" | \"emissive\" | \"emitter\" | \"spawner\" | \"trap\" | \"attackPool\" | \"seam\" | \"itemSpawn\";"
            ),
        "TypeScript must select each member handle by map kind:\n{ts}"
    );
    assert!(
        luau.contains("((kind: \"mover\", filter: MapEntityFilter?) -> {MoverEntityHandle})")
            && luau.contains(
                "((kind: \"trigger\", filter: MapEntityFilter?) -> {TriggerVolumeHandle})"
            )
            && luau.contains(
                "((kind: \"teleporter\", filter: MapEntityFilter?) -> {TeleporterHandle})"
            )
            && luau
                .contains("((kind: \"ghostLink\", filter: MapEntityFilter?) -> {GhostLinkHandle})")
            && luau.contains(
                "((kind: \"spawner\", filter: MapEntityFilter?) -> {SpawnerEntityHandle})"
            )
            && luau.contains("((kind: \"trap\", filter: MapEntityFilter?) -> {TrapEntityHandle})")
            && luau.contains(
                "((kind: \"attackPool\", filter: MapEntityFilter?) -> {AttackPoolEntityHandle})"
            )
            && luau.contains(
                "((kind: \"emissive\", filter: MapEntityFilter?) -> {EmissiveVolumeHandle})"
            )
            && luau.contains("((kind: \"seam\", filter: MapEntityFilter?) -> {SeamHandle})")
            && luau
                .contains("((kind: \"itemSpawn\", filter: MapEntityFilter?) -> {ItemSpawnHandle})"),
        "Luau must select each member handle by map kind:\n{luau}"
    );
}

/// The level seam's member handle, events, subject token and step
/// types reach both author surfaces, mirroring the teleporter's.
#[test]
fn seam_member_event_and_token_types_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    for needle in [
        "export interface SeamHandle extends SeamEntity {",
        "on(event: \"arrive\" | \"waiting\" | \"ready\" | \"cancelled\", fire: SeamEventReaction[]): SeamEventDescriptor;",
        "export type SeamEventDescriptor = { seam: EntityId; event: \"arrive\" | \"waiting\" | \"ready\" | \"cancelled\"; fire: string[] };",
        "export type SeamEventParams = Readonly<{ activators: ActivatorsTarget; seam: SeamTarget }>;",
        "export type ArmSeamStep = { id: EntityId; primitive: \"armSeam\"; args: Record<string, never> };",
        "export type DisarmSeamStep = { id: EntityId; primitive: \"disarmSeam\"; args: Record<string, never> };",
        "    | ArmSeamStep\n    | DisarmSeamStep\n",
        "seamEvents?: SeamEventDescriptor[];",
        "export type SubjectTokenTarget = \"@activators\" | \"@trigger\" | \"@teleporter\" | \"@seam\" | \"@itemSpawn\" | \"@player\";",
        "export function defineReaction(name: string, tracer: (params: SeamEventParams) => ReactionBody<SeamEventParams>): Reaction<SeamEventParams>;",
    ] {
        assert!(ts.contains(needle), "TypeScript lacks `{needle}`");
    }
    for needle in [
        "export type SeamHandle = {",
        "on: (self: SeamHandle, event: \"arrive\" | \"waiting\" | \"ready\" | \"cancelled\", fire: {Reaction<any> | string}) -> SeamEventDescriptor,",
        "export type SeamEventDescriptor = { seam: EntityId, event: \"arrive\" | \"waiting\" | \"ready\" | \"cancelled\", fire: {string} }",
        "export type SeamEventParams = { activators: ActivatorsTarget, seam: SeamTarget }",
        "export type ArmSeamStep = { id: EntityId, primitive: \"armSeam\", args: {} }",
        "| ArmSeamStep | DisarmSeamStep |",
        "seamEvents: {SeamEventDescriptor}?,",
        "export type SubjectTokenTarget = \"@activators\" | \"@trigger\" | \"@teleporter\" | \"@seam\" | \"@itemSpawn\" | \"@player\"",
        "& ((name: string, tracer: (SeamEventParams) -> (ProgressReactionDescriptor | PrimitiveReactionDescriptor | SequenceReactionDescriptor | ReactionStepList)) -> Reaction<SeamEventParams>)",
    ] {
        assert!(luau.contains(needle), "Luau lacks `{needle}`");
    }
}

/// So do the item point's.
#[test]
fn item_point_member_event_and_token_types_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);
    for needle in [
        "export type ItemSpawns = {",
        "itemSpawns?: ItemSpawns;",
        "itemEvents?: ItemEventDescriptor[];",
        "on(event: \"taken\", fire: ItemEventReaction[]): ItemEventDescriptor;",
        "export type ItemTakenParams = Readonly<{ activators: ActivatorsTarget; itemSpawn: ItemSpawnTarget }>;",
        "    | FireItemSpawnStep\n",
        "export function pickedUp(item?: EntityTypeDescriptor): PlayerEventEdge;",
        "export function shotFired(weapon?: WeaponEntityDescriptor): PlayerEventEdge;",
    ] {
        assert!(ts.contains(needle), "TypeScript lacks `{needle}`");
    }
    for needle in [
        "export type ItemSpawns = {",
        "itemSpawns: ItemSpawns?,",
        "itemEvents: {ItemEventDescriptor}?,",
        "on: (self: ItemSpawnHandle, event: \"taken\", fire: {Reaction<any> | string}) -> ItemEventDescriptor,",
        "export type ItemTakenParams = { activators: ActivatorsTarget, itemSpawn: ItemSpawnTarget }",
        "| FireItemSpawnStep |",
        "declare function pickedUp(item: EntityTypeDescriptor?): PlayerEventEdge",
        "declare function shotFired(weapon: WeaponEntityDescriptor?): PlayerEventEdge",
    ] {
        assert!(luau.contains(needle), "Luau lacks `{needle}`");
    }
}

/// The ghost-link member steps and their argument shapes reach both author
/// surfaces, and join the `SequenceStep` union.
#[test]
fn ghost_link_command_step_types_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);
    for (label, output) in [("ts", &ts), ("luau", &luau)] {
        for needle in [
            "GhostLinkHandle",
            "GhostLinkMembersArgs",
            "GhostColorFilterArgs",
            "primitive: \"armGhostLink\"",
            "primitive: \"disarmGhostLink\"",
            "primitive: \"setGhostLinkMembers\"",
            "primitive: \"setGhostLinkColorFilter\"",
        ] {
            assert!(output.contains(needle), "{label} is missing {needle}");
        }
    }
    assert!(ts.contains("    | SetGhostLinkColorFilterStep\n"));
    assert!(luau.contains("| SetGhostLinkMembersStep | SetGhostLinkColorFilterStep |"));
}

#[test]
fn trap_member_handle_and_step_types_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    for (label, output) in [("ts", generate_typescript(&r)), ("luau", generate_luau(&r))] {
        for needle in [
            "TrapEntity",
            "TrapEntityHandle",
            "TrapStartOptions",
            "FireTrapStep",
            "StartTrapStep",
            "StopTrapStep",
            "\"fireTrap\"",
            "\"startTrap\"",
            "\"stopTrap\"",
        ] {
            assert!(output.contains(needle), "{label} typedef lacks {needle}");
        }
    }
}

#[test]
fn attack_pool_member_handle_and_step_types_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    for (label, output) in [("ts", generate_typescript(&r)), ("luau", generate_luau(&r))] {
        for needle in [
            "AttackPoolEntity",
            "AttackPoolEntityHandle",
            "StartAttackPoolStep",
            "StopAttackPoolStep",
            "\"startAttackPool\"",
            "\"stopAttackPool\"",
        ] {
            assert!(output.contains(needle), "{label} typedef lacks {needle}");
        }
    }
}

#[test]
fn trigger_command_step_types_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    for (label, output) in [("ts", &ts), ("luau", &luau)] {
        for needle in [
            "ArmTriggerArgs",
            "DisarmTriggerArgs",
            "ArmTriggerStep",
            "DisarmTriggerStep",
            "armTrigger",
            "disarmTrigger",
        ] {
            assert!(
                output.contains(needle),
                "{label} typedef output missing trigger command type `{needle}`"
            );
        }
    }
}

/// E18 Task 2: `wait`/`fire` control-step types and builders must reach both
/// SDK surfaces the same way `armTrigger`/`disarmTrigger` do (the boundary
/// inventory's settled wire shapes).
#[test]
fn wait_and_fire_step_types_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    for (label, output) in [("ts", &ts), ("luau", &luau)] {
        for needle in [
            "WaitArgs",
            "FireArgs",
            "WaitStep",
            "FireStep",
            "\"@wait\"",
            "\"@fire\"",
            "wait",
            "fire",
        ] {
            assert!(
                output.contains(needle),
                "{label} typedef output missing wait/fire control-step type `{needle}`"
            );
        }
    }

    // Pin the exact settled signatures (Boundary inventory): `fire` takes
    // `Reaction<{}>`, not `Reaction<S>` — the phantom scope gate that makes
    // firing a scoped reaction a TS compile error (O30).
    assert!(
        ts.contains("export function wait(durationMs: number, opts?: { interruptible?: boolean }): SequenceStep[];"),
        "ts must declare the settled `wait` signature:\n{ts}"
    );
    assert!(
        ts.contains("export function fire(reaction: Reaction<{}> | Transaction | PlayerRequest | string): SequenceStep[];"),
        "ts `fire` must accept `Reaction<{{}}>`, not a scoped reaction:\n{ts}"
    );
    assert!(
        luau.contains("declare function wait(durationMs: number, opts: { interruptible: boolean? }?): {SequenceStep}"),
        "luau must declare the settled `wait` signature:\n{luau}"
    );
    assert!(
        luau.contains("declare function fire(reaction: Reaction<any> | Transaction | PlayerRequest | string): {SequenceStep}"),
        "luau `fire` relies on the V4b engine gate, not a type gate:\n{luau}"
    );
    assert!(
        luau.contains("wait: typeof(wait),") && luau.contains("fire: typeof(fire),"),
        "luau `require(\"postretro\")` virtual module must export wait/fire:\n{luau}"
    );
}

/// What a press may ask for is declared, asked for and heard in both SDKs.
#[test]
fn player_request_types_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);
    for needle in [
        "export function definePlayerRequest(): PlayerRequest;",
        "export function definePlayerRequest(name: string): PlayerRequest;",
        "export function requested(request: PlayerRequest, options?: { when?: BoolRef }): PlayerEventEdge;",
        "export type FireArgs = { readonly event: string } | { readonly ask: Transaction | PlayerRequest };",
        "onPress: ReactionHandleRef | Transaction | PlayerRequest | string;",
    ] {
        assert!(ts.contains(needle), "TypeScript lacks `{needle}`");
    }
    for needle in [
        "declare function definePlayerRequest(name: string): PlayerRequest",
        "declare function requested(request: PlayerRequest, options: { when: BoolRef? }?): PlayerEventEdge",
        "export type FireArgs = { event: string } | { ask: Transaction | PlayerRequest }",
        "onPress: ReactionHandleRef | Transaction | PlayerRequest | string,",
        "definePlayerRequest: typeof(definePlayerRequest),",
        "requested: typeof(requested),",
    ] {
        assert!(luau.contains(needle), "Luau lacks `{needle}`");
    }
}

/// `defineStore` returns a pure flattened store handle. The generator
/// special-cases it (like `worldQuery`) so the static SDK block's generic
/// `defineStore<const S>` supplies its schema-keyed top-level refs and the
/// `defineMod` input accepts the opaque handle.
#[test]
fn define_store_emits_flattened_handle_and_converged_refs() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);

    // TypeScript supports both binding-name sugar and the explicit namespace.
    assert!(
        ts.contains(
            "export function defineStore<const S extends Record<string, StoreSlotSchema>>(\n    schema: S,\n  ): StoreDefinition<S>;\n  export function defineStore<const S extends Record<string, StoreSlotSchema>>(\n    namespace: string,\n    schema: S,"
        ),
        "ts defineStore must expose both binding-sugar and explicit-name arities:\n{ts}"
    );
    assert!(
        ts.contains("readonly [K in keyof S]: StateValueForSlot<S[K]>;"),
        "ts StoreDefinition missing flattened schema-keyed refs"
    );
    assert!(
        ts.contains("readonly [storeDefinitionBrand]: S;"),
        "ts StoreDefinition missing opaque store-handle identity"
    );
    assert!(
        ts.contains("Slot extends { readonly: true } ? StoreComputedRef<T> : StoreRef<T>;"),
        "ts StoreStateRefForSlot must preserve readonly schema capability"
    );
    assert!(
        ts.contains("Slot extends { type: \"number\" } ? StoreStateRefForSlot<Slot, number>"),
        "ts StateValueForSlot must route through readonly-aware ref selection"
    );
    assert!(
        ts.contains("accumulate: (t: TickParams) => RuntimeValue")
            && ts.contains("type: \"number\"; readonly?: boolean;")
            && ts.contains("readonly?: false; network?: \"shared\"; perOwner?: false; persist?: boolean | \"run\"; accumulate:")
            && ts.contains("perOwner?: false")
            && ts.contains("network?: \"ownerPrivate\"; perOwner: true; persist?: boolean; accumulate?: never")
            && !ts.contains("network?: \"shared\" | \"ownerPrivate\"; perOwner: true")
            && ts.contains("byPlayer(owner: PlayerOwner): OwnerAddressedComputedRef<T>")
            && ts.contains("export type OwnerToken = \"@impact.source\" | \"@player\" | \"@assist.helper\" | \"@assist.target\";")
            && ts.contains("readonly owner: OwnerToken")
            && ts.contains("export type TickParams = Readonly<{ dt: RuntimeRead }>")
            && ts.contains("read(name: string | ComputedRef<unknown>): RuntimeRead;")
            && ts.contains("export function read(ref: StateRef<number>): NumberRef;")
            && ts.contains("export function set(ref: Ref<number> | OwnerAddressedRef<number>, value: NumberValue): Effect;")
            && ts.contains("export function update(ref: Ref<number> | OwnerAddressedRef<number>, build: (cur: NumberRef) => NumberValue): Effect;")
            && ts.contains("export function when(cond: BoolRef, effects: readonly Effect[]): GatedEffect;"),
        "ts must expose accumulator tracing and state-ref runtime reads:\n{ts}"
    );
    // The old uniform registry-driven handle map must be gone.
    assert!(
        !ts.contains("export function defineStore(namespace: string, schema: unknown)"),
        "ts must not emit the registry-driven uniform StateValue<string> defineStore"
    );
    assert!(
        !ts.contains("readonly declaration: StoreDeclaration;")
            && !ts
                .contains("readonly state: { readonly [K in keyof S]: StateValueForSlot<S[K]> };"),
        "ts must not retain the old declaration/state store shape"
    );

    let luau = generate_luau(&r);
    assert!(
        luau.contains("declare function defineStore(namespace: string, schema: { [string]: StoreSlotSchema }): StoreDefinition"),
        "luau missing StoreDefinition defineStore declaration:\n{luau}"
    );
    assert!(
        luau.contains("export type StoreStateRef<T> = StoreComputedRef<T> | StoreRef<T>")
            && luau.contains("export type StoreDefinition = {\n  [string]: StoreStateRef<any>,\n}")
            && luau.contains("declare function defineMod(config: ModManifestInput): ModManifest"),
        "luau StoreDefinition must expose the flattened handle:\n{luau}"
    );
    assert!(
        luau.contains("accumulate: (TickParams) -> RuntimeValue")
            && luau.contains("type: \"number\", readonly: boolean?")
            && luau.contains("readonly: false?, network: \"shared\"?, perOwner: false?, persist: (boolean | \"run\")?, accumulate:")
            && luau.contains("perOwner: false?")
            && luau.contains("network: \"ownerPrivate\"?, perOwner: true, persist: boolean?, accumulate: nil?")
            && !luau.contains("network: (\"shared\" | \"ownerPrivate\")?, perOwner: true")
            && luau.contains("byPlayer: (self: StoreComputedRef<T>, owner: PlayerOwner) -> OwnerAddressedComputedRef<T>")
            && luau.contains("export type OwnerToken = \"@impact.source\" | \"@player\" | \"@assist.helper\" | \"@assist.target\"")
            && luau.contains("owner: OwnerToken")
            && luau.contains("export type TickParams = { dt: RuntimeRead }")
            && luau.contains("read: (name: string | ComputedRef<any>) -> RuntimeRead")
            && luau.contains("declare function set(ref: Ref<number> | OwnerAddressedRef<number>, value: NumberValue): Effect")
            && luau.contains("declare function update(ref: Ref<number> | OwnerAddressedRef<number>, build: (cur: NumberRef) -> NumberValue): Effect"),
        "luau must expose accumulator tracing and state-ref runtime reads:\n{luau}"
    );
}

#[test]
fn mod_manifest_catalog_helpers_are_covered_by_typedefs() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    assert!(
        ts.contains("export type ModMapEntry = {")
            && ts.contains("export type MenuCamera = {")
            && ts.contains("position: readonly [number, number, number];")
            && ts.contains("export type Frontend = {")
            && ts.contains("menuTree: string;")
            && ts.contains("backgroundLevel?: string;")
            && ts.contains("camera: MenuCamera;")
            && ts.contains("tags?: ReadonlyArray<string>;")
            && ts.contains("maps?: ReadonlyArray<ModMapEntry>;")
            && ts.contains("frontend?: Frontend;")
            && ts.contains("reactions?: ReadonlyArray<NamedReactionDescriptor>;")
            && ts.contains("crossings?: ReadonlyArray<CrossingDescriptor>;")
            && ts.contains("export type FactionDescriptor = {")
            && ts.contains("factions?: ReadonlyArray<FactionDescriptor>;")
            && ts.contains("export type SwitchingDescriptor = {")
            && ts.contains("commitOnDirectSelect: boolean;")
            && ts.contains("cycleCommitDwellMs: number;")
            && ts.contains("blockDuringReload: boolean;")
            && ts.contains("switching?: SwitchingDescriptor;")
            && ts.contains("blockDuringReload?: boolean;")
            && ts.contains("defaultWeaponPlacement?: WeaponPlacementDescriptor;")
            && ts.contains("defaultViewmodelMotion?: ViewmodelMotionDescriptor;")
            && ts.contains("viewmodelMotion?: ViewmodelMotionDescriptor;")
            && ts.contains("export type ViewmodelLookLagGroup = ViewmodelLookLag | false;")
            && ts.contains("clips?: WeaponClips;")
            && ts.contains("events?: { readonly [event: string]: ViewClipEvent };")
            && ts.contains("events?: { readonly [event: string]: BodyClipEvent };")
            && ts.contains("arms?: ArmsDescriptor | null;")
            && ts.contains(
                "export function defineViewmodelMotion(desc: ViewmodelMotionDescriptor): ViewmodelMotionDescriptor;"
            )
            && ts.contains("export function defineMod(config: ModManifestInput): ModManifest;")
            && ts.contains(
                "export function defineMapCatalog(entries: ModMapEntry[]): ModMapEntry[];"
            )
            && ts.contains(
                "export function defineWeaponPlacement(desc: WeaponPlacementDescriptor): WeaponPlacementDescriptor;"
            ),
        "ts output missing mod map catalog helper/type coverage:\n{ts}"
    );
    assert!(
        luau.contains("export type ModMapEntry = {")
            && luau.contains("export type MenuCamera = {")
            && luau.contains("position: {number},")
            && luau.contains("export type Frontend = {")
            && luau.contains("menuTree: string,")
            && luau.contains("backgroundLevel: string?,")
            && luau.contains("camera: MenuCamera,")
            && luau.contains("tags: {string}?")
            && luau.contains("maps: {ModMapEntry}?")
            && luau.contains("frontend: Frontend?")
            && luau.contains("reactions: {NamedReactionDescriptor}?")
            && luau.contains("crossings: {CrossingDescriptor}?")
            && luau.contains("export type FactionDescriptor = {")
            && luau.contains("factions: {FactionDescriptor}?")
            && luau.contains("export type SwitchingDescriptor = {")
            && luau.contains("commitOnDirectSelect: boolean,")
            && luau.contains("cycleCommitDwellMs: number,")
            && luau.contains("blockDuringReload: boolean,")
            && luau.contains("switching: SwitchingDescriptor?")
            && luau.contains("blockDuringReload: boolean?")
            && luau.contains("defaultWeaponPlacement: WeaponPlacementDescriptor?")
            && luau.contains("defaultViewmodelMotion: ViewmodelMotionDescriptor?")
            && luau.contains("viewmodelMotion: ViewmodelMotionDescriptor?")
            && luau.contains("export type ViewmodelLookLagGroup = ViewmodelLookLag | false")
            && luau.contains("clips: WeaponClips?")
            && luau.contains("events: { [string]: ViewClipEvent }?")
            && luau.contains("events: { [string]: BodyClipEvent }?")
            && luau.contains("arms: ArmsDescriptor?")
            && luau.contains(
                "declare function defineViewmodelMotion(desc: ViewmodelMotionDescriptor): ViewmodelMotionDescriptor"
            )
            && luau.contains("defineViewmodelMotion: typeof(defineViewmodelMotion),")
            && luau.contains("declare function defineMod(config: ModManifestInput): ModManifest")
            && luau.contains(
                "declare function defineMapCatalog(entries: {ModMapEntry}): {ModMapEntry}"
            )
            && luau.contains("defineMod: typeof(defineMod),")
            && luau.contains("defineMapCatalog: typeof(defineMapCatalog),")
            && luau.contains(
                "declare function defineWeaponPlacement(desc: WeaponPlacementDescriptor): WeaponPlacementDescriptor"
            )
            && luau.contains("defineWeaponPlacement: typeof(defineWeaponPlacement),"),
        "luau output missing mod map catalog helper/type coverage:\n{luau}"
    );
}

/// The main `postretro` module exposes a generated `GameStateRefs` tree.
/// Leaves are direct `{ slot }` reference descriptors with readonly/writable
/// capability in the type only.
#[test]
fn game_state_refs_emit_catalog_paths_and_capabilities() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_entities::engine_state_catalog::engine_state_catalog;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);

    assert!(
        ts.contains("export function getGameState(): GameStateRefs;"),
        "ts missing getGameState declaration:\n{ts}"
    );
    assert!(
        ts.contains("readonly player: {") && ts.contains("readonly textEntry: Ref<string>;"),
        "ts GameStateRefs missing catalog path/capability refs:\n{ts}"
    );
    assert!(
        !ts.contains("postretro/game-state") && !ts.contains("ReadonlyStateValue"),
        "legacy game-state module/value handles must be gone"
    );

    let luau = generate_luau(&r);
    assert!(
        luau.contains("declare function getGameState(): GameStateRefs"),
        "luau missing getGameState declaration:\n{luau}"
    );
    assert!(
        luau.contains("ammo: PlayerComputedRef<number>,")
            && luau.contains("ammoReserve: PlayerComputedRef<number>,")
            && luau.contains("health: PlayerComputedRef<number> & Countable,")
            && luau.contains("maxHealth: PlayerComputedRef<number>,")
            && luau.contains("textEntry: Ref<string>,"),
        "luau GameStateRefs missing catalog path/capability refs"
    );

    let catalog = engine_state_catalog().unwrap();
    for entry in catalog.entries() {
        let leaf = entry
            .sdk_path
            .last()
            .expect("catalog validation requires nonempty SDK paths");
        let expected_ts = format!("readonly {leaf}: {};", engine_slot_ref_ts(entry));
        assert!(
            ts.contains(&expected_ts),
            "ts GameStateRefs missing catalog leaf `{}` as `{expected_ts}`",
            entry.sdk_path.join(".")
        );

        let expected_luau = format!("{leaf}: {},", engine_slot_ref_luau(entry));
        assert!(
            luau.contains(&expected_luau),
            "luau GameStateRefs missing catalog leaf `{}` as `{expected_luau}`",
            entry.sdk_path.join(".")
        );
    }

    for forbidden in [
        "postretro/game-state",
        "declare const gameState",
        "declare gameState",
        "export const gameState",
        "declare const playerState",
        "declare playerState",
        "export const playerState",
        "ReadonlyStateValue",
        "WritableStateValue",
        "storeHandle",
    ] {
        for line in ts.lines() {
            if line.trim_start().starts_with("//") || line.trim_start().starts_with("*") {
                continue;
            }
            assert!(
                !line.contains(forbidden),
                "ts must not declare legacy game-state surface `{forbidden}`; offending line: {line}"
            );
        }
        for line in luau.lines() {
            if line.trim_start().starts_with("--") {
                continue;
            }
            assert!(
                !line.contains(forbidden),
                "luau must not declare legacy game-state surface `{forbidden}`; offending line: {line}"
            );
        }
    }
}

#[test]
fn configure_command_takes_the_closed_command_set_in_both_sdks() {
    // The Luau gain of the builder is its typed signature: an author's editor
    // checks the command ID against `CommandId`, as TypeScript does.
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    assert!(
        generate_luau(&r).contains(
            "declare function configureCommand(command: CommandId, settings: ModInputCommandSettings?): ModInputCommand"
        )
    );
    assert!(generate_typescript(&r).contains(
        "export function configureCommand(command: CommandId, settings?: ModInputCommandSettings & { command?: never }): ModInputCommand;"
    ));
}
