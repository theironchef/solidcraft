import json,math,subprocess,os,hashlib
import sys; X=os.path.abspath(sys.argv[1])  # the 0.70.0 CLI
env=dict(os.environ,SOLIDCRAFT_NO_MODEL_CACHE='1')
def tor(M,m,z,op,**k): return {"command":"solid.torus","params":dict(major=M,minor=m,center=[0,0,z],operation=op,**k)}
def circles(B,b,z,A=20,a=5):
    dr,dz=B-A,z; d=math.hypot(dr,dz); x=(d*d+a*a-b*b)/(2*d); h=math.sqrt(a*a-x*x); u,v=dr/d,dz/d
    p=[(A+x*u-s*h*v,x*v+s*h*u) for s in(1,-1)]; return max(p),min(p)
def run(a): return subprocess.run([X]+a,capture_output=True,encoding='utf-8',errors='replace',env=env,timeout=300)
def tot(s):
    j=json.loads(s[s.index('{'):]); j=j if 'bodies' in j else j['results'][-1]; return j['body_count'],j['total']['faces'],j['total']['volume_mm3']
print(run(['--version']).stdout.strip()); M={"command":"inspect.measure","params":{}}
def make(name,base,pt,rad):
    c=base+[{"command":"solid.fillet","params":{"edges":[list(pt)],"radius":rad}}]; f=f'run/{name}.json'; sc=f'run/{name}.sc'
    json.dump({"commands":c},open(f,'w'),indent=1); r=run(['run',f,'--save',sc,'--results'])
    if r.returncode:
        print(name,rad,'REFUSED',(r.stderr or r.stdout)[:400].replace('\n',' ')); os.remove(f); os.path.exists(sc) and os.remove(sc); return False
    w=[l.strip()[:300] for l in r.stdout.splitlines() if '"warning"' in l and 'null' not in l]
    json.dump({"commands":[M]},open('run/m.json','w')); q=run(['run','run/m.json','--in',sc])
    print(name,'r',rad,'pick',pt,tot(q.stdout) if q.returncode==0 else q.stderr[:300],os.path.getsize(sc),hashlib.sha256(open(sc,'rb').read()).hexdigest(),w,r.stderr[:200]); return True
for n,(B,m,z) in {'tori3':(14,4,3),'tori4':(17,4,-4)}.items():
    o,i=circles(B,m,z); print(n,'outer',o,'inner',i)
    for op in('cut','intersect'):
        base=[tor(20,5,0,"new",body_name="P"),tor(B,m,z,op,targets=["P"])]
        json.dump({"commands":base+[M]},open('run/m0.json','w')); r=run(['run','run/m0.json']); print(n,op,'no round',tot(r.stdout) if not r.returncode else r.stderr[:300])
        make(f'{n}-{op}-inner-0.70.0',base,(i[0],0,i[1]),.3) or make(f'{n}-{op}-outer-0.70.0',base,(o[0],0,o[1]),.3)
make('tori5-join-inner-0.70.0',[tor(20,5,0,"new",body_name="P"),tor(20,5,6,"join")],(16,0,3),.3)
