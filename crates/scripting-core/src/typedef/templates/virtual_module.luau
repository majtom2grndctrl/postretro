
-- ---------------------------------------------------------------------------
-- Luau SDK virtual modules. Runtime module tables contain values only; these
-- structural aliases describe the read-only engine-owned singletons returned by
-- literal `require` calls. Root `postretro` excludes UI, audio and allegiance
-- authoring APIs; `postretro/audio` holds audio subsystem builders;
-- `postretro/combat` holds factions, sentiment and friendly fire; `postretro/sky`
-- holds sky declarations; `postretro/ui` is typed directly from SDK function
-- signatures instead of bare globals.

--- Accessibility toggles a menu button may cycle.
export type AccessibilityToggleField = "reduceMotion" | "flashLimiter" | "monoAudio"

--- Accessibility numeric fields a mod menu button may step, each within its range ([0, 1], or [1, 3] for `holdTimingScale`).
export type AccessibilityNumericField = "screenShakeScale" | "viewFeelScale" | "masterVolume" | "sfxVolume" | "musicVolume" | "uiVolume" | "holdTimingScale"

--- Reserved operations for the engine display-mode picker and confirmation.
export type DisplayModeOperation = "next" | "previous" | "apply" | "keep" | "revert"

export type PostretroUiModule = {
  --- Build a `text` widget descriptor. `props.content` is fallback text; optional `bind` can replace rendered content from state.
  Text: (props: TextProps) -> WidgetDescriptor,
  --- Build a solid panel descriptor. `fill` is required; optional `bind` can replace fill from RGBA state.
  Panel: (props: PanelProps) -> WidgetDescriptor,
  --- Build an image descriptor from a UI texture key. Exactly one of `label` or `decorative = true` is required.
  Image: (props: ImageProps) -> WidgetDescriptor,
  --- Build a spacer descriptor. `flexGrow` is finite and defaults to 1.
  Spacer: (props: SpacerProps?) -> WidgetDescriptor,
  --- Build a glyph for a command on the player's current device; follows rebinding and the confirm/cancel swap.
  Glyph: (props: GlyphProps) -> WidgetDescriptor,
  --- Build an interactive button descriptor. `onPress` accepts a reaction handle, bare reaction name, or reserved `ui.*` action. A press may not change the game or write a per-player slot; a debug engine refuses to load a button that would.
  Button: (props: ButtonProps) -> WidgetDescriptor,
  --- Build an interactive slider descriptor. Pressing or dragging the track with the left mouse button sets the value; list nav wires in `capturesNav` so keyboard and gamepad can step it too. Values land on `min` plus whole steps, or on `max`. A slider bound to a local cell displays it, but input cannot change it.
  Slider: (props: SliderProps) -> WidgetDescriptor,
  --- Build a passive bar descriptor. Displayed fill is `value / max` clamped to `[0, 1]`.
  Bar: (props: BarProps) -> WidgetDescriptor,
  --- Build a passive annulus or angular arc descriptor.
  Ring: (props: RingProps) -> WidgetDescriptor,
  --- Build a non-visual live-region announcement. `text` is positional display text.
  Announce: (props: AnnounceProps, text: LocalizedText) -> WidgetDescriptor,
  --- Build a vertical stack. `children` is positional, not a prop.
  VStack: (props: StackProps?, children: {WidgetDescriptor}?) -> WidgetDescriptor,
  --- Build a horizontal stack. `children` is positional, not a prop.
  HStack: (props: StackProps?, children: {WidgetDescriptor}?) -> WidgetDescriptor,
  --- Build a grid. `props.cols` must be an integer >= 1; children flow row-major.
  Grid: (props: GridProps, children: {WidgetDescriptor}?) -> WidgetDescriptor,
  --- Wrap a root widget in an anchored tree placement envelope.
  Tree: (props: TreeProps, root: WidgetDescriptor) -> AnchoredTreeDescriptor,
  --- Build a UI-tree registration object for `ModManifest.uiTrees` or `setupLevel().uiTrees`.
  defineUiTree: (registration: UiTreeRegistrationProps) -> UiTreeRegistration,
  --- Build an explicit-id passive presentation template. It is manifest data, not a modal UI tree.
  definePresentationTemplate: (id: string, props: PresentationTemplateProps) -> PresentationTemplate,
  --- Bind producer-stamped per-instance values inside a presentation template.
  fact: {
    number: (name: string, options: { format: string?, decimalPlaces: number?, tween: NumberTween? }?) -> FactBindRef & { format: string?, decimalPlaces: number?, tween: NumberTween? },
    text: (name: string, options: { format: string? }?) -> FactBindRef & { format: string? },
    bool: (name: string, options: { format: string? }?) -> FactBindRef & { format: string? },
  },
  --- Build a damaged-enemy source selected by the host in co-op or locally in single player.
  damagedEnemies: (props: DamagedEnemiesProps) -> DamagedEnemiesSource,
  --- Build the assistable-teammate marker source. It takes no options: the
  --- engine picks the teammates on each machine and stamps the `inRange` Bool fact.
  assistableTeammates: (options: {}?) -> AssistableTeammatesSource,
  --- Bind an overlay source to a world-anchored presentation template.
  --- `maxVisible` is an integer from 1 to 64. Register one result as
  --- `presentationOverlays`, or several as an array with at most one per source kind.
  defineOverlay: (props: { over: PresentationOverlaySource, template: PresentationTemplate, maxVisible: number }) -> PresentationOverlay,
  --- Add a passive visual effect to an impact policy `do` array.
  present: (template: PresentationTemplate, value: NumberValue) -> Effect,
  getGameState: typeof(getGameState),
  --- Compose bind-only options onto a state ref; pure and never reads live state.
  bindState: ((ComputedRef<number>, NumberStateBindOptions?) -> ComputedRef<number> & NumberStateBindOptions)
    & ((ComputedRef<{number}>, NumericArrayStateBindOptions?) -> ComputedRef<{number}> & NumericArrayStateBindOptions)
    & ((ComputedRef<string>, ScalarStateBindOptions?) -> ComputedRef<string> & ScalarStateBindOptions)
    & ((ComputedRef<boolean>, ScalarStateBindOptions?) -> ComputedRef<boolean> & ScalarStateBindOptions),
  --- Build a scalar equality predicate for visibility, selection, or checked state.
  stateEquals: <T>(ref: ComputedRef<T>, value: T) -> Predicate,
  --- Build a numeric comparison predicate on a Number state ref (e.g. assist progress above 0).
  stateCompare: (ref: ComputedRef<number>, op: PredicateCompareOp, value: number) -> Predicate,
  --- Declare presentation-local cells. Values may be number, boolean, string, or RGBA tuple.
  createLocalState: (init: { [string]: any }) -> { scope: any, cells: any },
  ui: { createLocalState: (init: { [string]: any }) -> { scope: any, cells: any } },
  --- Expand a string cell into sorted visible subtrees keyed by cell value.
  Switch: (cell: LocalStateHandle<string>, map: { [string]: WidgetDescriptor }) -> {WidgetDescriptor},
  --- Unroll a widget once per row of an engine list; rows show while present.
  forEach: <Row>(list: StateList<Row>, build: (row: Row, i: number) -> WidgetDescriptor) -> {WidgetDescriptor},
  defineTheme: (theme: ThemeDefinition) -> DefinedTheme,
  getDesignTokens: (theme: DefinedTheme) -> DesignTokens,
  --- Build a state-crossing watcher: either a numeric threshold or a Bool predicate over live store slots, a fluent value such as `read(player.swimming)` or a raw `runtime.*` node. A predicate already true at registration only arms; it must return false, then true, to fire.
  onStateCrossing: ((ref: ComputedRef<number>, condition: CrossingCondition, fire: {Reaction<any> | string}) -> CrossingDescriptor)
    & ((predicate: RuntimeValue | BoolRef, fire: {Reaction<any> | string}, options: CrossingOptions?) -> CrossingDescriptor),
  --- Play `sound`. `options.bus` routes to a mixer bus (SFX when omitted); `options.at = on.emitter` positions it where the named gameplay event happened, on the SFX bus.
  playSound: (sound: string, options: PlaySoundOptions?) -> SystemReactionStep,
  --- Trigger gamepad rumble. `strong` and optional `weak` are motor intensities in [0, 1]; `durationMs` is milliseconds.
  rumble: (strong: number, durationMs: number, weak: number?, options: PresentationOptions?) -> SystemReactionStep,
  --- Flash the screen with linear RGBA `color`; `durationMs` is the decay time in milliseconds.
  flashScreen: (color: {number}, durationMs: number, options: PresentationOptions?) -> SystemReactionStep,
  --- Apply a screen-edge vignette. `strength` is peak amount, `durationMs` is total rise+decay time, and optional `color` is linear RGB.
  vignette: (strength: number, durationMs: number, color: {number}?, options: PresentationOptions?) -> SystemReactionStep,
  --- Shake the screen. `amplitude` is logical-reference px, `durationMs` is milliseconds, and optional `frequency` is Hz.
  screenShake: (amplitude: number, durationMs: number, frequency: number?, options: PresentationOptions?) -> SystemReactionStep,
  --- Push UI tree `tree` as a modal; optional `onCommit` names a reaction fired on commit, or is the transaction or player request the commit asks the host for. A trigger or player event opens it for the players who set it off, or for `options.audience`, once however often it runs.
  showDialog: (tree: string, onCommit: (string | Transaction | PlayerRequest)?, options: PresentationOptions?) -> SystemReactionStep,
  --- Push a menu tree by registry name, for the same players as `showDialog`. Unknown tree names warn and no-op.
  openMenu: (tree: string, options: PresentationOptions?) -> SystemReactionStep,
  --- Pop the active modal. Empty stack warns and no-ops.
  closeDialog: () -> SystemReactionStep,
  --- Queue a catalog map load by committed `ModMapEntry.id`; unknown ids warn and no-op.
  loadLevel: (id: string) -> SystemReactionStep,
  --- Reload the active level from retained catalog id or raw dev path. No active level means no-op.
  restartLevel: () -> SystemReactionStep,
  --- Return to the frontend menu and reload its optional backdrop level. Navigation outside a session: a host and a connected client refuse it, so end a co-op run with `{ UI.endSession(), UI.returnToFrontend() }`.
  returnToFrontend: () -> SystemReactionStep,
  --- Leave the co-op session. Membership only, never navigates: a connected client closes its connection and lands at the frontend as single-player; a host warns and stays; single-player ignores it.
  leaveSession: () -> SystemReactionStep,
  --- End the co-op session. Membership only, never navigates: a host closes every client's connection and stays in its level as single-player; a connected client refuses it (it leaves with `UI.leaveSession()`); single-player ignores it.
  endSession: () -> SystemReactionStep,
  --- Host a co-op session from the frontend: a single-player machine at its frontend starts a new hosted run, protected by `session.hostPassword` when it is not empty. Pressed while a left level unloads or an ended host's connections close, it waits (`session.connection` reads `connecting`); anywhere else, in another role or with a press already waiting, it warns and changes nothing. Machine-local.
  hostSession: () -> SystemReactionStep,
  --- Join the co-op host at `session.joinAddress` (IPv4, port optional) from the frontend, answering its password from `session.joinPassword`. Saves the world and character first; `session.connection`, `session.waitReason` and `session.endCause` say how it goes. Waits and refuses as `UI.hostSession()` does. Machine-local.
  joinSession: () -> SystemReactionStep,
  --- Continue the run in slot `index` (the 1-based `UI.forEach` row of `getGameState().saves.runs`): select its character, then load the level or checkpoint it last reached. A save verb, frontend-only: inside a played level and on a connected client it is refused with a warning. While hosting at the frontend it continues only the host character's own run, and clients follow.
  continueRun: (index: number) -> SystemReactionStep,
  --- Start a new run in slot `index` (1-based `UI.forEach` row) at catalog map `level`, with the selected character as it stands: an existing character makes it New Game Plus. Resets run-scoped slots and faction sentiment. Writes only into an empty slot or the selected character's own run. A save verb, frontend-only: refused with a warning inside a played level and on a connected client; permitted while hosting at the frontend.
  newRun: (index: number, level: string) -> SystemReactionStep,
  --- Delete the run in slot `index` (1-based `UI.forEach` row). Permitted on an unreadable slot. A save verb, frontend-only: refused with a warning inside a played level, on a connected client and while hosting.
  deleteRun: (index: number) -> SystemReactionStep,
  --- Select the character in slot `index` (1-based `UI.forEach` row of `getGameState().saves.characters`). A save verb, frontend-only: refused with a warning inside a played level, on a connected client and while hosting.
  selectCharacter: (index: number) -> SystemReactionStep,
  --- Create a character in empty slot `index` (1-based `UI.forEach` row), named from `ui.textEntry` when this step fires, and select it; a later step that empties the entry keeps the name. Refused into an occupied slot. A save verb, frontend-only: refused with a warning inside a played level, on a connected client and while hosting.
  createCharacter: (index: number) -> SystemReactionStep,
  --- Delete the character in slot `index` (1-based `UI.forEach` row). Permitted on an unreadable slot. A save verb, frontend-only: refused with a warning inside a played level, on a connected client and while hosting.
  deleteCharacter: (index: number) -> SystemReactionStep,
  --- Reach checkpoint `name`: the host or single player saves the run at it, then the character and the world file (outside an active run, the character and world file only); a connected client changes nothing. The `player_spawn`s with `checkpoint=<name>` form its arrival set for Continue, respawns and late joiners.
  checkpoint: (name: string) -> SystemReactionStep,
  --- Save the run as it stands, then the character and the world file, without moving where the player returns: Continue still arrives at the level and checkpoint last reached. Run by the host or single player; outside a played level and on a connected client it changes nothing and warns once.
  saveRun: () -> SystemReactionStep,
  --- Open the engine keyboard modal. Optional `onCommit` names a reaction fired when text entry commits, or is the transaction or player request the commit asks the host for. Optional `target` is the writable String slot the entry is for: the keyboard opens with its text, and commit copies the entry into it.
  openTextEntry: (onCommit: (string | Transaction | PlayerRequest)?, target: Ref<string>?) -> SystemReactionStep,
  KEYBOARD_TREE: "keyboard",
  CLOSE_DIALOG_ACTION: "ui.closeDialog",
  EXIT_TO_DESKTOP_ACTION: "ui.exitToDesktop",
  --- Reserved button `onPress` action for quitting to the frontend menu, resolved by role: single-player returns to the frontend, a host ends the session then returns, a connected client leaves the session.
  QUIT_TO_MENU_ACTION: "ui.quitToMenu",
  --- Reserved button `onPress` action that opens the engine accessibility panel.
  OPEN_ACCESSIBILITY_ACTION: "ui.openAccessibility",
  --- Reserved button `onPress` action that opens the engine controls panel.
  OPEN_CONTROLS_ACTION: "ui.openControls",
  --- Build a reserved `ui.displayMode.<op>` action. `next`/`previous` browse without saving;
  --- `apply` commits the selection (exclusive opens the engine confirmation).
  displayModeAction: (op: DisplayModeOperation) -> string,
  --- The reserved `onPress` action for one accessibility field. Toggles `cycle`; numeric fields `increase` or `decrease`.
  accessibilityAction: ((field: AccessibilityToggleField, op: "cycle") -> string) & ((field: AccessibilityNumericField, op: "increase" | "decrease") -> string),
  appendText: (ref: Ref<string>, text: string) -> SystemReactionStep,
  backspaceText: (ref: Ref<string>) -> SystemReactionStep,
  clearText: (ref: Ref<string>) -> SystemReactionStep,
}

