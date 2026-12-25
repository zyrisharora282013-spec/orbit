"""Pack AutoEq (MIT, Jaakko Pasanen) parametric EQ results: name\tsource\tpreamp\t[type,fc,gain,q;...]"""
import sys,os,re,glob
root=sys.argv[1]; rows=[]
for p in glob.glob(root+'/**/*ParametricEQ.txt',recursive=True):
    r=os.path.relpath(p,root).split(os.sep); src=r[0]; name=r[-2]; t=open(p,encoding='utf8').read()
    pre=re.search(r'Preamp: ([-\d.]+)',t); fl=re.findall(r'ON (LSC|PK|HSC) Fc ([\d.]+) Hz Gain ([-\d.]+) dB Q ([\d.]+)',t)
    if not fl: continue
    rows.append((name,src,r[1],float(pre[1]) if pre else 0,';'.join(f"{'LPH'[['LSC','PK','HSC'].index(a)]}{float(b):g},{float(c):g},{float(d):g}" for a,b,c,d in fl)))
rank={'oratory1990':0,'crinacle':1,'Rtings':2}
rows.sort(key=lambda r:(r[0].lower(),rank.get(r[1],5),r[1]))
open(sys.argv[2],'w',encoding='utf8',newline='\n').write(''.join(f"{a}\t{b}\t{c}\t{d:g}\t{e}\n" for a,b,c,d,e in rows)); print(len(rows),len({r[0] for r in rows}))
