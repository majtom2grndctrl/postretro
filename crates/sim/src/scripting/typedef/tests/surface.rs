use super::*;

// Regression: stripping UI globals removed the display-mode declaration used
// by the generated module's typeof, leaving its closed operation type unresolved.
#[test]
fn display_mode_typedefs_preserve_closed_operations_without_bare_global_references() {
    use postretro_ui::actions::{DisplayModeAction, parse_display_mode_action};

    let registry = mini_registry();
    let ts = generate_typescript(&registry);
    let luau = generate_luau(&registry);
    let sdk = include_str!("../../../../../../sdk/lib/ui/reactions.luau");
    let alias_prefix = "export type DisplayModeOperation = ";
    let sdk_alias = sdk
        .lines()
        .find(|line| line.starts_with(alias_prefix))
        .expect("runtime SDK declares its display-mode operation vocabulary");
    let expected_ops = [
        DisplayModeAction::Next,
        DisplayModeAction::Previous,
        DisplayModeAction::Apply,
        DisplayModeAction::Keep,
        DisplayModeAction::Revert,
    ]
    .map(|action| {
        // Exhaustiveness makes a new Rust action require an SDK contract review.
        let op = match action {
            DisplayModeAction::Next => "next",
            DisplayModeAction::Previous => "previous",
            DisplayModeAction::Apply => "apply",
            DisplayModeAction::Keep => "keep",
            DisplayModeAction::Revert => "revert",
        };
        assert_eq!(action.op(), op);
        assert_eq!(
            parse_display_mode_action(&format!("ui.displayMode.{op}")),
            Some(action)
        );
        format!("\"{op}\"")
    });
    assert_eq!(
        sdk_alias.strip_prefix(alias_prefix).unwrap(),
        expected_ops.join(" | "),
        "runtime SDK operations must match the Rust action vocabulary"
    );

    for output in [&ts, &luau] {
        let aliases: Vec<_> = output
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with(alias_prefix))
            .collect();
        assert_eq!(aliases.len(), 1, "operation alias must be declared once");
        assert_eq!(
            aliases[0].trim_end_matches(';'),
            sdk_alias,
            "generated operations must match the runtime SDK's closed vocabulary"
        );
    }

    assert!(
        luau.contains("displayModeAction: (op: DisplayModeOperation) -> string,"),
        "the Luau module member must reference the surviving operation alias directly"
    );
    assert!(
        !luau.contains("typeof(displayModeAction)")
            && !luau.contains("declare function displayModeAction("),
        "the Luau UI helper must not depend on or expose a bare global"
    );
    assert!(
        ts_module_block(&ts, "postretro/ui").contains(
            "export function displayModeAction<O extends DisplayModeOperation>(op: O): `ui.displayMode.${O}`;"
        ),
        "TypeScript must preserve the selected operation in the action wire type"
    );
}

/// `defineReaction` (M13 G1a) widens to accept an optional `name`: both the
/// `(body)` overload (deterministic auto-id) and the `(name, body)` overload
/// surface in the root TypeScript output, and the Luau UI module prop types
/// (`ButtonProps.onPress`, crossing `fire`) accept a typed handle or a bare
/// string. The wire form (`onPress: string`) is unchanged.
#[test]
fn reaction_handle_authoring_types_widen_in_both_outputs() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    // The name-optional `(body)` overload is present alongside `(name, body)`.
    // Eight authoring shapes (data, crossing, trigger-event, teleport-event,
    // seam-event, item-event, emitter and player-event tracer), each with and
    // without an explicit name.
    assert_eq!(
        ts.matches("export function defineReaction").count(),
        16,
        "ts must declare data and all dispatch-scope tracer defineReaction overloads"
    );
    assert!(
        ts.contains("export type EmitterParams = Readonly<{ emitter: EmitterTarget }>")
            && ts.contains("tracer: (params: EmitterParams)")
            && ts.contains("export function playSound<O extends PlaySoundOptions = {}>(sound: string, options?: O)"),
        "ts must expose the emitter dispatch scope and playSound options:\n{ts}"
    );
    assert!(
        luau.contains("export type EmitterParams = { emitter: EmitterTarget }")
            && luau.contains("(tracer: (EmitterParams) ->")
            && luau.contains("export type PlaySoundOptions = { bus: string?, at: EmitterTarget?, audience: PresentationAudience? }"),
        "luau must expose the emitter dispatch scope and playSound options:\n{luau}"
    );
    assert!(
        ts.contains("levels?: string[]")
            && ts.contains("export function scopeReactions<S>(")
            && ts.contains("list: Reaction<S>[]")
            && ts.contains("export type Reaction<S = {}>")
            && ts.contains("readonly [reactionScopeBrand]?: (scope: S) => void")
            && ts.contains("export type CrossingParams = Readonly<{ rising: RuntimeRead }>")
            && ts.contains("tracer: (params: CrossingParams)"),
        "ts must expose reaction levels and scopeReactions:\n{ts}"
    );
    assert!(
        ts.contains(
            "export type CrossingDescriptor = ThresholdCrossingDescriptor | PredicateCrossingDescriptor;"
        ) && ts.matches("fire: string[];\n    levels?: string[];").count() == 2,
        "ts must expose reaction-handle crossing fires and levels on both discriminated crossing forms:\n{ts}"
    );
    assert!(
        luau.contains("levels: {string}?")
            && luau.contains("declare function scopeReactions<S>(tags: {string}, list: {Reaction<S>}): {Reaction<S>}")
            && luau.contains("scopeReactions: typeof(scopeReactions),"),
        "luau must expose reaction levels and scopeReactions:\n{luau}"
    );
    assert!(
        luau.contains(
            "export type CrossingDescriptor = ThresholdCrossingDescriptor | PredicateCrossingDescriptor"
        ) && luau.matches("fire: {string},\n  levels: {string}?,").count() == 2,
        "luau must expose reaction-handle crossing fires and levels on both discriminated crossing forms:\n{luau}"
    );
    // Widened reaction-reference props still appear in the Luau UI module
    // prop types. TypeScript root no longer exposes UI prop types in Task 1.
    assert!(
        luau.contains("onPress: ReactionHandleRef | Transaction | PlayerRequest | string"),
        "luau ButtonProps.onPress must accept a reaction's handle, what a press asks for, or a string"
    );
    assert!(
        luau.contains("fire: {Reaction<any> | string}"),
        "luau onStateCrossing.fire must accept handles or strings"
    );
}

