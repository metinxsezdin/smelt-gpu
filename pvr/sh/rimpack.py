"""packs a captured rims program: which register each constant goes to, which operands change; checked by the reader. rimpack.py PACKAGE NAME [parted]"""
import sys,os,struct
sys.path.insert(0,os.environ['W']+'/pvr/sh'); import gencaprims as r, fdec
P=os.environ['PVRSP']; m=r.m; s=r.reader()
# the same in every recorded draw and a condition of each draw, so it stands with the program's own numbers. (The scales and the limit were here too: run1 never changed them, step3 did.)
FIXED={'h10':.75}
# halves that go in as iOS's buffer has them, two in a register. Not the scale at 150: a group hands it on whole
RAW=lambda n: n[0]=='m' or n in ('h12','h13','h14','h15','h16','h17')
BITS=lambda v: ('Bits',struct.unpack('<I',struct.pack('<f',v))[0])
def byte(x):
    """where iOS's buffer has a name: (byte, a half)"""
    n=x[1]
    if n[0]=='f': return 4*int(n[1:]),False
    if n[0]=='h': return 208+2*int(n[1:]),True
    if n[0]=='m': a,b=n[1:].split('.'); return 96+8*int(a)+2*int(b),True
    return {'s148':148,'s150':150,'lim.0':136}[n],True
def made(x):
    """a constant expression as one of the named calculations"""
    p=r.put(x); L=sorted(q[1] for q in r.places(x,set()) if q[0]=='v')
    for kind,want in (('Over',lambda h:('u',(),('v',h))),('OneMore',lambda h:('f',('+',((s.ONE,False),(('v',h),False))))),('OverRest',lambda h:('u',(),('max',(('n',r.TINY),('f',('+',((s.ONE,False),(('v',h),True)))))))) ):
        if len(L)==1 and L[0][0]=='h' and r.match([x],[want(L[0])]) : return kind,byte(('v',L[0]))[0]
    reach=('f',('*',(('n',r.BLOCK['80d4bb'][52]),('abs',('v','f10')))))
    big=('max',(('v','f8'),('v','f9')))
    for kind,w in (('CornerReach',reach),('OverCornerReach',('u',(),reach)),('CornerInset',('f',('+',((('*',(big,('abs',('v','f10')))),False),(('f',('*',(('f',('+',((s.ONE,False),(big,True)))),reach))),False)))))):
        if L==sorted(q[1] for q in r.places(w,set()) if q[0]=='v') and r.match([x],[w]): return kind,32
    raise SystemExit('no name for '+p)
