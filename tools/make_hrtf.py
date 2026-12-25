"""Convert the MIT KEMAR HRIR set (Gardner & Martin, 1994) to Orbit's compact file.
Diffuse-field equalises it and fixes the bass, which the original speaker could not play."""
import bz2,pickle,sys,struct,numpy as np
class Stub:
    def __init__(s,*a,**k): s.a=a
    def __setstate__(s,st): s.__dict__.update(st if isinstance(st,dict) else {'st':st})
class U(pickle.Unpickler):
    def find_class(s,m,n):
        if m.startswith('numpy') and n in('_reconstruct','ndarray','dtype','scalar','_frombuffer'):
            m=m.replace('numpy.core','numpy._core'); return super().find_class(m,n)
        if m.startswith('slab'): return Stub
        raise pickle.UnpicklingError(f'blocked {m}.{n}')
h=U(bz2.BZ2File(sys.argv[1])).load()
fs=int(h.samplerate); src=np.asarray(h.sources,float)
ir=np.stack([np.asarray(f.data if hasattr(f,'data') else f.st) for f in h.data])
print(fs,src.shape,ir.shape,src[:3])
if ir.shape[1]>ir.shape[2]: ir=ir.transpose(0,2,1)
az=src[:,0]%360; el=src[:,1]
i=np.argmin(abs(az-90)+abs(el)); e=(ir[i]**2).sum(1); print('az90 energy L,R',e)
N=1024; H=np.fft.rfft(ir,N); f=np.fft.rfftfreq(N,1/fs)
w=np.array([np.cos(np.radians(x))/max(1,(el==x).sum()) for x in el])+1e-3/len(el)
P=(w[:,None,None]*abs(H)**2).sum((0,1))/(2*w.sum())
def smooth(p,frac=6):
    o=np.empty_like(p)
    for k,x in enumerate(f):
        a,b=x/2**(.5/frac),x*2**(.5/frac); m=(f>=a)&(f<=b); m[k]=True; o[k]=p[m].mean()
    return o
D=np.sqrt(smooth(P)); ref=np.sqrt(np.mean(P[(f>300)&(f<3000)])); inv=np.clip(ref/D,.1,8); 
inv[f>17000]=inv[np.argmin(abs(f-17000))]
def minph(m):
    c=np.fft.irfft(np.log(m),N); c[1:N//2]*=2; c[N//2+1:]=0; return np.exp(np.fft.rfft(c,N))
E=minph(inv); H=H*E/ref
# bass: magnitude below 250 Hz tends to the average there, linear phase from the onset
on=np.array([[np.argmax(abs(x)>.15*abs(x).max()) for x in y] for y in ir])
lo=(f<300); blend=np.clip((f-150)/150,0,1)
for a in range(len(H)):
    for b in range(2):
        k=np.argmin(abs(f-300)); g=abs(H[a,b,k-1:k+2]).mean(); target=1+(g-1)*blend
        m=abs(H[a,b]); ph=np.unwrap(np.angle(H[a,b])); s=ph[k]/f[k]
        # keep the delay slope measured at 300-600 Hz
        kk=(f>=300)&(f<=700); s=np.polyfit(f[kk],ph[kk],1)[0]
        off=ph[k]-s*f[k]; off-=2*np.pi*round(off/(2*np.pi))
        H[a,b,lo]=(target*np.exp(1j*(s*f+off*np.clip(f/300,0,1))))[lo]
out=np.fft.irfft(H,N)
out=np.roll(out,-(on.min()-24),axis=2)[:,:,:320]
out[:,:,-64:]*=np.hanning(128)[64:]; 
g=abs(np.fft.rfft(out,N)); k=np.argmin(abs(f-100)); print('100Hz mag spread',g[:,:,k].min(),g[:,:,k].max())
i=np.argmin(abs(az-90)+abs(el)); L=np.argmax(abs(out[i,0]));R=np.argmax(abs(out[i,1]));print('az90 peaks',L,R,(R-L)/fs*1e6,'us')
sc=np.abs(out).max(); q=np.round(out/sc*32767).astype('<i2')
with open(sys.argv[2],'wb') as o:
    o.write(b'ORBH'+struct.pack('<IIIf',fs,len(az),320,sc)); 
    o.write(np.stack([az,el],1).astype('<f4').tobytes()); o.write(q.tobytes())
