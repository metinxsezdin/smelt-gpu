import struct,glob,os,re,collections
D="C:/Android/work/pvr/"; pre=bytes.fromhex("f04200500dadd001980c0c04"); C={}
for p in glob.glob(D+"out2/*.bin"):
    b=open(p,"rb").read();q=0;h=None
    while q<len(b) and h is None:
        a,s=struct.unpack_from("<QQ",b,q); m=b[q+16:q+16+s]; q+=16+s; i=m.find(pre)
        if i>=0: h=m[i:i+320]
    C[os.path.basename(p)[:-4]]=h
open(D+"isa_codes2.txt","w").write("\n".join(f"{n} {v.hex()}" for n,v in sorted(C.items()) if v))
bad=0
for l in open(D+"out2/results.txt"):
    n,_,a,b,c=l.split(); m=re.match(r"([a-z]+)(\d+)$",n); op,k=m[1],int(m[2])
    f={"shl":lambda x:x<<k,"shr":lambda x:x>>k,"asr":lambda x:x>>k,"addk":lambda x:x+k,"andk":lambda x:x&k,"mulk":lambda x:x*k,"subk":lambda x:x-k}[op]
    bad+=[int(t.split("=")[1],16) for t in(a,b,c)]!=[f(x)&0xffffffff for x in(1,7,1023)]
print("captured",sum(v is not None for v in C.values()),"of",len(C),"| wrong GPU results:",bad)
w=lambda n:int.from_bytes(C[n][60:68],"little"); suf=bytes.fromhex("b02c5c1101")
T={}
for op in("shl","shr","asr"):
    ok=[s for s in range(32) if C[f"{op}{s}"][68:73]==suf]; mask=0
    for s in ok: mask|=w(f"{op}{s}")^w(f"{op}{ok[0]}")
    bits=[i for i in range(64) if mask>>i&1]; T[op]={s:tuple(w(f"{op}{s}")>>i&1 for i in bits) for s in ok}
    print(op,"8-byte form:",len(ok),"missing",[s for s in range(32) if s not in ok],"bits",bits,"distinct",len(set(T[op].values())))
common=[s for s in T["shl"] if s in T["shr"]]; print("held-out: shr/asr selector predicted from shl:",sum(T["shl"][s]==T["shr"][s] for s in common),"/",len(common),"|",sum(T["shl"][s]==T["asr"].get(s) for s in common),"/",len(common))
for s in range(0,32): print(s,"".join(map(str,T["shl"].get(s,("-",)))),end="  ")
print()
A8={k:w(f"addk{k}") for k in range(256) if C[f"addk{k}"][68:73]==suf}; L=collections.Counter(C[f"addk{k}"].find(suf,60)-60 if C[f"addk{k}"].find(suf,60)>0 else None for k in range(256))
print("add op length by constant:",dict(L)); from itertools import groupby
g=collections.defaultdict(list)
for k,v in A8.items(): g[v].append(k)
sh=[(hex(v),ks) for v,ks in g.items() if len(ks)>1]; print("distinct add codes",len(g),"| codes shared by several constants:",[(v,len(ks),ks[:12]) for v,ks in sh][:6])
