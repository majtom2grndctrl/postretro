--!strict
-- UI widget factories (M13 G1a, Task 3): capitalized constructors for the nine
-- non-container widget kinds -- Text, Panel, Image, Button, Slider, Bar, Ring, Spacer, Announce,
-- Glyph.
-- (Containers -- VStack/HStack/Grid -- live in `layout.luau`.) Each takes
-- a props table validated synchronously (throwing a
-- field-named error), documented defaults, a plain descriptor table whose keys
-- are the camelCase wire form of the matching `postretro-ui` descriptor `Widget`
-- variant. Exported as members of a returned module table (the `UiReactionsSdk`
-- / `reactions.luau` precedent) so a future loader installs them as globals.
--
-- Pure builders: constructing a widget has no engine side effect. Bound props
-- accept state references, presentation-local cells, or producer-stamped facts.
-- Fact refs are legal only in presentation templates; ordinary UI-tree drains
-- reject them.
-- `Button.onPress` accepts a reaction handle (a table with `.name`)
-- or a bare name string. Self-contained: the Luau prelude has no module loader, so the
-- validation helpers and shared types are redeclared here (not required across).
-- See: context/lib/ui.md · context/lib/scripting.md §7

--- The type of every user-facing text string (Task 2 alias; redeclared here as
--- the prelude has no cross-module require). `= string` today.
export type LocalizedText = string

export type ColorToken = { __postretroToken: "color", token: string }
export type FontToken = { __postretroToken: "font", token: string }
export type FontWeightToken = { __postretroToken: "fontWeight", token: string }

--- A widget color slot: an inline `{r, g, b, a}` tuple (0-1) or a color token.
export type WidgetColor = { number } | ColorToken

--- A flat descriptor table a widget factory produces.
export type WidgetDescriptor = { [string]: any }

--- Readonly numeric bind for `Ring` geometry. Presentation facts are unsupported.
export type RingBindProp = (ComputedRef<number> | LocalBindRef) & { tween: NumberTween? }

--- Presentation-only linear map for a bound `Ring.radius`.
export type RingRadiusRange = { inputMax: number, min: number, max: number }

export type SliderValueDisplay = {
  min: number,
  max: number,
  suffix: string?,
  decimalPlaces: number?,
}

export type RingProps = {
  diameter: number,
  radius: number | RingBindProp,
  radiusRange: RingRadiusRange?,
  thickness: number | RingBindProp,
  startAngle: (number | RingBindProp)?,
  sweep: (number | RingBindProp)?,
  fill: WidgetColor,
  track: WidgetColor?,
  id: string?,
  visibleWhen: WidgetCondition?,
  role: WidgetRole?,
}

local UiWidgetsSdk = {}
local unwrapThemeToken = rawget(_G, "__postretroUnwrapThemeToken")
if type(unwrapThemeToken) ~= "function" then
  error("widgets.luau: missing internal theme-token validator")
end
local unwrapThemeToken = unwrapThemeToken :: (any, string) -> string?
local readTextShadowProp = rawget(_G, "__postretroReadTextShadowProp") :: (any, string) -> any
if type(readTextShadowProp) ~= "function" then
  error("widgets.luau: missing internal text-shadow validator")
end

-- --- Validation helpers -----------------------------------------------------

local function requireObject(props: any, factory: string)
  if type(props) ~= "table" then
    error(`{factory}: props must be a table`)
  end
end

local function requireString(value: any, field: string, factory: string)
  if type(value) ~= "string" then
    error(`{factory}: \`{field}\` must be a string`)
  end
end

local function requireNonemptyString(value: any, field: string, factory: string)
  if type(value) ~= "string" or #value == 0 then
    error(`{factory}: \`{field}\` must be a nonempty string`)
  end
end

local function requireFiniteNumber(value: any, field: string, factory: string)
  if type(value) ~= "number" or value ~= value or value == math.huge or value == -math.huge then
    error(`{factory}: \`{field}\` must be a finite number`)
  end
end

local F32_MAX = 3.4028234663852886e38

local function requireFiniteF32Number(value: any, field: string, factory: string)
  requireFiniteNumber(value, field, factory)
  if math.abs(value) > F32_MAX then
    error(`{factory}: \`{field}\` must be representable as a finite f32`)
  end
end

local function unwrapToken(value: any, category: string, field: string, factory: string): string?
  if type(value) ~= "table" or value.__postretroToken == nil then
    return nil
  end
  local token = unwrapThemeToken(value, category)
  if token == nil then
    error(`{factory}: \`{field}\` must be a {category} token returned by getDesignTokens(theme)`)
  end
  return token
end

local function requireColor(value: any, field: string, factory: string): any
  local token = unwrapToken(value, "color", field, factory)
  if token ~= nil then
    return token
  end
  if type(value) == "string" then
    error(`{factory}: \`{field}\` must be a color token record, not a raw string`)
  end
  if type(value) == "table" and value.__postretroToken ~= nil then
    error(`{factory}: \`{field}\` must be a color token returned by getDesignTokens(theme)`)
  end
  if type(value) ~= "table" or #value ~= 4 then
    error(`{factory}: \`{field}\` must be a \{r, g, b, a\} tuple or a color token`)
  end
  for i = 1, 4 do
    requireFiniteNumber(value[i], `{field}[{i}]`, factory)
  end
  return value
