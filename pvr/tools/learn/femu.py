"""Captured fragment programs against their own shaders: fdec.py reads and runs the program, spvrun.py runs the shader, on 24 random pixels.

python3 femu.py ROUND... [-p placements] [-v all names] [-d ambiguous answers] [name=REGEX]
What a program leaves open (which component a sample or a start word put into a register, which uniform the program of the draw stored, the value of a table
constant, the register the write word starts from) is asked of a search; it counts only when exactly one answer fits all pixels.
Verdicts: equal; misread = every group was read and nothing fits; otherwise open, by name."""
import concurrent.futures, inspect, sys, os, json, collections, struct, random, re
sys.path[:0]=[os.path.dirname(os.path.abspath(__file__)),os.path.join(os.path.dirname(os.path.abspath(__file__)),'..')]
import learn,fdec,norm,fit,spvrun,intr; import frag_fields as FF
from fdec import Open; P=os.environ['PVRSP']
fb=lambda x: struct.unpack('<I',struct.pack('<f',x))[0]
def constants():
    pools,_,_=learn.known(); M=fit.Model([r for r in pools['float'] if r.get('set')!='learn8']); K={}
    for k,c in M.kcode.items():
        v=float(k.rstrip('h')); i,f,h=c
        K[(i,bool(f),bool(h))]=v if (f and not h) else spvrun.f16(v)
    return K
