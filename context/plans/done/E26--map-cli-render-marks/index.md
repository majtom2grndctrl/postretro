# E26--map-cli-render-marks

Brief · compact · Epic 26 · reads: `context/lib/build_pipeline.md` §Read surface · `docs/map-agent-guide.md` §Render · read at a8429e0fd

**Follow-up to `plans/done/E26--map-cli-read-surface/`.** This brief amends that brief's `render` Decision and its acceptance row on SVG descriptors. Everything else there still holds, and this brief reads with it as context.

## Problem

E26's H3 trial gave a fresh agent only `--help` and `--agent-guide` and asked it to render a region and name objects from the image. The `--descriptors` PNG was mostly overprinted text: 264 `billboard_emitter` descriptors in the region covered the lights, and the agent named its three objects from the few labels still legible. The cause is the image's design. `render` writes every drawn object's full descriptor at that object, while the selection only sets the window. The SVG gives every descriptor as text, but that helps a program parsing text, not a model looking at the picture.

When this is done, the agent marks the objects it is asking about:
- each selected object the view draws carries a short number on the image;
- everything else in the window draws without text, for context, except region names;
- the render's output maps each number to its descriptor and its place in pixels.

The agent looks at the PNG, sees "3 is the lamp by the north door", and reads 3's descriptor from the legend.

## Decisions

- **Marks replace `--descriptors`.** `--marks` draws a number on each selected object the view draws and writes no descriptor on the image. `--descriptors` goes, with no alias, since PostRetro is pre-release. A short number stays legible where a full descriptor overprints.
- **The selection now decides what is marked, not only the window.** Without `--marks` the selection still sets only the window, as in E26.
  - `--marks` with no selection exits 2: it would mark every object in the map. A broad selection such as `in:<region>` alone would number H3's clutter. The ceiling below refuses it, and the guide's worked example narrows the selection, as `class:light in:<region>`, with the window rule below keeping the whole region in view.
  - An object the view draws is one that shows at least one pixel of the image. One whose box reaches the window while its shape shows no pixel counts as not drawn.
  - Selected faces, groups, layers, regions and `worldspawn` get no mark. Neither does any `map_region` entity, lone or one of several sharing a name, or its brushes, though its outline draws: a region's name still draws, as in E26, and is its label.
- **The window follows `in:`.** With an `in:` term, the window is the box holding every region the `in:` terms name, plus the margin, whatever else the selection holds. So `class:light in:hall` shows the whole hall with its lights marked. Without an `in:` term, the window stays the selection's bounds plus the margin. This amends E26's rule, which clipped the selection's bounds to the regions' box.
- **Marks have a ceiling of 64.** A selection that would draw more marks exits 1 and writes no image, as other refusals do. Instead of listing the objects, the refusal counts them by class, world brushes as `brush`, and suggests narrowing by `class:`, `bounds:` or a smaller `in:`. No flag lifts the ceiling: a render without `--marks` gives every drawn object's pixel box, and pages of marks would have the agent match numbers across copies of one picture.
- **Numbers follow `find`.** Marks run from 1, in the order `find` prints the same terms, skipping selected objects the view does not draw. A brush entity takes one mark when the view draws it and the selection holds it or any of its brushes, drawn or not, as `in:`, `bounds:` and `texture:` select brushes. The mark is numbered where the first of them falls in `find`'s order and counts once toward the ceiling, and the legend gives the entity's descriptor; brushes inside a marked entity are not listed apart.
- **Placement.**
  - A mark's label sits at its object, inside the image.
  - Marked objects whose anchors fall on the same whole pixel share one label, their numbers joined by `/` in number order, as `3/17`. An anchor is a glyph's centre, or the centre of the part of a brush's outline the image shows; a brush entity's anchor is its first drawn brush's. A plan of a stacked arena puts upper and lower lights at one spot; the legend names each, and `show` gives its height. Labels are otherwise not moved to avoid each other.
  - The SVG and the PNG show the same drawing, marks included.
