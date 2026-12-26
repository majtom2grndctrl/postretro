-- Deliberate mistakes against the SDK declarations. `tools/check_luau.py` fails
-- unless every line marked `expect-error` is an error and no other line is.
-- No `--!strict` here: most of these pass outside strict mode, which proves that
-- the check applies it to scripts that do not ask for it.

local Postretro = require("postretro")

local triggers = Postretro.getMapEntities("trigger", { tag = "pad" })
local ping = Postretro.defineReaction("ping", { Postretro.wait(100) })

local wrongKind: SequenceStep = { primitive = "noSuchStep" } -- expect-error
local wrongStyle = Postretro.defineGhostStyle({ name = "plain", opacity = "half" }) -- expect-error
local wrongMode = Postretro.defineAttackMode("burst", { rangeScale = "far" }) -- expect-error
local wrongWeapon: WeaponDescriptor = { damage = 10 } -- expect-error
for _, pad in ipairs(triggers) do
  pad:on("leave", { ping }) -- expect-error
  pad:open() -- expect-error
end

return { step = wrongKind, style = wrongStyle, mode = wrongMode, weapon = wrongWeapon }
