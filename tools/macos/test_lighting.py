"""Exercise the launcher's lighting check without Wine, game files or a GPU."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import lighting


class Lighting(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.root = Path(root.name)
        for p in (patch.object(lighting.setup, "HOME", self.root),
                  patch.dict(os.environ, WINE="wine", D3DM_MTL4="0"),
                  patch.object(lighting.setup, "compiler", return_value=Path("fxc")),
                  patch.object(lighting.setup, "digest", side_effect=str),
                  patch.object(subprocess, "check_output", side_effect=self.identify)):
            p.start()
            self.addCleanup(p.stop)
        self.device = "Mac17,9\nApple M5 Pro\n26B131\n"
        self.wine = "wine-11"

    def identify(self, args, **kwargs):
        return self.wine if args[0] == "wine" else self.device

    def test_only_reuse_success_for_matching_device_runtime_and_probe(self):
        with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run:
            self.assertTrue(lighting.verified(self.root))
            self.assertEqual(run.call_args.kwargs["env"]["LARP_MACOS_LIGHTING_VIEWS"], "extended")
            self.assertTrue(lighting.verified(self.root))
            run.assert_called_once()
            self.device = self.device.replace("26B131", "26B132")
            self.assertTrue(lighting.verified(self.root))
            self.device = self.device.replace("M5 Pro", "M5 Max")
            self.assertTrue(lighting.verified(self.root))
            self.wine = "wine-12"
            self.assertTrue(lighting.verified(self.root))
            os.environ["D3DM_MTL4"] = "1"
            self.assertTrue(lighting.verified(self.root))
            for filename in ("D3DMetal", "lighting-probe.c"):
                lighting.setup.digest.side_effect = lambda p: "changed" if p.name == filename else str(p)
                self.assertTrue(lighting.verified(self.root))
            self.assertEqual(run.call_count, 7)

    def test_failed_metal4_probe_keeps_only_the_metal3_success(self):
        results = [subprocess.CompletedProcess([], code) for code in (0, 1, 1)]
        with patch.object(subprocess, "run", side_effect=results) as run:
            self.assertTrue(lighting.verified(self.root))
            os.environ["D3DM_MTL4"] = "1"
            self.assertFalse(lighting.verified(self.root))
            self.assertFalse(lighting.verified(self.root))
            os.environ["D3DM_MTL4"] = "0"
            self.assertTrue(lighting.verified(self.root))
            self.assertEqual([c.kwargs["env"]["D3DM_MTL4"] for c in run.call_args_list],
                             ["0", "1", "1"])

    def test_failed_probe_does_not_enable_or_cache(self):
        with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 1)) as run:
            self.assertFalse(lighting.verified(self.root))
            self.assertFalse(lighting.verified(self.root))
            self.assertEqual(run.call_count, 2)
            self.assertFalse((self.root / "lighting.sha256").exists())

    def test_cache_failure_keeps_live_result(self):
        with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0)), \
             patch.object(os, "replace", side_effect=PermissionError), patch("sys.stderr"):
            self.assertTrue(lighting.verified(self.root))
            self.assertEqual(list(self.root.iterdir()), [])

    def test_unknown_machine_never_reuses_success(self):
        self.device = "unknown"
        with self.assertRaises(ValueError):
            lighting.verified(self.root)
