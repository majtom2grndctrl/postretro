--!strict
-- UI theme authoring helpers. Authors declare nested singular token groups;
-- returned theme tables keep the flat manifest shape consumed by Rust.

export type ThemeColorValue = { number }
export type ThemeTokenTree<Leaf> = { [string]: Leaf | ThemeTokenTree<Leaf> }
-- A text shadow. Lengths are logical px.
export type ThemeTextShadow = {
  color: ThemeColorValue,
  outline: number?,
  blur: number?,
  offset: { number }?,
  strength: number?,
}
export type ThemeDefinition = {
  color: ThemeTokenTree<ThemeColorValue>?,
  font: ThemeTokenTree<string>?,
  -- Whole numbers from 1 to 1000.
  fontWeight: ThemeTokenTree<number>?,
  spacing: ThemeTokenTree<number>?,
  textShadow: ThemeTokenTree<ThemeTextShadow>?,
}
export type TokenCategory = "color" | "font" | "fontWeight" | "spacing" | "textShadow"
export type ColorToken = { __postretroToken: "color", token: string }
export type FontToken = { __postretroToken: "font", token: string }
export type FontWeightToken = { __postretroToken: "fontWeight", token: string }
export type SpacingToken = { __postretroToken: "spacing", token: string }
export type TextShadowToken = { __postretroToken: "textShadow", token: string }
export type DesignTokenTree<Token> = Token & { [string]: DesignTokenTree<Token> }
export type DesignTokens = {
  color: DesignTokenTree<ColorToken>,
  font: DesignTokenTree<FontToken>,
  fontWeight: DesignTokenTree<FontWeightToken>,
  spacing: DesignTokenTree<SpacingToken>,
  textShadow: DesignTokenTree<TextShadowToken>,
}
export type DefinedTheme = {
  colors: { [string]: ThemeColorValue },
  fonts: { [string]: string },
  fontWeights: { [string]: number }?,
  spacing: { [string]: number },
  textShadows: { [string]: ThemeTextShadow }?,
}

local UiThemeSdk = {}
local designTokensByTheme = setmetatable({}, { __mode = "k" })
local tokenCategories = setmetatable({}, { __mode = "k" })
local SPECIAL_THEME_KEYS = {
  ["__proto__"] = true,
  prototype = true,
  constructor = true,
}

local function isFiniteNumber(value: any): boolean
  return type(value) == "number" and value == value and value ~= math.huge and value ~= -math.huge
end

local F32_MAX = 3.4028234663852886e38

-- Exactly four finite f32 numbers, copied, or nil.
local function readShadowColor(value: any): ThemeColorValue?
  if type(value) ~= "table" then
    return nil
  end
  local count = 0
  for _ in pairs(value) do
    count += 1
  end
  if count ~= 4 then
    return nil
  end
  for index = 1, 4 do
    if not isFiniteNumber(value[index]) or math.abs(value[index]) > F32_MAX then
      return nil
    end
  end
  return { value[1], value[2], value[3], value[4] }
end

local TEXT_SHADOW_FIELDS = { color = true, outline = true, blur = true, offset = true, strength = true }
local MAX_SHADOW_OFFSET = 32

local function isIn(value: any, min: number, max: number): boolean
  return type(value) == "number" and value >= min and value <= max
end

-- Validate + clone a shadow, keeping only the fields it sets. Mirrors
-- `TextShadow` in `postretro-foundation`, limits included. `name` spells a field
-- for an error, and `readColor` checks the color slot.
local function readTextShadow(value: any, name: (string) -> string, readColor: (any) -> any): any
  for key in pairs(value) do
    if TEXT_SHADOW_FIELDS[key] == nil then
      error(`{name(tostring(key))} is not a shadow field; expected color, outline, blur, offset or strength`)
    end
  end
  local color = rawget(value, "color")
  if color == nil then
    error(`{name("color")} is required`)
  end
  local out: { [string]: any } = { color = readColor(color) }
  local function number(field: string, max: number)
    local authored = rawget(value, field)
    if authored == nil then
      return
    end
    if not isIn(authored, 0, max) then
      error(`{name(field)} must be a number from 0 to {max}`)
    end
    out[field] = authored
  end
  number("outline", 8)
  number("blur", 32)
  local offset = rawget(value, "offset")
  if offset ~= nil then
    local count = 0
    if type(offset) == "table" then
      for _ in pairs(offset) do
        count += 1
      end
    end
    if
      count ~= 2
      or not isIn(offset[1], -MAX_SHADOW_OFFSET, MAX_SHADOW_OFFSET)
      or not isIn(offset[2], -MAX_SHADOW_OFFSET, MAX_SHADOW_OFFSET)
    then
      error(`{name("offset")} must be two numbers from -{MAX_SHADOW_OFFSET} to {MAX_SHADOW_OFFSET}`)
    end
    out.offset = { offset[1], offset[2] }
  end
  number("strength", 4)
  return out
