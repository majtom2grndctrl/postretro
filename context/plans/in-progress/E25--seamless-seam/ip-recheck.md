# E25--seamless-seam — IP re-check of reflection-probe residency (S1)

> **Engineering due diligence, not legal advice.** Read at 1f9cf67, 2026-12-11. Scope: element S1 of `plans/done/reflection-probe-streaming/ip-check.md` (*the check*), as this brief's Decisions "Seam window" and "Fit guard" amend it. S2–S6, the carried fences and the other prior checks are not redone. "Appears absent" and "arguable" are engineering readings of claim text, as in the check; a negative means "not found", never "clear".

**Sources.** Claim text is the check's unless marked *new*. *New* text comes from a keyword scan of the Google Patents pages for US11195250B2 and CN114549723B on 2026-12-11, read through a fetch summariser, so it is not a full claim read. No other patent was fetched, and no new search was run. *Second read, 2026-12-27*, below, adds full '250 claim text, a sibling patent, one more design element and new prior art.

## S1 as amended

**Residency.** Slot pools, one per class (water, world-face), per loaded level. Each pool takes its capacity from a compiler-stored bound: the whole-map bound, or a seam's window bound (the id-51 worst-cell fit restricted to the window's cells: the prefetch region plus one portal hop; id 54 header). While the local view is in A's window, A's pools shrink to A's window bound, one pool family at a time. B's pools allocate at B's matching window bound and grow as B's settle set needs. After the swap, B grows to its full bound as the view leaves B's window. When no player is in A's window, B is released and A regrows. A resize copies the residents that current demand needs into the new pool. A fit guard admits or refuses each two-level residency change against projected device bytes. Which compile-time probes are resident still follows id-51 lists and pins; B's settle set seeds from the presented pose. A probe is never moved, re-captured or re-shaded. Only its residency and its pool's capacity change.

## Readings

| Source | Claim / element | Amended verdict | Confidence | Changed? |
|---|---|---|---|---|
| Tencent WO 4, 9 | Probe "generated based on the position of the virtual camera" | Appears absent. Window bounds and probe records are compiled into A's or B's PRL; no capacity change places a probe | Medium-high | No |
| WO 5, 6 | Probe position updated on camera displacement or a threshold | Appears absent. Window membership changes a pool's capacity, never a probe's position; there is no displacement threshold | Medium-high | No |
| WO 7 with ¶0132 | Grid-cell change → "deleting the original reflection probe, and generating a new reflection probe at the new position" | **Still closest, still arguable, on the same point.** Entering A's window is one more cell-change trigger: the shrink evicts probes, and B's installs give more instances of "generate". Every installed position still comes from a PRL, and a shrink generates nothing. The element the check found absent (a position from the camera or the cell) stays absent. Counsel question 1 unchanged | Medium | No; more instances of the arguable act, no new element |
| WO 8 | Update after "the duration for which the virtual camera is in the grid cell" | Appears absent. Acquire, hold and release read region or window occupancy each frame (hub D3 table). The brief and hub add no timer on the camera's stay | Medium-high | No |
| WO 10, 19 | "the illumination information collected by the reflection probe is updated" | Appears absent. A resize copy moves a record's bytes from one slot to another, unchanged. Arguable only on the check's slot-as-probe reading | Medium | No |
| WO 14 (paraphrase) | Polyhedral faces updated in turn over periods | Appears absent **if** each record copies whole before its map entry repoints (check invariant 7). Staging runs per pool family, never per face, octant or lobe. See R2 | Medium-high | No, conditional on R2 |
| NVIDIA US8633927B2 cl. 1 | Object-indexed per-point cache with stored inputs, reused after "a lighting change specified by a user" | Appears absent. Pools still hold whole encoded records; window occupancy and the fit guard drive a resize, never a lighting change. Expires about 2027-06-08 | High | No |
| Tencent US20250218111A1 | Voxelisation plus a light update on a scene change | Appears absent; resizing adds neither | High | No |
| **Unity US11195250B2** cl. 1 | "a plurality of predictors … combining … into a working set … priorities … loading subregions … into a streaming cache memory" | **Arguable, as before.** *New:* no claim recites cache size, capacity, allocation, resizing, defragmenting or a budget; independents 1, 19 and 20 say only "into a streaming cache memory". Resizing therefore supplies no element. New surface: B's pose-seeded settle set and the region-triggered prefetch could be argued to be further "prediction schemes". They feed B's own instance and pools, never a combined working set. The fit guard admits or refuses on bytes and ranks nothing | Low-medium | Verdict no; counsel question 5 widens |
| Unity '250 cl. 9 (fragment) | Sets chosen "within a predetermined virtual distance from a position in the virtual world" | Arguable. The default prefetch region (cells within a portal-graph distance of the seam's cells) is the nearest new match. It is a distance over a compiled portal graph from a cell set, not a distance from a position, and claim 9 depends on claim 1. Full claim text not checked | Low-medium | New row; same outcome as cl. 1 |
| Unity '250 cl. 15 | "selecting memory slots to be reused" | Appears present, as the check already found. A shrink choosing survivors is the same act | — | No |
| Perfect World CN114549723B | cl. 1: voxel probe grid, viewpoint capture, hierarchical indirect texture; *new:* "a plurality of probe data textures having the same data size" | Appears absent. *New:* no claim recites enlarging, shrinking, resizing or reallocating a resource texture. The two levels' maps stay flat and separate (R3) | Medium-high | No |
| NVIDIA US7884830B1 cl. 1 | Address cube map indexing an array of cube maps | Appears absent; a resize changes no addressing scheme | Medium-high | No |
| Screened: miHoYo CN117710570A | Selects probes to re-light | Still absent; nothing is re-lit | High | No |
| Screened: Imagination GB2571656B | Per-frame ray-traced probe updates | Still absent | High | No |
| Screened: Primal Space US9489762B2 family | Server-to-client mesh delivery from silhouette-wedge visibility | Region-triggered prefetch of the next level sits nearer this family's streaming theme. The set-aside elements stay absent: B reads a local PRL, with no server, mesh or wedge. Claim text not checked | Medium | No |
| Screened: NVIDIA US10008034B2, US12614345B2 | Server-computed lighting, light-field deltas | Still absent | High | No |
| Screened: Google US8654124B2 | Temporal LOD texture fade (lapsed) | S3 only; untouched | — | No |

