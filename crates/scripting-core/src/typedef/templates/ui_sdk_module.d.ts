

declare module "postretro/ui" {
  import type {
    ComputedRef,
    Ref,
    StateList,
    ScalarStateValue,
    NumericArrayStateValue,
    GameStateRefs,
    ModUiTree,
    SystemReactionStep,
    NamedReactionDescriptor,
    CrossingCondition,
    CrossingOptions,
    CrossingParams,
    EmitterTarget,
    ActivatorsTarget, TriggerTarget, PlayerTarget, TriggerEventParams, PlayerEventParams, EmitterParams,
    Reaction,
    Transaction,
    PlayerRequest,
    CrossingDescriptor,
    NumberValue,
    BoolRef,
    NumberRef,
    RuntimeValue,
    CommandId,
    Effect,
  } from "postretro";

  /** Linear RGBA color token value. Components are in display-linear 0-1 space; alpha is the fourth element. */
  export type ThemeColorValue = readonly [number, number, number, number];
  const themeTokenBrand: unique symbol;
  /** Runtime-authenticated SDK token record. Widget factories unwrap only records produced by `getDesignTokens(theme)`, not hand-built lookalikes. */
  export type ThemeToken<Category extends "color" | "font" | "fontWeight" | "spacing" | "textShadow"> = Readonly<{
    __postretroToken: Category;
    token: string;
    readonly [themeTokenBrand]: Category;
  }>;
  export type ColorToken = ThemeToken<"color">;
  export type FontToken = ThemeToken<"font">;
  export type FontWeightToken = ThemeToken<"fontWeight">;
  export type SpacingToken = ThemeToken<"spacing">;
  export type TextShadowToken = ThemeToken<"textShadow">;
  export type ThemeTokenTree<Leaf> = { readonly [key: string]: Leaf | ThemeTokenTree<Leaf> };
  /** A theme's text shadow: a crisp outline, a blurred shadow, or both. Lengths are logical px. */
  export type ThemeTextShadow = {
    /** Tints the outline and the blurred shadow. Linear RGBA. */
    readonly color: ThemeColorValue;
    /** Width of the crisp outline, 0 to 8. Omitted means 0. */
    readonly outline?: number;
    /** Radius of the blurred shadow, 0 to 32, as in CSS. Omitted means 0. */
    readonly blur?: number;
    /** Moves the blurred shadow by `[x, y]`, each -32 to 32. The outline stays put. */
    readonly offset?: readonly [number, number];
    /** Multiplies the blurred shadow's darkness, 0 to 4. Omitted means 1. */
    readonly strength?: number;
  };
  /** Nested text shadows. An object with a `color` is a shadow and one without is a group, so no token or group may be named `color`. A shadow's field names are checked when `defineTheme` builds the theme, not by this type. */
  export type ThemeTextShadowTree = { readonly [key: string]: ThemeTextShadow | ThemeTextShadowTree } & { readonly color?: never };
  /** Nested singular token groups accepted by `defineTheme`. */
  export type ThemeDefinition = {
    readonly color?: ThemeTokenTree<ThemeColorValue>;
    readonly font?: ThemeTokenTree<string>;
    /** Font weight tokens: whole numbers from 1 to 1000. `regular` (engine default 400) draws all text that names no weight; `strong` (700) is the shared name for emphasis. */
    readonly fontWeight?: ThemeTokenTree<number>;
    readonly spacing?: ThemeTokenTree<number>;
    /** Text shadow tokens. `default` is the shadow of text with no filled container above it; a theme that omits it keeps the engine's (black at 0.9, `outline` 1, `blur` 4, `strength` 1.6). No token may be named `none`. */
    readonly textShadow?: ThemeTextShadowTree & { readonly none?: ThemeTextShadowTree };
    readonly colors?: never;
    readonly fonts?: never;
    readonly fontWeights?: never;
    readonly textShadows?: never;
    readonly tokens?: never;
  };
  export type JoinThemePath<Prefix extends string, Key extends string> = Prefix extends "" ? Key : `${Prefix}.${Key}`;
  export type FlattenTokenKeys<Tree, Leaf, Prefix extends string = ""> = Tree extends Leaf
    ? Prefix
    : Tree extends Readonly<Record<string, unknown>>
      ? { [K in Extract<keyof Tree, string>]: FlattenTokenKeys<Tree[K], Leaf, JoinThemePath<Prefix, K>> }[Extract<keyof Tree, string>]
      : never;
  export type FlatTokenMap<Tree, Leaf, Value> = Record<FlattenTokenKeys<NonNullable<Tree>, Leaf>, Value>;
  export type DesignTokenTree<Tree, Leaf, Token, Prefix extends string = ""> = Tree extends Leaf
    ? Token
    : Tree extends Readonly<Record<string, unknown>>
      ? { readonly [K in Extract<keyof Tree, string>]: DesignTokenTree<Tree[K], Leaf, Token, JoinThemePath<Prefix, K>> }
      : never;
  export type DesignTokenGroup<Tree, Leaf, Token> = [Tree] extends [undefined] ? {} : DesignTokenTree<NonNullable<Tree>, Leaf, Token>;
  export type DesignTokens<T extends ThemeDefinition> = {
    readonly color: DesignTokenGroup<T["color"], ThemeColorValue, ColorToken>;
    readonly font: DesignTokenGroup<T["font"], string, FontToken>;
    readonly fontWeight: DesignTokenGroup<T["fontWeight"], number, FontWeightToken>;
    readonly spacing: DesignTokenGroup<T["spacing"], number, SpacingToken>;
    readonly textShadow: DesignTokenGroup<T["textShadow"], ThemeTextShadow, TextShadowToken>;
  };
  const definedThemeBrand: unique symbol;
  /** Manifest-compatible flat theme maps returned from `defineTheme`. */
  export type DefinedTheme<T extends ThemeDefinition> = {
    readonly colors: FlatTokenMap<T["color"], ThemeColorValue, ThemeColorValue>;
    readonly fonts: FlatTokenMap<T["font"], string, string>;
    /** Present only when the theme declares a `fontWeight` group. */
    readonly fontWeights?: FlatTokenMap<T["fontWeight"], number, number>;
    readonly spacing: FlatTokenMap<T["spacing"], number, number>;
    /** Present only when the theme declares a `textShadow` group. */
    readonly textShadows?: FlatTokenMap<T["textShadow"], ThemeTextShadow, ThemeTextShadow>;
    readonly [definedThemeBrand]: T;
  };
  export function defineTheme<const T extends ThemeDefinition>(theme: T): DefinedTheme<T>;
  export function getDesignTokens<const T extends ThemeDefinition>(theme: DefinedTheme<T>): DesignTokens<T>;