- **The legend is output, not image.**
  - Under `--json`, `render` lists every object it drew, marked or not: its descriptor, how it is drawn (filled, outlined, glyph or note) and its pixel box. A marked object also carries its number. An agent can then name an unmarked glyph it sees without another query.
  - Selected objects that drew no mark are listed by descriptor.
  - A colour key lists each class drawn as a glyph, with its colour. Once unmarked objects carry no text, a glyph's colour is the only thing on the image that identifies its class.
  - The text output prints the marked objects' numbers and descriptors, then the selected objects that drew no mark, then the colour key. It leaves out the full object list, which is for `--json`.
  - Pixel coordinates are image pixels from the top-left corner. A pixel box is clipped to the image: it bounds the part of the object the image shows.
- **Not in this brief.** Other friction from H3 belongs to the next read-surface brief:
  - choosing a plan height;
  - `find` printing key values;
  - negated terms.

## Acceptance

### Automated
- [ ] With `--marks`, each selected point entity, brush entity or world brush the view draws carries one mark, regions excepted. A selection of 3 lights in a region holding many other point entities draws exactly 3 marks, numbered 1–3, and draws the others as glyphs with no text.
- [ ] Marks are numbered in `find`'s order for the same terms. Each legend descriptor, passed to `show`, selects exactly the object it marks.
- [ ] A selected object the view does not draw has no mark and is listed in the legend as unmarked. For example: a world brush wholly above a plan cut, a face, or a group.
- [ ] Each pixel box is the smallest box inside the image holding the part of its object's shape the image shows, including for a brush reaching past the image's edge. Each label lies inside the image, including the label of an object at the image's edge.
- [ ] A selected brush entity the view draws with several brushes carries one mark, and its pixel box contains every brush it draws, as the image shows it.
- [ ] A selection holding two of a brush entity's brushes but not the entity, as `texture:<t>`, gives the entity one mark, numbered where its first brush falls in `find`'s order, with the entity's descriptor in the legend, and counts it once toward the ceiling.
- [ ] A selection holding a named lone `map_region` and its brushes gives them no mark. Its outline and name draw, and the legend lists it as unmarked. A selection holding one of several `map_region` entities sharing a name gives it no mark either.
- [ ] A selection holding two of a brush entity's brushes, one wholly above the plan cut, gives the entity one mark and lists neither brush apart. A selection holding only that brush above the cut, while the entity draws through its other brushes, marks the entity.
- [ ] A selected world brush whose box reaches the window while its shape shows no pixel of the image, such as an angled brush past a window corner, has no mark, is listed as unmarked, and is absent from the list of drawn objects.
- [ ] Two marked lights at the same x and y and different heights, in a plan, share one label reading their numbers joined by `/` in number order, drawn once. The legend lists both, each with its own descriptor.
- [ ] Three marked lights at the same x and y in a plan share one label reading their three numbers joined by `/` in number order.
- [ ] Two marked lights at the same x and y near the image's right edge, in a plan, share one label, drawn once. Two marked world brushes that outline at the same place in a plan share one label.
- [ ] `render class:light in:<region>` and `render in:<region>` give the same window when the region's lights all sit in one corner of it. A selection with no `in:` term keeps E26's window.
- [ ] A selection with two `in:` terms gives the window of the box holding both regions whole, in either order, whatever the selection matches inside them.
- [ ] `--marks` with no selection exits 2. `--descriptors` exits 2.
- [ ] A selection that would draw 65 marks exits 1 and writes no image, leaving a file already at the `-o` path unchanged. Its message counts the objects by class, world brushes as `brush`, the counts sum to 65, and it names `class:`, `bounds:` and `in:`. `--json` carries the same counts.
- [ ] A selection that draws exactly 64 marks renders. A selection over the ceiling, rendered without `--marks`, renders and lists every drawn object.
- [ ] A selection that draws exactly 64 marks and also holds objects the view does not draw, such as faces or a brush above the cut, renders with 64 marks and lists the undrawn ones as unmarked.
- [ ] With `--marks`, a selection the view draws none of renders with no marks, exits 0, and lists every selected object as unmarked.
- [ ] The SVG and the PNG of one request show the same mark numbers, and each label's place in the PNG holds pixels of the text colour. Each brush the SVG fills, in a request whose fills do not overlap, has its fill colour at that fill's centre pixel in the PNG wherever no mark covers that pixel. This replaces E26's row on descriptors in the SVG text.
- [ ] Rerunning a render with marks writes identical bytes and an identical legend, object list and colour key.
- [ ] `--json` lists every object the view draws once, each with its pixel box; the marked ones carry their numbers. Without `--marks` the list is the same and carries no numbers.
- [ ] Under `--json`, the object list orders drawn objects as `find` orders them, so marked objects appear in number order (pin R-1).
- [ ] The colour key names each class drawn as a glyph exactly once, and a glyph's fill pixel that no other shape or label covers in the PNG has its class's colour from the key. A note glyph draws in the note colour.
- [ ] `--json` prints the legend inside the one JSON object, and a golden file covers it. The text output lists the marks' numbers and descriptors, the selected objects that drew no mark, and the colour key, and not the list of every drawn object.
- [ ] `render --help` names `--marks` and its ceiling of 64, and no help text names `--descriptors`.
- [ ] `render --help` and the agent guide's render section say that with an `in:` term the window holds every named region whole, plus the margin, and that without one it is the selection's bounds plus the margin.
- [ ] With `--marks`, every text the SVG holds is a mark's label or the name of a region it outlines, and every named region it outlines shows its name. Without `--marks`, its only text is region names.
- [ ] The agent guide's render section uses `--marks`, its worked example marks `class:light in:<region>`, and its commands exit as stated.

