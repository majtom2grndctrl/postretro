import json, sys
for path in sys.argv[1:]:
    rec = json.load(open(path, encoding="utf-8"))
    rows = [r for r in rec["rows"] if r.get("phase") == "route" and not r.get("gap")]
    dr = lambda r: r.get("drain") or {}
    gpu = lambda r, k: (r.get("gpu") or {}).get(k)
    i = 0
    while i < len(rows):
        if dr(rows[i]).get("lightmap_held"):
            j = i
            while j < len(rows) and dr(rows[j]).get("lightmap_held"): j += 1
            seg = rows[i:j] + ([rows[j]] if j < len(rows) else [])
            kinds = {dr(r).get("lightmap_pool_repack") for r in seg} - {None, "none"}
            if any(dr(r).get("lightmap_pool_growth_layers_copied") or dr(r).get("lightmap_pool_growth_layers_zeroed") for r in seg): kinds.add("growth")
            pf = [dr(r)["lightmap_plan_frames"] for r in seg if dr(r).get("lightmap_plan_frames")]
            post = rows[j] if j < len(rows) else None
            print(f"hold @{rows[i]['frame']}: {j-i} frames, {','.join(sorted(kinds)) or '-'}, plan drains {pf}, slices {sum(1 for r in seg if dr(r).get('lightmap_pool_repack_copies'))}, post-hold uncharged {dr(post).get('lightmap_uncharged_bytes') if post else None} B, max gpu lm drain {max((gpu(r,'lightmap_drain_us') or 0) for r in seg):.0f} us")
            i = j
        else:
            i += 1
    for r in rows:
        d = dr(r)
        if d.get("lightmap_pool_growth_layers_copied") or d.get("lightmap_pool_growth_layers_zeroed"):
            print(f"growth frame {r['frame']}: copied {d.get('lightmap_pool_growth_layers_copied')} zeroed {d.get('lightmap_pool_growth_layers_zeroed')} grew {d.get('lightmap_pool_grew')}; gpu lm drain {gpu(r,'lightmap_drain_us')} us, gpu frame {gpu(r,'frame_us')} us")
