import json,sys,statistics as st
d=json.load(open(sys.argv[1]))
R=[r for r in d['rows'] if r.get('cpu_ns')]
print('rows',len(R),{p:sum(1 for r in R if r['phase']==p) for p in set(r['phase'] for r in R)})
sh=[(r['cpu_ns'].get('render_sh_drain',0)/1e6,r) for r in R]
v=sorted(x for x,_ in sh)
q=lambda p:v[int(p*(len(v)-1))]
print('sh_drain ms p50 %.3f p99 %.3f p99.9 %.3f max %.3f'%(q(.5),q(.99),q(.999),v[-1]))
for t in (1,3,4,10,20): print('>%d ms: %d'%(t,sum(1 for x in v if x>t)))
for x,r in sorted(sh,key=lambda t:-t[0])[:12]:
  dr=r['drain']; print('f%d %.2fms ph=%s adm_items=%d adm_B=%d cold_sh=%s cold=%s grew=%s late=%d interval_us=%d render_ms=%.2f lmdrain=%.2f'%(r['frame'],x,r['phase'],dr['sh_admitted_items'],dr['sh_admitted_bytes'],dr['cold_sh'],dr['cold'],dr['pool_grew'],dr['sh_late_cluster_frames'],r['interval_us'],r['cpu_ns']['render']/1e6,r['cpu_ns'].get('lightmap_drain',0)/1e6))
z=[x for x,r in sh if r['drain']['sh_admitted_items']==0]
print('zero-admit worst %.2f, zero-admit drains >3ms: %d, >10ms: %d'%(max(z),sum(1 for x in z if x>3),sum(1 for x in z if x>10)))
print('cold_sh',sum(1 for r in R if r['drain']['cold_sh']),'pool_grew',sum(1 for r in R if r['drain']['pool_grew']),'late_cluster_frames',sum(r['drain']['sh_late_cluster_frames'] for r in R),'admit items',sum(r['drain']['sh_admitted_items'] for r in R),'bytes',sum(r['drain']['sh_admitted_bytes'] for r in R))
iv=sorted(r['interval_us'] for r in R)
print('interval us p50 %d p99 %d max %d'%(iv[len(iv)//2],iv[int(.99*len(iv))],iv[-1]))
print('sh>4ms with interval>30ms:',sum(1 for x,r in sh if x>4 and r['interval_us']>30000))