  export type LocalizedText = string;
  export type WidgetColor = [number, number, number, number] | ColorToken;
  /** A widget's own text shadow. The fields are those of `ThemeTextShadow`, and `color` also takes a color token, so a `ThemeTextShadow` fits here too. */
  export type TextShadow = { readonly color: ThemeColorValue | ColorToken; readonly outline?: number; readonly blur?: number; readonly offset?: readonly [number, number]; readonly strength?: number };
  /** The shadow of a widget's text: a `textShadow` token from `getDesignTokens(theme)`, a shadow object, or `"none"`. Prefer a token: a theme cannot restyle an object. Omitted, text with no filled container above it draws the theme's `default` shadow, and text on a fill draws none. */
  export type TextShadowProp = TextShadowToken | TextShadow | "none";
  export type WidgetSpacing = number | SpacingToken;
  export type WidgetAlign = "start" | "center" | "end" | "stretch";
  export type WidgetEasing = "linear" | "easeIn" | "easeOut" | "easeInOut";
  export type NumberTween = { durationMs: number; easing: WidgetEasing; from?: number };
  export type ColorTween = { durationMs: number; easing: WidgetEasing; from?: [number, number, number, number] };
  export type LocalBindRef = { local: string };
  const presentationFactValueBrand: unique symbol;
  /** Producer-stamped scalar available only while laying out a passive presentation instance. */
  export type FactBindRef<T> = { readonly fact: string; readonly [presentationFactValueBrand]: T };
  export type PredicateValue = number | boolean | string;
  /** The ordered relation a numeric predicate tests: `"greaterThan"`, `"lessThan"`, `"atLeast"` (>=), `"atMost"` (<=). */
  export type PredicateCompareOp = "greaterThan" | "lessThan" | "atLeast" | "atMost";
  /** A numeric comparison against a Number source. Built by `stateCompare`. */
  export type PredicateCompare = { op: PredicateCompareOp; value: number };
  /** Fact sources are accepted only inside `definePresentationTemplate`; ordinary UI trees reject them during manifest validation. */
  export type Predicate = ((ComputedRef<PredicateValue> & { local?: never }) | LocalBindRef | FactBindRef<PredicateValue>) & ({ equals?: PredicateValue; compare?: never } | { compare: PredicateCompare; equals?: never });
  /** A Bool expression, which stands wherever a `Predicate` does. */
  export type BoolExpression = BoolRef | RuntimeValue;
  /** A Number expression: a value a widget shows. */
  export type NumberExpression = NumberRef | RuntimeValue;
  /** What a widget condition takes: a `Predicate`, or a Bool expression such as `read(shells.current).ge(read(shells.max))`. A per-player slot in an expression reads this player's own value, and one that reads a value not there yet is false. An expression that reads an unknown slot fails its tree's load. Presentation templates take no expressions. */
  export type WidgetCondition = Predicate | BoolExpression;
  export type WidgetRole = "tab" | "tablist" | "checkbox" | "radio" | "listitem" | "button" | "slider" | "progressbar" | "image" | "group" | "none";
  export type AnnouncePriority = "polite" | "assertive";
  /** A value source, or a Number expression. Spread a raw `runtime.*` node to add `format`, `decimalPlaces` or `tween` to it. Fact sources are accepted only inside `definePresentationTemplate`; ordinary UI trees reject them during manifest validation. */
  export type TextBindProp = NumberRef | ((ComputedRef<ScalarStateValue> & { local?: never }) | LocalBindRef | FactBindRef<ScalarStateValue> | RuntimeValue) & { format?: string; decimalPlaces?: number; tween?: NumberTween };
  export type PanelBindProp = ((ComputedRef<NumericArrayStateValue> & { local?: never; format?: never }) | LocalBindRef) & { tween?: ColorTween };
  export type SliderBindProp = ((Ref<number> & { local?: never; format?: never }) | LocalBindRef) & { tween?: NumberTween };
  /** A value source, or a Number expression. Spread a raw `runtime.*` node to add `tween` to it. Fact sources are accepted only inside `definePresentationTemplate`; ordinary UI trees reject them during manifest validation. */
  export type BarBindProp = NumberRef | ((ComputedRef<number> & { local?: never; format?: never }) | LocalBindRef | FactBindRef<number> | RuntimeValue) & { tween?: NumberTween };
  /** Readonly numeric bind for `Ring` geometry. Presentation facts are unsupported. */
  export type RingBindProp = ((ComputedRef<number> & { local?: never; format?: never }) | LocalBindRef) & { tween?: NumberTween };
  export type BarMaxProp = number | ComputedRef<number> | NumberExpression;
  export type StyleRangeEntry = { upTo?: number; color?: WidgetColor; pulse?: { periodMs: number }; flash?: { durationMs: number } };
  export type StyleRangesProp = { max: number; entries: StyleRangeEntry[] };
  /** 9-slice border descriptor. `texture` names a UI image; `slice` is `[left, top, right, bottom]` in texture pixels; `tint` multiplies every texel. `scale` is layout pixels per texture pixel, default 1. `drawCenter: false` skips the texture's middle region so `fill` shows. */
  export type BorderProp = { texture: string; slice: [number, number, number, number]; tint: WidgetColor; scale?: number; drawCenter?: boolean };
  export type FocusNeighborsProp = { up?: string; down?: string; left?: string; right?: string };
  export type RepeatPolicyProp = { initialDelayMs: number; intervalMs: number };
  export type ReactionHandleRef = { name: string };
  export type WidgetDescriptor = { kind: string; [field: string]: unknown };
  /** `motion.rise` and `spawnScatter.radius` are device pixels, not world metres. */
  export type PresentationTemplateProps = {
    root: WidgetDescriptor;
    lifetimeMs: number;
    motion: { rise: number; easing: WidgetEasing };
    fade: { startMs: number };
    spawnScatter: { radius: number };
    /** Overlay-only anchor. `socket` names a model socket or hit-zone tag; without one, or when the model lacks it, the overlay source's fallback anchor applies. `offsetY` lifts the anchor in world units. */
    worldAnchor?: { socket?: string; offsetY: number };
  };
  /** `motion.rise` and `spawnScatter.radius` are device pixels, not world metres. */
  export type PresentationTemplate<Name extends string = string> = Readonly<{
    id: Name;
    root: WidgetDescriptor;
    lifetimeMs: number;
    motion: { rise: number; easing: WidgetEasing };
    fade: { startMs: number };
    spawnScatter: { radius: number };
    worldAnchor?: { socket?: string; offsetY: number };
  }>;
  /** The sampled entity: its own state, and its own layer as `current` / `capacity`. An entity without the layer reads 0 / 0; a bad reference skips the shield pair. */
  export type OverlayEntity = Readonly<{
    state(name: string): RuntimeValue;
    defense(layer: import("postretro").DefenseLayer): Readonly<{ current: RuntimeValue; capacity: RuntimeValue }>;
  }>;
  export type DamagedEnemiesProps = {
    lingerMs: number;
    hideAtFull: boolean;
    shield?: {
      value: (entity: OverlayEntity) => RuntimeValue;
      max: (entity: OverlayEntity) => RuntimeValue;
    };
  };
  export type DamagedEnemiesSource = Readonly<{
    kind: "damagedEnemies";
    lingerMs: number;
    hideAtFull: boolean;
    shield?: { value: RuntimeValue; max: RuntimeValue };
  }>;
  /** Marker source over every remote teammate who can be assisted. Each instance carries one Bool fact, `inRange`: true only on the teammate a held `assist` would revive right now. The anchor falls back to the pawn's origin plus `worldAnchor.offsetY` when no socket is posed. At most `maxVisible` markers show; the teammate a hold would revive always keeps its marker and others fill the rest in player order. */
  export type AssistableTeammatesSource = Readonly<{ kind: "assistableTeammates" }>;
  /** Every source an overlay can bind to. */
  export type PresentationOverlaySource = DamagedEnemiesSource | AssistableTeammatesSource;
  export type PresentationOverlay = Readonly<{
    over: PresentationOverlaySource;
    template: string;
    maxVisible: number;
  }>;
  export type NumberFactOptions = { format?: string; decimalPlaces?: number; tween?: NumberTween };
  export type ScalarFactOptions = { format?: string };
  export type PresentationFactApi = Readonly<{
    number(name: string, options?: NumberFactOptions): FactBindRef<number> & NumberFactOptions;
    text(name: string, options?: ScalarFactOptions): FactBindRef<string> & ScalarFactOptions;
    bool(name: string, options?: ScalarFactOptions): FactBindRef<boolean> & ScalarFactOptions;
  }>;
  /** TypeScript derives the stable id from a direct const binding. */
  export function definePresentationTemplate<const Props extends PresentationTemplateProps>(props: Props): PresentationTemplate<string>;
  /** Build a damaged-enemy source selected by the host in co-op or locally in single player. */
  export function damagedEnemies(props: DamagedEnemiesProps): DamagedEnemiesSource;
  /** Build the assistable-teammate marker source. It takes no options: the engine picks the teammates on each machine and stamps the `inRange` Bool fact. */
  export function assistableTeammates(options?: Record<string, never>): AssistableTeammatesSource;
  /** Bind an overlay source to a world-anchored presentation template. `maxVisible` is an integer from 1 to 64. Register one result as `presentationOverlays`, or several as an array with at most one per source kind. */
  export function defineOverlay(props: { over: PresentationOverlaySource; template: PresentationTemplate; maxVisible: number }): PresentationOverlay;
  /** Bind producer-stamped per-instance values inside a presentation template. */
  export const fact: PresentationFactApi;
  /** Add a passive visual effect to an impact policy `do:` array. */
  export function present(template: PresentationTemplate, value: NumberValue): Effect;