end

local function requireF32Color(value: any, field: string, factory: string): any
  local color = requireColor(value, field, factory)
  if type(color) == "table" then
    for i = 1, 4 do
      requireFiniteF32Number(color[i], `{field}[{i}]`, factory)
    end
  end
  return color
end

local function requireColorLiteral(value: any, field: string, factory: string)
  if type(value) ~= "table" or #value ~= 4 or value.__postretroToken ~= nil then
    error(`{factory}: \`{field}\` must be a \{r, g, b, a\} tuple`)
  end
  for i = 1, 4 do
    requireFiniteNumber(value[i], `{field}[{i}]`, factory)
  end
end

local function requireFontToken(value: any, field: string, factory: string): string
  local token = unwrapToken(value, "font", field, factory)
  if token == nil then
    if type(value) == "string" then
      error(`{factory}: \`{field}\` must be a font token record, not a raw string`)
    end
    error(`{factory}: \`{field}\` must be a font token`)
  end
  return token
end

local function requireFontWeight(value: any, field: string, factory: string): any
  local token = unwrapToken(value, "fontWeight", field, factory)
  if token ~= nil then
    return token
  end
  if type(value) == "string" then
    error(`{factory}: \`{field}\` must be a fontWeight token record, not a raw string`)
  end
  if type(value) ~= "number" or value % 1 ~= 0 or value < 1 or value > 1000 then
    error(`{factory}: \`{field}\` must be a whole number from 1 to 1000 or a fontWeight token`)
  end
  return value
end

local function validateEasing(value: any, field: string, factory: string)
  if value ~= "linear" and value ~= "easeIn" and value ~= "easeOut" and value ~= "easeInOut" then
    error(`{factory}: \`{field}\` must be one of "linear" | "easeIn" | "easeOut" | "easeInOut"`)
  end
end

local function requireDecimalPlaces(value: any, field: string, factory: string)
  if not finite(value) or value % 1 ~= 0 or value < 0 or value > 6 then
    error(`{factory}: \`{field}\` must be an integer between 0 and 6`)
  end
end

-- The IR node behind a fluent ref or a raw `runtime.*` node; nil for any other value.
local loweredValue = __postretroExpressionRefs.loweredValue
local function expressionNode(value: any): any?
  local node = loweredValue(value)
  return if type(node) == "table" and type(node.op) == "string" then node else nil
end

-- Build a control's `disabled`: `false` and nil are omitted.
local function buildDisabled(value: any, factory: string): any?
  if value == nil or value == false then
    return nil
  end
  if value == true then
    return true
  end
  local node = expressionNode(value)
  if node == nil then
    error(`{factory}: \`disabled\` must be a boolean or a boolean expression`)
  end
  return node
end

-- Resolve a bind prop to its wire source table. `slot`, `local`, and `fact` are
-- checked in descriptor precedence order. `kind` selects optional members:
-- text accepts `format`; panel's
-- tween `from` is a color, others a number. Returns nil when no bind was
-- authored so the factory omits the key.
local function buildBind(bind: any, factory: string, kind: string): any?
  if bind == nil then
    return nil
  end
  if type(bind) ~= "table" then
    error(`{factory}: \`bind\` must be a table`)
  end
  local out: { [string]: any }
  local node = if kind == "text" or kind == "bar" then expressionNode(bind) else nil
  if node ~= nil then
    out = table.clone(node)
  elseif bind.slot ~= nil then
    requireNonemptyString(bind.slot, "bind.slot", factory)
    out = { slot = bind.slot }
  elseif bind["local"] ~= nil then
    requireNonemptyString(bind["local"], "bind.local", factory)
    out = { ["local"] = bind["local"] }
  elseif kind == "scalar" then
    error(`{factory}: scalar bindings must carry \`slot\` or \`local\``)
  else
    requireNonemptyString(bind.fact, "bind.fact", factory)
    out = { fact = bind.fact }
  end

  if kind == "text" and bind.format ~= nil then
    requireString(bind.format, "bind.format", factory)
    out.format = bind.format
  end
  if kind == "text" and bind.decimalPlaces ~= nil then
    requireDecimalPlaces(bind.decimalPlaces, "bind.decimalPlaces", factory)
    out.decimalPlaces = bind.decimalPlaces
  end

  if bind.tween ~= nil then
    if type(bind.tween) ~= "table" then
      error(`{factory}: \`bind.tween\` must be a table`)
    end
    local tw = bind.tween
    if kind == "scalar" then
      requireFiniteF32Number(tw.durationMs, "bind.tween.durationMs", factory)
    else
      requireFiniteNumber(tw.durationMs, "bind.tween.durationMs", factory)
    end
    if tw.durationMs < 0 then
      error(`{factory}: \`bind.tween.durationMs\` must be non-negative`)
    end
    validateEasing(tw.easing, "bind.tween.easing", factory)
    local tween: { [string]: any } = { durationMs = tw.durationMs, easing = tw.easing }
    if tw.from ~= nil then
      if kind == "panel" then
        requireColorLiteral(tw.from, "bind.tween.from", factory)
      elseif kind == "scalar" then
        requireFiniteF32Number(tw.from, "bind.tween.from", factory)
      else
        requireFiniteNumber(tw.from, "bind.tween.from", factory)
      end
      tween.from = tw.from
    end
    out.tween = tween
  end

  return out
