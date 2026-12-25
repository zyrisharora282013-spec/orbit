"""Write THIRD-PARTY.txt: the licences of everything built into Orbit.exe. Usage: make_notices.py AUTOEQ_LICENSE OUT"""
import json,subprocess,sys,glob,os,collections
m=json.loads(subprocess.check_output(['cargo','metadata','--format-version','1','--locked','--filter-platform','x86_64-pc-windows-msvc']))
pk={p['id']:p for p in m['packages']}; nodes={n['id']:n for n in m['resolve']['nodes']}; seen=set(); todo=[p for p in m['workspace_members']]
while todo:
    i=todo.pop()
    if i in seen: continue
    seen.add(i); todo+=[d['pkg'] for d in nodes[i]['deps'] if any(k['kind'] is None for k in d['dep_kinds'])]
texts=collections.defaultdict(list); listing=[]; bare=[]
for i in sorted(seen,key=lambda i:pk[i]['name']):
    p=pk[i]
    if p['source'] is None: continue
    n=f"{p['name']} {p['version']}"; listing.append(f"{n}: {p['license'] or 'see licence file'}"); d=os.path.dirname(p['manifest_path']); f=[x for g in ('LICENSE*','LICENCE*','COPYING*','NOTICE*','license*','UNLICENSE*','fonts/*LICENSE*','fonts/*OFL*','fonts/*UFL*','fonts/*.txt') for x in glob.glob(os.path.join(d,g)) if os.path.isfile(x)]
    if not f: bare.append(n)
    for x in sorted(set(f)): texts[open(x,encoding='utf8',errors='replace').read().strip()].append(n)
with open(sys.argv[2],'w',encoding='utf8',newline='\n') as o:
    o.write('Third-party material in Orbit\n\nHead responses: MIT KEMAR HRTF measurements, Bill Gardner and Keith Martin, MIT Media Lab, 1994.\n\nHeadphone curves (assets/headphones.tsv): AutoEq\n\n'+open(sys.argv[1]).read().strip()+'\n\nLibraries\n\n'+'\n'.join(listing)+'\n')
    for t,u in texts.items(): o.write('\n'+'='*78+'\n'+', '.join(sorted(set(u)))+'\n\n'+t+'\n')
print(len(listing),'libraries,',len(texts),'texts; no licence file in the package:',bare)
