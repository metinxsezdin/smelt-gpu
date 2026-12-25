"""sizes.py RUN...: targets that are not shared, by size, format, level and load. 'loads' is the hook's word; between cleared and DontCare it does not tell: that is from the submits of every log, by size"""
import re,glob,collections,os,sys
P=os.environ['PVRSP']+'/hybrid/shadow1/out/'
load=collections.defaultdict(collections.Counter); prog=collections.defaultdict(collections.Counter); eq=collections.Counter()
for l in glob.glob(P+'*/log.txt'):
    S={}
    for x in open(l,errors='replace'):
        m=re.search(r'submit (\d+): (?:turn: )?pass \d+ (\d+x\d+) (\S+) (dontcare|load|clear) atts=',x)
        if m: load[m[2]][m[4]]+=1; prog[m[2]][m[3]]+=1; S[m[1]]=m[2]
        m=re.search(r'submit (\d+): EQUAL',x)
        if m and m[1] in S: eq[S[m[1]]]+=1
for r in sys.argv[1:]:
    if not os.path.exists(P+r+'/log.txt'): print(r,'no log yet'); continue
    last=[x for x in open(P+r+'/log.txt',errors='replace') if 'turn: targets not shared, by memory' in x][-1]
    K=[]
    for part in last.split(' kinds: ',1)[1].split('; '):
        m=re.match(r"(\d+) of (\d+x\d+) format (\d+), level (\d+) of (\d+)(, loads)?, (.*)",part.strip())
        if m: K.append(m.groups())
    print('==',r,re.search(r'by memory: (.*?); (\d+) kinds',last)[0]); print('named %d kinds, %d passes'%(len(K),sum(int(k[0]) for k in K)))
    may=[k for k in K if not k[5] and k[2] in('80','115') and 'drawable' not in k[6]]; n=sum(int(k[0]) for k in may); print('not loaded, BGRA8 or RGBA16F, not a drawable: %d passes'%n)
    c=collections.Counter()
    for k in may:
        v=load[k[1]]; w='cleared' if v['clear'] and not v['dontcare'] else 'DontCare' if v['dontcare'] and not v['clear'] else 'both' if v else 'never submitted'; c[w]+=int(k[0])
    print('  of them:',dict(c))
    for k in sorted(may,key=lambda k:-int(k[0]))[:32]:
        v=load[k[1]]; print('%6s %-9s %3s level %s of %s  %-24s %-34s equal %d  %s'%(k[0],k[1],k[2],k[3],k[4],k[6].strip()[:24],dict(v),eq[k[1]],prog[k[1]].most_common(1)[0][0][:70] if prog[k[1]] else ''))
