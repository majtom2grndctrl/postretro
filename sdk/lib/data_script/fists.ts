// The SDK's `fists`: the weapon quick melee swings when a player names no other.
// The engine registers the same one in every mod (`fists_weapon` in Rust).
// See: context/lib/scripting.md §2

/** The engine's own fists: 15 damage at 2 m, one short punch. Every mod has it and never lists it in `entities`. What `inventory.quickMelee` swings when omitted. */
export const fists: import("postretro").WeaponEntityDescriptor = Object.freeze({
  canonicalName: "fists",
  components: {
    weapon: {
      resolution: "melee",
      damage: 15,
      range: 2,
      knockback: { speed: 2 },
      primary: {
        trigger: "press",
        recoveryMs: 450,
        steps: [Object.freeze({
          kind: "strike",
          name: "punch",
          arc: 90,
          swingMs: 350,
          window: { startMs: 80, endMs: 160 },
        }) as import("postretro").Strike],
      },
    },
  },
});
