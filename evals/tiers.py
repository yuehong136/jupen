# -*- coding: utf-8 -*-
import json,sys,glob
def L(p): return [json.loads(l) for l in open(p,encoding='utf-8') if l.strip()]
cases={c['id']:c for c in L('evals/cases-3.jsonl')}; sec={r['n']:r['doubts'] for r in L('evals/cases-3-second.jsonl')}
def touch(zh,a,b):
    i,j=zh.find(a),zh.find(b); return i>=0 and j>=0 and i<j+len(b) and j<i+len(a)
import collections
tot=collections.Counter()
for c in cases.values():
    for g in c['ambiguity']:
        g['strong']=any(touch(c['zh'],g['source'],d['source']) for d in sec[c['id']]); tot[c['split'],'两人都认' if g['strong'] else '只有出题人认']+=1
    for d in sec[c['id']]:
        if not any(touch(c['zh'],g['source'],d['source']) for g in c['ambiguity']): tot[c['split'],'只有复核人认']+=1
print(dict(tot))
split=sys.argv[1]
for name,system,path in [a.split('=') for a in sys.argv[2:]]:
    rows={r['id']:r for r in L(path) if r.get('system',system)==system}
    st=fs=we=fw=marks=none=noisy=clean=0
    for i,r in rows.items():
        c=cases[i]
        if c['split']!=split: continue
        js=[j for j in r['judgments'] if c['zh'].find(j['source'])>=0 and r['english'].count(j['span'])==1 and not j.get('settled_by','').strip() and not j.get('same_action')][:2]
        bad=0
        for j in js:
            marks+=1
            ok=any(touch(c['zh'],x['source'],j['source']) for x in c['ambiguity']+sec[i]); bad+=not ok
        none+=bad
        for g in c['ambiguity']:
            hit=any(touch(c['zh'],g['source'],j['source']) for j in js)
            if g['strong']: st+=1; fs+=hit
            else: we+=1; fw+=hit
        if not c['ambiguity'] and not sec[i]: clean+=1; noisy+=bool(js)
    print(f"{name}: 两人都认的找到 {fs}/{st}＝{fs/st:.0%}；只有出题人认的 {fw}/{we}；标了 {marks} 处，没人认的 {none} 处＝{none/max(marks,1):.0%}；两人都说没歧义的句子被标 {noisy}/{clean}＝{noisy/clean:.0%}")
