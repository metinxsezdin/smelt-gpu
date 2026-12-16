"""Compiles chain shaders with the vendor compiler on the phone and dumps their code (for ana5.py).
gen5.py DIR [name=expr ...]: expressions over r0..r7; default set below differs in one thing at a time."""
import sys, os, subprocess; import paths
E = {"s2a": "(r3-r4)-r6", "s2b": "(r3-r4)-r7", "s2c": "r6-(r3-r4)", "s2d": "(r3-r5)-r6", "s2e": "(r2-r4)-r6",
     "s3a": "((r3-r4)-r6)-r7", "s3b": "((r3-r4)-r6)-r5", "s3c": "r7-((r3-r4)-r6)", "s4a": "(((r3-r4)-r6)-r7)-r1", "s5a": "((((r3-r4)-r6)-r7)-r1)-r2"}
if __name__ == "__main__":
    d = sys.argv[1] + "/vend"; os.makedirs(d, exist_ok=True)
    if sys.argv[2:]: E = dict(a.split("=", 1) for a in sys.argv[2:])
    for n, e in E.items():
        b = "uint b=gl_LocalInvocationIndex;" + "".join(f"uint r{k}=v[b+{32*k}u];" for k in range(8)) + f"uint t={e};v[b+256u]=t;" + "".join(f"v[b+{288+32*k}u]=r{k}*{0x1001+k*34}u;" for k in range(8))
        open(f"{d}/{n}.comp", "w").write("#version 450\nlayout(local_size_x=32) in;\nlayout(std430,binding=0) buffer B{uint v[];};\nvoid main(){" + b + "}\n")
        subprocess.run([paths.glslc(), "-O", "-o", f"{d}/{n}.spv", f"{d}/{n}.comp"], check=True)
    R = "/data/local/tmp/pvrt"; q = dict(check=True, capture_output=True)
    subprocess.run(["adb", "push", d, R + "/"], **q)
    subprocess.run(["adb", "shell", f"cd {R}; [ $(ps -A -o NAME | grep -c ^libikernel) = 0 ] || exit 9; for n in {' '.join(E)}; do PVRDUMP=vend/$n.bin LD_PRELOAD=$PWD/libdumpsmall.so ./comp vend/$n.spv >/dev/null; done"], **q)
    subprocess.run(["adb", "pull", R + "/vend/.", d], **q)
