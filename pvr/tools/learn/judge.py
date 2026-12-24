"""May our program stand in for the vendor's in iOS's live pass? Only if it makes the same products and the same roundings to half (2026-12-23).

  judge.py EXPORT DRAWN OUT
    EXPORT    what platform's test the_list_of_seen_programs_is_of_the_cache_and_of_our_compiler writes with SMELT_SEEN_OUT (vendor code: never in git)
    DRAWN     genfac.py --drawn CAPDIR: the fragment functions whose picture on the phone was that of our arithmetic
    OUT       platform/src/uiown-seen.txt, hashes alone

judge(words) reads the vendor's outputs as trees of products and roundings, want(form) makes the same trees from our compiler's intermediate form, same()
looks for one naming of the leaves that makes all four trees the same. Anything not read is a named refusal. These functions are the ones that were
frozen (learn4work/freezeJ.txt) before the blind test: capfac3's 40 programs of known pictures; 18 called equal, none wrongly; all pairs that differ in 53 to
148 pixels told apart or refused. Bits 55 and 56 of a group are not explained; they stand in 16 of those 18. A clamp is not compared: the targets are
UNORM, whose source is clamped before blending.

That both programs compute the same function is asked too (function()): the resources metal2vulkan describes are those ours reads, as many samples, the same
texel channels, the pixel's inputs in the same registers (that the iterators are the same words is checked at run time, and refused otherwise), one write of
four channels, and our words, with their constants put in, are the tree of our form. Where a constant of the draw takes part, what byte the vendor reads is
not visible in its program: the function must be one that was drawn (DRAWN)."""
import concurrent.futures, inspect, sys, os, re, collections, struct                      # first: this folder's dis.py would stand in for Python's
sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')]
import fdec,norm


def groups(w):
    g=[];c=[]
    for x in w:
        c.append(x)
        if x>>31: g.append(tuple(c)); c=[]
    return g

