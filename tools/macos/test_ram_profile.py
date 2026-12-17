"""Tests for RAM-aware macOS defaults, quality controls, and CrossOver Preview CrossArch."""
import hashlib
import json
import os
import plistlib
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import setup


FXC_KNOWN_SHA = "33e3aa69151c9094153924c1e9b4b44faeb221d185947f92e4910cc1c4e6f801"


class VodkaShellProfileTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.wine_root = self.root / "wine"
        (self.wine_root / "bin").mkdir(parents=True)
        (self.wine_root / "lib/external/D3DMetal.framework/Versions/A/Resources").mkdir(parents=True)
        (self.wine_root / "lib/wine/x86_64-windows").mkdir(parents=True)
        (self.wine_root / "lib/wine/x86_64-unix").mkdir(parents=True)
        (self.wine_root / "lib/external/D3DMetal.framework/Versions/A/Resources/Info.plist").write_bytes(
            plistlib.dumps({"CFBundleShortVersionString": "4.0b4"})
        )
        (self.wine_root / "lib/wine/x86_64-windows/nvngx-on-metalfx.dll").touch()
        (self.wine_root / "lib/external/libd3dshared.dylib").touch()

        self.out_file = self.root / "captured.json"
        self.wine = self.wine_root / "bin/wine"
        self.wine.write_text(
            f"""#!/usr/bin/python3
import json, os, sys
if "--version" in sys.argv:
    print("wine-11.0")
    raise SystemExit(0)
with open({str(self.out_file)!r}, "w") as f:
    json.dump({{"argv": sys.argv[1:], "env": dict(os.environ)}}, f)
"""
        )
        self.wine.chmod(0o755)

        self.fxc = self.root / "d3dcompiler_47.dll"
        # Minimal dummy whose SHA-256 matches trusted_fxc? No: use empty would fail,
        # so write matching FXC hash bytes directly? We can't invert SHA-256, instead
        # copy or patch a test wrapper? Wait: vodka.sh checks shasum on the file.
        # Skip if no cached d3dcompiler_47.dll, or test with the cached verified DLL!
        cached_fxc = Path(os.path.expanduser("~/.cache/vodka-macos/bin/d3dcompiler_47.dll"))
        if not cached_fxc.is_file():
            self.skipTest("Requires verified ~/.cache/vodka-macos/bin/d3dcompiler_47.dll")
        self.fxc = cached_fxc
        self.repo = Path(__file__).resolve().parents[2]
        self.bin_dir = self.root / "bin"
        self.bin_dir.mkdir()
        (self.bin_dir / "vodka.exe").touch()

    def run_vodka(self, mem_gb, extra_env=None, args=None):
        env = {
            "PATH": "/usr/bin:/bin",
            "HOME": str(self.root),
            "LARP_MACOS_HOME": str(self.root / "vodka-home"),
            "WINE": str(self.wine),
            "VODKA_GPTK_LIB": str(self.wine_root / "lib"),
            "VODKA_FXC": str(self.fxc),
            "VODKA_SKIP_BUILD": "1",
            "VODKA_COMPARE_TRANSLATOR": "1",
            "VODKA_COMPARE_BIN": str(self.bin_dir),
            "LARP_MACOS_LIGHTING_VIEWS": "0",
            "VODKA_SWITCH_PAD": "0",
            "VODKA_MACOS_MEM_BYTES": str(mem_gb * 1024**3),
        }
        if extra_env:
            env.update(extra_env)
        cmd = [
            "/bin/sh",
            str(self.repo / "tools/macos/vodka.sh"),
            "run",
            *(args or []),
            str(self.root / "game.exe"),
            "--execute",
        ]
        subprocess.run(cmd, cwd=self.repo, env=env, check=True, capture_output=True, text=True)
        return json.loads(self.out_file.read_text())

    def test_16gb_profile_disables_rt_enables_discard_and_mip_bias(self):
        # Clear VODKA_COMPARE_TRANSLATOR only inside subtest? No, VODKA_COMPARE_BIN needs it,
        # so test stream-budget separately when comparator is unset? Wait: let's test both!
        res = self.run_vodka(16)
        env = res["env"]
        self.assertEqual(env["LARP_RT"], "off")
        self.assertEqual(env["D3DM_SUPPORT_DXR"], "0")
        self.assertEqual(env["LARP_ARENA_KEEP"], "128")
        self.assertEqual(env["LARP_KEPT_MIPS_MB"], "256")
        self.assertEqual(env["LARP_INFLATE_CACHE_MB"], "64")
        self.assertEqual(env["LARP_STREAMED_DISCARD"], "1")
        self.assertEqual(env["LARP_MIP_BIAS"], "auto")
        self.assertEqual(env["LARP_FRAME_GENERATION"], "2x")
        self.assertNotIn("LARP_MVFG_FALLBACK", env)

    def test_24gb_and_48gb_profiles_and_overrides(self):
        res24 = self.run_vodka(24)
        self.assertEqual(res24["env"]["LARP_RT"], "hardware")
        self.assertEqual(res24["env"]["D3DM_SUPPORT_DXR"], "1")
        self.assertEqual(res24["env"]["LARP_ARENA_KEEP"], "256")
        self.assertEqual(res24["env"]["LARP_STREAMED_DISCARD"], "0")

        res48 = self.run_vodka(48, extra_env={"LARP_FRAME_GENERATION": "3x"})
        self.assertEqual(res48["env"]["LARP_ARENA_KEEP"], "1024")
        self.assertEqual(res48["env"]["LARP_KEPT_MIPS_MB"], "1024")
        self.assertEqual(res48["env"]["LARP_MVFG_FALLBACK"], "1")

        # User explicit override must beat 16 GiB auto-off RT.
        res16_rt = self.run_vodka(16, extra_env={"LARP_RT": "hardware"})
        self.assertEqual(res16_rt["env"]["LARP_RT"], "hardware")
        self.assertEqual(res16_rt["env"]["D3DM_SUPPORT_DXR"], "1")


