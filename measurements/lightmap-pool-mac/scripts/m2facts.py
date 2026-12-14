import json, statistics, sys
for path in sys.argv[1:]:
    rec = json.load(open(path, encoding="utf-8"))
    rows = [r for r in rec["rows"] if r.get("phase") == "route" and not r.get("gap")]
    print(f"== {path}: {len(rows)} rows, pacing {rec['header'].get('pacing')}")
    dr = lambda r: r.get("drain") or {}
    cpu = lambda r, k: (r.get("cpu_ns") or {}).get(k, 0) / 1e6
    both = [(cpu(r, "lightmap_drain") + cpu(r, "render_sh_drain"), r["frame"]) for r in rows]
    print(f"max lightmap_drain + render_sh_drain: {max(both)[0]:.3f} ms at frame {max(both)[1]}; frames over 4 ms: {sum(1 for b,_ in both if b > 4)}")
    print(f"lightmap_drain over 3 ms: {sum(1 for r in rows if cpu(r,'lightmap_drain') > 3)}; render_sh_drain max {max(cpu(r,'render_sh_drain') for r in rows):.3f} ms")
    spans, start = [], None
    for r in rows:
        h = dr(r).get("lightmap_held")
        if h and start is None: start = r["frame"]
        if not h and start is not None: spans.append(r["frame"] - start); start = None
    if spans: print(f"holds: {len(spans)}, frames held min {min(spans)} median {statistics.median(spans)} max {max(spans)}")
    pf = [dr(r)["lightmap_plan_frames"] for r in rows if dr(r).get("lightmap_plan_frames")]
    if pf: print(f"plan landings: {len(pf)}, drains to land min {min(pf)} median {statistics.median(pf)} max {max(pf)}")
    copies = [dr(r).get("lightmap_pool_repack_copies", 0) + dr(r).get("mask_pool_repack_copies", 0) for r in rows]
    print(f"repack copies per drain max {max(copies)}; slice drains {sum(1 for c in copies if c)}")
    late = [(dr(r).get("lightmap_late_block_frames", 0), r["frame"]) for r in rows]
    print(f"late lightmap block-frames {sum(l for l,_ in late)} in {sum(1 for l,_ in late if l)} frames; frames: {[f for l,f in late if l]}")
    g = sorted((r.get("gpu") or {}).get("lightmap_drain_us") or 0 for r in rows)
    print(f"gpu lightmap_drain us max {g[-1]:.0f}; frames over 1500 us: {sum(1 for x in g if x > 1500)}")
