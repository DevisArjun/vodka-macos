"""Reuse a successful packed lighting probe on the same Mac and runtime."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import setup

TOOLS = Path(__file__).resolve().parent


def fingerprint(lib):
    device = subprocess.check_output(
        ["/usr/sbin/sysctl", "-n", "hw.model", "machdep.cpu.brand_string", "kern.osversion"],
        text=True, timeout=5).splitlines()
    if len(device) != 3 or not device[1].startswith("Apple M"):
        raise ValueError("unrecognized Mac hardware")
    wine = os.environ["WINE"]
    version = subprocess.check_output([wine, "--version"], timeout=5, text=True).strip()
    files = [TOOLS / name for name in ("lighting.py", "lighting-probe.c", "probe.sh", "env.sh")]
    files += [Path(wine), setup.compiler(True)]
    arch = "aarch64" if os.getenv("VODKA_COMPARE_TRANSLATOR") == "crossarch" else "x86_64"
    files += [lib / name for name in (
        "external/D3DMetal.framework/Versions/A/D3DMetal",
        "external/libd3dshared.dylib", f"wine/{arch}-windows/d3d12.dll",
        f"wine/{arch}-windows/d3d12core.dll", f"wine/{arch}-windows/dxgi.dll")]
    runtime = [(str(p.resolve()), setup.digest(p)) for p in files]
    settings = {k: v for k, v in os.environ.items()
                if k.startswith("D3DM_") or k in ("WINEDLLPATH", "WINEDLLOVERRIDES", "WINEPREFIX",
                                                 "LARP_TEST_WINEPREFIX", "LARP_D3DMETAL_VERSION")}
    return hashlib.sha256(json.dumps([device, version, runtime, settings], sort_keys=True).encode()).hexdigest()


def verified(lib):
    stamp = setup.HOME / "lighting.sha256"
    key = fingerprint(lib)
    if stamp.is_file() and stamp.read_bytes() == key.encode():
        print("Using verified packed lighting views for this Mac and D3DMetal build")
        return True

    # Force the extended check in the child. No partial or failed result
    # can enable a texture view in the game or populate the cache.
    result = subprocess.run(["sh", str(TOOLS / "probe.sh"), "--lighting"],
                            env=dict(os.environ, LARP_MACOS_LIGHTING_VIEWS="extended"))
    if result.returncode:
        return False
    try:
        with tempfile.TemporaryDirectory(dir=setup.HOME) as directory:
            temp = Path(directory) / stamp.name
            temp.write_bytes(key.encode())
            os.replace(temp, stamp)
    except OSError as exc:
        print(f"Could not cache packed lighting result: {exc}", file=sys.stderr)
    return True


if __name__ == "__main__":
    try:
        sys.exit(0 if verified(Path(sys.argv[1])) else 1)
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        sys.exit(f"Packed lighting check unavailable: {exc}")