def pack(words,k,parted=False,first=0):
    E=r.ours(words,s)[0]
    if parted: E,_=r.parted(E)
    A=r.few(s,r.named(k,s=s)[0]); M=r.match(A,E)
    if M is None: raise SystemExit('no map')
    used={}                                                            # (register, part) -> what
    for (b,n,t),x in M.items():
        if b=='s': used[n,t]=x
    raw,lits,block=[],[],[]; to={}
    for (n,t),x in sorted(used.items(),key=lambda z:z[0]):
        if x[0]=='v' and RAW(x[1]): b,_=byte(x); w=('F32',b&~3); part='hi' if b&2 else 'lo'; L=raw
        elif x[0]=='n': w=('Bits',struct.unpack('<I',struct.pack('<f',x[1]))[0]); part='f32'; L=lits
        elif x==s.ONE: w=('Bits',0x3f800000); part='f32'; L=lits
        elif x[0]=='v' and x[1] in FIXED: w=BITS(FIXED[x[1]]); part='f32'; L=lits
        elif x[0]=='v': b,h=byte(x); w=('HalfToF32' if h else 'F32',b); part='f32'; L=block
        else: w=('Made',)+made(x); part='f32'; L=block
        if w not in L: L.append(w)
        to[n,t]=(w,part,L)
    raw.sort(); order=block+raw+lits; at={w:first+i for i,w in enumerate(order)}
    G=m.groups(words); changes=[]; out=[]
    for i,g in enumerate(G):
        h=list(g)
        if g!=m.END and m.isf(g):
            d=r.dec(g)
            for q in 'ABC':
                if q in d and d[q][0]=='S':
                    n,t=d[q][1:3]
                    if t=='x2': raise SystemExit('a pair of shared halves in group %d'%i)
                    w,part,_=to[n,t]; new=at[w]
                    if len(h)<3: h[-1]&=0x7fffffff; h+=[0x400808,0x400][len(h)-1:]; h[-1]|=1<<31
                    v=sum(x<<32*j for j,x in enumerate(h))
                    for j,b in enumerate(fdec.IDX[q]): v=v&~(1<<b)|(new>>j&1)<<b
                    v=v&~(1<<fdec.F32[q]|1<<fdec.HI[q])|(part=='f32')<<fdec.F32[q]|(part=='hi')<<fdec.HI[q]
                    if q=='A': v&=~(1<<64)
                    h=[v>>32*j&0xffffffff for j in range(3)]; changes.append((i,q,n,t,new,part))
            # as short as it can be
            if tuple(h)!=tuple(g):
                h[-1]&=0x7fffffff
                for x in (0x400,0x400808):
                    if h[-1]!=x: break
                    h.pop()
                h[-1]|=1<<31
        out.append(tuple(h))
    w=[x for g in out for x in g]
    # once more by the reader: the packed program, its places by what the block holds
    E2=r.ours(w,s)[0]
    if parted: E2,_=r.parted(E2)
    M2=r.match([r.rebuild(s,x,lambda y: ('n',FIXED[y[1]]) if y[0]=='v' and y[1] in FIXED else y) for x in A],E2)      # iOS's with these four as numbers
    if M2 is None: raise SystemExit('the packed program is not read as iOS\'s')
    for (b,n,t),x in M2.items():
        if b!='s': continue
        W=order[n-first]
        # what iOS's expression has at this place, against what the block holds there
        if x==s.ONE: ok=W==('Bits',0x3f800000)
        elif x[0]=='n': ok=W==('Bits',struct.unpack('<I',struct.pack('<f',x[1]))[0])
        elif x[0]=='v': b,h=byte(x); ok=W==(('HalfToF32' if h else 'F32'),b) and t=='f32' or h and W==('F32',b&~3) and t==('hi' if b&2 else 'lo')
        else: ok=W==('Made',)+made(x) and t=='f32'
        if not ok: raise SystemExit('register %d %s: %s for %s'%(n,t,W,r.put(x)))
    return w,order,(len(block),len(raw),len(lits)),changes
NAMES={'HalfToF32':'HalfToF32','F32':'F32'}
def rust(name,order,c,ch):
    """the table of compiler/src/rimfrag.rs: no words of the program, only which operand's register becomes which"""
    def w(x):
        if x[0]=='Bits': return 'BlockWord::Bits(0x%s)'%('%08x'%x[1])
        if x[0]=='Made': return 'made(Made::%s(%d))'%(x[1],x[2])
        return '%s(%d)'%({'HalfToF32':'half','F32':'word'}[x[0]],x[1])
    out=['const %s_BLOCK: [BlockWord; %d] = ['%(name,len(order))]; line='   '
    for x in map(w,order):
        if len(line)+len(x)>190: out.append(line); line='   '
        line+=' '+x+','
    out+=[line,'];','const %s_READS: [Read; %d] = ['%(name,len(ch))]; line='   '
    for i,q,n,_,to,part in ch:
        x="(%d, '%s', %d, %d, %s)"%(i,q,n,to,{'f32':'Whole','lo':'Low','hi':'High'}[part])
        if len(line)+len(x)>190: out.append(line); line='   '
        line+=' '+x+','
    return '\n'.join(out+[line,'];'])
if __name__=='__main__':
    n=sys.argv[2]; k={'b':'b20a27','c':'80d4bb'}[n[0]]; L=r.dump(P+'/%s/out/%s.va.ta3d'%(sys.argv[1],n)); w,order,c,ch=pack(L,k,'parted' in sys.argv)
    if 'rust' in sys.argv: print('// %d a draw, %d of the matrix as they are, %d that never change'%c); print(rust({'b':'BOX','c':'CORNER'}[n[0]],order,c,ch))
    else: print(n,len(L),'words ->',len(w),'; block, raw matrix, literals',c,'; operands changed',len(ch),'in groups',len({x[0] for x in ch}))
    if 'words' in sys.argv: open(sys.argv[sys.argv.index('words')+1],'w').write(' '.join('%08x'%x for x in w))