#[test]
fn root_type_outputs_do_not_expose_ui_authoring_helpers() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);
    let ts_root = ts_module_block(&ts, "postretro");

    const UI_FUNCTIONS: &[&str] = &[
        "Text",
        "Panel",
        "Image",
        "Spacer",
        "Button",
        "Slider",
        "Bar",
        "Ring",
        "Announce",
        "VStack",
        "HStack",
        "Grid",
        "Tree",
        "defineUiTree",
        "bindState",
        "stateEquals",
        "stateCompare",
        "createLocalState",
        "Switch",
        "forEach",
        "defineTheme",
        "onStateCrossing",
        "playSound",
        "rumble",
        "flashScreen",
        "vignette",
        "screenShake",
        "showDialog",
        "openMenu",
        "closeDialog",
        "loadLevel",
        "restartLevel",
        "returnToFrontend",
        "leaveSession",
        "endSession",
        "setSentiment",
        "adjustSentiment",
        "openTextEntry",
        "appendText",
        "backspaceText",
        "clearText",
    ];
    for f in UI_FUNCTIONS {
        assert!(
            !ts_root.contains(&format!("export function {f}(")),
            "root TS d.ts must not expose UI helper `{f}`"
        );
        assert!(
            !luau.contains(&format!("declare function {f}(")),
            "Luau d.luau must not expose UI bare global `{f}`"
        );
    }
    assert!(
        !ts_root.contains("export const ui:")
            && !luau.contains("declare ui:")
            && !luau.contains("declare bindState:"),
        "root outputs must not expose UI state helper globals"
    );
    assert!(
        !ts_root.contains("export const KEYBOARD_TREE")
            && !ts_root.contains("export const CLOSE_DIALOG_ACTION")
            && !luau.contains("declare KEYBOARD_TREE")
            && !luau.contains("declare CLOSE_DIALOG_ACTION"),
        "root outputs must not expose UI reaction constants"
    );
    assert!(
        ts_root
            .contains("export type WidgetDescriptor = { kind: string; [field: string]: unknown };")
            && ts_root.contains("export type AnchoredTreeDescriptor = {")
            && luau.contains("export type WidgetDescriptor = { [string]: any }")
            && luau.contains("export type AnchoredTreeDescriptor ="),
        "manifest UI wire types must remain available for ModUiTree declarations"
    );
    assert!(
        !ts_root.contains("export function setState("),
        "ts must not expose raw-string setState as an author-facing helper"
    );
    assert!(
        !luau.contains("declare function setState("),
        "luau must not expose raw-string setState as an author-facing helper"
    );
    assert!(
        !ts.contains("storeHandle"),
        "ts must not expose storeHandle"
    );
    assert!(
        !luau.contains("storeHandle"),
        "luau must not expose storeHandle"
    );

    assert!(luau.contains("export type PostretroUiModule = {"));
}

#[test]
fn luau_virtual_module_types_and_require_overloads_are_generated() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_scripting_core::luau_prelude::{
        POSTRETRO_ROOT_MODULE_EXPORTS, POSTRETRO_UI_MODULE_EXPORTS,
    };

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let luau = generate_luau(&r);

    assert!(
        luau.contains("export type PostretroUiModule = {")
            && luau.contains("export type PostretroModule = {")
            && luau.contains(
                "export type ColorToken = { __postretroToken: \"color\", token: string }"
            )
            && luau
                .contains("export type FontToken = { __postretroToken: \"font\", token: string }")
            && luau.contains(
                "export type SpacingToken = { __postretroToken: \"spacing\", token: string }"
            )
            && luau.contains(
                "export type DesignTokenTree<Token> = Token & { [string]: DesignTokenTree<Token> }"
            )
            && luau.contains("color: DesignTokenTree<ColorToken>,")
            && luau.contains("export type WidgetColor = {number} | ColorToken")
            && luau.contains("export type WidgetSpacing = number | SpacingToken")
            && luau.contains(
                "export type RingBindProp = (ComputedRef<number> | LocalBindRef) & { tween: NumberTween? }"
            )
            && luau.contains("font: FontToken?"),
        "luau output missing virtual module aliases:\n{luau}"
    );
    assert!(
        luau.contains("declare require: ((path: \"postretro\") -> PostretroModule)")
            && luau.contains("& ((path: \"postretro/ui\") -> PostretroUiModule)")
            && luau.contains("& ((path: string) -> any)"),
        "luau output missing literal require overloads with string fallback:\n{luau}"
    );

    // `PostretroUiModule.accessibilityAction` (virtual_module.luau) references
    // these two aliases. They must survive `luau_public_sdk_lib_block`'s strip
    // range, which removes the bare-global UI section of sdk_lib.luau — a
    // regression here means the generated postretro.d.luau references an
    // undeclared type name.
    assert!(
        luau.contains("export type AccessibilityToggleField =")
            && luau.contains("export type AccessibilityNumericField ="),
        "luau output must declare AccessibilityToggleField and AccessibilityNumericField (used by PostretroUiModule.accessibilityAction):\n{luau}"
    );

    let root_module = luau
        .split_once("export type PostretroModule = {\n")
        .and_then(|(_, rest)| rest.split_once("\n}\n\ndeclare require:"))
        .map(|(block, _)| block)
        .expect("Luau output must contain a complete PostretroModule declaration");
    let actual_root_exports = root_module
        .lines()
        .filter_map(|line| {
            line.strip_prefix("  ")
                .and_then(|field| field.split_once(": "))
                .and_then(|(name, _)| {
                    name.bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                        .then_some(name)
                })
        })
        .collect::<std::collections::BTreeSet<_>>();
    let expected_root_exports = POSTRETRO_ROOT_MODULE_EXPORTS
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        actual_root_exports, expected_root_exports,
        "PostretroModule fields must match the runtime root-module export inventory"
    );

    for export in POSTRETRO_UI_MODULE_EXPORTS {
        assert!(
            luau.contains(&format!("{export}:")),
            "PostretroUiModule missing UI export `{export}`"
        );
    }
}