end

local function pathToString(pathParts: { string }): string
  return table.concat(pathParts, ".")
end

local function validateKey(key: any, category: string, path: string): string
  if
    type(key) ~= "string"
    or #key == 0
    or string.find(key, "%.", 1, false) ~= nil
    or SPECIAL_THEME_KEYS[key] == true
  then
    local location = if #path == 0 then category else `{category}.{path}`
    error(`defineTheme: invalid key under {location}`)
  end
  return key
end

local function colorLeaf(value: any, path: string): ThemeColorValue?
  if type(value) ~= "table" then
    return nil
  end

  local hasNumberKey = false
  local hasStringKey = false
  for key, _ in pairs(value) do
    if type(key) == "number" then
      hasNumberKey = true
    elseif type(key) == "string" then
      hasStringKey = true
    else
      error(`defineTheme: color.{path} has an invalid key`)
    end
  end

  if not hasNumberKey then
    return nil
  end
  if hasStringKey then
    error(`defineTheme: color.{path} mixes a color leaf with child groups`)
  end

  for index = 1, 4 do
    if not isFiniteNumber(value[index]) then
      error(`defineTheme: color.{path} must be exactly four finite numbers`)
    end
  end
  for key, _ in pairs(value) do
    if type(key) ~= "number" or key < 1 or key > 4 or key % 1 ~= 0 then
      error(`defineTheme: color.{path} must be exactly four finite numbers`)
    end
  end

  return { value[1], value[2], value[3], value[4] }
end

local function fontLeaf(value: any, path: string): string?
  if type(value) ~= "string" then
    return nil
  end
  if #value == 0 then
    error(`defineTheme: font.{path} must be a non-empty string`)
  end
  return value
end

local function fontWeightLeaf(value: any, path: string): number?
  if type(value) ~= "number" then
    return nil
  end
  if value % 1 ~= 0 or value < 1 or value > 1000 then
    error(`defineTheme: fontWeight.{path} must be a whole number from 1 to 1000`)
  end
  return value
end

local function spacingLeaf(value: any, path: string): number?
  if type(value) ~= "number" then
    return nil
  end
  if not isFiniteNumber(value) then
    error(`defineTheme: spacing.{path} must be a finite number`)
  end
  return value
end

-- A shadow leaf is a table, so its `color` tells it from a group.
local function textShadowLeaf(value: any, path: string): ThemeTextShadow?
  if path == "color" then
    error("defineTheme: textShadow.color is not allowed: `color` is a shadow's own field")
  end
  if type(value) ~= "table" then
    error(`defineTheme: textShadow.{path} must be a shadow, a table with a \`color\`, or a group of them`)
  end
  if rawget(value, "color") == nil then
    return nil
  end
  if path == "none" then
    error('defineTheme: textShadow.none is not allowed: a widget\'s "none" means no shadow')
  end
  local function name(field: string): string
    return `defineTheme: textShadow.{path}.{field}`
  end
  return readTextShadow(value, name, function(color)
    local literal = readShadowColor(color)
    if literal == nil then
      error(
        `{name("color")} must be four finite numbers; a table with a \`color\` is a shadow, so no token or group may be named \`color\``
      )
    end
    return literal
  end)
end

local function tokenLeaf(category: TokenCategory, token: string)
  local leaf = table.freeze({
    __postretroToken = category,
    token = token,
  })
  tokenCategories[leaf] = category
  return leaf
end

