# Style fixtures: TrenchBroom 2026.2 saves after known edits

The map tool's Style rows compare its output, byte for byte, with what
TrenchBroom 2026.2 saves after the same edit.
`crates/tool/src/map/verbs/edit/style_tests.rs` makes each stated edit with the
tool and compares the result with the matching file here. These files are saved
by hand in TrenchBroom; the tests read them and never write them.

Use TrenchBroom 2026.2 with the Postretro game configuration from
`sdk/TrenchBroom/`, **Texture Lock on** and **grid 8**. Save every file into
this folder under the exact name given. Start each edit from
`style-baseline.map` (reopen it; never save over it).

## 1. Baseline (once)

Open `style-start.map`, then:

1. **Layer.** Add a layer named `props`.
2. **Group.** Select the light labelled `fixture_lamp`; Group it and name the
   group `lamps`.
3. **Linked instance.** Select brush 1 (the box at x 256–320); Group it and
   name the group `cell`. With `cell` selected, Create Linked Duplicate, then
   move the duplicate by `0 256 0` and rotate it 90° about z (any pivot).
4. **Nesting.** Select the first `cell` instance (the one at x 256–320, y 0–64)
   together with brush 0 (the box at the origin); Group them and name the
   group `wing`.
5. Save as `style-baseline.map`.

## 2. Edits (each from a freshly opened baseline)

| Save as | Edit |
|---|---|
| `style-add-into-group.map` | Open group `lamps`. Place a `light` at `128 0 64`. In the entity inspector add, in this order, `light` = `200`, `_falloff_range` = `256`, `label` = `fixture_added`. Close the group. |
| `style-add-into-layer.map` | Make layer `props` current. Place a `light` at `0 0 64`. Add, in this order, `light` = `200`, `_falloff_range` = `256`. |
| `style-move-light.map` | Open group `lamps`. Move the light `fixture_lamp` by `0 128 0`. Close the group. |
| `style-move-brush.map` | Open group `wing`. Move brush 0 (the box at the origin, non-zero texture offsets) by `16 8 0`. Close the group. |
| `style-move-nested-linked.map` | Move group `wing` (closed) by `0 0 64`. |

Move by typing the vector where TrenchBroom allows it (Edit ▸ Transform
Objects ▸ Translate), or with arrow-key nudges at grid 8 — the result must be
exactly the vector above.

Then commit the six saved files with this README unchanged.