  /** Props for `Text`. `content` is the fallback/display string; `fontSize` is a finite logical-px number defaulting to 12; `color` is an RGBA tuple or color token defaulting to white. `bind` may replace rendered content from state; `styleRanges` recolors by normalized value. */
  export type TextProps = {
    content: LocalizedText;
    fontSize?: number;
    color?: WidgetColor;
    font?: FontToken;
    /** How heavy the text draws: a `fontWeight` token from `getDesignTokens(theme)`, or a whole number from 1 to 1000. Prefer a token: a theme cannot restyle a number. Omitted, the text draws at the theme's `regular` weight. */
    fontWeight?: FontWeightToken | number;
    /** Upright (`"normal"`, the default) or italic. A family with no italic file draws its upright file slanted. */
    fontStyle?: "normal" | "italic";
    textShadow?: TextShadowProp;
    bind?: TextBindProp;
    styleRanges?: StyleRangesProp;
    id?: string;
    focusNeighbors?: FocusNeighborsProp;
    visibleWhen?: WidgetCondition;
    role?: WidgetRole;
    mask?: boolean;
  };
  /** Build a `text` widget descriptor. Pure: returns data retained by Rust after manifest/setup load. */
  export function Text(props: TextProps): WidgetDescriptor;
  /** Props for `Panel`. `fill` is required RGBA/token color; `border` is optional 9-slice data; `bind` may replace fill from a numeric RGBA state value. */
  export type PanelProps = { fill: WidgetColor; border?: BorderProp; bind?: PanelBindProp; styleRanges?: StyleRangesProp; id?: string; focusNeighbors?: FocusNeighborsProp; visibleWhen?: WidgetCondition; role?: WidgetRole };
  /** Build a solid panel widget descriptor. Pure; no engine side effect. */
  export function Panel(props: PanelProps): WidgetDescriptor;
  /** Props for `Image`. `asset` is a UI texture key. Exactly one accessible-name path is required: `label` for meaningful images or `decorative: true` for ignored imagery. */
  export type ImageProps = { asset: string; width?: number; height?: number; id?: string; focusNeighbors?: FocusNeighborsProp; visibleWhen?: WidgetCondition; role?: WidgetRole } & ({ label: string; decorative?: never } | { decorative: true; label?: never });
  /** Build an image widget descriptor. Without `width` / `height` (logical-reference px) it takes the texture asset's natural size; one keeps the source aspect; both give an exact box. */
  export function Image(props: ImageProps): WidgetDescriptor;
  /** Props for `Spacer`. `flexGrow` is a finite proportional share of leftover space; defaults to 1. */
  export type SpacerProps = { flexGrow?: number; id?: string; visibleWhen?: WidgetCondition; role?: WidgetRole };
  /** Build a spacer widget descriptor. */
  export function Spacer(props?: SpacerProps): WidgetDescriptor;
  /** Props for `Glyph`. `command` is a command ID. `textShadow` applies when the glyph draws as a text label, not as art. */
  export type GlyphProps = { command: CommandId; id?: string; visibleWhen?: WidgetCondition; textShadow?: TextShadowProp };
  /** The glyph for a command on the player's current device: the mod's art for the input bound to it, else that input's label, else nothing when it is unbound there or irrelevant. Follows rebinding and the confirm/cancel swap. */
  export function Glyph(props: GlyphProps): WidgetDescriptor;
  /** One `Button.valueText` case: `text` shows while every condition in `when` holds. An absent or empty `when` always holds. */
  export type ValueTextCase = { when?: WidgetCondition[]; text: LocalizedText };
  /** Props for `Button`. `id` is required for focus/activation. `onPress` accepts a `defineReaction` handle, bare reaction name, or reserved `ui.*` action. A press may not change the game or write a per-player slot; a debug engine refuses to load a button that would. Exactly one of `label` or `labelledBy` is required. `valueText` makes the visible text follow state: the first case whose conditions all hold, else `label`. `disabled`, a boolean or a Bool expression, makes it non-interactive. */
  export type ButtonProps = { id: string; onPress: ReactionHandleRef | Transaction | PlayerRequest | string; repeatOnHold?: RepeatPolicyProp; focusNeighbors?: FocusNeighborsProp; selected?: WidgetCondition; checked?: WidgetCondition; bind?: WidgetCondition; styleRanges?: StyleRangesProp; disabled?: boolean | BoolExpression; visibleWhen?: WidgetCondition; role?: WidgetRole; valueText?: ValueTextCase[]; textShadow?: TextShadowProp } & ({ label: LocalizedText; labelledBy?: never } | { labelledBy: string; label?: never });
  /** Build an interactive button descriptor. Pure; activation is resolved by the app at runtime. */
  export function Button(props: ButtonProps): WidgetDescriptor;
  export type SliderValueDisplay = { min: number; max: number; suffix?: string; decimalPlaces?: number };
  /** Props for `Slider`. `bind` is writable numeric state, or a local cell to display. `min`, `max`, and `step` are finite numbers. Exactly one of `label` or `labelledBy` is required. `textShadow` covers the label and the value text. */
  export type SliderProps = { id: string; bind: SliderBindProp; min: number; max: number; step: number; valueDisplay?: SliderValueDisplay; capturesNav?: string[]; focusNeighbors?: FocusNeighborsProp; disabled?: boolean | BoolExpression; visibleWhen?: WidgetCondition; role?: WidgetRole; textShadow?: TextShadowProp } & ({ label: LocalizedText; labelledBy?: never } | { labelledBy: string; label?: never });
  /** Build an interactive slider descriptor. Pressing or dragging the track with the left mouse button sets the value; list nav wires in `capturesNav` so keyboard and gamepad can step it too. Values land on `min` plus whole steps, or on `max`. A slider bound to a local cell displays it, but input cannot change it. `disabled`, a boolean or a Bool expression, makes it non-interactive. */
  export function Slider(props: SliderProps): WidgetDescriptor;
  /** Linear retained-UI exit fade for a `Bar` with `visibleWhen`. */
  export type BarExitFade = { durationMs: number };
  /** Props for `Bar`. `width`/`height` are positive logical-reference px; `exitFade` requires `visibleWhen` and fades the retained terminal image linearly. */
  export type BarProps = { bind: BarBindProp; max: BarMaxProp; fill: WidgetColor; background: WidgetColor; width?: number; height?: number; styleRanges?: StyleRangesProp; id?: string; visibleWhen?: WidgetCondition; exitFade?: BarExitFade; role?: WidgetRole };
  /** Build a passive bar descriptor. Displayed fill is `value / max` clamped to `[0, 1]`. */
  export function Bar(props: BarProps): WidgetDescriptor;
  /** Presentation-only linear map from a bound `Ring.radius` source range into visible pixels after tweening. */
  export type RingRadiusRange = { inputMax: number; min: number; max: number };
  /** Props for `Ring`. Geometry is literal or a readonly state/local bind; angles are degrees with 0 at 12 o'clock and positive clockwise. */
  export type RingProps = { diameter: number; radius: number | RingBindProp; radiusRange?: RingRadiusRange; thickness: number | RingBindProp; startAngle?: number | RingBindProp; sweep?: number | RingBindProp; fill: WidgetColor; track?: WidgetColor; id?: string; visibleWhen?: WidgetCondition; role?: WidgetRole };
  /** Build a passive annulus or angular arc descriptor. */
  export function Ring(props: RingProps): WidgetDescriptor;
  /** Props for `Announce`. `priority` defaults to `"polite"`; `visibleWhen` gates whether the live-region message is active. */
  export type AnnounceProps = { priority?: AnnouncePriority; visibleWhen?: WidgetCondition };
  /** Build a non-visual live-region announcement. `text` is positional display text. */
  export function Announce(props: AnnounceProps, text: LocalizedText): WidgetDescriptor;

