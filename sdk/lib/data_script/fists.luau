--!nocheck
-- The SDK's `fists`: the weapon quick melee swings when a player names no other.
-- The engine registers the same one in every mod (`fists_weapon` in Rust).
-- Part chunk of `data_script.luau`: its builders are merged into the returned
-- table.
-- See: context/lib/scripting.md §2

local FistsSdk = {}

--- The engine's own fists: 15 damage at 2 m, one short punch. Every mod has it
--- and never lists it in `entities`. What `inventory.quickMelee` swings when
--- omitted.
FistsSdk.fists = table.freeze({
  canonicalName = "fists",
  components = {
    weapon = {
      resolution = "melee",
      damage = 15,
      range = 2,
      knockback = { speed = 2 },
      primary = {
        trigger = "press",
        recoveryMs = 450,
        steps = {
          table.freeze({
            kind = "strike",
            name = "punch",
            arc = 90,
            swingMs = 350,
            window = { startMs = 80, endMs = 160 },
          }),
        },
      },
    },
  },
})

return { builders = FistsSdk }