## Invariants to add (proposed; amend the check's invariants 4–7)

- **R1.** A planned resize's target is a compiled bound (whole-map or seam window), chosen by whether the local eye's cell lies in a compiled cell set, or a per-device figure the tier planner fixes before play. Growth for unplaced mandatory demand stays today's net. No camera-to-probe distance, dwell time or score sets capacity (WO 5–8, '250).
- **R2.** A resize copies whole records byte-for-byte. Light data copies byte for byte; the table saying where it sits may be rewritten (owner, 2026-12-24). A map entry repoints only once its record is complete in the new pool. No record splits across frames (WO 10, 14, 19).
- **R3.** Each loaded level keeps its own flat id→slot map, keyed by that level's probe id. There is no cross-level hierarchy, and no lookup by sample position (CN114549723B).
- **R4.** The fit guard reads projected bytes and compiled bounds. It admits or refuses a change and never ranks, merges or reprioritises either level's demand ('250 "based on an analysis of output from each predictor").

## Prior art that strengthens the free-art position

- Silvennoinen & Timonen, Quantum Break, SIGGRAPH Advances 2015 (in the check; local quote): "global arrays per data type … streamed in and defragmented on the fly". This is runtime relocation of resident specular-probe data in GPU arrays, the copy half of a resize.
- Funkhouser, UCB/CSD-93-771 (1993) and GI '96 (in the check): a bounded cache, filled ahead of predicted observer motion through precomputed cell visibility. Region-driven prefetch of what is needed next.
- Stefanov & Gilabert, Far Cry 3 DRTV, GDC 2012 (in the check): "a maximum of 51 sectors around the player loaded". Residency capacity bounded by spatial region.
- UE4 reflection captures (in the check; primary source not read): captures of several loaded sublevels share one capture array. This is prior art for two levels' probes co-resident. **Lead, not checked:** UE4's capture array may grow by reallocate-and-copy when captures exceed it. Verify in Epic's source before citing.
- Khronos ARB_copy_image, core in OpenGL 4.3 (2012-08-06): `glCopyImageSubData` copies texel regions GPU-side between textures. It is the generic mechanism for moving residents into a resized pool.
- Not found: a dated source that shrinks one level's probe pool to admit a second level's.

## SH, lightmap and mask pools

The check charts these pools only once, in its Unity '250 row ("the shared cell-demand stage SH and lightmap streaming already ship on, uncharted until now"). No IP check for SH or lightmap streaming exists under `context/plans/`. On '250 the reading above carries over unchanged, since no '250 claim recites capacity. Beyond '250 these pools are **not checked**, before or after this brief. That includes whether NVIDIA '927's per-point cache reads on lightmap texels; it expires about 2027-06-08.

## Second read, 2026-12-27

Scope: what checkpoint 2 built, above all the awaited step below. Same terms: engineering readings of claim text, "not found" never "clear".

**Sources.** '250: all 20 claims and the description, from the scanned text of Google's PDF, so small character errors are possible. US11893656B2: the added step's words and the bibliographic data from its Google Patents page; the rest of its claims in paraphrase. Neither status was checked against the patent office.

**The awaited step.** The running level's stream requests go before those of the level beside it, in a fixed order. One exception: while a growth A needs waits for a resize step of B's already under way, that step's own requests go before A's, with only the requests of their lane the step must follow. It ends with the wait (`rendering_pipeline.md` §4, *Shared frame*).