#[test]
fn typescript_ui_module_declaration_is_generated() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let ui_module = ts_module_block(&ts, "postretro/ui");
    let root_module = ts_module_block(&ts, "postretro");

    assert!(
        ui_module.contains("export function Text(props: TextProps): WidgetDescriptor;")
            && ui_module.contains(
                "export type RingBindProp = ((ComputedRef<number> & { local?: never; format?: never }) | LocalBindRef) & { tween?: NumberTween };"
            )
            && ui_module.contains(
                "export type RingRadiusRange = { inputMax: number; min: number; max: number };"
            )
            && ui_module.contains(
                "export type RingProps = { diameter: number; radius: number | RingBindProp; radiusRange?: RingRadiusRange;"
            )
            && ui_module.contains("export function Ring(props: RingProps): WidgetDescriptor;")
            && ui_module.contains("export function defineTheme<const T extends ThemeDefinition>")
            && ui_module
                .contains("export function getDesignTokens<const T extends ThemeDefinition>")
            && ui_module.contains("export function createLocalState")
            && ui_module.contains("export const ui:")
            && ui_module
                .contains("export function showDialog<O extends PresentationOptions = {}>(")
            && ui_module.contains("export function openMenu<O extends PresentationOptions = {}>(")
            && ui_module.contains("export function returnToFrontend(): SystemReactionStep;")
            && ui_module.contains("export function leaveSession(): SystemReactionStep;")
            && ui_module.contains("export function endSession(): SystemReactionStep;")
            && ui_module.contains("export function getGameState(): GameStateRefs;")
            && ui_module.contains(
                "export type ThemeToken<Category extends \"color\" | \"font\" | \"fontWeight\" | \"spacing\" | \"textShadow\">"
            )
            && ui_module.contains("export type ColorToken = ThemeToken<\"color\">;")
            && ui_module.contains("export type FontToken = ThemeToken<\"font\">;")
            && ui_module.contains("export type SpacingToken = ThemeToken<\"spacing\">;")
            && ui_module.contains(
                "export type WidgetColor = [number, number, number, number] | ColorToken;"
            )
            && ui_module.contains("export type WidgetSpacing = number | SpacingToken;")
            && ui_module.contains("font?: FontToken;"),
        "TypeScript `postretro/ui` module missing UI authoring surface:\n{ui_module}"
    );
    assert!(
        !root_module.contains("export function Text(props: TextProps): WidgetDescriptor;")
            && !root_module.contains("export function defineTheme("),
        "root TypeScript module leaked UI authoring helpers:\n{root_module}"
    );
}

// `setGhostAudio` is declared by `postretro/audio` in both outputs, with
// a literal Luau `require` overload, and never on the root module.
#[test]
fn set_ghost_audio_is_declared_on_postretro_audio_and_not_the_root_module() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_scripting_core::luau_prelude::POSTRETRO_AUDIO_MODULE_EXPORTS;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    let audio_module = ts_module_block(&ts, "postretro/audio");
    for export in POSTRETRO_AUDIO_MODULE_EXPORTS {
        assert!(
            audio_module.contains(&format!("export function {export}(")),
            "TypeScript `postretro/audio` missing `{export}`:\n{audio_module}"
        );
        assert!(
            luau.contains(&format!("  {export}: ")),
            "PostretroAudioModule missing `{export}`"
        );
    }
    assert!(
        audio_module.contains(
            "export function setGhostAudio(fields: GhostAudioFields): SystemReactionStep;"
        )
    );
    for module in ["postretro", "postretro/ui"] {
        assert!(
            !ts_module_block(&ts, module).contains("setGhostAudio"),
            "`{module}` must not declare setGhostAudio"
        );
    }
    assert!(
        luau.contains("& ((path: \"postretro/audio\") -> PostretroAudioModule)"),
        "Luau require overload for postretro/audio missing"
    );
    assert!(
        !luau.contains("declare function setGhostAudio"),
        "setGhostAudio is never a bare Luau global"
    );
    let root_module = luau
        .split_once("export type PostretroModule = {\n")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map(|(block, _)| block)
        .expect("PostretroModule declaration");
    assert!(!root_module.contains("setGhostAudio"));
}

// Every `postretro/sky` export is declared by that module in both outputs, with
// a literal Luau `require` overload.
#[test]
fn sky_names_are_declared_on_postretro_sky_with_a_require_overload() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_scripting_core::luau_prelude::POSTRETRO_SKY_MODULE_EXPORTS;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    let sky_module = ts_module_block(&ts, "postretro/sky");
    let luau_sky = luau
        .split_once("export type PostretroSkyModule = {\n")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map(|(block, _)| block)
        .expect("PostretroSkyModule declaration");
    for export in POSTRETRO_SKY_MODULE_EXPORTS {
        assert!(
            sky_module.contains(&format!("export function {export}("))
                || sky_module.contains(&format!("export function {export}<")),
            "TypeScript `postretro/sky` missing `{export}`:\n{sky_module}"
        );
        assert!(
            luau_sky.contains(&format!("  {export}: ")),
            "PostretroSkyModule missing `{export}`"
        );
    }
    assert!(
        luau.contains("& ((path: \"postretro/sky\") -> PostretroSkyModule)"),
        "Luau require overload for postretro/sky missing"
    );
}

// The allegiance names are declared by `postretro/combat` in both
// outputs, with a literal Luau `require` overload, and nowhere else: not on
// the root or UI module and not as Luau bare globals.
#[test]
fn allegiance_names_are_declared_on_postretro_combat_only() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_scripting_core::luau_prelude::POSTRETRO_COMBAT_MODULE_EXPORTS;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    let combat_module = ts_module_block(&ts, "postretro/combat");
    let luau_combat = luau
        .split_once("export type PostretroCombatModule = {\n")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map(|(block, _)| block)
        .expect("PostretroCombatModule declaration");
    let luau_root = luau
        .split_once("export type PostretroModule = {\n")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map(|(block, _)| block)
        .expect("PostretroModule declaration");
    for export in POSTRETRO_COMBAT_MODULE_EXPORTS {
        assert!(
            combat_module.contains(&format!("export function {export}("))
                || combat_module.contains(&format!("export const {export}: ")),
            "TypeScript `postretro/combat` missing `{export}`:\n{combat_module}"
        );
        assert!(
            luau_combat.contains(&format!("  {export}: ")),
            "PostretroCombatModule missing `{export}`"
        );
        for module in ["postretro", "postretro/ui", "postretro/audio"] {
            let block = ts_module_block(&ts, module);
            assert!(
                !block.contains(&format!("function {export}("))
                    && !block.contains(&format!("const {export}: ")),
                "`{module}` must not declare `{export}`"
            );
        }
        assert!(
            !luau_root.contains(&format!("  {export}: ")),
            "PostretroModule must not carry `{export}`"
        );
        assert!(
            !luau.contains(&format!("declare function {export}("))
                && !luau.contains(&format!("declare {export}: ")),
            "`{export}` is never a bare Luau global"
        );
    }
    assert!(combat_module.contains("export const playerFaction: \"@postretro.player\";"));
    assert!(combat_module.contains(
        "export function setFriendlyFire(from: string, to: string, values: FriendlyFireRow): SystemReactionStep;"
    ));
    assert!(
        luau.contains("& ((path: \"postretro/combat\") -> PostretroCombatModule)"),
        "Luau require overload for postretro/combat missing"
    );
}

