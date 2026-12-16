import sys,subprocess,glob,concurrent.futures as cf
out=sys.argv[1]; G=glob.glob("C:/Android/sdk/ndk/29.0.13846066/shader-tools/windows-x86_64/glslc.exe")[0]
S={}
for s in range(32): S[f"shl{s}"]=f"x<<{s}"; S[f"shr{s}"]=f"x>>{s}"; S[f"asr{s}"]=f"uint(int(x)>>{s})"
for k in range(256): S[f"addk{k}"]=f"x+{k}u"
for k in (1,2,3,4,5,8,16,31,32,64,127,128,255): S[f"andk{k}"]=f"x&{k}u"; S[f"mulk{k}"]=f"x*{k}u"; S[f"subk{k}"]=f"x-{k}u"
def one(t):
    k,e=t; p=f"{out}/{k}.comp"; open(p,"w",newline="\n").write(f"#version 450\nlayout(local_size_x=32) in;\nlayout(std430,binding=0) buffer B{{uint v[];}};\nvoid main(){{uint x=gl_GlobalInvocationID.x; v[x]={e};}}\n")
    return subprocess.run([G,"-O","-o",f"{out}/{k}.spv",p],capture_output=True).returncode
with cf.ThreadPoolExecutor(8) as ex: r=list(ex.map(one,S.items()))
print("compiled",r.count(0),"of",len(S))
