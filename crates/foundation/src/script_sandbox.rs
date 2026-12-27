// Script source the level compiler's evaluators and the engine's run alike, so
// that one script yields the same data in both. Text only: no VM is linked here.
// See: context/lib/scripting.md §2 (Sky declarations)

/// Pins the QuickJS clock and `Math.random`.
pub const JS_DETERMINISM_PINS: &str = r#"
(() => {
  const NativeDate = Date;
  function PinnedDate(...args) {
    if (new.target) {
      return Reflect.construct(NativeDate, args.length ? args : [0], new.target);
    }
    // Native Date is both callable and constructible. Its callable
    // form ignores arguments and returns the current instant as text.
    return new NativeDate(0).toString();
  }
  Object.setPrototypeOf(PinnedDate, NativeDate);
  PinnedDate.prototype = NativeDate.prototype;
  Object.defineProperty(PinnedDate, "now", { value: () => 0 });
  globalThis.Date = PinnedDate;
  let state = 0x6d2b79f5;
  Math.random = () => {
    state = (state * 1664525 + 1013904223) >>> 0;
    return state / 4294967296;
  };
})();
"#;

/// Pins the Luau clock and `math.random`. Run before the globals are frozen.
pub const LUAU_DETERMINISM_PINS: &str = r#"
local state = 0x6d2b79f5
local function nextRandom()
  state = (state * 1664525 + 1013904223) % 4294967296
  return state / 4294967296
end
math.random = function(lower, upper)
  local sample = nextRandom()
  if lower == nil then
    return sample
  end
  if upper == nil then
    upper = lower
    lower = 1
  end
  if type(lower) ~= "number" or type(upper) ~= "number"
      or lower % 1 ~= 0 or upper % 1 ~= 0 or lower > upper then
    error("bad argument(s) to 'random' (interval is empty or bounds are not integers)")
  end
  return lower + math.floor(sample * (upper - lower + 1))
end
os.time = function(...) return 0 end
os.clock = function() return 0 end
"#;

/// Builds the sandboxed globals' `__index` from `(fallback, raise, describe)`: a
/// read of a global nothing declared raises at the read, naming it and the
/// script line. `fallback` is the frozen `_G` every SDK and builtin global reads
/// through.
pub const LUAU_STRICT_GLOBALS_INDEX: &str = r#"
local fallback, raise, describe = ...
return function(_, key)
  local value = fallback[key]
  if value == nil then
    raise("undeclared global `" .. describe(key) .. "`; check the spelling, or declare it with `local`", 2)
  end
  return value
end
"#;

/// Returns a function writing a Luau value as JSON, as `JSON.stringify` writes
/// the same data: a number that is not finite is null and a function field is
/// left out. Luau has one table for both shapes, so an empty one and one keyed
/// by whole numbers alone are lists. `from = false` is written null: a table
/// cannot hold nil.
pub const LUAU_JSON_ENCODE: &str = r#"
local MAX_DEPTH = 64
local MAX_LIST = 4096

local function quote(text)
  local escaped = string.gsub(text, "[%c\"\\]", function(char)
    return string.format("\\u%04x", string.byte(char))
  end)
  return "\"" .. escaped .. "\""
end

local function number(value)
  if value ~= value or value == math.huge or value == -math.huge then
    return "null"
  end
  if value == 0 then
    return "0"
  end
  -- The shortest form that reads back as the same number.
  for digits = 15, 16 do
    local text = string.format("%." .. digits .. "g", value)
    if tonumber(text) == value then
      return text
    end
  end
  return string.format("%.17g", value)
end

local function encode(value, depth)
  local kind = type(value)
  if kind == "number" then
    return number(value)
  elseif kind == "boolean" then
    return tostring(value)
  elseif kind == "string" then
    return quote(value)
  elseif kind ~= "table" then
    return "null"
  end
  if depth >= MAX_DEPTH then
    error("it nests deeper than 64 tables, or holds itself")
  end

  local highest, listed, fields = 0, true, {}
  for key, held in next, value do
    if type(key) == "number" and key >= 1 and key % 1 == 0 and key <= MAX_LIST then
      highest = math.max(highest, key)
    else
      listed = false
    end
    if type(key) == "string" and type(held) ~= "function" then
      table.insert(fields, key)
    end
  end

  local out = {}
  if listed then
    for index = 1, highest do
      out[index] = encode(rawget(value, index), depth + 1)
    end
    return "[" .. table.concat(out, ",") .. "]"
  end
  table.sort(fields)
  for index, key in fields do
    local held = rawget(value, key)
    local written = if key == "from" and held == false then "null" else encode(held, depth + 1)
    out[index] = quote(key) .. ":" .. written
  end
  return "{" .. table.concat(out, ",") .. "}"
end

return function(value)
  return encode(value, 0)
end
"#;