/// The runtime-value vocabulary (scripting.md §11) is a closed union: every
/// opcode tag must be typed in both `.d.ts` and `.d.luau` so an author
/// cannot name an op outside it. Asserts each tag appears in both outputs
/// generated through the same path the `gen-script-types` bin uses. The
/// author surface is `RuntimeValue`; the wire `op` tags are unchanged.
#[test]
fn runtime_opcode_vocabulary_appears_in_both_type_outputs() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    // The closed opcode set, matching `IrNode`'s snake_case wire tags.
    // Assertions are anchored on the discriminant field form, not a bare
    // quoted string, so they can only pass when the opcode appears as the
    // `op` field value in the emitted union variant:
    //   TS:   `op: "const";`  (semicolon-separated struct field)
    //   Luau: `op: "const",`  (comma-separated struct field)
    const OPCODES: &[&str] = &[
        "const", "input", "add", "sub", "mul", "div", "clamp", "lerp", "select", "lt", "le", "gt",
        "ge", "eq", "ne", "and", "or", "not",
    ];
    for op in OPCODES {
        let ts_discriminant = format!("op: \"{op}\";");
        let luau_discriminant = format!("op: \"{op}\",");
        assert!(
            ts.contains(&ts_discriminant),
            "ts d.ts missing runtime opcode discriminant `{ts_discriminant}`"
        );
        assert!(
            luau.contains(&luau_discriminant),
            "luau d.luau missing runtime opcode discriminant `{luau_discriminant}`"
        );
    }

    // The union alias itself must surface so the closure is nameable.
    assert!(
        ts.contains("export type RuntimeValue ="),
        "ts missing RuntimeValue union"
    );
    assert!(
        luau.contains("export type RuntimeValue ="),
        "luau missing RuntimeValue union"
    );
}

/// The reaction-side IR adopter must be discoverable from the generated SDK
/// declarations, not just accepted by the untyped SDK builders. The threshold
/// and predicate crossing variants have mutually exclusive wire discriminants:
/// `slot` versus `predicate`.
#[test]
fn ir_valued_state_reactions_are_emitted_in_both_sdk_surfaces() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let ts = generate_typescript(&registry);
    let luau = generate_luau(&registry);
    let ts_ui = ts_module_block(&ts, "postretro/ui");

    assert!(
        ts.contains("export function updateState<T>(ref: Ref<T>, value: T | RuntimeValue | NumberRef | BoolRef): SystemReactionStep;")
            && ts.contains("export function onStateCrossing(predicate: RuntimeValue | BoolRef, fire: (Reaction<{}> | Reaction<CrossingParams> | string)[], options?: CrossingOptions): CrossingDescriptor;")
            && ts.contains("export type PredicateCrossingDescriptor = {")
            && ts.contains("predicate: RuntimeValue;")
            && ts.contains("slot?: never;"),
        "TypeScript typedefs must expose IR-valued state writes and predicate crossings:\n{ts}"
    );
    // `postretro/ui` names `RuntimeValue` in the predicate overload. Verify
    // its declaration imports that root-module type so the generated module is
    // consumable, not merely textually present in the combined file.
    assert!(
        ts_ui.contains("    RuntimeValue,")
            && ts_ui.contains("onStateCrossing(predicate: RuntimeValue"),
        "TypeScript postretro/ui declaration must import RuntimeValue before using it:\n{ts_ui}"
    );
    assert!(
        luau.contains("declare function updateState<T>(ref: Ref<T>, value: T | RuntimeValue | NumberRef | BoolRef): SystemReactionStep")
            && luau.contains("& ((predicate: RuntimeValue | BoolRef, fire: {Reaction<any> | string}, options: CrossingOptions?) -> CrossingDescriptor)")
            && luau.contains("export type PredicateCrossingDescriptor = {")
            && luau.contains("predicate: RuntimeValue,")
            && luau.contains("slot: nil?,")
            && luau.contains("export type ThresholdCrossingDescriptor = {")
            && luau.contains("} & (\n  { below: number, above: nil? }\n  | { below: nil?, above: number }\n)"),
        "Luau typedefs must expose IR-valued state writes and predicate crossings:\n{luau}"
    );
}

/// `updateState` writes game store slots, so it is a core `postretro` export
/// in both runtimes and `postretro/ui` does not export it: a TypeScript
/// `import { updateState } from "postretro/ui"` fails to type-check, and the
/// Luau UI module type has no such field.
#[test]
fn update_state_is_a_core_export_and_absent_from_the_ui_module() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_scripting_core::luau_prelude::{
        POSTRETRO_ROOT_MODULE_EXPORTS, POSTRETRO_UI_MODULE_EXPORTS,
    };

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let ts = generate_typescript(&registry);
    let luau = generate_luau(&registry);

    assert!(
        ts_module_block(&ts, "postretro").contains("export function updateState<T>("),
        "root `postretro` TS module must export updateState"
    );
    assert!(
        !ts_module_block(&ts, "postretro/ui").contains("updateState"),
        "`postretro/ui` TS module must not export updateState"
    );

    let luau_block = |marker: &str| -> &str {
        luau.split_once(marker)
            .and_then(|(_, rest)| rest.split_once("\n}\n"))
            .map(|(block, _)| block)
            .unwrap_or_else(|| panic!("Luau output must contain `{marker}`"))
    };
    assert!(
        luau_block("export type PostretroModule = {\n")
            .contains("  updateState: typeof(updateState),"),
        "Luau PostretroModule must carry updateState"
    );
    assert!(
        !luau_block("export type PostretroUiModule = {\n").contains("updateState"),
        "Luau PostretroUiModule must not carry updateState"
    );

    assert!(POSTRETRO_ROOT_MODULE_EXPORTS.contains(&"updateState"));
    assert!(!POSTRETRO_UI_MODULE_EXPORTS.contains(&"updateState"));
}