end

-- Build one ring geometric scalar: a literal number or a `{ slot }`/`{ local }` bind.
local function buildScalar(value: any, name: string, factory: string): any
  if type(value) == "number" then
    requireFiniteF32Number(value, name, factory)
    return value
  end
  if type(value) ~= "table" then
    error(`{factory}: \`{name}\` must be a finite number or a state/local reference`)
  end
  return buildBind(value, factory, "scalar") :: any
end

-- Validate + clone a `styleRanges` prop, or nil when absent.
local function buildStyleRanges(value: any, factory: string): any?
  if value == nil then
    return nil
  end
  if type(value) ~= "table" then
    error(`{factory}: \`styleRanges\` must be a table`)
  end
  requireFiniteNumber(value.max, "styleRanges.max", factory)
  if type(value.entries) ~= "table" then
    error(`{factory}: \`styleRanges.entries\` must be an array`)
  end
  local entries: { any } = {}
  for i, raw in ipairs(value.entries) do
    if type(raw) ~= "table" then
      error(`{factory}: \`styleRanges.entries[{i}]\` must be a table`)
    end
    local entry: { [string]: any } = {}
    if raw.upTo ~= nil then
      requireFiniteNumber(raw.upTo, `styleRanges.entries[{i}].upTo`, factory)
      entry.upTo = raw.upTo
    end
    if raw.color ~= nil then
      entry.color = requireColor(raw.color, `styleRanges.entries[{i}].color`, factory)
    end
    if raw.pulse ~= nil then
      if type(raw.pulse) ~= "table" then
        error(`{factory}: \`styleRanges.entries[{i}].pulse\` must be a table`)
      end
      requireFiniteNumber(raw.pulse.periodMs, `styleRanges.entries[{i}].pulse.periodMs`, factory)
      entry.pulse = { periodMs = raw.pulse.periodMs }
    end
    if raw.flash ~= nil then
      if type(raw.flash) ~= "table" then
        error(`{factory}: \`styleRanges.entries[{i}].flash\` must be a table`)
      end
      requireFiniteNumber(raw.flash.durationMs, `styleRanges.entries[{i}].flash.durationMs`, factory)
      entry.flash = { durationMs = raw.flash.durationMs }
    end
    entries[i] = entry
  end
  return { max = value.max, entries = entries }
end

-- Validate + clone an optional `focusNeighbors` prop, or nil when empty.
local function buildFocusNeighbors(value: any, factory: string): any?
  if value == nil then
    return nil
  end
  if type(value) ~= "table" then
    error(`{factory}: \`focusNeighbors\` must be a table`)
  end
  local out: { [string]: any } = {}
  local any = false
  for _, dir in ipairs({ "up", "down", "left", "right" }) do
    if value[dir] ~= nil then
      requireNonemptyString(value[dir], `focusNeighbors.{dir}`, factory)
      out[dir] = value[dir]
      any = true
    end
  end
  if not any then
    return nil
  end
  return out
end

local function buildRepeatPolicy(value: any, field: string, factory: string): any
  if type(value) ~= "table" then
    error(`{factory}: \`{field}\` must be a table`)
  end
  requireFiniteNumber(value.initialDelayMs, `{field}.initialDelayMs`, factory)
  requireFiniteNumber(value.intervalMs, `{field}.intervalMs`, factory)
  return { initialDelayMs = value.initialDelayMs, intervalMs = value.intervalMs }
end

local function applyTextShadow(out: { [string]: any }, props: any, factory: string)
  if props.textShadow ~= nil then
    out.textShadow = readTextShadowProp(props.textShadow, factory)
  end
end

-- Append optional `id`/`focusNeighbors` to a leaf descriptor in place.
local function applyFocusFields(out: { [string]: any }, props: any, factory: string)
  if props.id ~= nil then
    requireNonemptyString(props.id, "id", factory)
    out.id = props.id
  end
  local neighbors = buildFocusNeighbors(props.focusNeighbors, factory)
  if neighbors ~= nil then
    out.focusNeighbors = neighbors
  end
end

local ROLES: { [string]: boolean } = {
  tab = true,
  tablist = true,
  checkbox = true,
  radio = true,
  listitem = true,
  button = true,
  slider = true,
  progressbar = true,
  image = true,
  group = true,
  none = true,
}

-- Validate an optional `role` prop, appending it to `out` when present.
local function applyRole(out: { [string]: any }, role: any, factory: string)
  if role == nil then
    return
  end
  if type(role) ~= "string" or not ROLES[role] then
    error(
      `{factory}: \`role\` must be one of "tab" | "tablist" | "checkbox" | "radio" | "listitem" | "button" | "slider" | "progressbar" | "image" | "group" | "none"`
    )
  end
  out.role = role
end