local function finalizeTokenTree(category: TokenCategory, path: string, target: { [string]: any })
  for key, value in pairs(target) do
    if type(value) == "table" and tokenCategories[value] == nil then
      target[key] = finalizeTokenTree(category, if #path == 0 then key else `{path}.{key}`, value)
    end
  end
  setmetatable(target, {
    __index = function(_, key)
      if type(key) == "string" then
        local fullPath = if #path == 0 then key else `{path}.{key}`
        error(`getDesignTokens: unknown {category} token \`{fullPath}\``)
      end
      return nil
    end,
    __newindex = function()
      error("getDesignTokens: token trees are read-only")
    end,
  })
  return table.freeze(target)
end

function UiThemeSdk.__unwrapThemeToken(value: any, category: TokenCategory): string?
  if type(value) ~= "table" then
    return nil
  end
  if tokenCategories[value] ~= category then
    return nil
  end
  return (value :: any).token
end

-- Read a widget's `textShadow` prop to its wire form. Here rather than in
-- `widgets.luau` because the prelude has no module loader to share
-- `readTextShadow` through.
function UiThemeSdk.__readTextShadowProp(value: any, factory: string): any
  if value == "none" then
    return value
  end
  if type(value) == "string" then
    error(`{factory}: \`textShadow\` must be a textShadow token record or "none", not another string`)
  end
  if type(value) ~= "table" then
    error(`{factory}: \`textShadow\` must be a textShadow token, a shadow table or "none"`)
  end
  local token = UiThemeSdk.__unwrapThemeToken(value, "textShadow")
  if token ~= nil then
    return token
  end
  if rawget(value, "__postretroToken") ~= nil then
    error(`{factory}: \`textShadow\` must be a textShadow token returned by getDesignTokens(theme)`)
  end
  return readTextShadow(value, function(field)
    return `{factory}: \`textShadow.{field}\``
  end, function(color)
    local resolved = UiThemeSdk.__unwrapThemeToken(color, "color") or readShadowColor(color)
    if resolved == nil then
      error(`{factory}: \`textShadow.color\` must be four finite numbers or a color token returned by getDesignTokens(theme)`)
    end
    return resolved
  end)
end

local function flattenThemeGroup<Leaf>(
  group: any,
  category: TokenCategory,
  readLeaf: (any, string) -> Leaf?
): ({ [string]: Leaf }, { [string]: any })
  if group == nil then
    return {}, finalizeTokenTree(category, "", {})
  end
  if type(group) ~= "table" then
    error(`defineTheme: {category} must be a table`)
  end

  local flat = {}
  local tokens = {}
  local seen = {}

  local function visit(node: any, pathParts: { string }, out: { [string]: any })
    local path = pathToString(pathParts)
    local leaf = if #path > 0 then readLeaf(node, path) else nil
    if leaf ~= nil then
      if seen[path] then
        error(`defineTheme: duplicate {category} token \`{path}\``)
      end
      seen[path] = true
      flat[path] = leaf
      return
    end

    if type(node) ~= "table" then
      local location = if #path == 0 then category else `{category}.{path}`
      error(`defineTheme: malformed {location} token leaf`)
    end

    for rawKey, childValue in pairs(node) do
      local key = validateKey(rawKey, category, path)
      local childPathParts = {}
      for index, part in ipairs(pathParts) do
        childPathParts[index] = part
      end
      table.insert(childPathParts, key)
      local childPath = pathToString(childPathParts)
      local childLeaf = readLeaf(childValue, childPath)
      if childLeaf ~= nil then
        if seen[childPath] then
          error(`defineTheme: duplicate {category} token \`{childPath}\``)
        end
        seen[childPath] = true
        flat[childPath] = childLeaf
        out[key] = tokenLeaf(category, childPath)
      else
        local childTokens = {}
        visit(childValue, childPathParts, childTokens)
        out[key] = childTokens
      end
    end
  end

  visit(group, {}, tokens)
  return flat, finalizeTokenTree(category, "", tokens)
end

function UiThemeSdk.defineTheme(theme: ThemeDefinition): DefinedTheme
  if type(theme) ~= "table" then
    error("defineTheme: theme must be a table")
  end
  local rawTheme = theme :: any
  if rawget(rawTheme, "colors") ~= nil then
    error("defineTheme: `colors` is unsupported")
  end
  if rawget(rawTheme, "fonts") ~= nil then
    error("defineTheme: `fonts` is unsupported")
  end
  if rawget(rawTheme, "fontWeights") ~= nil then
    error("defineTheme: `fontWeights` is unsupported")
  end
  if rawget(rawTheme, "textShadows") ~= nil then
    error("defineTheme: `textShadows` is unsupported")
  end
  if rawget(rawTheme, "tokens") ~= nil then
    error("defineTheme: `tokens` is unsupported")
  end

  local colors, colorTokens = flattenThemeGroup(rawTheme.color, "color", colorLeaf)
  local fonts, fontTokens = flattenThemeGroup(rawTheme.font, "font", fontLeaf)
  local fontWeights, fontWeightTokens = flattenThemeGroup(rawTheme.fontWeight, "fontWeight", fontWeightLeaf)
  local spacing, spacingTokens = flattenThemeGroup(rawTheme.spacing, "spacing", spacingLeaf)
  local textShadows, textShadowTokens = flattenThemeGroup(rawTheme.textShadow, "textShadow", textShadowLeaf)

  local defined = {
    colors = colors,
    fonts = fonts,
    fontWeights = if rawTheme.fontWeight ~= nil then fontWeights else nil,
    spacing = spacing,
    textShadows = if rawTheme.textShadow ~= nil then textShadows else nil,
  }
  designTokensByTheme[defined] = {
    color = colorTokens,
    font = fontTokens,
    fontWeight = fontWeightTokens,
    spacing = spacingTokens,
    textShadow = textShadowTokens,
  }

  return defined
end

function UiThemeSdk.getDesignTokens(theme: DefinedTheme): DesignTokens
  if type(theme) ~= "table" then
    error("getDesignTokens: theme must be returned by defineTheme")
  end
  local tokens = designTokensByTheme[theme :: any]
  if tokens == nil then
    error("getDesignTokens: theme must be returned by defineTheme")
  end
  return tokens
end

return UiThemeSdk