/// `WidgetAnchor` in both typedef outputs must enumerate EXACTLY the variants
/// of `postretro_ui::layout::Anchor` — no more, no less.
///
/// The expected union is DERIVED from `Anchor::ALL`/`Anchor::wire()` (the
/// single source of truth), not a hand-copied list. `wire()` is an
/// exhaustive `match` with no catch-all arm, so adding a variant to `Anchor`
/// is a compile error until its wire string is defined; the new variant then
/// joins `ALL` and this test fails unless the emitted `WidgetAnchor` union is
/// updated to match. `parse_anchor` in `data_descriptors.rs` maps the same
/// wire strings back to variants.
#[test]
fn widget_anchor_typedef_matches_layout_anchor_variants() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_ui::layout::Anchor;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    // Derive the expected union body straight from the enum's source of truth.
    // `Anchor::ALL` enumerates the variants; `wire()` is the exhaustive
    // variant→camelCase map that `parse_anchor` and serde also honor.
    let expected_union_body: String = Anchor::ALL
        .iter()
        .map(|a| format!("\"{}\"", a.wire()))
        .collect::<Vec<_>>()
        .join(" | ");

    // Assert each derived variant appears in both outputs.
    for anchor in Anchor::ALL {
        let wire = anchor.wire();
        assert!(
            ts.contains(&format!("\"{wire}\"")),
            "ts d.ts WidgetAnchor union missing anchor variant \"{wire}\""
        );
        assert!(
            luau.contains(&format!("\"{wire}\"")),
            "luau d.luau WidgetAnchor union missing anchor variant \"{wire}\""
        );
    }

    // Assert the union contains no extras by matching the full type alias line.
    // TS terminates with a semicolon; Luau omits it.
    let ts_union_line = format!("export type WidgetAnchor = {expected_union_body};");
    let luau_union_line = format!("export type WidgetAnchor = {expected_union_body}");
    assert!(
        ts.contains(&ts_union_line),
        "ts d.ts WidgetAnchor union does not exactly match `Anchor::ALL`/`wire()`.\n\
         Expected line: {ts_union_line}"
    );
    assert!(
        luau.contains(&luau_union_line),
        "luau d.luau WidgetAnchor union does not exactly match `Anchor::ALL`/`wire()`.\n\
         Expected line: {luau_union_line}"
    );
}

/// The generated `LightKind` union in both SDK files is exactly the runtime
/// enum's serde spelling, every variant once. Variants are walked by an
/// exhaustive successor match, so a new `LightKind` fails to compile here
/// until the walk and the registered enum both carry it.
#[test]
fn light_kind_typedef_matches_the_component_enum() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::components::light::LightKind;
    use postretro_entities::ctx::ScriptCtx;

    fn next(kind: LightKind) -> Option<LightKind> {
        match kind {
            LightKind::Point => Some(LightKind::Spot),
            LightKind::Spot => Some(LightKind::Directional),
            LightKind::Directional => Some(LightKind::Area),
            LightKind::Area => None,
        }
    }
    let expected: Vec<String> = std::iter::successors(Some(LightKind::Point), |kind| next(*kind))
        .map(|kind| {
            serde_json::to_value(kind)
                .unwrap()
                .as_str()
                .expect("a unit variant serializes as its name")
                .to_owned()
        })
        .collect();

    /// The quoted members of the `export type LightKind =` alias, which may
    /// span lines with doc comments between members.
    fn members(output: &str) -> Vec<String> {
        let start = output
            .find("export type LightKind =")
            .expect("LightKind alias emitted");
        let rest = &output[start + "export type LightKind =".len()..];
        let mut found = Vec::new();
        for line in rest.lines() {
            let line = line.trim();
            if line.starts_with("/**") || line.starts_with("---") {
                continue;
            }
            if !found.is_empty() && !line.starts_with('|') && !line.starts_with('"') {
                break;
            }
            found.extend(
                line.split('"')
                    .skip(1)
                    .step_by(2)
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            );
            if line.ends_with(';') {
                break;
            }
        }
        found
    }

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    assert_eq!(members(&generate_typescript(&r)), expected, "TS LightKind");
    assert_eq!(members(&generate_luau(&r)), expected, "Luau LightKind");
}

/// M13 G2 Task 5: the emitted typedefs must NARROW props per widget kind, so
/// an author wiring the wrong prop to the wrong widget gets a compile error
/// in their editor (the no-`tsc`-CI contract — the committed `.d.ts`/`.d.luau`
/// IS the type-safety surface.
///
/// This test guards the narrowing at the typedef-block level: it asserts that
/// `content` lives ONLY on the `Text` prop type (so `Button({ content })` is a
/// type error — `ButtonProps`/`SliderProps` carry no `content`), that the
/// passive `Bar` prop type requires no accessible name (no `label`/`labelledBy`
/// XOR appended), and that the interactive `Button`/`Slider` prop types DO
/// carry the name XOR.
#[test]
fn luau_widget_props_narrow_per_kind() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let luau = generate_luau(&r);

    // `content` is a Text-only prop. The TextProps type declares it; the
    // Button/Slider/Bar prop types must NOT — that absence is exactly what
    // makes `Button({ content: "x" })` a type error (an unknown-prop excess).
    assert!(
        luau.contains("export type TextProps = { content: LocalizedText"),
        "luau TextProps must carry `content`"
    );
    // The interactive + passive widget prop types must be content-free.
    for props in ["ButtonProps", "SliderProps", "BarProps"] {
        let luau_line = extract_decl_line(&luau, &format!("export type {props} = "));
        assert!(
            !luau_line.contains("content"),
            "luau {props} must NOT carry a `content` prop (Text-only), got: {luau_line}"
        );
    }

    // A passive widget (`Bar`) needs no accessible name — its prop type ends
    // at the plain object, with no `label`/`labelledBy` name-XOR appended.
    let bar_luau = extract_decl_line(&luau, "export type BarProps = ");
    assert!(
        !bar_luau.contains("label") && !bar_luau.contains("labelledBy"),
        "luau BarProps must require no name, got: {bar_luau}"
    );

    // The interactive widgets DO carry the `label` xor `labelledBy` name
    // requirement (the union tail).
    for props in ["ButtonProps", "SliderProps"] {
        let luau_line = extract_decl_line(&luau, &format!("export type {props} = "));
        assert!(
            luau_line.contains("({ label: LocalizedText } | { labelledBy: string })"),
            "luau {props} must carry the label-xor-labelledBy union, got: {luau_line}"
        );
    }

    // `Image` narrows to `label` xor `decorative: true` (the alt-vs-decorative
    // contract): neither/both is a type error.
    let img_luau = extract_decl_line(&luau, "export type ImageProps = ");
    assert!(
        img_luau.contains("({ label: string } | { decorative: true })"),
        "luau ImageProps must narrow label xor decorative, got: {img_luau}"
    );
}

/// State equality uses `stateEquals(ref, value)` for authoritative refs, while
/// presentation-local cells keep their existing `LocalStateHandle.is(value)`.
#[test]
fn luau_predicate_helpers_are_typed_to_the_value_type() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let luau = generate_luau(&r);

    assert!(
        luau.contains("stateEquals: <T>(ref: ComputedRef<T>, value: T) -> Predicate,"),
        "luau stateEquals declaration must type the comparand to the ref value type"
    );
    assert!(
        luau.contains("is: (self: LocalStateHandle<T>, value: T) -> Predicate,"),
        "luau LocalStateHandle:is must be typed `(self, value: T) -> Predicate`"
    );
}

