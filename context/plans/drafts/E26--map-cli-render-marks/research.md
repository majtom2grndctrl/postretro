# E26--map-cli-render-marks — research

## Pins

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| R-1 | Order of the drawn-object list under `--json` | `find`'s order over the drawn objects (entities, then world brushes, file order within each); the drawing's own records run in paint order, by layer | Marks appear in number order, and reruns match |
