"""Check the boundary between submitted frames and a failed GPU queue."""
import datetime as dt
import unittest

import rates


class Samples(unittest.TestCase):
    start = dt.datetime.fromisoformat("2026-01-01T00:00:00+00:00")
    row = ("2026-01-01T00:00:01Z INFO macOS frame rates frames=30 seconds=1.0 "
           "real=30 generated=29 dxr_builds_recorded=123")
    fault = "[ERROR] ExecuteCL MTL4 completion error: Error Domain=MTL4CommandQueueErrorDomain"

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