#[test]
fn luau_mod_manifest_input_preserves_manifest_fields_and_only_widens_stores() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use std::collections::BTreeMap;

    fn object_fields(output: &str, type_name: &str) -> BTreeMap<String, String> {
        let header = format!("export type {type_name} = {{");
        let mut lines = output.lines().skip_while(|line| line.trim() != header);
        assert_eq!(
            lines.next().map(str::trim),
            Some(header.as_str()),
            "missing Luau object type `{type_name}`"
        );

        lines
            .take_while(|line| line.trim() != "}")
            .filter_map(|line| {
                let line = line.trim().strip_suffix(',')?;
                let (name, value_type) = line.split_once(": ")?;
                Some((name.to_string(), value_type.to_string()))
            })
            .collect()
    }

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let luau = generate_luau(&registry);
    let mut manifest = object_fields(&luau, "ModManifest");
    let mut input = object_fields(&luau, "ModManifestInput");

    assert_eq!(
        manifest.remove("stores"),
        Some("{StoreDeclaration}?".into())
    );
    assert_eq!(
        input.remove("stores"),
        Some("{StoreDeclaration | StoreDefinition}?".into()),
        "ModManifestInput must widen only the stores element type"
    );
    assert_eq!(
        input, manifest,
        "ModManifestInput must mirror every non-store ModManifest field"
    );
    for required_identity in ["name", "id", "version"] {
        assert_eq!(
            input.get(required_identity).map(String::as_str),
            Some("string"),
            "ModManifestInput must require `{required_identity}` so a stores-only table is invalid"
        );
    }
}

#[test]
fn impact_policy_surface_uses_author_ids_and_closed_effect_union() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let ts = generate_typescript(&registry);
    let luau = generate_luau(&registry);

    assert!(
        ts.contains(
            "export function defineImpactEvent(\n    filter: ImpactEventFilter,\n    build: (impact: Impact) => readonly EffectOrGroup[],"
        ) && ts.contains(
            "export function defineImpactEvent(\n    id: string,\n    filter: ImpactEventFilter,\n    build: (impact: Impact) => readonly EffectOrGroup[],"
        ),
        "TypeScript defineImpactEvent must expose both binding-sugar and explicit-id arities"
    );
    assert!(
        luau.contains("declare function defineImpactEvent(id: string,"),
        "Luau defineImpactEvent must require an author id"
    );
    // Luau uses an SDK-internal lowering capability to keep builder results opaque.
    assert!(
        ts.contains("export interface Effect { readonly [effectBrand]: true; }")
            && luau.contains("export type Effect = (ImpactEffectCapability) -> ImpactEffectWire")
            && !luau.contains("__impactEffectBrand"),
        "impact Effect must be an opaque SDK-lowered builder result"
    );
    assert!(
        ts.contains("export type ImpactEventOverrideFilter = { tag: string;")
            && luau.contains("export type ImpactEventOverrideFilter = { tag: string,"),
        "impact overrides must require an additional tag in both SDKs"
    );
    assert!(
        !ts.contains("slot.add")
            && !luau.contains("slot.add")
            && !ts.contains("NumberSlot")
            && !luau.contains("NumberSlot")
            && !ts.contains("function slot(")
            && !luau.contains("function slot("),
        "the retired slot.add/NumberSlot authoring surface must not return in either SDK"
    );

    let effect_builders = [
        (
            "despawn",
            "despawn(opts?: { afterMs?: number }): Effect;",
            "despawn: (self: TargetHandle, opts: { afterMs: number? }?) -> Effect,",
        ),
        (
            "playAnim",
            "playAnim(clip: string): Effect;",
            "playAnim: (self: TargetHandle, clip: string) -> Effect,",
        ),
        (
            "setHealth",
            "setHealth(value: NumberValue, opts?: { afterMs?: number }): Effect;",
            "setHealth: (self: TargetHandle, value: NumberValue, opts: { afterMs: number? }?) -> Effect,",
        ),
        (
            "target.setLifeState",
            "setLifeState(name: string, opts?: { afterMs?: number }): Effect;",
            "setLifeState: (self: TargetHandle, name: string, opts: { afterMs: number? }?) -> Effect,",
        ),
        (
            "setState",
            "setState(name: string, value: NumberValue): Effect;",
            "setState: (self: TargetHandle, name: string, value: NumberValue) -> Effect,",
        ),
        (
            "target.adjustSentimentToward",
            "adjustSentimentToward(toward: TargetHandle | SourceHandle, delta: NumberValue): Effect;",
            "adjustSentimentToward: (self: TargetHandle, toward: TargetHandle | SourceHandle, delta: NumberValue) -> Effect,",
        ),
        (
            "target.grantHealth",
            "grantHealth(amount: NumberValue): Effect;",
            "grantHealth: (self: TargetHandle, amount: NumberValue) -> Effect,",
        ),
        (
            "target.applyStatus",
            "applyStatus(status: Status): Effect;",
            "applyStatus: (self: TargetHandle, status: Status) -> Effect,",
        ),
        (
            "target.clearStatus",
            "clearStatus(status: Status): Effect;",
            "clearStatus: (self: TargetHandle, status: Status) -> Effect,",
        ),
        (
            "target.spawnParticles",
            "spawnParticles(effect: ParticlesHandle): Effect;",
            "spawnParticles: (self: TargetHandle, effect: ParticlesHandle) -> Effect,",
        ),
        (
            "grantHealth",
            "grantHealth(amount: NumberValue): Effect;",
            "grantHealth: (self: SourceHandle, amount: NumberValue) -> Effect,",
        ),
        (
            "grantResource",
            "grantResource(resource: Resource, amount: NumberValue): Effect;",
            "grantResource: (self: SourceHandle, resource: Resource, amount: NumberValue) -> Effect,",
        ),
        (
            "takeResource",
            "takeResource(resource: Resource, amount: NumberValue): Effect;",
            "takeResource: (self: SourceHandle, resource: Resource, amount: NumberValue) -> Effect,",
        ),
        (
            "grantLayer",
            "grantLayer(layer: DefenseLayer, amount?: NumberValue): Effect;",
            "grantLayer: (self: SourceHandle, layer: DefenseLayer, amount: NumberValue?) -> Effect,",
        ),
        (
            "source.setLifeState",
            "setLifeState(name: string): Effect;",
            "setLifeState: (self: SourceHandle, name: string) -> Effect,",
        ),
        (
            "source.adjustSentimentToward",
            "adjustSentimentToward(toward: TargetHandle | SourceHandle, delta: NumberValue): Effect;",
            "adjustSentimentToward: (self: SourceHandle, toward: TargetHandle | SourceHandle, delta: NumberValue) -> Effect,",
        ),
        (
            "slot.set",
            "export function set(ref: Ref<number> | OwnerAddressedRef<number>, value: NumberValue): Effect;",
            "declare function set(ref: Ref<number> | OwnerAddressedRef<number>, value: NumberValue): Effect",
        ),
        (
            "slot.update",
            "export function update(ref: Ref<number> | OwnerAddressedRef<number>, build: (cur: NumberRef) => NumberValue): Effect;",
            "declare function update(ref: Ref<number> | OwnerAddressedRef<number>, build: (cur: NumberRef) -> NumberValue): Effect",
        ),
    ];
    for (builder, ts_signature, luau_signature) in effect_builders {
        assert!(
            ts.contains(ts_signature),
            "TypeScript impact Effect is missing `{builder}` builder"
        );
        assert!(
            luau.contains(luau_signature),
            "Luau impact Effect is missing `{builder}` builder"
        );
    }
    assert_eq!(
        ts.matches("): Effect;").count(),
        19,
        "TypeScript must expose exactly the nineteen closed impact-effect builders"
    );
    assert_eq!(
        luau.matches("-> Effect").count(),
        17,
        "Luau must expose exactly the seventeen receiver-method impact-effect builders"
    );
    assert!(ts.contains("inLifeState(name: string): BoolRef;"));
    assert!(luau.contains("inLifeState: (self: TargetHandle, name: string) -> BoolRef,"));
    assert!(luau.contains("inLifeState: (self: SourceHandle, name: string) -> BoolRef,"));
    // TypeScript intentionally keeps the wire union private behind the opaque
    // Effect brand; the SourceHandle signatures above are its public contract.
    for wire in [
        "grantHealth\", target: \"@impact.target",
        "grantHealth\", target: \"@impact.source",
        "grantResource\" | \"takeResource\", target: \"@impact.source",
        "grantLayer\", target: \"@impact.source",
        "adjustSentiment\", target: \"@impact.target\" | \"@impact.source",
        "slot.set\", target: \"@impact.source",
        "setLifeState\", target: \"@impact.source",
    ] {
        assert!(
            luau.contains(wire),
            "Luau impact wire arm `{wire}` is missing"
        );
    }
}