  export type FocusKind = "linear" | "spatial";
  export type FocusPolicyProp = FocusKind | { policy: FocusKind; wrap?: boolean; repeat?: RepeatPolicyProp };
  /** A vertical scroll viewport for `VStack`/`Grid`: sizes to content up to `maxHeight`, then clips and scrolls. Ignored with a diagnostic on `HStack`. */
  export type ScrollProp = { maxHeight: number };
  /** Props for `VStack`/`HStack`. `gap`/`padding` default to 0, `align` defaults to `"start"`, `width` fixes the stack width in logical-reference pixels, and optional `localState` declares presentation-only cells scoped to this container. */
  export type StackProps = { gap?: WidgetSpacing; padding?: WidgetSpacing; align?: WidgetAlign; width?: number; scroll?: ScrollProp; id?: string; focusNeighbors?: FocusNeighborsProp; focus?: FocusPolicyProp; fill?: WidgetColor; border?: BorderProp; localState?: { scope: string; cells: Record<string, CellInit> }; visibleWhen?: WidgetCondition; role?: WidgetRole };
  /** Props for `Grid`. `cols` is required and must be an integer >= 1; children flow row-major. */
  export type GridProps = { gap?: WidgetSpacing; padding?: WidgetSpacing; align?: WidgetAlign; id?: string; focusNeighbors?: FocusNeighborsProp; focus?: FocusPolicyProp; cols: number; scroll?: ScrollProp; visibleWhen?: WidgetCondition; role?: WidgetRole };
  /** Build a vertical stack descriptor. `children` is positional, not a prop. */
  export function VStack(props?: StackProps, children?: WidgetDescriptor[]): WidgetDescriptor;
  /** Build a horizontal stack descriptor. `children` is positional, not a prop. */
  export function HStack(props?: StackProps, children?: WidgetDescriptor[]): WidgetDescriptor;
  /** Build a grid descriptor. `children` is positional, not a prop. */
  export function Grid(props: GridProps, children?: WidgetDescriptor[]): WidgetDescriptor;