--- Ghost bus fields `setGhostAudio` may set. Volume and drive are linear 0..=1; cutoffs are 20..=20000 Hz with the high-pass below the low-pass; `periodMs` (finite, >= 0, default 0) is the ramp length.
export type GhostAudioFields = { volume: number?, highPassHz: number?, lowPassHz: number?, drive: number?, periodMs: number? }

export type PostretroAudioModule = {
  --- Change the mod-wide Ghost bus mix during play. Returns a system reaction: a body on its own, or a step in a sequence or array body (it names no target). Applies on the host at its next tick and replicates; does nothing on a connected client. Each named field ramps on its own over `periodMs`; omitted fields keep their value and ramp. Out-of-range, non-finite, empty, or crossing-cutoff calls warn and drop.
  setGhostAudio: (fields: GhostAudioFields) -> SystemReactionStep,
}

export type PostretroCombatModule = {
  --- The faction every player pawn carries. Any faction-name argument accepts it.
  playerFaction: "@postretro.player",
  --- The faction a brain without `components.faction` joins. Any faction-name argument accepts it.
  defaultEnemyFaction: "@postretro.default-enemy",
  --- Pure builder for a stable named faction declaration for `factions`. Archetypes refer to its name through `components.faction`. Names beginning with `@postretro.` are engine-reserved.
  defineFaction: (name: string) -> FactionDescriptor,
  --- Build one directed relationship for `sentiment`: negative hostile, zero neutral, positive allied. Optional non-negative `decay` overrides `factionSentimentDecay`; zero holds the pair. Without a `tolerance` the row adds none of its own.
  sentiment: (fromFaction: string, toFaction: string, values: { sentiment: number, tolerance: number?, decay: number? }) -> FactionSentimentDescriptor,
  --- Build one directed row for `friendlyFire`: what a landed hit from `fromFaction` does to `toFaction`. `damage` is required; `knockback` defaults to `damage`; `dispatch` (`true`, `false` or a list of damage types) defaults to `damage > 0`; `shots` (`"pass"` or `"stop"`) defaults to passing a hit the row reduces to nothing. A pair appears at most once.
  friendlyFire: (fromFaction: string, toFaction: string, values: FriendlyFireRow) -> FriendlyFireDescriptor,
  --- Set the live directional sentiment from `from` toward `to` at frame end. Negative values degrade the relationship; positive values bond it. Unknown faction names warn and no-op.
  setSentiment: (from: string, to: string, value: number) -> SystemReactionStep,
  --- Add `delta` to the current live directional sentiment from `from` toward `to` at frame end. Negative deltas degrade the relationship; positive deltas bond it. Unknown faction names warn and no-op.
  adjustSentiment: (from: string, to: string, delta: number) -> SystemReactionStep,
  --- Replace the live friendly-fire row from `from` toward `to` at frame end; the first hit to read it lands on the next tick. `values` takes a manifest row's keys and defaults. Host-owned: it replicates, saves with the run and resets with a new run. A write equal to the pair's authored or default row leaves no live row. An unknown faction or `dispatch` damage type warns and no-ops; a malformed row skips that step and the reaction's other steps still run.
  setFriendlyFire: (from: string, to: string, values: FriendlyFireRow) -> SystemReactionStep,
}