-- Validate + clone a `Predicate` prop (`visibleWhen`/`selected`/`checked`, or a
-- Button `bind`), or nil when absent. The source is `{ slot }` (a store
-- handle/string) or `{ local }`; `equals` is an optional scalar comparand. `slot`
-- wins when present.
local function buildPredicate(value: any, field: string, factory: string): any?
  if value == nil then
    return nil
  end
  if type(value) ~= "table" then
    error(`{factory}: \`{field}\` must be a table`)
  end
  local node = expressionNode(value)
  if node ~= nil then
    return node
  end
  local out: { [string]: any }
  if value.slot ~= nil then
    requireNonemptyString(value.slot, `{field}.slot`, factory)
    out = { slot = value.slot }
  elseif value["local"] ~= nil then
    requireNonemptyString(value["local"], `{field}.local`, factory)
    out = { ["local"] = value["local"] }
  else
    requireNonemptyString(value.fact, `{field}.fact`, factory)
    out = { fact = value.fact }
  end
  if value.equals ~= nil then
    local e = value.equals
    if type(e) ~= "number" and type(e) ~= "boolean" and type(e) ~= "string" then
      error(`{factory}: \`{field}.equals\` must be a number, boolean, or string`)
    end
    if type(e) == "number" and (e ~= e or e == math.huge or e == -math.huge) then
      error(`{factory}: \`{field}.equals\` number must be finite`)
    end
    out.equals = e
  end
  if value.compare ~= nil then
    if value.equals ~= nil then
      error(`{factory}: \`{field}\` cannot carry both \`equals\` and \`compare\``)
    end
    local c = value.compare
    if type(c) ~= "table" then
      error(`{factory}: \`{field}.compare\` must be an object`)
    end
    local op = c.op
    if op ~= "greaterThan" and op ~= "lessThan" and op ~= "atLeast" and op ~= "atMost" then
      error(`{factory}: \`{field}.compare.op\` must be one of greaterThan, lessThan, atLeast, atMost`)
    end
    local v = c.value
    if type(v) ~= "number" or v ~= v or v == math.huge or v == -math.huge then
      error(`{factory}: \`{field}.compare.value\` must be a finite number`)
    end
    out.compare = { op = op, value = v }
  end
  return out
end

local function buildBarMax(value: any, factory: string): any
  if type(value) == "number" then
    requireFiniteNumber(value, "max", factory)
    return value
  end
  if type(value) ~= "table" then
    error(`{factory}: \`max\` must be a finite number, a state reference, or an expression`)
  end
  local node = expressionNode(value)
  if node ~= nil then
    return node
  end
  requireNonemptyString(value.slot, "max.slot", factory)
  return { slot = value.slot }
end

-- Append an optional `visibleWhen` predicate + `role` shared by every widget.
local function applyA11yFields(out: { [string]: any }, props: any, factory: string)
  local visibleWhen = buildPredicate(props.visibleWhen, "visibleWhen", factory)
  if visibleWhen ~= nil then
    out.visibleWhen = visibleWhen
  end
  applyRole(out, props.role, factory)
end

-- Validate a 9-slice border prop, returning the wire table. Exported for reuse
-- by `layout.luau` stacks (which redeclare the helper -- see that file).
local function validateBorder(value: any, factory: string): any
  if type(value) ~= "table" then
    error(`{factory}: \`border\` must be a table`)
  end
  requireString(value.texture, "border.texture", factory)
  if type(value.slice) ~= "table" or #value.slice ~= 4 then
    error(`{factory}: \`border.slice\` must be a \{left, top, right, bottom\} tuple`)
  end
  for i = 1, 4 do
    requireFiniteNumber(value.slice[i], `border.slice[{i}]`, factory)
    if value.slice[i] < 0 then
      error(`{factory}: \`border.slice[{i}]\` must be non-negative`)
    end
  end
  local out: any = {
    texture = value.texture,
    slice = value.slice,
    tint = requireColor(value.tint, "border.tint", factory),
  }
  if value.scale ~= nil then
    requireFiniteNumber(value.scale, "border.scale", factory)
    if value.scale <= 0 then
      error(`{factory}: \`border.scale\` must be greater than zero`)
    end
    out.scale = value.scale
  end
  if value.drawCenter ~= nil then
    if type(value.drawCenter) ~= "boolean" then
      error(`{factory}: \`border.drawCenter\` must be a boolean`)
    end
    out.drawCenter = value.drawCenter
  end
  return out
end
UiWidgetsSdk.validateBorder = validateBorder

-- `value` as the handle a press asks the host by, when it is one: a transaction
-- or a player request.
local function askHandle(value: any): any?
  if type(value) ~= "table" or type(value.name) ~= "string" then
    return nil
  end
  if value.kind ~= "transaction" and value.kind ~= "playerRequest" then
    return nil
  end
  return { kind = value.kind, name = value.name }
end

-- Read a reaction name from a handle (`.name`) or accept a bare name string.
local function resolveReactionName(value: any, factory: string): string
  if type(value) == "string" then
    if #value == 0 then
      error(`{factory}: \`onPress\` must be a nonempty reaction name`)
    end
    return value
  end
  if type(value) == "table" and type(value.name) == "string" then
    if #value.name == 0 then
      error(`{factory}: \`onPress\` handle has an empty \`.name\``)
    end
    return value.name
  end
  error(`{factory}: \`onPress\` must be a reaction, transaction or player request handle, or a reaction-name string`)
