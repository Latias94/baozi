import json
from pathlib import Path
from struct import pack
import sys
import tempfile
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from run_scale_profile import PROFILE_SCHEMA, baseline_alerts, comparison_metrics, read_peak_rss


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


class ScaleComparisonTests(unittest.TestCase):
    unused_packed = Path("unused.glb")
    single_tile_oracle = {
        "draws": 1, "faces": 5000, "unit_meters": 1,
        "rest": [0, 0, 0, 50, 50, 0.015625], "frames": [],
    }

    def test_ufbx_oracle_accepts_json_with_absolute_bound_tolerance(self):
        for oracle in (
            self.single_tile_oracle,
            {"draws": 21, "faces": 105_000, "unit_meters": 1.0,
             "rest": [-9e-6, 0, 0, 1019, 101, 0.015634], "frames": []},
        ):
            with self.subTest(draws=oracle["draws"]):
                self.assertEqual(
                    comparison_metrics(
                        "ufbx_oracle", json.dumps(oracle, indent=2), oracle["faces"],
                        self.unused_packed,
                    ),
                    {},
                )

    def test_ufbx_oracle_rejects_incorrect_counts_units_and_bounds(self):
        for field, value in (
            ("draws", 2),
            ("draws", True),
            ("faces", 4999),
            ("faces", 5000.0),
            ("unit_meters", 1.000001),
            ("unit_meters", True),
            ("rest", [0, 0, 0, 50, 50]),
            ("rest", [0, 0, 0, 50, 50, 0.015625, 0]),
            ("rest", [0, 0, 0, 50.00002, 50, 0.015625]),
            ("rest", [False, 0, 0, 50, 50, 0.015625]),
            ("rest", [0, 0, 0, 50, 50, float("nan")]),
        ):
            with self.subTest(field=field, value=value):
                oracle = self.single_tile_oracle | {field: value}
                with self.assertRaisesRegex(RuntimeError, field):
                    comparison_metrics("ufbx_oracle", json.dumps(oracle), 5000, self.unused_packed)

    def test_ufbx_oracle_rejects_non_json_and_missing_fields(self):
        with self.assertRaises(json.JSONDecodeError):
            comparison_metrics("ufbx_oracle", "1 5000 1 0 0 0 50 50 0.015625", 5000,
                               self.unused_packed)
        with self.assertRaisesRegex(RuntimeError, "JSON object"):
            comparison_metrics("ufbx_oracle", "[]", 5000, self.unused_packed)
        for field in ("draws", "faces", "unit_meters", "rest"):
            with self.subTest(field=field):
                oracle = self.single_tile_oracle.copy()
                del oracle[field]
                with self.assertRaisesRegex(RuntimeError, field):
                    comparison_metrics("ufbx_oracle", json.dumps(oracle), 5000, self.unused_packed)

    def test_assimp_requires_matching_faces_and_import_time(self):
        stdout = (
            "Importing file ...                   OK\n"
            "   import took approx. 0.01641 seconds\n\n"
            "Faces:              100000\n"
        )
        self.assertEqual(
            comparison_metrics("assimp", stdout, 100_000, self.unused_packed),
            {"import_seconds": 0.01641},
        )
        for output, triangles in ((stdout, 105_000), ("Faces: 100000\n", 100_000)):
            with self.subTest(triangles=triangles):
                with self.assertRaisesRegex(RuntimeError, "expected faces and import time"):
                    comparison_metrics("assimp", output, triangles, self.unused_packed)

    def test_gltfpack_requires_meshopt_and_reports_file_size(self):
        with tempfile.TemporaryDirectory() as directory:
            packed = Path(directory) / "packed.glb"
            for has_meshopt in (True, False):
                with self.subTest(has_meshopt=has_meshopt):
                    extensions = ["EXT_meshopt_compression"] if has_meshopt else []
                    document = {
                        "asset": {"version": "2.0"}, "extensionsUsed": extensions,
                        "buffers": [{"byteLength": 4}],
                    }
                    chunk = json.dumps(document).encode("ascii")
                    chunk += b" " * (-len(chunk) % 4)
                    binary = pack("<I4sI", 4, b"BIN\0", 0)
                    header = pack("<4sIII4s", b"glTF", 2, 20 + len(chunk) + len(binary),
                                  len(chunk), b"JSON")
                    output = header + chunk + binary
                    packed.write_bytes(output)
                    if has_meshopt:
                        self.assertEqual(
                            comparison_metrics("gltfpack", "", 5000, packed),
                            {"output_bytes": len(output)},
                        )
                    else:
                        with self.assertRaisesRegex(RuntimeError, "EXT_meshopt_compression"):
                            comparison_metrics("gltfpack", "", 5000, packed)