--- Linear RGB.
export type SkyColor = {number}

--- How a texel switches as a control passes it: `"stutter"` relights it twice on the way, `"fade"` eases it, `"cut"` switches it once.
export type SkyTransition = "stutter" | "fade" | "cut"

--- A number from 0 to 1 that level scripts move: 1 is whole, 0 is gone. Declare with `defineSkyControl`.
export type SkyControl = {
  kind: "skyControl",
  name: string,
  start: number,
  --- Ramp from the current value to `value` (0 to 1) over `periodMs` (0 or more); with none, at once. A step outside those bounds warns and is dropped.
  set: (value: number, options: { periodMs: number? }?) -> {SequenceStep},
  --- Run from 0 to 1 over `periodMs` (0 or more) once, and rest at 0.
  play: (options: { periodMs: number }) -> {SequenceStep},
}

--- An order map under `textures/`, no extension: black goes first, white last. `span` (metres, overhead layers) and `facing` (degrees) place it.
export type DrivenByOptions = { order: string?, span: number?, facing: number?, transition: SkyTransition? }

--- `order` is a map or a list giving one per play; `width` is the share of the control's travel lit at once, above 0 to 1.
export type StreakOptions = { order: string | {string}, width: number, color: SkyColor?, span: number?, facing: number? }