end
UiWidgetsSdk.resolveReactionName = resolveReactionName

-- --- Text -------------------------------------------------------------------

--- A `text` leaf. `content` is the literal/fallback string; `fontSize` defaults
--- to 12 (logical px); `color` defaults to opaque white; `fontWeight` and
--- `fontStyle` pick a face of `font`. An optional `bind` resolves the rendered
--- string from a store slot; `styleRanges` recolors by value. `mask = true` draws
--- one `*` per character (grapheme) instead, for a password field, and keeps the
--- content from screen readers. Mirrors `descriptor.rs` `TextWidget`.
function UiWidgetsSdk.Text(props: any): WidgetDescriptor
  requireObject(props, "Text")
  requireString(props.content, "content", "Text")
  local fontSize = if props.fontSize ~= nil then props.fontSize else 12.0
  requireFiniteNumber(fontSize, "fontSize", "Text")
  local color = if props.color ~= nil then props.color else { 1.0, 1.0, 1.0, 1.0 }
  color = requireColor(color, "color", "Text")

  local out: { [string]: any } = { kind = "text", content = props.content, fontSize = fontSize, color = color }
  applyFocusFields(out, props, "Text")
  if props.font ~= nil then
    out.font = requireFontToken(props.font, "font", "Text")
  end
  if props.fontWeight ~= nil then
    out.fontWeight = requireFontWeight(props.fontWeight, "fontWeight", "Text")
  end
  if props.fontStyle ~= nil then
    if props.fontStyle ~= "normal" and props.fontStyle ~= "italic" then
      error('Text: `fontStyle` must be "normal" or "italic"')
    end
    out.fontStyle = props.fontStyle
  end
  local bind = buildBind(props.bind, "Text", "text")
  if bind ~= nil then
    out.bind = bind
  end
  local styleRanges = buildStyleRanges(props.styleRanges, "Text")
  if styleRanges ~= nil then
    out.styleRanges = styleRanges
  end
  applyA11yFields(out, props, "Text")
  if props.mask ~= nil then
    if type(props.mask) ~= "boolean" then
      error("Text: `mask` must be a boolean")
    end
    if props.mask then
      out.mask = true
    end
  end
  applyTextShadow(out, props, "Text")
  return out
end

-- --- Panel ------------------------------------------------------------------

--- A `panel` leaf: a solid `fill` with an optional 9-slice `border`. An optional
--- `bind` resolves the fill from a length-4 RGBA slot. A border-less panel OMITS
--- the `border` key (the lua->json walker drops nil-valued keys, so an explicit
--- `null` cannot be carried). The Rust `PanelWidget.border` is `#[serde(default)]`,
--- so an absent key deserializes to `None` and re-serializes as `border: null` --
--- byte-identical to the shipped fixtures, and identical to the TS factory's
--- output. Mirrors `PanelWidget`.
function UiWidgetsSdk.Panel(props: any): WidgetDescriptor
  requireObject(props, "Panel")
  local fill = requireColor(props.fill, "fill", "Panel")

  local out: { [string]: any } = { kind = "panel", fill = fill }
  if props.border ~= nil then
    out.border = validateBorder(props.border, "Panel")
  end
  applyFocusFields(out, props, "Panel")
  local bind = buildBind(props.bind, "Panel", "panel")
  if bind ~= nil then
    out.bind = bind
  end
  local styleRanges = buildStyleRanges(props.styleRanges, "Panel")
  if styleRanges ~= nil then
    out.styleRanges = styleRanges
  end
  applyA11yFields(out, props, "Panel")
  return out
end

-- --- Image ------------------------------------------------------------------

--- An `image` leaf referencing a texture asset by key. Without `width` /
--- `height` (logical-reference px) it takes the asset's natural size; one of
--- them keeps the source aspect; both give an exact box. No bind capability.
--- Name-XOR-decorative (M13 G2):
--- exactly one of `label` (accessible name) or `decorative = true` (hidden from
--- a11y) is required -- neither or both errors. Mirrors `ImageWidget`.
function UiWidgetsSdk.Image(props: any): WidgetDescriptor
  requireObject(props, "Image")
  requireNonemptyString(props.asset, "asset", "Image")
  local hasLabel = props.label ~= nil
  if props.decorative ~= nil and type(props.decorative) ~= "boolean" then
    error("Image: `decorative` must be a boolean")
  end
  local decorative = props.decorative == true
  if hasLabel and decorative then
    error("Image: set exactly one of `label` or `decorative: true`, not both")
  end
  if not hasLabel and not decorative then
    error("Image: needs an accessible name: set exactly one of `label` or `decorative: true`")
  end
  local out: { [string]: any } = { kind = "image", asset = props.asset }
  for _, field in { "width", "height" } do
    local value = props[field]
    if value ~= nil then
      requireFiniteNumber(value, field, "Image")
      if value <= 0 then
        error(`Image: \`{field}\` must be greater than zero`)
      end
      out[field] = value
    end
  end
  applyFocusFields(out, props, "Image")
  if hasLabel then
    requireNonemptyString(props.label, "label", "Image")
    out.label = props.label
  end
  if decorative then
    out.decorative = true
  end
  applyA11yFields(out, props, "Image")
  return out