class SetupCrossArchAndRtTests(unittest.TestCase):
    def test_crossover_preview_arm64_crossarch_runtime_staging(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            cx = root / "CrossOver Preview.app/Contents/SharedSupport/CrossOver"
            (cx / "bin").mkdir(parents=True)
            wine = cx / "bin/wine"
            wine.touch()
            wine.chmod(0o755)
            arm64_loader = cx / "lib/wine/aarch64-unix/wine.app/Contents/MacOS/wine"
            arm64_loader.parent.mkdir(parents=True)
            arm64_loader.touch()
            arm64_loader.chmod(0o755)
            (cx / "lib/apple_gptk").mkdir(parents=True)

            ext_lib = root / "GPTK/redist/lib"
            (ext_lib / "external").mkdir(parents=True)
            (ext_lib / "external/libd3dshared.dylib").touch()
            (ext_lib / "wine/x86_64-windows").mkdir(parents=True)
            (ext_lib / "wine/x86_64-unix").mkdir(parents=True)
            (ext_lib / "wine/x86_64-windows/nvngx-on-metalfx.dll").touch()

            with patch.multiple(setup, HOME=root / "home"):
                (root / "home").mkdir()
                self.assertEqual(setup.runtime(wine, cx / "lib/apple_gptk"), wine)
                staged = setup.runtime(wine, ext_lib)
                self.assertTrue((staged.parent.parent / "lib/apple_gptk/wine/x86_64-windows/nvngx.dll").is_symlink())
                self.assertTrue((staged.parent.parent / "lib/apple_gptk/wine/x86_64-unix/nvngx.so").is_symlink())

    def test_rt_cli_flag_sets_larp_rt_env(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            game = root / "game.exe"
            game.write_bytes(b"fixture")
            for name in setup.NEEDED:
                (root / name).touch()
            for args, expected in [
                (["--rt", "off"], "off"),
                (["--rt", "hardware"], "hardware"),
                (["--rt", "auto"], None),
            ]:
                with self.subTest(args=args), \
                     patch.object(setup, "GAME_BYTES", 7), \
                     patch.object(setup, "GAME_HASH", hashlib.sha256(b"fixture").hexdigest()), \
                     patch.object(setup.sys, "argv", ["start-macos.sh", "--gptk", str(root), *args, str(game)]), \
                     patch.object(setup, "CONFIG", root / "launcher.json"), \
                     patch.object(setup, "HOME", root), \
                     patch.object(setup, "require_tools"), \
                     patch.object(setup, "compiler", return_value=game), \
                     patch.object(setup, "wine_path", return_value=game), \
                     patch.object(setup, "gptk_path", return_value=root), \
                     patch.object(setup, "metal_version", return_value="4.0b4"), \
                     patch.object(setup, "runtime", return_value=game), \
                     patch.object(setup.os, "chdir"), \
                     patch.object(setup.os, "execl"), \
                     patch.dict(os.environ, {}, clear=True), \
                     patch.object(setup.sys, "stdout"):
                    setup.main()
                    self.assertEqual(os.environ.get("LARP_RT"), expected)


if __name__ == "__main__":
    unittest.main()