--- `seconds` is the length of one loop; `share` (default 0.8) the part of it a texel is on.
export type BlinkOptions = { seconds: number, share: number?, order: string?, span: number?, facing: number? }

--- What `drivenBy`, `streak` and `blink` return. One type for all three, so that a list may mix them: the build refuses a `streak` on `visible`.
export type SkyHelper = { bind: "drivenBy" | "streak" | "blink", control: SkyControl? }
export type DrivenByHelper = SkyHelper
export type StreakHelper = SkyHelper
export type BlinkHelper = SkyHelper
--- A number that follows a control: `from` with it at 0, `to` with it at 1.
export type SkyDrivenNumber = { bind: "drivenNumber", control: SkyControl, from: number, to: number }

--- What decides which texels glow. A list is on where all of its helpers are.
export type SkyGlow = SkyHelper | {SkyHelper}
--- What decides which texels show. A list is on where all of its helpers are.
export type SkyVisible = SkyHelper | {SkyHelper}

--- A flat sheet of the image overhead: `height` and `texel` in metres, `tilt` (0 to 80) toward `facing`, `speed` in metres a second along the sky's wind.
--- `dither` names a small grayscale tile, still in the sky, that frays the image's soft edges: black cells go first.
export type OverheadLayer = {
  image: string,
  dither: string?,
  height: number,
  texel: number,
  tilt: number?,
  facing: number?,
  speed: (number | SkyDrivenNumber)?,
  emissive: number?,
  glow: SkyGlow?,
  visible: SkyVisible?,
}