end

-- --- Spacer -----------------------------------------------------------------

--- A `spacer` leaf claiming a proportional share of leftover space (`flexGrow`,
--- default 1). No bind capability. Mirrors `SpacerWidget`.
function UiWidgetsSdk.Spacer(props: any?): WidgetDescriptor
  local p = if props ~= nil then props else {}
  requireObject(p, "Spacer")
  local flexGrow = if p.flexGrow ~= nil then p.flexGrow else 1.0
  requireFiniteNumber(flexGrow, "flexGrow", "Spacer")
  local out: { [string]: any } = { kind = "spacer", flexGrow = flexGrow }
  if p.id ~= nil then
    requireNonemptyString(p.id, "id", "Spacer")
    out.id = p.id
  end
  applyA11yFields(out, p, "Spacer")
  return out
end

-- --- Glyph ------------------------------------------------------------------

--- The glyph for a command on the player's current device: the mod's art for
--- the input bound to it, else that input's label, else nothing when the command
--- is unbound there or irrelevant. Follows rebinding and the confirm/cancel
--- swap. Mirrors `GlyphWidget`.
function UiWidgetsSdk.Glyph(props: any): WidgetDescriptor
  requireObject(props, "Glyph")
  requireNonemptyString(props.command, "command", "Glyph")
  local out: { [string]: any } = { kind = "glyph", command = props.command }
  if props.id ~= nil then
    requireNonemptyString(props.id, "id", "Glyph")
    out.id = props.id
  end
  local visibleWhen = buildPredicate(props.visibleWhen, "visibleWhen", "Glyph")
  if visibleWhen ~= nil then
    out.visibleWhen = visibleWhen
  end
  applyTextShadow(out, props, "Glyph")
  return out
end

-- --- Button -----------------------------------------------------------------

-- Validate + clone a Button's `valueText` cases, or nil when absent or empty.
local function buildValueText(value: any, factory: string): any?
  if value == nil then
    return nil
  end
  if type(value) ~= "table" then
    error(`{factory}: \`valueText\` must be an array of cases with \`text\` and optional \`when\``)
  end
  local cases = {}
  for i, raw in ipairs(value) do
    if type(raw) ~= "table" then
      error(`{factory}: \`valueText[{i}]\` must be a table`)
    end
    requireString(raw.text, `valueText[{i}].text`, factory)
    local case: { [string]: any } = { text = raw.text }
    if raw.when ~= nil then
      if type(raw.when) ~= "table" then
        error(`{factory}: \`valueText[{i}].when\` must be an array of conditions`)
      end
      local when = {}
      for j, p in ipairs(raw.when) do
        table.insert(when, buildPredicate(p, `valueText[{i}].when[{j}]`, factory))
      end
      if #when > 0 then
        case.when = when
      end
    end
    table.insert(cases, case)
  end
  if #cases == 0 then
    return nil
  end
  return cases
end

--- An interactive `button`. `id` is required. `onPress` accepts a reaction
--- handle (the `.name` is read) or a bare reaction-name string. Given a
--- transaction or a player request, the press asks the host for it. Name-XOR (M13 G2): exactly one of
--- `label` / `labelledBy` is required -- neither or both errors. `selected`/
--- `checked` are reactive predicates; `bind`+`styleRanges` drive the reactive
--- highlight; `disabled` makes it non-interactive. `valueText` makes the
--- visible text follow state: the first `{ when?, text }` case whose predicates
--- all hold is shown, else `label`. A press may not change the game or write a
--- per-player slot; a debug engine refuses to load a button that would.
function UiWidgetsSdk.Button(props: any): WidgetDescriptor
  requireObject(props, "Button")
  requireNonemptyString(props.id, "id", "Button")
  local hasLabel = props.label ~= nil
  local hasLabelledBy = props.labelledBy ~= nil
  if hasLabel and hasLabelledBy then
    error("Button: set exactly one of `label` or `labelledBy`, not both")
  end
  if not hasLabel and not hasLabelledBy then
    error("Button: needs an accessible name: set exactly one of `label` or `labelledBy`")
  end

  local onPress = askHandle(props.onPress) or resolveReactionName(props.onPress, "Button")
  local out: { [string]: any } = { kind = "button", id = props.id, onPress = onPress }
  if hasLabel then
    requireString(props.label, "label", "Button")
    out.label = props.label
  else
    requireNonemptyString(props.labelledBy, "labelledBy", "Button")
    out.labelledBy = props.labelledBy
  end
  if props.focusNeighbors ~= nil then
    local neighbors = buildFocusNeighbors(props.focusNeighbors, "Button")
    if neighbors ~= nil then
      out.focusNeighbors = neighbors
    end
  end
  if props.repeatOnHold ~= nil then
    out.repeatOnHold = buildRepeatPolicy(props.repeatOnHold, "repeatOnHold", "Button")
  end
  local selected = buildPredicate(props.selected, "selected", "Button")
  if selected ~= nil then
    out.selected = selected
  end
  local checked = buildPredicate(props.checked, "checked", "Button")
  if checked ~= nil then
    out.checked = checked
  end
  local bind = buildPredicate(props.bind, "bind", "Button")
  if bind ~= nil then
    out.bind = bind
  end
  local styleRanges = buildStyleRanges(props.styleRanges, "Button")
  if styleRanges ~= nil then
    out.styleRanges = styleRanges
  end
  out.disabled = buildDisabled(props.disabled, "Button")
  applyA11yFields(out, props, "Button")
  local valueText = buildValueText(props.valueText, "Button")
  if valueText ~= nil then
    out.valueText = valueText
  end
  applyTextShadow(out, props, "Button")
  return out
