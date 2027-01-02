// QuickJS SDK prelude entry.
//
// This file is bundled by `postretro-script-compiler --prelude` and every named
// export is rewritten to `globalThis.<name> = <name>`. It intentionally exports
// more than the public root `postretro` module while imports are stripped
// without alias rewriting. In particular, UI names remain here only as
// implementation plumbing for existing TypeScript authoring. The public root
// module surface is decided by `sdk/lib/index.ts` and `sdk/types/postretro.d.ts`.
//
// Once the compiler rewrites `postretro/ui` imports to explicit aliases instead
// of relying on globals, remove the UI re-exports from this prelude entry.

export * from "./index";

export type { LocalizedText } from "./ui/text";

export type {
  WidgetColor,
  WidgetSpacing,
  TextShadowProp,
  WidgetAlign,
  WidgetEasing,
  ScalarStateValue,
  NumericArrayStateValue,
  ComputedRef,
  Ref,
  NumberTween,
  ColorTween,
  TextBindProp,
  PanelBindProp,
  SliderBindProp,
  BarBindProp,
  RingBindProp,
  RingRadiusRange,
  BarMaxProp,
  LocalBindRef,
  FactBindRef,
  PredicateValue,
  Predicate,
  WidgetCondition,
  WidgetRole,
  AnnouncePriority,
  StyleRangeEntry,
  StyleRangesProp,
  BorderProp,
  FocusNeighborsProp,
  RepeatPolicyProp,
  ReactionHandleRef,
  WidgetDescriptor,
  TextProps,
  PanelProps,
  ImageProps,
  SpacerProps,
  GlyphProps,
  ButtonProps,
  ValueTextCase,
  SliderProps,
  BarProps,
  RingProps,
  AnnounceProps,
} from "./ui/widgets";
export type { BoolExpression, NumberExpression } from "./ui/expressions";
export { Text, Panel, Image, Spacer, Glyph, Button, Slider, Bar, Ring, Announce } from "./ui/widgets";

export type {
  FocusKind,
  FocusPolicyProp,
  StackProps,
  GridProps,
} from "./ui/layout";
export { VStack, HStack, Grid } from "./ui/layout";

export type {
  WidgetAnchor,
  WidgetCaptureMode,
  TreeProps,
  TreeBackground,
  AnchoredTreeDescriptor,
  UiTreeRegistrationProps,
  UiTreeRegistration,
} from "./ui/tree";
export { Tree, defineUiTree } from "./ui/tree";

export type {
  PresentationTemplateProps,
  PresentationTemplate,
  OverlayEntity,
  DamagedEnemiesProps,
  DamagedEnemiesSource,
  AssistableTeammatesSource,
  PresentationOverlaySource,
  PresentationOverlay,
  PresentationFactApi,
  NumberFactOptions,
  ScalarFactOptions,
} from "./ui/presentation";
export {
  assistableTeammates,
  defineOverlay,
  definePresentationTemplate,
  damagedEnemies,
  fact,
} from "./ui/presentation";
export { present } from "./data_script";

export type {
  LocalStateHandle,
  LocalStateBundle,
  StateBindOptionsFor,
} from "./ui/state";
export { bindState, stateEquals, stateCompare, createLocalState, ui, Switch, forEach } from "./ui/state";

export type { TextShadow, ThemeTextShadow } from "./ui/text_shadow";

export type {
  ThemeColorValue,
  ThemeDefinition,
  ThemeTokenTree,
  ThemeTextShadowTree,
  DesignTokens,
  DefinedTheme,
} from "./ui/theme";
export { defineTheme, getDesignTokens } from "./ui/theme";

export type {
  CrossingCondition,
  CrossingOptions,
  CrossingDescriptor,
  PlaySoundOptions,
  DisplayModeOperation,
} from "./ui/reactions";
export {
  onStateCrossing,
  playSound,
  rumble,
  flashScreen,
  vignette,
  screenShake,
  showDialog,
  openTextEntry,
  KEYBOARD_TREE,
  CLOSE_DIALOG_ACTION,
  EXIT_TO_DESKTOP_ACTION,
  QUIT_TO_MENU_ACTION,
  OPEN_ACCESSIBILITY_ACTION,
  OPEN_CONTROLS_ACTION,
  accessibilityAction,
  displayModeAction,
  openMenu,
  closeDialog,
  loadLevel,
  restartLevel,
  returnToFrontend,
  leaveSession,
  endSession,
  hostSession,
  joinSession,
  continueRun,
  newRun,
  deleteRun,
  selectCharacter,
  createCharacter,
  deleteCharacter,
  checkpoint,
  saveRun,
  appendText,
  backspaceText,
  clearText,
} from "./ui/reactions";

// `postretro/audio`: installed as globals for stripped imports, never part of
// the root `postretro` module surface.
export type { GhostAudioFields } from "./audio";
export { setGhostAudio } from "./audio";

// `postretro/sky`: installed as globals for stripped imports, never part of
// the root `postretro` module surface.
export type {
  BlinkHelper,
  BlinkOptions,
  DrivenByHelper,
  DrivenByOptions,
  HorizonLayer,
  OverheadLayer,
  Sky,
  SkyColor,
  SkyControl,
  SkyDeclaration,
  SkyDrivenNumber,
  SkyGlow,
  SkyLayer,
  SkyLayers,
  SkyOrderPlace,
  SkyTransition,
  SkyVisible,
  StreakHelper,
  StreakOptions,
} from "./sky";
export {
  defineSky,
  defineSkyLayer,
  defineSkyControl,
  overheadLayer,
  horizonLayer,
  drivenBy,
  streak,
  blink,
} from "./sky";

// `postretro/combat`: installed as globals for stripped imports, never part of
// the root `postretro` module surface.
export {
  playerFaction,
  defaultEnemyFaction,
  defineFaction,
  sentiment,
  friendlyFire,
  setSentiment,
  adjustSentiment,
  setFriendlyFire,
} from "./combat";