  export type WidgetAnchor = "topLeft" | "top" | "topRight" | "left" | "center" | "right" | "bottomLeft" | "bottom" | "bottomRight";
  export type WidgetCaptureMode = "capture" | "passthrough";
  /** A tree's background. `image` is a UI image key (the same namespace as `Image({ asset })`). It fills the whole window with cover fit (scaled to fill, cropped to keep its aspect), beneath the tree's widgets, ignoring `anchor` and `offset`. Decorative: no focus or accessibility node. A missing image draws nothing. */
  export type TreeBackground = { image: string };
  /** Props for `Tree`. `anchor` and `offset` place the root against the window: corner and edge anchors sit on its corners and edges, in logical UI px (1280x720 at 16:9, scaled uniformly). `captureMode` defaults to `"passthrough"`; `initialFocus` names a widget id; `textEntryTarget` is a writable string state ref; `restoreOnReturn` (on by default) returns focus to the control it left when a tree pushed above closes, and `false` lands on `initialFocus` instead. `background` draws one UI image across the whole window beneath the tree. */
  export type TreeProps = { anchor: WidgetAnchor; offset: [number, number]; captureMode?: WidgetCaptureMode; initialFocus?: string; textEntryTarget?: Ref<string>; accessibleName?: string; role?: WidgetRole; restoreOnReturn?: boolean; background?: TreeBackground };
  export type AnchoredTreeDescriptor = { anchor: WidgetAnchor; offset: [number, number]; root: WidgetDescriptor; captureMode?: WidgetCaptureMode; initialFocus?: string; textEntryTarget?: string; accessibleName?: string; role?: WidgetRole; restoreOnReturn?: boolean; background?: TreeBackground };
  /** Wrap a root widget in an anchored tree placement envelope. Pure; registration happens through `defineUiTree` and manifest data. */
  export function Tree(props: TreeProps, root: WidgetDescriptor): AnchoredTreeDescriptor;
  /** Props accepted by `defineUiTree`. `name` is the registry key; `tree` is from `Tree`; `alwaysOn` renders as a base layer such as HUD; `hideBelow` visually occludes retained lower pushed trees. */
  export type UiTreeRegistrationProps<Name extends string = string> = { name: Name; tree: AnchoredTreeDescriptor; alwaysOn?: boolean; hideBelow?: boolean };
  export type UiTreeRegistration<Name extends string = string> = ModUiTree & { readonly name: Name };
  /** Build a UI-tree registration object. Pure; include the result in `ModManifest.uiTrees` or `setupLevel().uiTrees` to register it. */
  export function defineUiTree<const Name extends string>(registration: UiTreeRegistrationProps<Name>): UiTreeRegistration<Name>;