end

-- --- Slider -----------------------------------------------------------------

--- An interactive `slider`. Pressing or dragging the track with the left mouse
--- button sets the value; list nav wires in `capturesNav` so keyboard and gamepad
--- can step it too. Values land on `min` plus whole steps, or on `max`. A slider
--- bound to a local cell displays it, but input cannot change it. `id` and `bind`
--- are required. Name-XOR (M13 G2): exactly one of `label` / `labelledBy` is
--- required. `disabled` makes it non-interactive.
function UiWidgetsSdk.Slider(props: any): WidgetDescriptor
  requireObject(props, "Slider")
  requireNonemptyString(props.id, "id", "Slider")
  local hasLabel = props.label ~= nil
  local hasLabelledBy = props.labelledBy ~= nil
  if hasLabel and hasLabelledBy then
    error("Slider: set exactly one of `label` or `labelledBy`, not both")
  end
  if not hasLabel and not hasLabelledBy then
    error("Slider: needs an accessible name: set exactly one of `label` or `labelledBy`")
  end
  requireFiniteNumber(props.min, "min", "Slider")
  requireFiniteNumber(props.max, "max", "Slider")
  requireFiniteNumber(props.step, "step", "Slider")
  local bind = buildBind(props.bind, "Slider", "slider")
  if bind == nil then
    error("Slider: `bind` is required")
  end

  local out: { [string]: any } = { kind = "slider", id = props.id }
  if hasLabel then
    requireString(props.label, "label", "Slider")
    out.label = props.label
  else
    requireNonemptyString(props.labelledBy, "labelledBy", "Slider")
    out.labelledBy = props.labelledBy
  end
  out.bind = bind
  out.min = props.min
  out.max = props.max
  out.step = props.step
  if props.valueDisplay ~= nil then
    requireObject(props.valueDisplay, "Slider.valueDisplay")
    requireFiniteNumber(props.valueDisplay.min, "valueDisplay.min", "Slider")
    requireFiniteNumber(props.valueDisplay.max, "valueDisplay.max", "Slider")
    local display: { [string]: any } = {
      min = props.valueDisplay.min,
      max = props.valueDisplay.max,
    }
    if props.valueDisplay.suffix ~= nil then
      requireString(props.valueDisplay.suffix, "valueDisplay.suffix", "Slider")
      if #props.valueDisplay.suffix > 0 then
        display.suffix = props.valueDisplay.suffix
      end
    end
    if props.valueDisplay.decimalPlaces ~= nil then
      local places = props.valueDisplay.decimalPlaces
      requireFiniteNumber(places, "valueDisplay.decimalPlaces", "Slider")
      if places % 1 ~= 0 or places < 0 or places > 6 then
        error("Slider: `valueDisplay.decimalPlaces` must be an integer between 0 and 6")
      end
      display.decimalPlaces = places
    end
    out.valueDisplay = display
  end
  if props.capturesNav ~= nil then
    if type(props.capturesNav) ~= "table" then
      error("Slider: `capturesNav` must be a string array")
    end
    for i, n in ipairs(props.capturesNav) do
      requireNonemptyString(n, `capturesNav[{i}]`, "Slider")
    end
    if #props.capturesNav > 0 then
      local copy: { string } = {}
      for i, n in ipairs(props.capturesNav) do
        copy[i] = n
      end
      out.capturesNav = copy
    end
  end
  if props.focusNeighbors ~= nil then
    local neighbors = buildFocusNeighbors(props.focusNeighbors, "Slider")
    if neighbors ~= nil then
      out.focusNeighbors = neighbors
    end
  end
  out.disabled = buildDisabled(props.disabled, "Slider")
  applyA11yFields(out, props, "Slider")
  applyTextShadow(out, props, "Slider")
  return out
end

-- --- Bar --------------------------------------------------------------------

