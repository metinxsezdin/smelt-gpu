"""Shared paths for the PVR tools. Override with the environment: GLSLC (compiler), PVR_DIR (data directory)."""
import glob, os, shutil

def glslc():
    c = [os.environ.get("GLSLC"), shutil.which("glslc")]
    for r in (os.environ.get("ANDROID_NDK_HOME"), os.environ.get("NDK"), "~/Library/Android/sdk/ndk/*", "~/Android/Sdk/ndk/*", "C:/Android/sdk/ndk/*"):
        if r: c += sorted(glob.glob(os.path.expanduser(r) + "/shader-tools/*/glslc*"), reverse=True)
    for p in c:
        if p and os.path.exists(p): return p
    raise SystemExit("glslc not found: set GLSLC=/path/to/glslc (it is in the NDK under shader-tools/)")

# data directory: pvr/ of this repository unless PVR_DIR is set
D = os.path.join(os.environ.get("PVR_DIR") or os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "")
