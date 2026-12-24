
  // -------------------------------------------------------------------------
  // UI manifest wire types used by `ModManifest.uiTrees` / `LevelManifest.uiTrees`.
  //
  // Root `postretro` intentionally exposes only data shapes needed by manifest
  // declarations. UI authoring factories, layout helpers, state helpers,
  // reactions, and theme helpers are excluded from this root module; they live
  // behind the `postretro/ui` surface. The QuickJS prelude still installs
  // UI globals from `sdk/lib/prelude.ts` as temporary implementation plumbing
  // while import stripping lacks alias rewriting.

  /** The flat `kind`-tagged descriptor retained by Rust after setup. */
  export type WidgetDescriptor = { kind: string; [field: string]: unknown };
  /** Accessibility role override carried on widget and tree descriptors. */
  export type WidgetRole = "tab" | "tablist" | "checkbox" | "radio" | "listitem" | "button" | "slider" | "progressbar" | "image" | "group" | "none";
  /** Tree viewport anchor. */
  export type WidgetAnchor = "topLeft" | "top" | "topRight" | "left" | "center" | "right" | "bottomLeft" | "bottom" | "bottomRight";
  /** Tree input behavior. */
  export type WidgetCaptureMode = "capture" | "passthrough";
  /** Tree background: `image` is a UI image key (the `Image({ asset })` namespace), drawn full-window with cover fit beneath the tree's widgets. Decorative; a missing image draws nothing. */
  export type TreeBackground = { image: string };
  /** Flat `AnchoredTree` manifest envelope stored in UI registries. */
  export type AnchoredTreeDescriptor = {
    anchor: WidgetAnchor;
    offset: [number, number];
    root: WidgetDescriptor;
    captureMode?: WidgetCaptureMode;
    initialFocus?: string;
    textEntryTarget?: string;
    accessibleName?: string;
    role?: WidgetRole;
    restoreOnReturn?: boolean;
    background?: TreeBackground;
  };
  /** A cubic easing curve: how a passive world-anchored presentation template rises, or how a glow follows visual heat. */
  export type PresentationEasing = "linear" | "easeIn" | "easeOut" | "easeInOut";
  /** VM-free passive template resolved by the impact and renderer registries. `motion.rise` and `spawnScatter.radius` are device pixels, not world metres. */
  export type PresentationTemplate = {
    id: string;
    root: WidgetDescriptor;
    lifetimeMs: number;
    motion: { rise: number; easing: PresentationEasing };
    fade: { startMs: number };
    spawnScatter: { radius: number };
    /** Overlay-only authored socket (optional) and vertical world offset. */
    worldAnchor?: { socket?: string; offsetY: number };
  };
  /** Recently damaged target source. Shield values remain raw IR expressions. */
  export type DamagedEnemiesOverlay = {
    kind: "damagedEnemies";
    lingerMs: number;
    hideAtFull: boolean;
    shield?: { value: RuntimeValue; max: RuntimeValue };
  };
  /** Marker over every remote teammate who can be assisted; stamps the `inRange` Bool fact. */
  export type AssistableTeammatesOverlay = { kind: "assistableTeammates" };
  /** Passive overlay declaration. The declaration is host-local and never crosses the wire. In single player it is local; in co-op the host selects damaged enemies for every machine, while assistable-teammate markers are derived on each machine. */
  export type PresentationOverlay = {
    over: DamagedEnemiesOverlay | AssistableTeammatesOverlay;
    template: string;
    maxVisible: number;
  };
  /** `ModManifest.presentationOverlays`: one overlay, or an array with at most one per source kind. */
  export type PresentationOverlays = PresentationOverlay | readonly PresentationOverlay[];
  /** Files for one style of a font family: one path, or a map from weight (a whole number from 1 to 1000) to path. A plain path to a variable file supplies its whole weight range; a plain path to a static file supplies the one weight that file declares. A file under a weight key draws only at that weight. Paths are relative to the mod root. */
  export type FontFiles = string | { [weight: number]: string; normal?: never; italic?: never };
  /** One font family: the files for its upright style alone, or `{ normal, italic }`. `normal` is required, and style keys never mix with weight keys. */
  export type FontFamily = FontFiles | { normal: FontFiles; italic?: FontFiles; [weight: number]: never };
