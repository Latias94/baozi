import json
from pathlib import Path
import sys
import tempfile
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from run_scale_profile import PROFILE_SCHEMA, baseline_alerts, read_peak_rss


def report(seconds=0.1, rss=100 * 1024**2, digest="fixture", threads=4):
    return {
        "schema": PROFILE_SCHEMA,
        "status": "completed",
        "cohort": {"parallel_threads": threads},
        "cases": [{
            "format": "glb",
            "triangles": 100_000,
            "input_sha256": digest,
            "modes": {"import_only": {"median": {
                "import_seconds": seconds, "peak_rss_bytes": rss,
            }}},
        }],
    }


class ScaleBaselineTests(unittest.TestCase):
    def compare(self, earlier, current):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "report.json"
            path.write_text(json.dumps(earlier), encoding="utf-8")
            return baseline_alerts(current, path)

    def test_regressions_report_time_and_rss_without_failing_the_profile(self):
        current = report(0.13, 130 * 1024**2)
        comparison = self.compare(report(), current)
        self.assertEqual(comparison["status"], "compared")
        self.assertEqual(
            {alert["metric"] for alert in comparison["alerts"]},
            {"import_seconds", "peak_rss_bytes"},
        )
        self.assertEqual(current["status"], "completed")

    def test_absolute_floors_ignore_small_changes_but_compare_available_metrics(self):
        comparison = self.compare(
            report(0.001, 1024**2), report(0.004, 3 * 1024**2)
        )
        self.assertEqual(comparison["status"], "compared")
        self.assertEqual(comparison["compared_metrics"], 2)
        self.assertEqual(comparison["alerts"], [])

    def test_different_fixture_or_thread_count_cannot_emit_regressions(self):
        for current, status in (
            (report(9, None, digest="new-fixture"), "no_matching_metrics"),
            (report(9, None, threads=8), "incompatible"),
        ):
            with self.subTest(status=status):
                comparison = self.compare(report(), current)
                self.assertEqual(comparison["status"], status)
                self.assertEqual(comparison["alerts"], [])

    def test_unavailable_rss_is_not_treated_as_zero(self):
        comparison = self.compare(report(rss=None), report())
        self.assertEqual(comparison["compared_metrics"], 1)
        self.assertEqual(comparison["alerts"], [])

    def test_rss_units_and_missing_measurements(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "rss.txt"
            self.assertIsNone(read_peak_rss(path, mac_time=False))
            path.write_text("2048\n", encoding="utf-8")
            self.assertEqual(read_peak_rss(path, mac_time=False), 2 * 1024**2)
            path.write_text(" 4194304  maximum resident set size\n", encoding="utf-8")
            self.assertEqual(read_peak_rss(path, mac_time=True), 4 * 1024**2)