class No(Exception): pass
isf=lambda g: norm.cls(g)=='float' and not(len(g)==1 and g[0]&0xf==0xa)
def first(w): return (w>>24&1)|(w>>15&1)<<1|(w>>25&1)<<2
def H(v): return v if v[0]=='H' or v[0]=='leaf' and v[2]!='f32' else ('H',v)          # a half rounded to half is itself
def judge(words):
    """[r, g, b, a] of ('H', x), x = ('mul', a, b) or ('leaf', register, type); also whether inputs start packed as halves"""
    G=groups(words); end=next((i for i,g in enumerate(G) if g==(0x800101dc,)),None)
    if end is None: raise No('no end')
    after=G[end+1:]
    if len(after)==3 and after[0]==(0x0000029c,0x80040000): return 'moved',None
    if len(after)!=2 or len(after[0])!=1 or after[0][0]>>16&0x12!=0x12 or after[0][0]&0xff not in(0x6a,0xea,0xaa): raise No('a write of another form')
    a=end
    while a and isf(G[a-1]): a-=1
    for g in G[:a]:
        if not isf(g): continue
        try: d=fdec.decode(g,(55,56))
        except fdec.Open as e: raise No('a group before the tail: '+str(e)[:30])
        if 'D' in d and d['D'][1]!='f32': raise No('a half before the tail')
    if a==end: raise No('no tail')
    R,I={},{}; ty=lambda v: 'f32' if v[0] in('mul','raw') or v[0]=='leaf' and v[2]=='f32' else 'half'
    def rd(o):
        if o[0]=='K': return ('leaf','K%d%s'%(o[1][0],'-' if o[2] else ''),'f32')
        if o[3] or o[4]: raise No('a sign')
        s,n,t=(I if o[0]=='I' else R),o[1],o[2]
        if o[0]=='S': return ('leaf','S%d'%n,t)
        def part(p):
            v=s.get((n,p))
            if v is None:
                if any((n,q) in s for q in('lo','hi','f32')): raise No('a register read otherwise than written')
                return ('leaf',o[0]+str(n),p)
            return v
        if t=='x2': raise No('a pair read')
        return part(t)
    for g in G[a:end]:
        try: d=fdec.decode(g,(55,56))
        except fdec.Open as e: raise No('a group of the tail: '+str(e)[:30])
        if 'ifp' in d or d.get('floor'): raise No('a condition or floor')
        if d.get('fwd')==(5,8): raise No('handed on without bit 18')
        n,t=d['D'] if 'D' in d else (None,None); s=I if 'fwd' in d else R
        if d['op']=='mov' and t=='f32' and d['C'][0] in 'RI' and d['C'][2]=='f32' and not d['C'][3] and not d['C'][4] and not d.get('sat'):
            q=I if d['C'][0]=='I' else R; n0=d['C'][1]                                     # an f32 move copies the bits: also two halves
            if 'hand' in d: raise No('a move that hands on')
            v={p:q[(n0,p)] for p in('lo','hi','f32') if (n0,p) in q} or {'f32':('leaf',d['C'][0]+str(n0),'f32')}
            for p in('lo','hi','f32'): s.pop((n,p),None)
            for p,x in v.items(): s[(n,p)]=x
            continue
        if d['op']=='mul': v=('mul',rd(d['A']),rd(d['B']))
        elif d['op']=='mov': v=rd(d['C'])
        elif d['op']=='add' and d['A'][0]=='K' and d['A'][1][0]==0: v=rd(d['C'])            # -0 + x
        else: raise No('operation '+d['op'])
        h=d.get('hand')
        if h in('A','B','C'):
            x=rd(d[h]); 
            for p in('lo','hi','f32'): I.pop((d['place'],p),None)
            I[(d['place'],d[h][2] if d[h][0]!='K' else 'f32')]=x
        elif h: raise No('hands on '+str(h))
        if t is None: raise No('no result')
        for p in('lo','hi','f32') if t in('f32','x2') else (t,'f32'): s.pop((n,p),None)
        for p in ('lo','hi') if t=='x2' else (t,): s[(n,p)]=v if t=='f32' else H(v)
    f=first(after[0][0]); out=[R.get((f+k//2,('lo','hi')[k%2])) for k in range(4)]
    if None in out: raise No('an output the tail does not write')
    return out,any(g[-1]==0xa1000090 or g[0]>>28==0xa and g[0]&0x8f==0x8c and g[0]&0x7f000000 for g in G[:a])
def want(ir,how):
    """trees of our compiler's intermediate form"""
    N={}; out={}
    for l in ir.split('\n'):
        m=re.match(r'\s*(\d+): Ty \{[^}]*\} (.*)$',l)
        if not m: continue
        k,b=int(m.group(1)),m.group(2); r=lambda i: N[int(i)] if int(i) in N else None
        if b.startswith('Input'): q=re.search(r'key: "([^"]*)"',b).group(1)+'.'+re.search(r'comp: (\d+)',b).group(1); N[k]=('leaf','V '+q,'f32')
        elif b.startswith('Sample {'): q=re.search(r'texture: (\d+).*coord: (\[[^\]]*\]).*comp: (\d+)',b); N[k]=('leaf','T %s %s.%s'%q.groups(),'f32')
        elif b.startswith(('LoadHalf','LoadBuf')): N[k]=('leaf','U '+b,'any')
        elif b.startswith('Const'): N[k]=('leaf','C '+b,'any')
        elif b.startswith('Soft(RoundHalf'):
            x=r(re.search(r'\[(\d+)\]',b).group(1)); N[k]=x if how=='once' or x is None or x[0]=='leaf' else H(x)
        elif b.startswith('Bin(FMul'):
            q=[r(x) for x in re.findall(r'\d+',b[8:])]; N[k]=('mul',*q) if None not in q else None
        elif b.startswith('Output'):
            m=re.search(r'comp: (\d+), val: (\d+)',b)
            if 'target: 0' in b or 'target: 1' in b: out[(int(re.search(r'target: (\d)',b).group(1)),int(m.group(1)))]=r(m.group(2))
        else: N[k]=None
    t=sorted({a for a,_ in out}); 
    if len(t)!=1 or len(out)!=4: raise No('ours: %d outputs'%len(out))
    o=[out[(t[0],c)] for c in range(4)]
    if None in o: raise No('ours: an operation other than a product')
    return [H(x) for x in o]
def same(a,b):
    """one naming of the vendor's leaves (a) that makes all four trees ours (b); products commute, nothing else does. A value of a pixel must not be a half
    inside a product: that would be one more rounding"""
    def go(P,N,B):
        if not P: return N
        (x,y,inside),P=P[0],P[1:]
        if x[0]!=y[0]: return None
        if x[0]=='H': return go([(x[1],y[1],inside)]+P,N,B) if x[1][0]!='mul' or y[1][0]!='mul' else go([(x[1],y[1],True)]+P,N,B)
        if x[0]=='mul':
            for q in ((y[1],y[2]),(y[2],y[1])):
                n=go([(x[1],q[0],True),(x[2],q[1],True)]+P,N,B)
                if n is not None: return n
            return None
        k=(x[1],x[2]); 
        if N.get(k,y[1])!=y[1] or B.get(y[1],k)!=k: return None
        if y[2]=='f32' and x[2]!='f32' and inside: return None
        if y[1][0]=='C' and x[1][0]!='K': return None
        return go(P,{**N,k:y[1]},{**B,y[1]:k})
    def strip(x): return x[1] if x[0]=='H' and x[1][0]=='leaf' else x                       # a leaf moved to the output is rounded there in any case
    return go([(strip(x),strip(y),False) for x,y in zip(a,b)],{},{})
def show(v): return 'H(%s)'%show(v[1]) if v[0]=='H' else '(%s*%s)'%(show(v[1]),show(v[2])) if v[0]=='mul' else re.sub(r'generated\(\d*(\w+?)_\w*\)',r'\1',v[1]) if v[2] in('any',) or v[1][0] in 'VT' else v[1]+'.'+v[2]


def roundings(words,form):
    """'once', 'products', both ('once/products'), 'OTHER ROUNDING', 'moved' or a refusal"""
    try: t,packs=judge(words)
    except No as e: return 'refused: '+str(e)
    if t=='moved': return 'moved'
    r=[]
    for how in('once','products'):
        try: b=want(form,how)
        except No as e: return 'refused: '+str(e)
        if same(t,b) is not None: r.append(how)
    return '/'.join(r) if r else 'OTHER ROUNDING'


def constants(v,reg,block):
    """our own words' tree with the block's constants put in: 1.0 is no factor, one constant of the draw is one leaf however many registers hold it"""
    if v[0]=='H': return H(constants(v[1],reg,block))
    if v[0]=='mul':
        a,b=constants(v[1],reg,block),constants(v[2],reg,block)
        return b if a==1.0 else a if b==1.0 else ('mul',a,b)
    if v[1][0]=='S':
        w=block[int(v[1][1:])-reg] if 0<=int(v[1][1:])-reg<len(block) else None
        if w is None: raise No('ours: a shared register outside of its block')
        return 1.0 if w=='Bits(%d)'%0x3f800000 else ('leaf','U '+w,'any')
    return ('leaf',v[1],v[2])


def samples(words): return [g for g in groups(words) if g[0]&0x7f==0x3e]


def base(g):
    """the register of a sample's channel 0: bits 32, 22 and 26, each the only one that fits (162 programs of learn3 to 6, registers 0, 2, 5, 6, 7).
    Bits 36, 49 and 58 are its 8, 16 and 32 (a83ae635496fe01cf, symrun.py): not read here, so refused"""
    if g[1]&(1<<4|1<<17|1<<26): raise No('a sample into a register above 7')
    return (g[1]&1)|(g[0]>>22&1)<<1|(g[0]>>26&1)<<2


def channels(words):
    """the texel channels the vendor's program reads behind its one sample: the registers of the f32 groups between it and the next write of them. Bit 13 of the
    sample's first word: it writes a fourth. Clear in 36 of 215 captures of learn3 to 6 and 8, none of which uses channel 3; set in all 177 that do; seven pairs of captures differ
    in it alone. Where it is clear the register behind the third holds something else (c9b758: the draw's factor)"""
    G=groups(words); k=next(i for i,g in enumerate(G) if g[0]&0x7f==0x3e); b=base(G[k]); n_=4 if G[k][0]>>13&1 else 3; R=set(); W=set()
    for g in G[k+1:]:
        if g==(0x800101dc,): break
        if not isf(g): continue
        d=fdec.decode(g,(55,56)); q=[d[x] for x in 'ABC' if x in d and d[x][0]=='R']; s=[x[1] for x in q]
        # the live programs decode a texel in f32 first: a half in its registers is not one
        if any(x[2]!='f32' and b<=x[1]<b+n_ and x[1] not in W for x in q): raise No('a half in the texel\'s registers')
        R|={n-b for n in s if b<=n<b+n_ and n not in W}
        if 'D' in d and 'fwd' not in d: W.add(d['D'][0])
    return R


def by_register(v):
    """a tree of our words whose pixel registers go by their name and type, to see which of the vendor's each is"""
    if v[0]!='leaf': return (v[0],*map(by_register,v[1:]))
    return v if v[2]=='any' else ('leaf',v[1]+'.'+v[2],v[2])


def pixel(v): return v[0]=='leaf' and v[1][0] in 'RI'


def as_f32(v):
    """a tree of our words whose pixel registers all go for f32: to see what is multiplied by what, not in which precision"""
    return ('leaf',v[1]+'.'+v[2],'f32') if pixel(v) else v if v[0]=='leaf' else (v[0],*map(as_f32,v[1:]))


def exact(vw,ow,form,reg,block):
    """None if the two programs make the same tree, every rounding and every input's precision included, and ours is wired as our form says; else why not.
    For a program that rounds as iOS's shader does and not once at the end (8ff2dc). Stricter than same(), which lets a half stand for an f32 at the output.
    Not seen here: which channel of the texel or the colour a register holds. For ours the compiler answers (it takes the shape in the order r, g, b, a alone),
    for the vendor's the picture of the drawn function"""
    try: v,o=judge(vw)[0],judge(ow)[0]
    except No as e: return 'refused: '+str(e)
    if 'moved' in (v,o): return 'moved'
    try: o=[constants(x,reg,block) for x in o]; a=want(form,'products')
    except No as e: return 'refused: '+str(e)
    if same([as_f32(x) for x in o],a) is None: return 'our words are not our form with its products rounded'
    n=same(v,[by_register(x) for x in o])
    if n is None: return 'our words round elsewhere'
    for (r,ty),l in n.items():
        if r[0] in 'RI' and l[0] in 'RI' and l[1].isdigit() and (ty=='f32')!=l.endswith('.f32'): return 'an input as a half in one of the two alone: %s.%s, ours %s'%(r,ty,l)
        # the other way round is usual: the vendor's head loads a constant of the draw into a temporary, which the tail does not tell from an input
        if r[0] not in 'RI' and l[0] in 'RI' and l[1].isdigit(): return 'a constant for an input of the pixel: %s, ours %s'%(r,l)
    return None


def function(vw,ow,form,described,slots,reg,block,drawn,rounds=False):
    """why the two programs may not compute the same function (None: nothing speaks against it). `rounds`: they round as exact() says, not once"""
    I=form.split('\n'); S={re.search(r'texture: (\d+), sampler: (\d+), coord: (\[[^\]]*\])',x).groups() for x in I if 'Sample {' in x}
    B={int(x) for l in I for x in re.findall(r'Load(?:Half|Buf) \{ binding: (\d+)',l)}; q=re.findall(r'\d+|None',slots)
    want_=collections.Counter(['Buffer %d'%b for b in B]+(['Texture '+q[0],'ConstexprSampler' if q[1]=='None' else 'Sampler '+q[1]] if S else []))
    got=collections.Counter(re.sub(r'(\w+) \{ slot: (\d+).*',r'\1 \2',x) for x in described.split(';') if x)
    if got!=want_: return 'other resources: '+' '.join(sorted((got-want_)+(want_-got)))
    if len(S)>1 or len(samples(vw))!=len(S): return 'another number of samples'
    if S:
        try: c=channels(vw)
        except fdec.Open: return 'a group behind the sample is not read'
        except No as e: return str(e)
        mine={int(re.search(r'comp: (\d)',x).group(1)) for x in I if 'Sample {' in x and re.search(r'\b%s\b'%x.split(':')[0],' '.join(y.split(':',1)[1] for y in I if 'Sample {' not in y))}
        if c!=mine: return 'texel channels %s, ours %s'%(sorted(c),sorted(mine))
    v=judge(vw)[0]
    if ow!=vw:
        try: o=judge(ow)[0]
        except No as e: o=None
        if o not in(None,'moved'):
            o=[constants(x,reg,block) for x in o]; a=want(form,'products' if rounds else 'once')
            if same([as_f32(x) for x in o] if rounds else o,a) is None: return 'our words are not our form'
            if rounds and not drawn: return 'inputs packed as halves, and the function was not drawn'
            if v!='moved':
                n=same(v,[by_register(x) for x in o]); own=samples(ow)
                if n is None: return 'our words round elsewhere'
                first_=base(own[0]) if own else 99
                for (r,ty),l in n.items():
                    m=re.match(r'R(\d+)\.f32$',l)
                    if m and int(m.group(1))<first_ and r!='R'+m.group(1):
                        # a start word packed it as a half, into a register that is not read off the program: the drawn picture has to say so
                        if ty=='f32' or not drawn: return 'an input in another register: %s, ours %s'%(r,l)
    if any('Half' in x or 'F32' in x for x in block if 'byte: 0' not in x or 'Half' in x) and not drawn: return 'a constant of the draw, and the function was not drawn'
    return None


def dither(e,drawn):
    """None if ours may stand in for the vendor's dither, else why not. Ours is made for iOS's function node by node (compiler/src/dither.rs, which gives a block of 17 or 21 words from register
    11 for it and nothing else); here the two programs' tails are compared as graphs of values (sums.py). What stands before the tail (the noise's coordinate, the clamp, which channel
    is which) and the number behind each shared register of the vendor's are answered by the drawn picture alone, so without it there is no yes"""
    import sums
    v,o=e['vendor'],e['ours']; clamped=len(e['block'])==21
    if (e['reg'],len(e['block'])) not in ((11,17),(11,21)): return 'not the block of a dither'
    if not drawn: return 'the function was not drawn'
    I=e['form'].split('\n'); T={re.search(r'texture: (\d+)',x).group(1) for x in I if 'Sample {' in x}
    if len(T)!=2 or len(samples(v))!=2 or len(samples(o))!=2: return 'not two samples'
    B={int(x) for l in I for x in re.findall(r'Load(?:Half|Buf) \{ binding: (\d+)',l)}
    got=collections.Counter(re.sub(r'(\w+) \{ slot: (\d+).*',r'\1',x) if 'Buffer' not in x else re.sub(r'(\w+) \{ slot: (\d+).*',r'\1 \2',x) for x in e['described'].split(';') if x)
    if got!=collections.Counter(['Buffer %d'%b for b in B]+['Texture','Texture','Sampler','ConstexprSampler']): return 'other resources: '+str(dict(got))
    try: a,b=sums.graph(v),sums.graph(o)
    except No as x: return 'refused: '+str(x)
    n=sums.alike(a,b)
    if n is None: return 'the tails are not alike'
    # of ours: q, y, h and the infinite limit where the tail reads them, by what stands in the block; each once
    f=4*clamped; want_={'S%d'%(11+f+k):w for k,w in ((0,'HalfToF32'),(1,'HalfToF32'),(2,'HalfToF32'),(14,'Bits(%d)'%0x7f800000))}
    regs=sorted(l[0] for l in n.values() if l[0][0]=='S')
    if regs!=sorted(want_) or any(not e['block'][int(k[1:])-11].startswith(w) for k,w in want_.items()): return 'our tail reads other constants: '+' '.join(regs)
    return None


def lines(path):
    for l in open(path):
        q=l.rstrip('\n').split('\t'); side=q[0].split(' '); w=[[int(x,16) for x in y.split(',')] for y in (q[2],q[3])]
        yield dict(line=q[0],vendor=w[0],ours=w[1],near=q[1]=='1',function=q[4],described=q[5],slots=q[6],reg=int(q[7]),block=re.findall(r'\w+(?: \{[^}]*\}|\([^)]*\))',q[8]),uniform=q[9],form=q[11].replace(';;','\n'))


def main(export,drawn,out):
    D={l.strip() for l in open(drawn)}; L=[]; why=collections.Counter()
    for e in lines(export):
        if e['block']==[]: why['without data: compared word for word at run time']+=1; continue
        if e['reg']==11 and len(e['block']) in (17,21):
            f=dither(e,e['function'] in D); why['LISTED, a dither' if f is None else 'a dither: '+f]+=1
            if f is None: L.append(e['line'])
            continue
        t=roundings(e['vendor'],e['form'])
        rounds='once' not in t
        # a program of ours that leaves roundings out (near) cannot be one that has them all
        if rounds and (e['near'] or exact(e['vendor'],e['ours'],e['form'],e['reg'],e['block'])): why[t]+=1; continue
        f=function(e['vendor'],e['ours'],e['form'],e['described'],e['slots'],e['reg'],e['block'],e['function'] in D,rounds)
        if f: why['not shown to be the same function: '+f]+=1; continue
        why['LISTED'+(', left out before' if e['near'] else '')]+=1; L.append(e['line'])
    open(out,'w').write('# made by pvr/tools/learn/judge.py: sha256 of the fragment side, of the vendor\'s live program, of ours\n'+''.join(x+'\n' for x in sorted(set(L))))
    for k,n in why.most_common(): print(n,k)


if __name__=='__main__': main(*sys.argv[1:4])