/// The emitted `BrainInputs` shape is a second spelling of `BRAIN_INPUTS`.
///
/// The `brain` guard-input object is a hand-authored SDK prelude helper, not
/// generated output (the plan's "compile-time sync obligation against
/// `BRAIN_INPUTS`") — which means the table and the two emitted type blocks can
/// drift silently. This test is that obligation: it derives the expected field
/// names from `BRAIN_INPUTS` itself, so a brain input added in foundation and
/// forgotten in either typedef template fails here rather than shipping as a
/// guard input authors cannot reach.
#[test]
fn brain_input_typedefs_match_the_foundation_table() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_foundation::{BRAIN_INPUT_PREFIX, BRAIN_INPUTS};

    /// The field names declared in the emitted `BrainInputs` block, in order.
    /// Both emitters open the block with `BrainInputs` and write one field per
    /// line; doc lines (`/**`, `*`, `---`) are skipped and the scan stops at
    /// the closing brace.
    fn field_names(output: &str) -> Vec<String> {
        let mut lines = output
            .lines()
            .skip_while(|line| !line.contains("BrainInputs"));
        assert!(
            lines.next().is_some(),
            "`BrainInputs` block missing from generated output"
        );
        let mut fields = Vec::new();
        for line in lines {
            let line = line.trim();
            if line.starts_with("/**")
                || line.starts_with('*')
                || line.starts_with("---")
                || line.is_empty()
            {
                continue;
            }
            if line.starts_with('}') {
                break;
            }
            // `readonly hasTarget: RuntimeRead;` / `hasTarget: RuntimeRead,`
            let field = line
                .trim_start_matches("readonly ")
                .split(':')
                .next()
                .expect("a field line carries a name");
            fields.push(field.trim().to_string());
        }
        fields
    }

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());

    // `@brain.hasTarget` is authored as `brain.hasTarget`, so the expected
    // field is the table name with its namespace prefix removed.
    let expected: Vec<String> = BRAIN_INPUTS
        .iter()
        .map(|(name, _)| {
            name.strip_prefix(BRAIN_INPUT_PREFIX)
                .unwrap_or_else(|| panic!("`{name}` must carry the `{BRAIN_INPUT_PREFIX}` prefix"))
                .to_string()
        })
        .collect();

    for output in [&generate_typescript(&r), &generate_luau(&r)] {
        assert_eq!(
            field_names(output),
            expected,
            "emitted `BrainInputs` fields do not match `BRAIN_INPUTS`"
        );
    }
}

#[test]
fn candidate_input_typedefs_match_the_foundation_table() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_foundation::{CANDIDATE_INPUT_PREFIX, CANDIDATE_INPUTS};

    fn field_names(output: &str) -> Vec<String> {
        let mut lines = output
            .lines()
            .skip_while(|line| !line.contains("CandidateInputs"));
        assert!(lines.next().is_some(), "`CandidateInputs` block missing");
        let mut fields = Vec::new();
        for line in lines {
            let line = line.trim();
            if line.starts_with("/**")
                || line.starts_with('*')
                || line.starts_with("---")
                || line.is_empty()
            {
                continue;
            }
            if line.starts_with('}') {
                break;
            }
            fields.push(
                line.trim_start_matches("readonly ")
                    .split(':')
                    .next()
                    .expect("candidate field has a name")
                    .trim()
                    .to_string(),
            );
        }
        fields
    }

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let expected: Vec<String> = CANDIDATE_INPUTS
        .iter()
        .map(|(name, _)| {
            name.strip_prefix(CANDIDATE_INPUT_PREFIX)
                .expect("candidate input carries its prefix")
                .to_string()
        })
        .collect();
    for output in [&generate_typescript(&registry), &generate_luau(&registry)] {
        assert_eq!(field_names(output), expected);
    }
}