| Source | Element | Reading | Confidence |
|---|---|---|---|
| Unity '250 cl. 19, 20 | Storage medium and method | Same operations as claim 1, so the same reading | High |
| '250 cl. 9 | One predicted set comes from what lies "within a predetermined virtual distance from a position in the virtual world" | Arguable, as before. Depends on claim 1 | Low-medium |
| '250 cl. 1, fixed A-before-B order | Priorities "based on an analysis of output from each predictor" | Appears absent: the order is fixed and reads no demand | Medium |
| '250 cl. 16 | Changes one predictor's output by another's, then adjusts the combining or the priorities | The awaited step is arguable: A's need moves requests of B's. Against: it answers a dependency already blocking A, predicts nothing, and merges and ranks no demand | Low-medium |
| **Unity US11893656B2** cl. 1, 16, 19 (*new*) | Claim 1's steps plus "modifying an output of one or more predictors using the output of at least one other predictor", then adjusting the combining or priorities | As claim 16, but here the step stands in every independent claim. Same family and 2014-11-03 priority; shown active to 2035-12-23 | Low-medium |

What the '250 description adds:
- **Precomputed lists count as predictors there.** It names looking up a precompiled list of tiles, or a structure generated in advance, as ways to predict. "We look it up" is therefore a weak distinction for the shared cell-demand stage.
- **One predictor doing several jobs counts as several.** "We have one stage" is weak too.
- **Its example of one predictor refining another** compares a wide and a narrow view of the same scene. The awaited step is far from that example; the claim words are broader than it.
- **Processor and language do not matter.** Predictors may run on a CPU or a GPU, and no programming language is named.
- **No claim recites cache capacity, resizing or a budget.** The keyword scan's finding holds on the full text.

**Prior art added.**
- **Prediction and streaming.** Funkhouser, GI '96, §4, read in the paper. A shortest-path search of the cell adjacency graph gives the cells a viewer can reach soonest; precomputed cell-to-object visibility gives the objects. They load in order of detail and of how soon they can be seen, under a byte limit a frame, into a bounded cache that frees before it loads. Nearest art found to the generated region and to the streaming order. It does not plainly describe several predictors compared with each other. Not seen among '250's listed references.
- **Prioritised streaming.** van Waveren, "Software Virtual Textures", dated 2012-02-25: one feedback pass lists the pages needed, sorts them by priority and loads into a fixed physical texture. One source of demand, no prediction.
- **The awaited step.** Sun US7478179B2 (filed 2006-05-12, priority 2005-11-04, published 2007-06-07): a storage request's dependency takes that request's priority. Sha, Rajkumar and Lehoczky, "Priority Inheritance Protocols", IEEE Transactions on Computers 39(9), 1990: the general idea; paper not read.
- **UE4 capture array lead.** Epic's tracker and API pages, seen only in search summaries, say reallocation loses the old contents and captures again. Not a reallocate-and-copy source unless Epic's source shows otherwise.
- **Still not found:** a dated source that shrinks one level's pool to admit a second level's.

**Not checked.** '656's full claims and US10748241B2's; EP3216011B1's status; US7876329, a possible lead on ordering dependent texture reads; prosecution history.

**Owner decision (2026-12-27).** The awaited step stays. It is accepted under R4 as the order a resize depends on, not a ranking of demand. The acceptance covers the step as described here. Moving up any other request of B's, or choosing what moves by either level's demand, needs the owner.

Counsel question 5 widens to '656 and to one more point: whether a dependency's boost modifies one predictor's output by another's.

## Conclusion

No charted or screened claim gains a missing element from runtime resizing, window-driven capacity or two levels' coexisting pools. Every verdict holds, conditional on R1–R4. WO 7 (with ¶0132) and Unity '250 stay the arguable rows. No '250 claim recites cache capacity. The second read adds the awaited step and US11893656B2 as arguable rows; the owner accepts the step.

Owner decisions (2026-12-11):
1. **Probe pools stay out of windows.** Each level holds both probe classes at the whole-map bound, which never changes. S1 is therefore not amended: the original check's S1 stands as checked, and the probe-specific readings above are moot. The Unity '250 rows and the NVIDIA '927 row carry over to the SH, lightmap and mask pools, which do resize.
2. **R1–R4 adopted** for SH, lightmap and mask resizes (R3 as each level's own flat slot maps). The brief's IP Decision binds them; promotion lands them in `rendering_pipeline.md` §4, where those pools live.
3. **Counsel question 5 widens** to cover the pose-seeded settle set, the region-triggered prefetch, claim 9's "predetermined virtual distance", and the one read issuer and drain rank shared across both loads, with the fixed order that runs the playing level's streaming before the loading level's (added 2026-12-22), which sits nearer '250 claim 1 than this check's rows state. Claims 9, 19 and 20 were read on 2026-12-27 (*Second read*), and the question widens again there.
4. **SH and lightmap streaming get their own IP check** as a roadmap item (Lighting and GI). It does not block this brief.