--- The image standing round the horizon: `distance` in metres for parallax, `arc` the degrees it spans (default 360), `facing` its centre's bearing.
--- `dither` names a small grayscale tile, still in the sky, that frays the image's soft edges: black cells go first.
export type HorizonLayer = {
  image: string,
  dither: string?,
  distance: number?,
  arc: number?,
  facing: number?,
  speed: (number | SkyDrivenNumber)?,
  emissive: number?,
  glow: SkyGlow?,
  visible: SkyVisible?,
}

--- One layer of a sky, as `overheadLayer` and `horizonLayer` make it.
export type SkyLayer = { kind: "overhead" | "horizon" | "failed", image: string? }

--- Layers farthest first. Lists nest at any depth.
export type SkyLayers = SkyLayer | {SkyLayers}

export type SkyDeclaration = {
  zenith: SkyColor,
  horizon: SkyColor,
  wind: number,
  moon: { angles: {number}, color: SkyColor },
  cityGlow: { color: SkyColor, strength: number | SkyDrivenNumber },
  layers: {SkyLayers},
}

export type Sky = SkyDeclaration & { kind: "sky", name: string }

export type PostretroSkyModule = {
  --- Declare a control. `start` (0 to 1, default 1) is its value when a level loads.
  defineSkyControl: (name: string, options: { start: number? }?) -> SkyControl,
  --- Declare a sky. `materials.toml` names it.
  defineSky: (name: string, sky: SkyDeclaration) -> Sky,
  --- Wrap a function that builds one layer or a list of them. The name may be left out. An error inside it costs that layer alone.
  defineSkyLayer: (<P>(name: string, build: (P) -> SkyLayers) -> ((P) -> SkyLayers)) & (<P>(build: (P) -> SkyLayers) -> ((P) -> SkyLayers)),
  overheadLayer: (layer: OverheadLayer) -> SkyLayer,
  horizonLayer: (layer: HorizonLayer) -> SkyLayer,
  --- With `{ from, to }`, on `speed` and light `strength`: a number that follows the control. Otherwise, on `glow` and `visible`: a texel is on while the control has not fallen past its place in the order.
  drivenBy: ((control: SkyControl, range: { from: number, to: number }) -> SkyDrivenNumber) & ((control: SkyControl, options: DrivenByOptions?) -> DrivenByHelper),
  --- On `glow`: only the texels the control is passing are lit.
  streak: (control: SkyControl, options: StreakOptions) -> StreakHelper,
  --- On `glow` and `visible`: a texel is on for `share` of each loop, from its place in the order.
  blink: (options: BlinkOptions) -> BlinkHelper,
}