  export type StateBindOptionsFor<T> =
    T extends number ? { format?: string; decimalPlaces?: number; tween?: NumberTween; slot?: never; local?: never; kind?: never } :
    T extends NumericArrayStateValue ? { tween?: ColorTween; slot?: never; local?: never; kind?: never } :
    T extends ScalarStateValue ? { format?: string; slot?: never; local?: never; kind?: never } :
    never;
  /** Compose bind-only options onto a state ref. Pure; it emits `{ slot, ...options }` for widget props and never reads live state. */
  export function bindState<T>(ref: ComputedRef<T>): ComputedRef<T>;
  export function bindState<T, Options extends StateBindOptionsFor<T>>(ref: ComputedRef<T>, options: Options): ComputedRef<T> & Omit<Options, "slot" | "local">;
  /** Build a scalar equality predicate for `visibleWhen`, `selected`, or `checked`. */
  export function stateEquals<T extends PredicateValue>(ref: ComputedRef<T>, value: T): Predicate;
  /** Build a numeric comparison predicate on a Number state ref, e.g. `stateCompare(player.assistProgress, "greaterThan", 0)`. Throws on a non-number ref, an unknown op, or a non-finite `value`. */
  export function stateCompare(ref: ComputedRef<number>, op: PredicateCompareOp, value: number): Predicate;
  type CellInit = number | boolean | string | [number, number, number, number];
  export type LocalStateHandle<T extends CellInit> = { get(): LocalBindRef; set(value: T): SystemReactionStep; is(value: T): Predicate };
  export type LocalStateBundle<I extends Record<string, CellInit>> = { scope: { scope: string; cells: I }; cells: { [K in keyof I]: LocalStateHandle<I[K]> } };
  /** Declare presentation-local cells. `init` keys are cell names; values may be number, boolean, string, or RGBA tuple. Pure; cells live only inside the nearest container using the returned `scope`. */
  export function createLocalState<I extends Record<string, CellInit>>(init: I): LocalStateBundle<I>;
  export function Switch(cell: LocalStateHandle<string>, map: Record<string, WidgetDescriptor>): WidgetDescriptor[];
  /** Unroll a widget once per row of an engine list (`getGameState().session.players`) up to its capacity. A row shows only while its `present` flag and any `visibleWhen` it declares hold; its authored ids get the suffix `.<row>`, and same-row `labelledBy` / `focusNeighbors` targets follow. `i` counts from 0. */
  export function forEach<Row extends { readonly present: ComputedRef<boolean> }>(list: StateList<Row>, build: (row: Row, i: number) => WidgetDescriptor): WidgetDescriptor[];
  export const ui: { createLocalState: typeof createLocalState };
  export function getGameState(): GameStateRefs;