### Manual
- [ ] A fresh agent gets only `--help` and `--agent-guide`. It works on a copy of `campaign-test` with a `map_region` around the west room, as E26's H3 did. It renders the region's lights with marks, names three objects from the image by descriptor, and confirms each with `show`. The marks it names are legible in the PNG.
- [ ] Owner looks at a marked render of a crowded window with 64 marks and judges whether the ceiling stays legible.

## Path

- **Seams.**
  - `draw::draw` takes `descriptors: bool`; it becomes the set of selected objects.
  - `verbs/render.rs` `selected` returns the selection in `find`'s order.
  - `Window::of` calls `selection_bounds` in `draw/window.rs`, which holds the `in:` clip; `regions_named` collects the regions, including through a group scope.
  - The existing internal `draw::Mark` records every drawn shape except text, under the object it draws, so the executor may rename it to free the word.
  - E26's descriptor placement is the starting point for labels: `Builder::described`, `draw_brush` and `draw_point` place one text per object, right of a glyph or left where that runs off the image, centred on a brush's shown outline (a brush entity's on its first drawn brush), clamped inside the image.
  - `render`'s option list in `verbs/mod.rs` declares `--descriptors`; dropping it there makes the flag an unknown option, which exits 2.
  - The `render` golden (`render_json_matches_its_golden`).
  - `render` help in `verbs/help.rs` and the `map` HELP text.
- **Precedent.** Numbered marks plus a separate legend is set-of-mark prompting (Yang et al., 2023, "Set-of-Mark Prompting Unleashes Extraordinary Visual Grounding in GPT-4V"). It marks image regions with short labels so a vision model can ground what it sees.
- **Strongest rival:** the caller states the window and the marked set separately, as `render in:hall --mark class:light`. It is more general but adds a second term list to the grammar, and no case yet needs a window other than the `in:` region or the selection's bounds. The window rule can grow into it later. A lighter rival, descriptor labels only on the selection, still overprints a dozen lights' descriptors.
- **First slice:** marks and the legend on the H3 scene, a region holding many emitters with three lights selected, checked by the first acceptance row.
- **Landing:** `docs/changelog.md` records `--descriptors` going. `build_pipeline.md` §Read surface gains one line on marks. `context/research/map-editor-cli.md` §Render and its layering table's Drawing row still describe descriptors printed on the image; they change to marks.

## Open questions
- How a mark is drawn: plain digits, or digits on a small backing box for contrast over fills — **delegated**
- Legend field names under `--json` — **delegated**