--- A passive `bar`: fill fraction is `value/max` clamped to `[0, 1]`.
--- `styleRanges` recolors the fill from that displayed fraction. `bind` is required.
function UiWidgetsSdk.Bar(props: any): WidgetDescriptor
  requireObject(props, "Bar")
  local bind = buildBind(props.bind, "Bar", "bar")
  if bind == nil then
    error("Bar: `bind` is required")
  end
  local max = buildBarMax(props.max, "Bar")
  local fill = requireColor(props.fill, "fill", "Bar")
  local background = requireColor(props.background, "background", "Bar")

  local out: { [string]: any } = {
    kind = "bar",
    bind = bind,
    max = max,
    fill = fill,
    background = background,
  }
  for _, field in { "width", "height" } do
    local value = props[field]
    if value ~= nil then
      requireFiniteNumber(value, field, "Bar")
      if value <= 0 then
        error(`Bar: \`{field}\` must be greater than zero`)
      end
      out[field] = value
    end
  end
  if props.id ~= nil then
    requireNonemptyString(props.id, "id", "Bar")
    out.id = props.id
  end
  local styleRanges = buildStyleRanges(props.styleRanges, "Bar")
  if styleRanges ~= nil then
    out.styleRanges = styleRanges
  end
  applyA11yFields(out, props, "Bar")
  if props.exitFade ~= nil then
    if out.visibleWhen == nil then
      error("Bar: `exitFade` requires `visibleWhen`")
    end
    requireObject(props.exitFade, "Bar.exitFade")
    requireFiniteNumber(props.exitFade.durationMs, "exitFade.durationMs", "Bar")
    if props.exitFade.durationMs <= 0 then
      error("Bar: `exitFade.durationMs` must be greater than zero")
    end
    out.exitFade = { durationMs = props.exitFade.durationMs }
  end
  return out
end

-- --- Ring -------------------------------------------------------------------

--- A passive annulus or angular arc. Geometry is literal or a readonly 1:1 state/local bind.
function UiWidgetsSdk.Ring(props: RingProps): WidgetDescriptor
  requireObject(props, "Ring")
  requireFiniteF32Number(props.diameter, "diameter", "Ring")
  if props.diameter <= 0 then
    error("Ring: `diameter` must be greater than zero")
  end
  local radius = buildScalar(props.radius, "radius", "Ring")
  if props.radiusRange ~= nil then
    if type(radius) == "number" then
      error("Ring: `radiusRange` requires a bound `radius`")
    end
    requireObject(props.radiusRange, "Ring.radiusRange")
    requireFiniteF32Number(props.radiusRange.inputMax, "radiusRange.inputMax", "Ring")
    requireFiniteF32Number(props.radiusRange.min, "radiusRange.min", "Ring")
    requireFiniteF32Number(props.radiusRange.max, "radiusRange.max", "Ring")
    if props.radiusRange.inputMax <= 0 or props.radiusRange.min <= 0 then
      error("Ring: `radiusRange.inputMax` and `radiusRange.min` must be greater than zero")
    end
    if props.radiusRange.max < props.radiusRange.min or props.radiusRange.max > props.diameter / 2 then
      error("Ring: `radiusRange.max` must be at least `min` and no greater than half of `diameter`")
    end
  end
  local thickness = buildScalar(props.thickness, "thickness", "Ring")
  if type(radius) == "number" then
    if radius <= 0 then
      error("Ring: `radius` must be greater than zero")
    end
    if radius > props.diameter / 2 then
      error("Ring: `radius` must not exceed half of `diameter`")
    end
  end
  if type(thickness) == "number" then
    if thickness <= 0 then
      error("Ring: `thickness` must be greater than zero")
    end
    if type(radius) == "number" and thickness > radius then
      error("Ring: `thickness` must not exceed `radius`")
    end
  end
  local fill = requireF32Color(props.fill, "fill", "Ring")

  local out: { [string]: any } = {
    kind = "ring",
    diameter = props.diameter,
    radius = radius,
    thickness = thickness,
  }
  if props.radiusRange ~= nil then out.radiusRange = props.radiusRange end
  if props.startAngle ~= nil then
    out.startAngle = buildScalar(props.startAngle, "startAngle", "Ring")
  end
  if props.sweep ~= nil then
    local sweep = buildScalar(props.sweep, "sweep", "Ring")
    if type(sweep) == "number" and (sweep <= 0 or sweep > 360) then
      error("Ring: `sweep` must be within (0, 360]")
    end
    out.sweep = sweep
  end
  out.fill = fill
  if props.track ~= nil then
    out.track = requireF32Color(props.track, "track", "Ring")
  end
  if props.id ~= nil then
    requireNonemptyString(props.id, "id", "Ring")
    out.id = props.id
  end
  applyA11yFields(out, props, "Ring")
  return out
end

-- --- Announce ---------------------------------------------------------------

--- A non-visual `announce` widget (M13 G2): lays out as nothing; its `text` is a
--- live-region message routed to the platform a11y layer at the declared
--- `priority`. `text` is the POSITIONAL second argument. `priority` is emitted
--- ONLY for `"assertive"`; `"polite"` (and an omitted value) drop the key,
--- matching the Rust `skip_serializing_if = "is_polite"`. Mirrors `AnnounceWidget`.
function UiWidgetsSdk.Announce(props: any, text: any): WidgetDescriptor
  requireObject(props, "Announce")
  requireString(text, "text", "Announce")
  local out: { [string]: any } = { kind = "announce", text = text }
  if props.priority ~= nil then
    if props.priority ~= "polite" and props.priority ~= "assertive" then
      error('Announce: `priority` must be "polite" or "assertive"')
    end
    if props.priority == "assertive" then
      out.priority = "assertive"
    end
  end
  local visibleWhen = buildPredicate(props.visibleWhen, "visibleWhen", "Announce")
  if visibleWhen ~= nil then
    out.visibleWhen = visibleWhen
  end
  return out
end

return UiWidgetsSdk
