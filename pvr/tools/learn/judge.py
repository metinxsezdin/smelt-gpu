"""Does the vendor's live program round where ours does? (2026-12-23)

  judge.py SEEN OUT     SEEN: what platform's test the_list_of_seen_programs_is_of_the_cache_and_of_our_compiler writes with SMELT_SEEN_OUT (vendor
                        code: never in git); OUT: platform/src/uiown-seen.txt, hashes alone

judge(words) reads the four outputs of a program as trees of products and roundings to half; same(vendor, ours) looks for one naming of the leaves that
makes all four trees the same. Anything not read is a named refusal. What is not compared: a clamp (the targets are UNORM: the source is clamped before
blending), and what a leaf is; that both programs compute the same function is known, only the roundings are asked for.
Blind test (frozen before): capfac3's 40 programs of known pictures. None called equal whose picture is not that of one rounding; the pairs that differ
in 53 to 148 pixels all told apart or refused. Bits 55 and 56 of a group are not explained; they stand in 16 of the programs called equal there."""
import concurrent.futures, inspect, sys, os, re, collections                              # first: this folder's dis.py would stand in for Python's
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
def leaves_of_ours(v):
    """our own program's tree: a shared register is a constant of the draw (whatever its type), another register a value of the pixel"""
    if v[0]!='leaf': return (v[0],*map(leaves_of_ours,v[1:]))
    if v[1][0]=='K': return ('leaf','C '+v[1],'any')
    return ('leaf',('U ' if v[1][0]=='S' else 'V ')+v[1]+'.'+v[2],'any' if v[1][0]=='S' else v[2])


def main(a,b):
    lines=[]; why=collections.Counter()
    for l in open(a):
        side,vh,oh,near,tex,vw,ow=l.split(); vw,ow=([int(x,16) for x in y.split(',')] for y in (vw,ow))
        if tex=='0': why['without a texture: compared word for word at run time']+=1; continue
        try: v,o=judge(vw)[0],judge(ow)[0]
        except No as e: why['refused: '+str(e)]+=1; continue
        if v=='moved' or o=='moved': why['moved']+=1; continue
        if same(v,[leaves_of_ours(x) for x in o]) is None: why['rounds elsewhere']+=1; continue
        why['listed'+(' (left out so far)' if near=='1' else '')]+=1; lines.append('%s %s %s'%(side,vh,oh))
    open(b,'w').write('# made by pvr/tools/learn/judge.py; each line: sha256 of the fragment side, of the vendor\'s program, of ours\n'+''.join(x+'\n' for x in sorted(set(lines))))
    for k,n in why.most_common(): print(n,k)


if __name__=='__main__': main(*sys.argv[1:3])