export type PostretroModule = {
  runtime: Runtime,
  --- Pure bounded weapon-action data builders with read-only normalized charge.
  activation: Activation,
  --- Builders for what a model's glowing materials do.
  glow: GlowBuilders,
  --- Map-placed members of one kind (`mover`, `trigger`, `light`, `fog`, `emissive`, `emitter`, `spawner`, `trap`, `attackPool`, `seam`, `itemSpawn`), as handles.
  --- Callable only inside a level's data script (module evaluation or `setupLevel`).
  getMapEntities: typeof(getMapEntities),
  --- Map groups with a name, one for each copy; `group:getMapEntities(...)` answers for one group alone. Callable where `getMapEntities` is.
  getMapGroups: typeof(getMapGroups),
  --- Level default gravity in m/s² (negative = downward): the gravity outside every gravity volume. Inside a `gravity_volume` the volume's own value holds; this still returns the level default.
  getGravity: typeof(getGravity),
  --- Set the level default gravity in m/s²: the gravity outside every gravity volume. A `gravity_volume`'s value holds inside it regardless. Non-finite values are ignored with a warning.
  setGravity: typeof(setGravity),
  getGameState: typeof(getGameState),
  timeline: typeof(timeline),
  sequence: typeof(sequence),
  --- Build a named reaction descriptor. Accepts a `progress`, `primitive` or `sequence` body, or a table of steps, which lowers to a `sequence`; nested tables flatten.
  defineReaction: typeof(defineReaction),
  --- Define a pure impact-policy descriptor. Register it only through `events`.
  defineImpactEvent: typeof(defineImpactEvent),
  --- Address NPCs, optionally by tag. An opaque group resolved when each command takes effect.
  npcs: typeof(npcs),
  --- Address every seat-bound player pawn. An opaque group resolved when each command takes effect.
  players: typeof(players),
  --- Player-event edge word: fire when a Bool condition turns true for a player.
  becomes: typeof(becomes),
  --- Player-event edge word: fire when a Bool condition turns false for a player.
  ceases: typeof(ceases),
  --- Discrete player-event source: an assist completed on the player (the target).
  assistReceived: typeof(assistReceived),
  --- Discrete player-event source: the player completed an assist (the helper).
  assistGiven: typeof(assistGiven),
  --- Discrete player-event source: the player took an item, or the one named.
  pickedUp: typeof(pickedUp),
  --- Discrete player-event source: the player fired a shot or swung, with any weapon or the one named.
  shotFired: typeof(shotFired),
  --- Discrete player-event source: the player bought something, or the one transaction named.
  transacted: typeof(transacted),
  --- Discrete player-event source: the player tried to buy and was sold nothing, or the one thing named.
  refused: typeof(refused),
  --- Discrete player-event source: the player asked for the request from a button or a text entry.
  requested: typeof(requested),
  --- Fire when an NPC enters the named life state through an impact policy.
  entersLifeState: typeof(entersLifeState),
  wait: typeof(wait),
  fire: typeof(fire),
  --- Declare a mod-global, tag-keyed trigger event for `ModManifest.triggerEvents`.
  defineTriggerEvent: typeof(defineTriggerEvent),
  --- Stamp a shared map-tag scope onto a reaction list.
  scopeReactions: typeof(scopeReactions),
  --- Pure identity builder for entity type descriptors returned from `ModManifest.entities`.
  defineEntity: typeof(defineEntity),
  --- Pure identity builder for the mod manifest. `config.name`, `config.id`, and `config.version` are required.
  defineMod: typeof(defineMod),
  --- Configure one engine command's default bindings and controls-panel presentation for a mod manifest's `input.commands`.
  configureCommand: typeof(configureCommand),
  --- Pure identity builder for a fluid declaration in a mod manifest's `fluids`.
  defineFluid: typeof(defineFluid),
  --- Pure identity builder for a ghost style in a mod manifest's `ghostStyles`.
  defineGhostStyle: typeof(defineGhostStyle),
  --- Declare a particle effect; its handle carries its layers.
  defineParticles: typeof(defineParticles),
  --- The engine's own effects; every mod has them.
  defaultParticles: DefaultParticles,
  --- Declare a surface: the textures it covers and how it answers a hit.
  defineSurface: typeof(defineSurface),
  --- Throw a particle effect where the reaction's event happened.
  spawnParticles: typeof(spawnParticles),
  --- Pure identity builder for map catalog entries with required `id`, `path`, and `name`.
  defineMapCatalog: typeof(defineMapCatalog),
  --- Pure identity builder for reusable first-person weapon placement data.
  defineWeaponPlacement: typeof(defineWeaponPlacement),
  --- Pure identity builder for a reusable first-person motion profile.
  defineViewmodelMotion: typeof(defineViewmodelMotion),
  --- Pure identity builder for trigger-pool declarations returned from level or mod manifests.
  defineTriggerPool: typeof(defineTriggerPool),
  --- Pure state-store builder returning a flattened, frozen schema-keyed handle.
  defineStore: typeof(defineStore),
  defineDefenseLayer: typeof(defineDefenseLayer),
  defineResource: typeof(defineResource),
  defineGear: typeof(defineGear),
  defineEquipment: typeof(defineEquipment),
  defineDamageType: typeof(defineDamageType),
  defineStatus: typeof(defineStatus),
  --- Declare what a player pays and what they get.
  defineTransaction: typeof(defineTransaction),
  --- Declare something a player may ask for from a button or a text entry.
  definePlayerRequest: typeof(definePlayerRequest),
  --- Declare an attack token by its default budget.
  defineAttackToken: typeof(defineAttackToken),
  --- The SDK's attack token at the default budget; every mod has it.
  defaultToken: AttackToken,
  --- The engine's own fists, which every mod has.
  fists: WeaponEntityDescriptor,
  --- Declare an attack; its handle carries its declaration.
  defineAttack: typeof(defineAttack),
  --- Declare a stance an attack begins or ends in.
  defineStance: typeof(defineStance),
  --- Declare an attack mode a weapon offers; its handle carries its declaration.
  defineAttackMode: typeof(defineAttackMode),
  --- Declare a strike, one swing of a melee weapon or of an enemy's `strike` attack.
  defineStrike: typeof(defineStrike),
  --- Alt-fire routes: `attackMode.cycle()` and `attackMode.select(mode)`.
  attackMode: AttackModeRoutes,
  --- Read a state ref into an expression value.
  read: typeof(read),
  --- Read whether the evaluated player (or local crossing's own pawn) is in an authored life state.
  inLifeState: typeof(inLifeState),
  --- Lift raw `runtime.*` expressions into public NumberRef/BoolRef values.
  fromRuntime: typeof(fromRuntime),
  --- Build an absolute writable-number store-slot write.
  set: typeof(set),
  --- Build a writable-number store-slot read-modify-write; `cur` is read during plan phase before effects apply. Owner-addressed reads resolve the live per-seat map, not a frozen snapshot.
  update: typeof(update),
  --- Gate impact effects with a Bool expression.
  when: typeof(when),
  --- Write a literal, fluent or runtime value to a writable state ref at game-logic time. Fluent values (`byPlayer(on.player)` reads included) and runtime values may read known Number/Boolean slots, including readonly slots; unknown/nonprojectable inputs and readonly output targets reject.
  updateState: typeof(updateState),
  --- The helper and target of an assist pair, for `assistable` expressions.
  assist: Assist,
  --- Pre-wrapped behavior-graph guard inputs for the fixed `@brain.*` namespace.
  brain: BrainInputs,
  --- Pre-wrapped candidate-filter inputs for the fixed `@candidate.*` namespace.
  candidate: CandidateInputs,
  --- Build a `@state.<name>` guard input leaf for a per-entity state field.
  state: typeof(state),
  --- Build `@defense.<name>` guard input leaves for the brain's own layer.
  defense: typeof(defense),
  hasStatus: typeof(hasStatus),
  --- Build an `@attackTurnHeld.<attack>` guard input leaf from one of the archetype's attack handles.
  attackTurnHeld: typeof(attackTurnHeld),
  --- Build an `@attackTurnFree.<attack>` guard input leaf from one of the archetype's attack handles.
  attackTurnFree: typeof(attackTurnFree),
  --- `true` while the brain entity currently carries `weapon`, wielded or holstered.
  carries: typeof(carries),
  --- `true` once `weapon` is fully raised in hand, or while a built-in weapon is carried.
  wields: typeof(wields),
}

declare require: ((path: "postretro") -> PostretroModule)
  & ((path: "postretro/ui") -> PostretroUiModule)
  & ((path: "postretro/audio") -> PostretroAudioModule)
  & ((path: "postretro/combat") -> PostretroCombatModule)
  & ((path: "postretro/sky") -> PostretroSkyModule)
  & ((path: string) -> any)