  /** Build a state-crossing watcher for numeric refs. `condition` gives exactly one finite `below` or `above` threshold; optional `max` is a finite denominator. `fire` accepts reaction handles or names. */
  export function onStateCrossing(ref: ComputedRef<number>, condition: CrossingCondition, fire: (Reaction<{}> | Reaction<CrossingParams> | string)[]): CrossingDescriptor;
  /** Build a watcher from a Bool-valued predicate over live store slots: a fluent value such as `read(player.swimming)` or `read(player.health).lt(25)`, or a raw `runtime.*` node. It fires on false-to-true edges and re-arms after the predicate returns false. A predicate already true at registration only arms; it must later return false, then true, to fire. */
  export function onStateCrossing(predicate: RuntimeValue | BoolRef, fire: (Reaction<{}> | Reaction<CrossingParams> | string)[], options?: CrossingOptions): CrossingDescriptor;
  /** Options for `playSound`: `bus` routes to a mixer bus (SFX when omitted); `at: on.emitter` positions the sound where the named gameplay event happened, on the SFX bus. */
  export type PresentationAudience = ActivatorsTarget | TriggerTarget | PlayerTarget | "everyone";
  export type PresentationOptions = { audience?: PresentationAudience };
  export type AudienceScope<A> = (Extract<A, ActivatorsTarget> extends never ? {} : Pick<TriggerEventParams, "activators">) & (Extract<A, TriggerTarget> extends never ? {} : Pick<TriggerEventParams, "trigger">) & (Extract<A, PlayerTarget> extends never ? {} : PlayerEventParams);
  export type PlaySoundOptions = PresentationOptions & { bus?: string; at?: EmitterTarget };
  export type PresentationBody<O extends PresentationOptions> = SystemReactionStep<AudienceScope<O["audience"]>>;
  export type SoundBody<O extends PlaySoundOptions> = SystemReactionStep<AudienceScope<O["audience"]> & (Extract<O["at"], EmitterTarget> extends never ? {} : EmitterParams)>;
  /** Play sound on its default or explicit audience, optionally at the event emitter. */
  export function playSound<O extends PlaySoundOptions = {}>(sound: string, options?: O): SoundBody<O>;
  export function rumble<O extends PresentationOptions = {}>(strong: number, durationMs: number, weak?: number | null, options?: O): PresentationBody<O>;
  export function flashScreen<O extends PresentationOptions = {}>(color: [number, number, number, number], durationMs: number, options?: O): PresentationBody<O>;
  export function vignette<O extends PresentationOptions = {}>(strength: number, durationMs: number, color?: [number, number, number] | null, options?: O): PresentationBody<O>;
  export function screenShake<O extends PresentationOptions = {}>(amplitude: number, durationMs: number, frequency?: number | null, options?: O): PresentationBody<O>;
  /** Push UI tree `tree` as a modal; optional `onCommit` names a reaction fired on commit, held to what a button's press may run, or is the transaction or player request the commit asks the host for. A trigger or player event opens it for the players who set it off, or for `audience`, once however often it runs. Unknown tree names warn and no-op. */
  export function showDialog<O extends PresentationOptions = {}>(tree: string, onCommit?: string | Transaction | PlayerRequest | null, options?: O): PresentationBody<O>;
  export const KEYBOARD_TREE: "keyboard";
  export const CLOSE_DIALOG_ACTION: "ui.closeDialog";
  export const EXIT_TO_DESKTOP_ACTION: "ui.exitToDesktop";
  /** Reserved `Button.onPress` action for quitting to the frontend menu, resolved by role: single-player returns to the frontend, a host ends the session then returns, a connected client leaves the session. */
  export const QUIT_TO_MENU_ACTION: "ui.quitToMenu";
  /** Reserved `Button.onPress` action that opens the engine accessibility panel. */
  export const OPEN_ACCESSIBILITY_ACTION: "ui.openAccessibility";
  /** Reserved `Button.onPress` action that opens the engine controls panel. */
  export const OPEN_CONTROLS_ACTION: "ui.openControls";
  /** Accessibility toggles a menu button may cycle. */
  export type AccessibilityToggleField = "reduceMotion" | "flashLimiter" | "monoAudio";
  /** Accessibility numeric fields a mod menu button may step, each within its range ([0, 1], or [1, 3] for `holdTimingScale`). */
  export type AccessibilityNumericField = "screenShakeScale" | "viewFeelScale" | "masterVolume" | "sfxVolume" | "musicVolume" | "uiVolume" | "holdTimingScale";
  /** Reserved operations for the engine display-mode picker and confirmation. */
  export type DisplayModeOperation = "next" | "previous" | "apply" | "keep" | "revert";
  /**
   * Build a reserved `ui.displayMode.<op>` action. `next`/`previous` browse without saving;
   * `apply` commits the selection (exclusive opens the engine confirmation).
   */
  export function displayModeAction<O extends DisplayModeOperation>(op: O): `ui.displayMode.${O}`;