/// Drift guard for the behavior-graph verb vocabularies. The registry
/// registrations in `scripting/primitives/mod.rs` are a second spelling of the
/// closed vocabularies, so this test derives the expected motion, facing and
/// patrol unions from the enums themselves. `ActionVerb` carries its required attack name as
/// an object, which the registry must preserve as a struct rather than flatten
/// into the old string union.
#[test]
fn behavior_descriptor_typedefs_match_the_foundation_enums() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_foundation::data_descriptors::{
        ActionVerb, FacingPolicy, MotionVerb, PatrolMode,
    };

    fn wire<T: serde::Serialize>(variant: &T) -> String {
        serde_json::to_value(variant)
            .expect("verb serializes")
            .as_str()
            .expect("verb serializes as a wire string")
            .to_string()
    }

    /// The quoted members of the union body emitted for `name`, in order.
    /// Both emitters write one member per line (`| "hold"`, doc lines
    /// interleaved) once any variant carries a doc string; the scan stops at
    /// the first line that is neither.
    fn union_members(output: &str, name: &str) -> Vec<String> {
        let header = format!("export type {name} =");
        let mut lines = output
            .lines()
            .skip_while(|line| !line.trim_start().starts_with(&header));
        assert!(
            lines.next().is_some(),
            "`{name}` union missing from generated output"
        );
        let mut members = Vec::new();
        for line in lines {
            let line = line.trim().trim_start_matches("| ");
            if line.starts_with("/**") || line.starts_with("---") {
                continue;
            }
            let Some(member) = line.strip_prefix('"') else {
                break;
            };
            let Some(member) = member.split('"').next() else {
                break;
            };
            members.push(member.to_string());
        }
        members
    }

    let mut r = PrimitiveRegistry::new();
    register_all(&mut r, ScriptCtx::new());
    let ts = generate_typescript(&r);
    let luau = generate_luau(&r);

    let motion: Vec<String> = MotionVerb::ALL.iter().map(wire).collect();
    let patrol_modes: Vec<String> = PatrolMode::ALL.iter().map(wire).collect();
    let facing: Vec<String> = FacingPolicy::ALL.iter().map(wire).collect();
    for output in [&ts, &luau] {
        assert_eq!(
            union_members(output, "FacingPolicy"),
            facing,
            "emitted `FacingPolicy` union does not match `FacingPolicy::ALL`"
        );
        assert_eq!(
            union_members(output, "MotionVerb"),
            motion,
            "emitted `MotionVerb` union does not match `MotionVerb::ALL`"
        );
        assert!(
            output.contains("export type ActionVerb = {")
                && (output.contains("attack: Attack;") || output.contains("attack: Attack,")),
            "emitted `ActionVerb` must carry its attack handle payload"
        );
        assert!(
            !output.contains("attack: string")
                && !output.contains("attackTurn?: string")
                && !output.contains("attackTurn: string?"),
            "no emitted behavior type takes an attack as a string"
        );
        assert_eq!(
            union_members(output, "PatrolMode"),
            patrol_modes,
            "emitted `PatrolMode` union does not match `PatrolMode::ALL`"
        );
        assert!(output.contains("export type PatrolDescriptor ="));
        assert!(output.contains("points"));
        assert!(output.contains("patrol"));
    }
    assert!(ts.contains("points: ReadonlyArray<readonly [number, number]>;"));
    assert!(luau.contains("points: {{number, number}},"));
    assert!(
        !luau.contains("points: {{number}},"),
        "patrol points must retain their fixed `[x, z]` arity"
    );
    assert!(
        ts.contains("at?: string | readonly string[] }")
            && luau.contains("at: (string | {string})? }"),
        "emitted `ActionVerb` must carry its optional clip events `at`"
    );
    assert!(ts.contains("arc?: readonly [number, number];"));
    assert!(
        luau.contains("arc: {number, number}?,"),
        "a reposition arc must retain its fixed `[min, max]` arity"
    );
    assert_eq!(
        ActionVerb::all(),
        [ActionVerb::attack("attack"), ActionVerb::wield("weapon")],
        "`ActionVerb::all()` must retain its representative named payload"
    );
}

#[test]
fn anonymous_particle_state_is_absent_from_both_sdk_type_surfaces() {
    let mut registry = PrimitiveRegistry::new();
    crate::scripting::typedef::register_all(
        &mut registry,
        postretro_entities::ctx::ScriptCtx::new(),
    );
    for output in [generate_typescript(&registry), generate_luau(&registry)] {
        for forbidden in ["ParticleState", "\"particle_state\"", "\"particle\""] {
            assert!(
                !output.contains(forbidden),
                "removed particle type leaked: {forbidden}"
            );
        }
        assert!(output.contains("\"billboard_emitter\""));
        assert!(output.contains("\"sprite_visual\""));
    }
}

// Both descriptor readers reject a `components.mesh` key, or a weapon-mount
// entry key, outside the accepted lists, so the SDK's declared fields must be
// exactly those lists: a typed field the readers reject breaks content, and an
// accepted key the SDK omits goes untyped.
#[test]
fn mesh_sdk_fields_match_the_keys_the_descriptor_readers_accept() {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;
    use postretro_entities::data_descriptors::{MESH_DESCRIPTOR_KEYS, MOUNT_KEYS};
    use postretro_scripting_core::primitives_registry::TypeShape;
    use std::collections::BTreeSet;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    let sdk_fields = |name: &str| -> BTreeSet<&str> {
        let registered = registry
            .iter_types()
            .find(|registered| registered.name == name)
            .unwrap_or_else(|| panic!("the SDK registers `{name}`"));
        let TypeShape::Struct { fields } = &registered.shape else {
            panic!("`{name}` is a struct type");
        };
        fields
            .iter()
            .map(|field| field.name.trim_end_matches('?'))
            .collect()
    };
    assert_eq!(
        sdk_fields("MeshDescriptor"),
        MESH_DESCRIPTOR_KEYS
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
    );
    // `MountDescriptor` is an alias, so the SDK can say which maps exclude
    // each other; its keys are the object keys written in each language.
    let alias_keys = |text: &str| -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        for (colon, _) in text.match_indices(':') {
            let before = text[..colon].trim_end().trim_end_matches('?');
            let start = before
                .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
                .map_or(0, |index| index + 1);
            let opens_key = before[..start].trim_end().ends_with(['{', ';', ',', '(']);
            if start < before.len() && opens_key {
                keys.insert(before[start..].to_owned());
            }
        }
        keys
    };
    let mount = registry
        .iter_types()
        .find(|registered| registered.name == "MountDescriptor")
        .expect("the SDK registers `MountDescriptor`");
    let TypeShape::Alias { typescript, luau } = &mount.shape else {
        panic!("`MountDescriptor` is an alias type");
    };
    let accepted: BTreeSet<String> = MOUNT_KEYS.iter().map(|key| key.to_string()).collect();
    assert_eq!(alias_keys(typescript), accepted, "TypeScript: {typescript}");
    assert_eq!(alias_keys(luau), accepted, "Luau: {luau}");
}
