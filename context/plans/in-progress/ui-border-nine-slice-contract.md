# ui-border-nine-slice — design contract

Reads: `context/lib/ui.md` §1, §2, §5 · read at 03a29711

## Goal
A `border` on `Panel`, `VStack` or `HStack` is accepted and never drawn. When this is done it draws its texture as a 9-slice: corners keep their size, edges and centre stretch, `tint` colours every texel.

## Decisions
- **Keep the field** (owner). Framed panels are table stakes for the genre. No shipped content authors one, so its shape is free to change.
- **`slice` is texture px; optional `scale` sets draw size** (owner). `slice` is `[left, top, right, bottom]`. A corner draws at `slice × scale` logical px, `scale` defaulting to 1: one texel per logical px, as `Image` does. High-resolution art uses a `scale` below 1.
- **A flag chooses the centre** (owner). Named `drawCenter`, default `true` (session call). On: the texture's middle region draws over `fill`. Off: the middle region is skipped and `fill` shows. Omitted means the whole texture draws, so no authored art goes missing silently.
- **`fill` paints the whole rect first, the border over it, children over both.** `fill` therefore shows through transparent art, cut outer corners included.
- **A missing texture draws an opaque magenta rim and warns once.** It never draws a centre, so content stays readable. Every rim side is at least 2 device px, so a zero `slice` still shows. This matches unknown colour tokens (`ui.md` §2).
- **An image still decoding draws no rim.** Loading-only images arrive late by design (`ui.md` §5). A decode that fails then draws the rim, without a second warning.
- **Border never affects layout.** Authors pad the container.

## Invariants
- Authored slices reject negative or non-finite numbers, and `scale` must be finite and above zero, on every path: both SDKs, both bridges, JSON, presentation templates.
- Absent `scale` and default `drawCenter` stay off the wire, so existing descriptors round-trip unchanged.
- Device margins round to whole pixels. When opposite corners exceed the rect, all four sides shrink by one common factor, as CSS does. Texture cuts never change.
- Each region samples only its own texels. The sampler is linear, so without a clamp a stretched edge smears the corner's last texel.
- One border is one paint op, after its fill. Border batches never write depth.
- Texture fractions come from the image registry's natural size at composition, so a late upload needs no relayout.

## Acceptance
- [ ] GPU: at two panel sizes, every corner texel is identical and equals source × tint; edges and centre take their own region's colour across their whole span.
- [ ] GPU: `drawCenter: false` shows `fill`; default shows the texture's centre.
- [ ] GPU: `scale: 2` draws a corner at twice its texel size.
- [ ] GPU: a missing texture draws a magenta rim over a visible fill and logs one warning over two frames. A key still decoding draws no rim and logs nothing. A failed decode draws the rim and logs nothing more.
- [ ] CPU: paint order is fill, border, child. A rect smaller than its corners shrinks them proportionally.
- [ ] TypeScript and Luau produce the same descriptor, and refuse the same bad `slice`, `scale` and `drawCenter`.
- [ ] Committed SDK types match the generator.
- [ ] `docs/scripting-reference.md`, the changelog and `ui.md` describe the behaviour.
- [ ] Manual, owner: a framed panel looks right in-engine at 720p and 4K.

## Non-goals
`border` on `Grid`, buttons or bars. Tiled edges. Sprite theme tokens. Binding or tweening a border.
