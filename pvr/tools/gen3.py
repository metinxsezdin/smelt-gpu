import sys,subprocess,glob,concurrent.futures as cf
out=sys.argv[1]; G=glob.glob("C:/Android/sdk/ndk/29.0.13846066/shader-tools/windows-x86_64/glslc.exe")[0]; S={}
E={"sub":"r{i}-r{j}","shl":"r{i}<<(r{j}&31u)","and":"r{i}&r{j}","mul":"r{i}*r{j}"}
for op,e in E.items():
    for i in range(8):
        for j in range(8):
            if i==j: continue
            b="uint b=gl_LocalInvocationIndex;"+"".join(f"uint r{k}=v[b+{32*k}u];" for k in range(8))+f"uint t={e.format(i=i,j=j)};v[b+256u]=t;"+"".join(f"v[b+{288+32*k}u]=r{k}*{0x1001+k*34}u;" for k in range(8))
            S[f"{op}_{i}_{j}"]=b
def one(t):
    k,b=t; p=f"{out}/{k}.comp"; open(p,"w",newline="\n").write("#version 450\nlayout(local_size_x=32) in;\nlayout(std430,binding=0) buffer B{uint v[];};\nvoid main(){"+b+"}\n")
    return subprocess.run([G,"-O","-o",f"{out}/{k}.spv",p],capture_output=True).returncode
with cf.ThreadPoolExecutor(8) as ex: r=list(ex.map(one,S.items()))
print("compiled",r.count(0),"of",len(S))
