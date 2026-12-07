# E26--map-cli-render-marks — research

## Pins

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| R-1 | Order of the drawn-object list under `--json` | `find`'s order: file order, each object at its entity's place in the file and an entity's brushes right after it; world brushes sit with worldspawn, or with the group or layer entity holding them, so worldspawn's brushes come first in a TrenchBroom file. The drawing's own records run in paint order, by layer | Marks appear in number order, and reruns match |