def loads(B,ubos):
    """S register -> (binding, byte), from every move of uniform memory"""
    S={}; amb=set()
    for va,x in B:
        if va>>32!=0xda: continue
        w=struct.unpack('<%dI'%(len(x)//4),x)
        for i in range(len(w)-2):
            c=w[i+2] if w[i+2]>>28 in (1,9) else w[i-1] if i else 0       # its control word stands behind it, or before a second address
            if w[i+1]==0x80 and c>>28 in (1,9) and 0<(c&0xfff)<64:
                a=w[i]|0x80<<32
                for b,base in ubos.items():
                    if base<=a<base+0x1000:
                        for j in range(c&0xfff):
                            r=(c>>13&0x3fff)+j
                            if S.setdefault(r,(b,a-base+4*j))!=(b,a-base+4*j): amb.add(r)
    for r in amb: S[r]=None
    return S
def ubos(B,frag):
    """binding -> address, from the descriptor set: address, 0x80, size 0x100. The harness writes binding 3 first, then 4"""
    w=FF.words(B,0x8000020c00,40) or []
    out=[w[i]|0x80<<32 for i in range(len(w)-2) if w[i+1]==0x80 and w[i+2]==0x100]
    bs=sorted(int(m) for m in re.findall(r'binding\s*=\s*(\d+)\)\s*uniform\s+\w+\s*\{',frag))
    if len(out)>2 or not set(bs)<={3,4}: raise Open('descriptor set')
    return dict(zip((3,4),out))
def fold(b):
    """comparisons of a value with itself, as the vendor's compiler folds them, and what follows from them"""
    G=r'(?:\((?:[^()]|\([^()]*\))*\)|!\([^()]*\)|true|false|[\w.]+ [<>]=? [\w.]+)'
    R=[(r'(?<![\w.])([\w.]+) (?:<=|>=) \1(?![\w.])','true'),(r'(?<![\w.])([\w.]+) [<>] \1(?![\w.])','false'),(r'\((true|false)\)',r'\1'),(r'!\s*true','false'),(r'!\s*false','true'),
       (G+r' \|\| true|true \|\| '+G,'true'),(G+r' && false|false && '+G,'false'),('(%s) (?:\\|\\| false|&& true)'%G,r'\1'),('(?:false \\|\\||true &&) (%s)'%G,r'\1'),
       (r'true \? ([^?:;]+) : [^?:;]+',r'\1'),(r'false \? [^?:;]+ : ([^?:;]+)',r'\1'),(r'= [^=?;]*(?:[<>]=?[^?;]*)\? ([^?:;]+) : \1;',r'= \1;')]
    while 1:
        c=b
        for x,y in R: b=re.sub(x,y,b)
        if b==c: return b
def varyings(p,frag):
    """register -> (location, component), from the iteration words: 24-25 shading, 18-19 components - 1, 0-7 the place among the vertex outputs (2 + 2 per component),
    register in bits 22-29 of the second word. The components the shader uses stand in a row, uv before col, and are iterated in fours"""
    b=frag[frag.index('void main'):]; use=[]
    b=fold(b)
    while 1:                                                       # a value nobody reads is not computed: its inputs are not iterated
        d=next((m for m in re.finditer(r'[ \t]*\b(?:float|float16_t|(?:f16)?vec\d|bool)\s+(\w+)\s*=[^;]*;',b) if len(re.findall(r'\b%s\b'%m.group(1),b))==1),None)
        if not d: break
        b=b.replace(d.group(0),'')
    # l, q and other local copies: a name set to col or uv counts as it
    for v,loc in (('uv',0),('col',1)):
        k=set()
        c=b
        # a local copy of the whole varying: what counts is which of its components are used
        for m in re.finditer(r'\b(?:f16)?vec\d\s+(\w+)\s*=\s*(?:(?:f16)?vec\d\s*\(\s*%s\s*\)|%s)\s*;'%(v,v),b): c=re.sub(r'(?<![.\w])%s\b'%m.group(1),v,c.replace(m.group(0),''))      # not the component of that name
        for m in re.finditer(r'\b%s\b(\.([xyzwrgba]+))?'%v,c):
            k|=set('xyzw'.index(c) if c in 'xyzw' else 'rgba'.index(c) for c in m.group(2)) if m.group(2) else set(range(4 if v=='col' else 2))
        use+=[(loc,c) for c in sorted(k)]
    st=learn.usc_state(p); w=[x for x in st[2:]]; out={}
    varyings.used=use
    for i in range(0,len(w)-1,2):
        lo,hi=w[i],w[i+1]; persp=lo>>16&1                          # the start words divide by w and store from the register below
        if lo==0 and hi==0: continue
        n=(lo>>18&3)+1; o=((lo&0xff)-2)//2; d=(hi>>22&0xff)-persp
        if o<0: continue                                          # place 0: 1/w for a perspective varying, read by the iteration itself
        for j in range(n):
            if o+j>=len(use): raise Open('iteration of %d components, the shader uses %d'%(o+j+1,len(use)))
            out[d+j]=use[o+j]
        if hi>>31: break
    return out
ONLY=['']
def starts(g):
    """the groups before the first one that computes, samples or ends the program. Bit 7 of their low byte: the inputs are packed as halves"""
    out=[]
    for w in g:
        w=tuple(w)
        if norm.cls(w) in ('float','sfu') or w[0]&0xff==0x3e or w[0]==0x800101dc: break
        if w[0]&0xf==0xc: out.append(w)
    return out
def first(w):
    """the first register a write word reads its halves from: bits 24, 15, 25"""
    return (w>>24&1)|(w>>15&1)<<1|(w>>25&1)<<2
def programs(rounds):
    for n in rounds:
        d=P+'/learn%d'%n
        for s in json.load(open(d+'/spec.json')):
            if s['kind']=='f' and re.search(ONLY[0],s['name']): yield n,s,d+'/out/%s.va.ta3d'%s['name'],d+'/push/tex/%s/tri.frag.spv'%s['name']
def members(f):
    """(binding, byte, 'h' or 'f', components) of the uniforms"""
    out=[]
    for m in re.finditer(r'binding\s*=\s*(\d+)\)\s*uniform\s+\w+\s*\{(.*?)\}',f,re.S):
        at=0
        for x in re.finditer(r'(?:layout\(offset\s*=\s*(\d+)\)\s*)?(float16_t|f16vec\d|float|vec\d|uint\w*|\w+)\s+(\w+)\s*;',m.group(2)):
            t=x.group(2); n=int(t[-1]) if 'vec' in t else 1; h='16' in t and 'f' in t; at=int(x.group(1)) if x.group(1) else at
            if t.startswith(('f','v')): out.append((int(m.group(1)),at,'h' if h else 'f',n))
            at+=n*(2 if h else 4)
    return out
K=None
def halfbits(x): return struct.unpack('<H',struct.pack('<e',spvrun.f16(x)))[0]*0x10001
def both(x):
    """an iterated input: f32, or a half where it is read as one (assumption, tested by the comparison: the start words set it)"""
    return lambda t: fb(x) if t=='f32' else struct.unpack('<H',struct.pack('<e',spvrun.f16(x)))[0]*0x10001
class Inputs(dict):
    """the iterated registers as f32; a half of one is what a start word packed there: asked of the search"""
    def __init__(self,v,order): super().__init__(); self.v=v; self.order=order
    def __contains__(self,i): return dict.__contains__(self,i) or i in self.order or PACK[0]
    def get(self,i,d=None): return self[i] if i in self else d
    def __getitem__(self,i):
        if dict.__contains__(self,i): return dict.__getitem__(self,i)
        def at(t):
            if t=='f32' and (PACK[0] or WIDE[0]):
                k=(i,'in f')
                if k not in ASSIGN:
                    if k not in ASKED: ASKED.append(k)
                    return 0x7fc00000
                return fb(self.v[ASSIGN[k]])
            if t=='f32':
                if i in self.order: return fb(self.v[self.order[i]])
                raise Open('register %d is not written'%i)
            def part(t):
                if not PACK[0]:
                    if i in self.order: return both(self.v[self.order[i]])(t)
                    raise Open('register %d is not written'%i)
                k=(i,'in '+t)
                if k not in ASSIGN:
                    if k not in ASKED: ASKED.append(k)
                    return 0x7e007e00
                return both(self.v[ASSIGN[k]])(t)
            return part(t) if t!='x2' else part('lo')&0xffff|part('hi')&0xffff0000
        return at
PACK=[0]; WIDE=[0]
def outputs(g):
    """the write word"""
    return next((w[0] for w in g if len(w)==1 and w[0]&0xff in(0x6a,0xea,0xaa) and w[0]>>16&0xff0f in(0x8002,0x8003,0x8005) ),None)
class Missing(Exception): pass
class Misread(Exception): pass
X={}
def draw_program(k):
    if k not in X:
        try: X[k]=intr.load(P+'/'+k)['perdraw'] or []
        except Exception: X[k]=[]
    return X[k]
def perdraw(k,shared):
    """what the program of the draw leaves in shared registers, where that is known. Bits 55 and 56 of its groups are not explained and not read"""
    out={}; m=fdec.Machine({},shared,K); bad=lambda w: (lambda x: x&0x7f800000==0x7f800000 and x&0x7fffff)(w('f32') if callable(w) else w)
    for w in draw_program(k):
        w=tuple(w); i=fdec.store(w)
        if i is not None:
            if 0 in m.I and not bad(m.I[0]): out[i]=m.I[0]
            continue
        m.I.pop(0,None)
        if norm.cls(w)!='float': continue
        try: m.group(fdec.decode(w,(55,56)))
        except (Open,Missing): m.I.pop(0,None)
    return out
def value(c,env):
    """a candidate for a shared register: ('u', binding, byte, h or f, rcp or '') a uniform, ('i', binding, byte, bits, divisor) an integer as a float,
    ('bit', binding, byte, bits) its lowest bit, ('lit', x)"""
    if c[0]=='lit': return c[1]
    if c[0]=='u':
        x=struct.unpack('<e' if c[3]=='h' else '<f',env.uniform(c[1],c[2],2 if c[3]=='h' else 4))[0]; return spvrun.f32(spvrun.sdiv(1.0,x)) if c[4]=='rcp' else -x if c[4] else x
    n=int.from_bytes(env.uniform(c[1],c[2],c[3]//8),'little'); return n&1 if c[0]=='bit' else n/c[4]
KEY=None; SEARCH=[0]; PLACED=[]
def emulate(g,inputs,S,env):
    done=None
    def shared(i):
        nonlocal done
        m=S.get(i)
        if not m and KEY:
            if done is None: done={}; n0=len(ASKED); done=perdraw(KEY,shared); del ASKED[n0:]
            if i in done: return done[i]
        if not m:
            # filled by the program of the draw: each part is asked when something reads it
            def at(t):
                def part(t):
                    k=('S',i,'f' if t=='f32' else t)
                    if k not in ASSIGN:
                        if k not in ASKED: ASKED.append(k)
                        return 0x7fc00000 if t=='f32' else 0x7e007e00
                    x=value(ASSIGN[k],env); return (x if ASSIGN[k][0]=='bit' else fb(spvrun.f32(x))) if t=='f32' else halfbits(x)
                return part(t) if t!='x2' else part('lo')&0xffff|part('hi')&0xffff0000
            return at
        return struct.unpack('<I',env.uniform(m[0],m[1],4))[0]
    ms=[fdec.Machine({},shared,K) for i in inputs]
    for m,i in zip(ms,inputs): m.R=i
    ms[0].near=ms[1:]; ns=0
    if [0x800101dc] in [list(w) for w in g]: g=g[:[list(w) for w in g].index([0x800101dc])]
    for w in g:
        w=tuple(w); c=norm.cls(w)
        if w[0]&0xff==0x3e:
            ns+=1
            if ns==SAMPLES[0]:                                     # behind the last sample every register not written since is asked of the search
                for m in ms: m.R=Ask(m.R)
            continue
        if c=='sfu' or c=='float' and len(w)==1 and w[0]&0xf==0xa:
            for m in ms: fdec.unary(m,w)
            continue
        if c!='float':
            if c=='other' and (len(w)==1 or w[0]==0x0000029c or w[0]>>24==0xa0 or w[0]&0xff in (0x4c,0xcc,0x8c)): continue
            raise Open('group of class %s'%c)
        d=fdec.decode(w)
        for m in ms: m.group(d)
    return ms[0]
SAMPLES=[0]; ASSIGN={}; ASKED=[]
def uints(f):
    """(binding, byte, bits) of the integer uniforms"""
    return [(int(m.group(1)),int(x.group(1)),int(x.group(2) or 32)) for m in re.finditer(r'binding\s*=\s*(\d+)\)\s*uniform\s+\w+\s*\{(.*?)\}',f,re.S) for x in re.finditer(r'offset\s*=\s*(\d+)\)\s*uint(8|16|32)?(?:_t)?\s',m.group(2))]
class Table(dict):
    """the constant table: an entry no compute capture showed is asked of the search"""
    def get(self,k,d=None):
        if k in self: return self[k]
        i,f,h=k
        if f and h: k=(i,True,False)
        if k in self: return self[k]
        if ('K',k) in ASSIGN: return ASSIGN[('K',k)]
        if ('K',k) not in ASKED: ASKED.append(('K',k))
        return float('nan')
class Ask(dict):
    """registers behind a sample: `ASSIGN` says what a register holds that nothing has written since"""
    def __init__(self,old): super().__init__(); self.old=old
    def __contains__(self,i): return True
    def __getitem__(self,i):
        if dict.__contains__(self,i): return dict.__getitem__(self,i)
        def at(t):
            # a sample writes floats or packed halves: which, is asked for each part that is read
            def part(t):
                k=(i,'f' if t=='f32' else t)
                if k not in ASSIGN:
                    if k not in ASKED: ASKED.append(k)
                    return 0x7fc00000 if t=='f32' else 0x7e007e00
                v=ASSIGN[k]
                if v=='input': x=self.old[i]; return x(t) if callable(x) else x
                if v[0]=='in': return both(self.old.v[v[1]])(t)      # the start words moved it out of the sample's way
                return both(ENV[0].sampled[v[0]][v[1]])(t)
            return part(t) if t!='x2' else part('lo')&0xffff|part('hi')&0xffff0000
        return at
    def get(self,i,d=None): return self[i]
ENV=[None]
class SEnv(spvrun.Env):
    """remembers what each call of texture() returned, in the order of the calls"""
    def texture(self,t,c,how):
        x=super().texture(t,c,how); self.sampled.append(x); return x
    def moved(self,q):
        e=super().moved(q); e.__class__=SEnv; return e
K=Table(constants())
if __name__=='__main__':
    rounds=[int(x) for x in sys.argv[1:] if x.isdigit()]; C=collections.Counter(); why=collections.Counter(); ex={}; v='-v' in sys.argv; ONLY[0]=next((x[5:] for x in sys.argv if x[:5]=='name='),'')
    for n,s,p,spv in programs(rounds):
        f=s['frag']
        try:
            g=learn.program(p)
            if g is None: raise Open('no program')
            if sum(len(w)==1 and w[0]&0xf==0xa and w[0]>>16&0xff in range(0x02,0x60) and [0x800101dc] in [list(y) for y in g[:j]] for j,w in enumerate(g))>1: raise Open('several targets')
            e_=[list(x) for x in g]
            if [0x800101dc] in e_ and any(len(x)==2 and x[0]&0xff==0x6a for x in g[e_.index([0x800101dc]):]): raise Open('a write that computes')
            ASKED.clear(); PACK[0]=int(any(w[0]&0x8f==0x8c for w in starts(g))); SAMPLES[0]=sum(w[0]&0xff==0x3e for w in g); ASSIGN.clear()
            if SAMPLES[0]!=len(re.findall(r'\btexture\w*\(',f[f.index('void main'):])): raise Open('samples in a loop or folded')
            if 'subpass' in f: raise Open('tile read')
            if not s['args'].startswith('format=bgra8') and 'format=' in s['args'] or 'rgba16f' in s['args'].split('attfmts')[0]: raise Open('another target format')
            B=FF.load_dump(p); u=ubos(B,f)
            if u is None: raise Open('uniform buffers')
            KEY='learn%d/out/%s.va.ta3d'%(n,s['name']); S=loads(B,u); order=varyings(p,f)
            if not PACK[0] and len(set(order.values()))!=len(varyings.used): raise Open('fewer inputs iterated than the text uses')
            m=spvrun.Module(spv); bad=None; w=outputs(g)
            # a register the program of the draw fills (no load): the one uniform of the shader, read as a half or a float, with which all pixels agree
            cand=[('u',b,int(o)+j*(2 if t=='h' else 4),t,k) for b,o,t,cnt in members(f) for k in ('','rcp')+(('neg',) if re.search(r'-\s*(?:float\()?u\.',f) else ()) for j in range(cnt)]
            def pixels(S,way='halves0'):
              for k in range(24):
                  e=SEnv(random.Random(k)); e.sampled=[]
                  for b_,o_,t_,c_ in members(f):
                      if t_=='h': e.halves(b_,[int(o_)+2*j_ for j_ in range(c_)])
                  want=spvrun.run(m,e); ENV[0]=e
                  if 0 not in want or len(want[0])!=4: raise Open('not one vec4 at location 0')
                  want=want[0]
                  inp=[Inputs({o:q.input(*o) for o in order.values()},order) for q in (e,e.moved(1),e.moved(2))]
                  M=emulate(g,inp,S,e)
                  h=lambda x: struct.unpack('<e',struct.pack('<H',x&0xffff))[0]
                  base=int(way[-1]); at=lambda i,t: (lambda x: x(t) if callable(x) else x)(M.R[i+base] if SAMPLES[0] or i+base in M.R else 0x7e007e00)
                  got=[h(at(i//2,'hi' if i%2 else 'lo')>>16*(i%2)) for i in range(4)] if way[0]=='h' else [struct.unpack('<f',struct.pack('<I',at(i,'f32')))[0] for i in range(4)]
                  if ASKED:
                      if any(a==a and abs(min(max(a,0),1)-min(max(b,0),1))>.0011 for a,b in zip(got,want)): return (got,want)
                      return 'more'
                  cl=lambda x: min(max(x,0),1) if x==x else 0
                  if any(abs(cl(a)-cl(b))>.0011 for a,b in zip(got,want)): return (got,want)
              return None
            u_=[x for x in g if len(x)==1]
            if w is None and len(u_)>1 and u_[-2][0]>>16&0x12!=0x12: raise Open('write word of another form')      # bits 17 and 20 are set in every write that was explained
            base_lits=sorted({float(x) for x in re.findall(r'(?<![\w.])\d+\.?\d*(?:e-?\d+)?(?![\w.])',f[f.index('void main'):])}|{0.0,1.0})
            # what the compiler may fold: the literal, its reciprocal, one minus it, products and sums of two
            lits=[]
            for x in base_lits: lits+=[x]+([1/x] if x else [])+[1-x]
            for x in base_lits:
                for y in base_lits: lits+=[x*y,x+y,x-y]+([x/y] if y else [])
            lits=list(dict.fromkeys(lits)); lits=[z for x in lits for z in ((x,-x) if x else (x,))]
            # an integer of the uniforms that the program of the draw turns into a float
            ints=[('i',b,o,z,q) for b,o,z in uints(f) for q in (1.,2.**z-1)]+[('bit',b,o,z) for b,o,z in uints(f) if '& 1u' in f]
            full=[]; last=[None]; steps=[0]
            def dom(i,way):
                if i[0]=='S': return (cand+ints if i[2]=='f' else [c for c in cand if c[4]!='rcp'])+[('lit',x) for x in (lits if WIDE[0] else base_lits)]
                if i[0]=='K': return lits if WIDE[0] else [z for x in base_lits for z in ((x,-x) if x else (x,))]
                if i[1][:2]=='in': return ([order[i[0]]] if i[1]=='in f' and i[0] in order else [])+[c for r_,c in order.items() if not(i[1]=='in f' and r_==i[0])]
                return (['input'] if i[0] in order else [])+[('in',c) for r_,c in order.items() if WIDE[0] and r_!=i[0]]+[(q,c) for q in range(SAMPLES[0]) for c in range(4)]
            def dfs(way):
                steps[0]+=1
                if steps[0]>12000: raise Open('search too large')
                ASKED.clear(); SEARCH[0]=1; x=pixels(S,way); SEARCH[0]=0
                if x is None: full.append((dict(ASSIGN),way)); return
                if x!='more': last[0]=x; return
                i=ASKED[0]
                # an input, a channel or a uniform stands in one place (the wide search lets go of that)
                taken=set(str(v) for k,v in ASSIGN.items() if k[0]!='K' and v!='input' and v[0]!='lit' and (k[0]=='S')==(i[0]=='S')) if i[0]!='K' and not WIDE[0] or i[0] not in ('S','K') and i[1][:2]!='in' else set()
                for v in dom(i,way):
                    if v!='input' and str(v) in taken: continue
                    ASSIGN[i]=v; dfs(way); del ASSIGN[i]
                    if len(full)>8: return
            w=[x for x in g if len(x)==1][-2][0] if not w else w
            for WIDE[0],way in [(z,y) for z in (0,1) for y in ('halves%d'%first(w),'floats%d'%first(w),'floats%d'%(2*first(w)))]:
                if way[0]=='h': steps[0]=0
                dfs(way)
                if full: break
            bad=None
            if not full:
                if steps[0]==2: bad=last[0]
                else: raise Misread()
            elif len(full)>1:
                if '-d' in sys.argv: print(s['name'],full[:4])
                raise Open('%d answers fit'%len(full))
            else: ASSIGN.update(full[0][0]); way=full[0][1]; PLACED.append(('learn%d/'%n+s['name'],dict(ASSIGN),[' '.join('%08x'%x for x in q) for q in g if q[0]&0xff==0x3e],'%08x'%w,way))
            if bad: C['misread']+=1; k='write word %08x'%(w or 0); why['MISREAD '+k]+=1; ex.setdefault('MISREAD '+k,[]).append(s['name']+' '+' '.join('%.3f'%x for x in bad[0])+' | '+' '.join('%.3f'%x for x in bad[1]))
            else: C['equal']+=1; why['equal %08x %s'%(w or 0,way)]+=1
        except Misread: C['misread']+=1; k='MISREAD, write word %08x'%w; why[k]+=1; ex.setdefault(k,[]).append(s['name'])
        except (Open,spvrun.Unknown) as x: C['open']+=1; why['open '+str(x)[:60]]+=1; ex.setdefault('open '+str(x)[:60],[]).append(s['name'])
        except Exception as x: C['open']+=1; why['open HARNESS '+repr(x)[:60]]+=1; ex.setdefault('open HARNESS '+repr(x)[:60],[]).append(s['name'])
    print(C)
    for k,q in why.most_common(60): print(q,k,(ex.get(k) or [])[:4 if not v else 40])
    if '-p' in sys.argv:
        for x in PLACED: print(x)
