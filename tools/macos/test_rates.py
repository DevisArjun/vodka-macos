"""Check the boundary between submitted frames and a failed GPU queue."""
import datetime as dt
import unittest

import rates


class Samples(unittest.TestCase):
    start = dt.datetime.fromisoformat("2026-01-01T00:00:00+00:00")
    row = ("2026-01-01T00:00:01Z INFO macOS frame rates frames=30 seconds=1.0 "
           "real=30 generated=29 dxr_builds_recorded=123")
    fault = "[ERROR] ExecuteCL MTL4 completion error: Error Domain=MTL4CommandQueueErrorDomain"
    banner = "2026-01-01T00:00:00Z INFO vodka: host: Wine 11.0"

    def test_below_target_weights_seconds_and_breaks_at_exact_target(self):
        intervals = [(1, 29), (1.5, 44), (1, 30), (1, 31), (2, 57)]
        self.assertEqual(rates.below_target(intervals, 30), (4.5, 2.5))
        self.assertEqual(rates.below_target(intervals, 25), (0, 0))

    def test_game_rate_can_hold_while_generation_falls_short(self):
        _, seconds, (frames, real, generated, _), _ = next(rates.samples([self.row], self.start))
        self.assertEqual(rates.below_target([(seconds, frames)], 30), (0, 0))
        self.assertEqual(rates.below_target([(seconds, real + generated)], 60), (1, 1))

    def test_startup_uses_first_success_and_skips_unobserved_milestones(self):
        lines = ["launcher output", self.banner,
                 "2026-01-01T00:00:16Z INFO macOS quick start: confirming Player A once",
                 "2026-01-01T00:00:39Z INFO MetalFX 2x interpolator created",
                 "2026-01-01T00:00:39.5Z INFO macOS frame interpolation succeeded",
                 self.fault]
        self.assertEqual(list(rates.startup(lines)), [
            (16, "Player A auto-confirmed"), (39.5, "First successful interpolation")])

    def test_only_measure_camera_lock_spanning_first_interpolation(self):
        look = "Z INFO LookInputBlock camera-look lock state changed locked="
        lock = "2026-01-01T00:00:25" + look + "true"
        unlock = "2026-01-01T00:00:26" + look + "false"
        pair = "2026-01-01T00:00:39Z INFO macOS frame interpolation succeeded"
        early = [self.banner, lock, unlock]
        loading = early + [lock.replace(":25Z", ":36Z"), pair]
        after = unlock.replace(":26Z", ":47Z")
        seen = [(39, "First successful interpolation")]
        self.assertEqual(list(rates.startup(early + [pair, after])), seen)
        self.assertEqual(list(rates.startup(loading)), seen)
        self.assertEqual(list(rates.startup(loading + [after, self.fault])),
                         seen + [(47, "Camera look unlocked after interpolation")])
        self.assertEqual(list(rates.startup(loading + [after.replace("00:00:47", "00:02:47")])), seen)
        with self.assertRaises(rates.GPUFailure):
            list(rates.startup(loading + [self.fault, after]))

    def test_storage_windows_stop_at_first_interpolation(self):
        batch = ("Z DEBUG dstorage requests, last 5.1 s: 12345 "
                 "(400.5 MB of destination; file sources 12344, memory 1), failed 2; by kind: plain")
        lines = [self.banner, "2026-01-01T00:00:08" + batch,
                 "2026-01-01T00:00:13" + batch.split(", failed")[0],
                 "2026-01-01T00:00:14Z INFO LookInputBlock camera-look lock state changed locked=true",
                 "2026-01-01T00:00:15Z INFO macOS frame interpolation succeeded",
                 "2026-01-01T00:00:18" + batch]
        self.assertEqual(list(rates.startup(lines)), [
            (8, "DirectStorage last 5.1s: 12,345 requests, 400.5 MB destination, 2 failed"),
            (15, "First successful interpolation")])

    def test_incomplete_startup_never_infers_gameplay(self):
        ready = "2026-01-01T00:00:26Z INFO render phases are built ms=2964"
        self.assertEqual(list(rates.startup([self.banner, ready, ready])),
                         [(26, "Render phases ready (includes 2.96s pipeline hold)")])
        for lines in ([ready], [self.banner, self.banner], [self.banner, self.fault, ready]):
            with self.assertRaises(ValueError):
                list(rates.startup(lines))

    def test_streaming_predictions_are_separate_from_pipeline_hold(self):
        hold = "2026-01-01T00:00:22Z INFO render phases are built predicted=432 ms=1200"
        tail = ("2026-01-01T00:00:28Z INFO pipelines: quick start predictions queued "
                "during streaming admitted=1102 ms=6000")
        self.assertEqual(list(rates.startup([self.banner, hold, tail, tail])), [
            (22, "Render phases ready (includes 1.20s pipeline hold)"),
            (28, "Streaming prewarm stopped (1,102 predictions queued)")])
        self.assertEqual(list(rates.startup([self.banner, tail + " replayed=67"])), [
            (28, "Streaming prewarm stopped (1,102 jobs queued, including 67 recovered)")])
        self.assertEqual(list(rates.startup([self.banner, tail + " replayed=0"])),
                         list(rates.startup([self.banner, tail])))

    def test_fault_invalidates_later_successful_presents(self):
        for fault in (self.fault, "kIOGPUCommandBufferCallbackErrorHang", "larp: host GPU failure: fence"):
            with self.subTest(fault=fault), self.assertRaises(rates.GPUFailure):
                list(rates.samples([fault, self.row], self.start))

    def test_clean_interval_before_fault_remains_measurable(self):
        stream = rates.samples([self.row, self.fault, self.row], self.start)
        self.assertEqual(next(stream)[2], [30, 30, 29, 123])
        with self.assertRaises(rates.GPUFailure):
            next(stream)

    def test_missing_hitch_counts_are_distinct_from_zero(self):
        counts = " over_100ms=3 over_250ms=2 over_500ms=1 over_1s=0"
        self.assertIsNone(next(rates.samples([self.row], self.start))[3])
        self.assertEqual(next(rates.samples([self.row + counts], self.start))[3], [3, 2, 1, 0])


if __name__ == "__main__":
    unittest.main()