  /** The reserved `onPress` action for one accessibility field. Toggles `cycle`; numeric fields `increase` or `decrease`. */
  export function accessibilityAction<F extends AccessibilityToggleField>(field: F, op: "cycle"): `ui.accessibility.cycle.${F}`;
  export function accessibilityAction<F extends AccessibilityNumericField, O extends "increase" | "decrease">(field: F, op: O): `ui.accessibility.${O}.${F}`;
  /** Open the engine keyboard modal. Optional `onCommit` names a reaction fired when text entry commits, or is the transaction or player request the commit asks the host for. Optional `target` is the writable String slot the entry is for: the keyboard opens with its text, and commit copies the entry into it. */
  export function openTextEntry(onCommit?: string | Transaction | PlayerRequest | null, target?: Ref<string>): SystemReactionStep;
  /** Push a menu tree by registry name, for the same players as `showDialog`. Unknown tree names warn and no-op. */
  export function openMenu<O extends PresentationOptions = {}>(tree: string, options?: O): PresentationBody<O>;
  /** Pop the active modal. Empty stack warns and no-ops. */
  export function closeDialog(): SystemReactionStep;
  /** Queue a catalog map load. `id` must match a committed `ModMapEntry.id`; unknown ids warn and no-op. */
  export function loadLevel(id: string): SystemReactionStep;
  /** Reload the active level from retained catalog id or raw dev path. No active level means no-op. */
  export function restartLevel(): SystemReactionStep;
  /** Return to the frontend menu and reload its optional backdrop level. Navigation outside a session: a host and a connected client refuse it, so end a co-op run with `[endSession(), returnToFrontend()]`. */
  export function returnToFrontend(): SystemReactionStep;
  /** Leave the co-op session. Membership only, never navigates: a connected client closes its connection and lands at the frontend as single-player; a host warns and stays; single-player ignores it. */
  export function leaveSession(): SystemReactionStep;
  /** End the co-op session. Membership only, never navigates: a host closes every client's connection and stays in its level as single-player; a connected client refuses it (it leaves with `leaveSession()`); single-player ignores it. */
  export function endSession(): SystemReactionStep;
  /** Host a co-op session from the frontend: a single-player machine at its frontend starts a new hosted run, protected by `session.hostPassword` when it is not empty. Pressed while a left level unloads or an ended host's connections close, it waits (`session.connection` reads `connecting`); anywhere else, in another role or with a press already waiting, it warns and changes nothing. Machine-local. */
  export function hostSession(): SystemReactionStep;
  /** Join the co-op host at `session.joinAddress` (IPv4, port optional) from the frontend, answering its password from `session.joinPassword`. Saves the world and character first; `session.connection`, `session.waitReason` and `session.endCause` say how it goes. Waits and refuses as `hostSession()` does. Machine-local. */
  export function joinSession(): SystemReactionStep;
  /** Continue the run in slot `index` (the 0-based `forEach` row of `getGameState().saves.runs`): select its character, then load the level or checkpoint it last reached. A save verb, frontend-only: inside a played level and on a connected client it is refused with a warning. While hosting at the frontend it continues only the host character's own run, and clients follow. */
  export function continueRun(index: number): SystemReactionStep;
  /** Start a new run in slot `index` (0-based `forEach` row) at catalog map `level`, with the selected character as it stands: an existing character makes it New Game Plus. Resets run-scoped slots and faction sentiment. Writes only into an empty slot or the selected character's own run. A save verb, frontend-only: refused with a warning inside a played level and on a connected client; permitted while hosting at the frontend. */
  export function newRun(index: number, level: string): SystemReactionStep;
  /** Delete the run in slot `index` (0-based `forEach` row). Permitted on an unreadable slot. A save verb, frontend-only: refused with a warning inside a played level, on a connected client and while hosting. */
  export function deleteRun(index: number): SystemReactionStep;
  /** Select the character in slot `index` (0-based `forEach` row of `getGameState().saves.characters`). A save verb, frontend-only: refused with a warning inside a played level, on a connected client and while hosting. */
  export function selectCharacter(index: number): SystemReactionStep;
  /** Create a character in empty slot `index` (0-based `forEach` row), named from `ui.textEntry` when this step fires, and select it; a later step that empties the entry keeps the name. Refused into an occupied slot. A save verb, frontend-only: refused with a warning inside a played level, on a connected client and while hosting. */
  export function createCharacter(index: number): SystemReactionStep;
  /** Delete the character in slot `index` (0-based `forEach` row). Permitted on an unreadable slot. A save verb, frontend-only: refused with a warning inside a played level, on a connected client and while hosting. */
  export function deleteCharacter(index: number): SystemReactionStep;
  /** Reach checkpoint `name`: the host or single player saves the run at it, then the character and the world file (outside an active run, the character and world file only); a connected client changes nothing. The `player_spawn`s with `checkpoint=<name>` form its arrival set for Continue, respawns and late joiners. */
  export function checkpoint(name: string): SystemReactionStep;
  /** Save the run as it stands, then the character and the world file, without moving where the player returns: Continue still arrives at the level and checkpoint last reached. Run by the host or single player; outside a played level and on a connected client it changes nothing and warns once. */
  export function saveRun(): SystemReactionStep;
  export function appendText(ref: Ref<string>, text: string): SystemReactionStep;
  export function backspaceText(ref: Ref<string>): SystemReactionStep;
  export function clearText(ref: Ref<string>): SystemReactionStep;
}
