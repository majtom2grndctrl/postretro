import json,sys,statistics
def pct(s,p): return s[min(len(s)-1,int(len(s)*p))]
for p in sys.argv[1:]:
    rec=json.load(open(p,encoding="utf-8"))
    rows=[r for r in rec["rows"] if r.get("phase")=="route" and not r.get("gap")]
    name=p.split('/')[-1].replace('.playback.json','')
    # (a) slice drains
    for kind in ("all","compaction","downward"):
        sel=[]; cur=None
        for r in rows:
            d=r.get("drain") or {}
            k=d.get("lightmap_pool_repack")
            if k not in (None,"none"): cur=k
            c=d.get("lightmap_pool_repack_copies",0)+d.get("mask_pool_repack_copies",0)
            if c and (kind=="all" or cur==kind): sel.append((r["cpu_ns"]["lightmap_drain"]/1e6,c,r["frame"]))
        if not sel: continue
        ms=sorted(x[0] for x in sel); med=statistics.median(ms); mx=max(sel)
        full=sorted(x[0] for x in sel if x[1]==max(y[1] for y in sel))
        per=sorted(x[0]*1000/x[1] for x in sel)
        print(f"{name} slices {kind}: n {len(sel)} median {med:.2f} p99 {pct(ms,.99):.2f} max {ms[-1]:.2f} ms; copies/drain max {max(x[1] for x in sel)}; us/copy (full-size slices) median {statistics.median(full)*1000/max(y[1] for y in sel):.1f}, at max drain {mx[0]*1000/mx[1]:.1f} ({mx[1]} copies, f{mx[2]}); over 3 ms {sum(1 for x in ms if x>3)}")
    # (b) install-only (Windows agent's filter)
    nr=[]
    for r in rows:
        d=r.get("drain") or {}
        if d.get("lightmap_pool_repack") in (None,"none") and not d.get("lightmap_pool_grew") and not d.get("lightmap_held") and not d.get("lightmap_pool_growth_layers_copied"):
            nr.append((r["cpu_ns"]["lightmap_drain"]/1e6, r["frame"], d.get("lightmap_admitted_items"), d.get("cold_lightmap"), d.get("lightmap_uncharged_bytes"), d.get("lightmap_pool_repack_copies",0)))
    nr.sort()
    print(f"{name} install-only frames {len(nr)} p99 {nr[int(len(nr)*.99)][0]:.3f} over 3 ms {sum(1 for x in nr if x[0]>3)} top5 {[(round(a,3),f,i,c,u) for a,f,i,c,u,_ in nr[-5:]]}")
    nr2=[x for x in nr if not x[5]]
    print(f"{name}   same, also excluding frames with copies: top3 {[(round(a,3),f,i,c,u) for a,f,i,c,u,_ in nr2[-3:]]}")
