"""Unit tests for portable-v1 measurement and command-line evidence."""

from copy import deepcopy
import json
from pathlib import Path
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import verify_portable_v1_parity as parity


def png_chunk(kind, payload):
    return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", zlib.crc32(kind + payload))


def png(width, height, color, rows):
    header = struct.pack(">IIBBBBB", width, height, 8, color, 0, 0, 0)
    compressed = zlib.compress(rows)
    return (parity.PNG_SIGNATURE + png_chunk(b"IHDR", header) + png_chunk(b"IDAT", compressed[:4])
            + png_chunk(b"IDAT", compressed[4:]) + png_chunk(b"IEND", b""))


def image(width=4, height=3, pixels=None):
    result = bytearray()
    pixels = pixels or {}
    for y in range(height):
        for x in range(width):
            result.extend(pixels.get((x, y), (20 + 2 * y, 30 + y, 40 + 3 * y, 255)))
    return parity.Image(width, height, bytes(result))


class PngTests(unittest.TestCase):
    def test_every_png_filter_and_split_idat(self):
        # Adjacent pixels and previous rows differ, exercising channel stride and
        # row history. Encoded bytes are fixed independently of the decoder.
        rows = bytes([
            0, 7, 9, 11, 13, 20, 23, 25, 29,
            1, 11, 13, 17, 19, 20, 24, 24, 24,
            2, 6, 10, 12, 18, 17, 17, 18, 18,
            3, 9, 9, 8, 7, 27, 27, 17, 10,
            4, 1, 2, 3, 4, 7, 6, 5, 4,
        ])
        expected = bytes([
            7, 9, 11, 13, 20, 23, 25, 29,
            11, 13, 17, 19, 31, 37, 41, 43,
            17, 23, 29, 37, 48, 54, 59, 61,
            17, 20, 22, 25, 59, 64, 57, 53,
            18, 22, 25, 29, 66, 70, 62, 57,
        ])
        self.assertEqual(parity.decode_png(png(2, 5, 6, rows)), parity.Image(2, 5, expected))

    def test_rgb_becomes_opaque_rgba(self):
        decoded = parity.decode_png(png(2, 1, 2, b"\x01\x01\x02\x03\x03\x03\x03"))
        self.assertEqual(decoded.rgba, b"\x01\x02\x03\xff\x04\x05\x06\xff")

    def test_invalid_pngs_fail_closed(self):
        good = png(1, 1, 6, b"\x00\x01\x02\x03\xff")
        cases = [
            (b"not PNG", "signature"),
            (good[:-1], "incomplete"),
            (good + b"junk", "incomplete"),
            (good[:-1] + bytes([good[-1] ^ 1]), "CRC"),
            (png(1, 1, 6, b"\x00\x01"), "scanline length"),
            (png(1, 1, 6, b"\x00" + b"x" * 100), "scanline length"),
            (png(1, 1, 6, b"\x05\x01\x02\x03\xff"), "row filter"),
            (png(1, 1, 3, b"\x00\x01"), "8-bit RGB or RGBA"),
        ]
        for data, reason in cases:
            with self.subTest(reason=reason), self.assertRaisesRegex(parity.VerificationError, reason):
                parity.decode_png(data)

    def test_rejects_noncontiguous_idat_and_palette_after_idat(self):
        good = png(1, 1, 6, b"\x00\x01\x02\x03\xff")
        after_idat = len(parity.PNG_SIGNATURE) + 25 + 16
        split = good[:after_idat] + png_chunk(b"tEXt", b"key\x00value") + good[after_idat:]
        palette = good[:-12] + png_chunk(b"PLTE", b"x") + good[-12:]
        for data, error in ((split, "IDAT chunks must be contiguous"), (palette, "unsupported PNG chunk.*PLTE")):
            with self.subTest(error=error), self.assertRaisesRegex(parity.VerificationError, error):
                parity.decode_png(data)

    def test_mask_uses_rgb_and_ignores_gradient_and_alpha(self):
        alpha_only = image(pixels={(1, 1): (22, 31, 43, 0)})
        self.assertEqual(sum(parity.foreground_mask(alpha_only)), 0)
        opaque = image(pixels={(1, 1): (200, 31, 43, 255)})
        self.assertEqual(sum(parity.foreground_mask(opaque)), 1)
        self.assertEqual(parity.foreground_mask(opaque)[5], 1)

    def test_iou_counts_and_worst_channel_coordinates(self):
        a = image(pixels={(1, 1): (23, 31, 43, 255), (2, 1): (140, 150, 160, 255)})
        b = image(pixels={(2, 1): (140, 150, 160, 248), (1, 2): (25, 32, 46, 255)})
        self.assertEqual(parity.compare_images(a, b), {
            "foreground_pixels": [2, 2], "intersection_pixels": 1, "union_pixels": 3,
            "mask_iou": 1 / 3, "max_channel_delta": 7, "worst_pixel": {"x": 2, "y": 1, "channel": "A"},
        })
        self.assertEqual(parity.compare_images(image(), image())["mask_iou"], 0.0)


def sample_reading():
    scene = {key: 2 for key in parity.SCENE_COUNTS}
    scene.update({"is_watertight": True, "bounds_min_meters": [0.0, 0.0, 0.0],
                  "bounds_max_meters": [0.1, 0.2, 0.3]})
    imported = deepcopy(scene)
    imported.update({"stored_vertices": 6, "evaluated_vertices": 6})
    contacts = {"body_count": 2, "budget_incomplete": False, "unexamined_pairs": 0,
                "mating_budget_exceeded": False, "status_counts": dict.fromkeys(parity.CONTACT_STATUSES, 0)}
    contacts["status_counts"]["near_gap"] = 1
    pair = {"endpoints": ["/base_plate", "/top_cap"], "verdict": "contact.near_gap", "gap_meters": 0.019}
    return {"formatted_sha256": "a" * 64,
            "check": {"passed": True, "param_names": sorted(parity.PARAM_PROBES), "diagnostics_count": 0,
                      "param_names_source": "reported"},
            "variants": {
                variant: deepcopy({"recipe_digest": digest * 64, "scene": scene, "glb_reimport": imported,
                                   "contacts": contacts, "contact_pair": pair})
                for variant, digest in zip(parity.VARIANTS, "bc")
            }}


def contact_finding(a, b, gap=0.019):
    return {"subject": {"kind": "contact", "a": {"node_path_or_id": a}, "b": {"node_path_or_id": b}},
            "code": "contact.near_gap", "metric": gap}


class RequestTests(unittest.TestCase):
    def test_class_c_requires_both_geometry_only_switches(self):
        renders = parity.driver_requests()["build"]["renders"]
        self.assertEqual([render["mode"] for render in renders], list(parity.VIEWS))
        for render in renders:
            parity.require_geometry_only(render)
            for flag in ("show_grid", "show_overlay"):
                missing = dict(render)
                del missing[flag]
                for invalid in (missing, {**render, flag: True}):
                    with self.subTest(render=invalid), self.assertRaisesRegex(parity.VerificationError, "Class C"):
                        parity.require_geometry_only(invalid)

    def test_undeclared_parameter_rejection_must_identify_the_probe(self):
        diagnostic = {"severity": "error", "message": "params.undeclared_parity_probe: unknown parameter override"}
        parity.require_undeclared_rejected({"diagnostics": [diagnostic]}, passed=False)
        for passed, diagnostics in ((True, [diagnostic]), (False, []),
                                    (False, [{**diagnostic, "message": "other error"}])):
            with self.subTest(passed=passed, diagnostics=diagnostics), self.assertRaisesRegex(
                parity.VerificationError, "rejection of undeclared parameter",
            ):
                parity.require_undeclared_rejected({"diagnostics": diagnostics}, passed=passed)


class ComparisonTests(unittest.TestCase):
    def setUp(self):
        self.runtimes = {name: sample_reading() for name in ("native_cli", "python")}
        self.candidate = self.runtimes["python"]
        self.variant = self.candidate["variants"]["overrides"]
        self.images = {name: {(variant, mode): image(pixels={(1, 1): (28, 31, 43, 255)})
                              for variant in parity.VARIANTS for mode in parity.VIEWS} for name in self.runtimes}

    def compare(self):
        failures = []
        comparisons = parity.compare_evidence(deepcopy(self.runtimes), self.images, failures)
        return failures, comparisons

    def assert_failure(self, category, reason):
        failures, _ = self.compare()
        self.assertTrue(any(item["class"] == category and reason in item["reason"] for item in failures), failures)

    def test_equal_geometry_and_inclusive_numeric_tolerance(self):
        self.variant["scene"]["bounds_min_meters"][0] = -parity.BOUNDS_TOLERANCE
        self.images["python"]["default", "clay"] = image(pixels={(1, 1): (29, 31, 43, 255)})
        failures, comparisons = self.compare()
        self.assertEqual(failures, [])
        self.assertEqual(comparisons[0]["variants"]["default"]["previews"]["clay"]["max_channel_delta"], 1)

    def test_class_a_failures(self):
        self.candidate["formatted_sha256"] = "f" * 64
        self.candidate["check"]["diagnostics_count"] = 1
        self.variant["recipe_digest"] = self.candidate["variants"]["default"]["recipe_digest"]
        self.assert_failure("A", "formatted_sha256 differs")
        self.assert_failure("A", "check differs")
        self.assert_failure("A", "overrides did not change")
        self.assert_failure("A", "canonical recipe digests differ")
        self.candidate["check"]["passed"] = False
        self.candidate["check"]["param_names"] = ["width"]
        self.assert_failure("A", "invalid fixture check")

    def test_class_a_compares_names_independent_of_probe_or_reported_provenance(self):
        self.candidate["check"]["param_names_source"] = "probed_and_undeclared_rejected"
        self.assertEqual(self.compare()[0], [])
        self.candidate["check"]["param_names"].append("undeclared_parity_probe")
        self.assert_failure("A", "invalid fixture check")

    def test_class_b_counts_aabb_and_contact_drift(self):
        self.variant["scene"]["mesh_count"] = 3
        self.variant["scene"]["bounds_min_meters"][0] = -2 * parity.BOUNDS_TOLERANCE
        self.variant["contacts"]["status_counts"]["near_gap"] = 0
        self.variant["contacts"]["status_counts"]["unknown"] = 1
        self.assert_failure("B", "scene.mesh_count differs")
        self.assert_failure("B", "scene AABB")
        self.assert_failure("B", "unknown or intersecting")
        self.variant["contacts"]["body_count"] = 3
        self.variant["contacts"]["status_counts"].update(unknown=0, near_gap=1, disjoint=2)
        self.assert_failure("B", "status counts differ")

    def test_class_b_rejects_empty_incomplete_or_intersecting_contacts_and_missing_pair(self):
        for field, value in (("body_count", 0), ("budget_incomplete", True), ("unexamined_pairs", 1),
                             ("mating_budget_exceeded", True), ("status_counts", {"unknown": 0})):
            with self.subTest(field=field), self.assertRaises(parity.VerificationError):
                parity.check_contacts({**self.variant["contacts"], field: value}, self.variant["contact_pair"])
        self.variant["contacts"]["status_counts"]["intersecting"] = 1
        self.assert_failure("B", "unknown or intersecting")
        with self.assertRaisesRegex(parity.VerificationError, "expected one"):
            parity.contact_pair({"new_findings": []})

    def test_contact_endpoints_are_exact_and_independent_of_order(self):
        expected = self.variant["contact_pair"]
        other = contact_finding("/other_parent/top_cap", "/base_plate")
        for findings in ([contact_finding("/base_plate", "/top_cap"), other],
                         [other, contact_finding("/top_cap", "/base_plate")]):
            self.assertEqual(parity.contact_pair({"new_findings": findings}), expected)
        for wrong in (other, contact_finding("/base_plate", "node:2")):
            with self.assertRaisesRegex(parity.VerificationError, "expected one"):
                parity.contact_pair({"new_findings": [wrong]})

    def test_class_c_rejects_roundtrip_preview_iou_and_rgba_drift(self):
        self.variant["glb_reimport"]["stored_triangles"] = 3
        self.variant["glb_reimport"]["stored_vertices"] = 8
        self.images["python"]["default", "clay"] = image(pixels={(1, 1): (30, 31, 43, 255)})
        self.images["python"]["default", "shaded"] = image(pixels={(2, 1): (28, 31, 43, 255)})
        self.assert_failure("C", "GLB round trip")
        self.assert_failure("C", "glb_reimport.stored_vertices differs")
        self.assert_failure("C", "clay RGBA8 channel delta")
        self.assert_failure("C", "shaded foreground mask IoU")

    def test_class_c_fails_when_no_geometry_pixels_were_rendered(self):
        for readings in self.images.values():
            readings["default", "clay"] = image()
        self.assert_failure("C", "clay foreground mask IoU")

    def test_nan_and_malformed_numeric_evidence_fail(self):
        self.variant["scene"]["bounds_min_meters"][0] = float("nan")
        with self.assertRaisesRegex(parity.VerificationError, "bounds_min_meters"):
            parity.scene_metrics(self.variant["scene"])
        self.variant["scene"]["mesh_count"] = True
        with self.assertRaisesRegex(parity.VerificationError, "scene metrics"):
            parity.scene_metrics(self.variant["scene"])


class CliTests(unittest.TestCase):
    def test_arguments(self):
        args = parity.parse_args(["--baozi-bin", "cli", "--python", "py", "--wasm-preview-dir", "preview",
                                  "--workerd-bin", "worker", "--require-workerd", "--json-out", "evidence.json"])
        self.assertEqual((args.baozi_bin, args.python, args.wasm_preview_dir), ("cli", "py", Path("preview")))
        self.assertEqual((args.workerd_bin, args.require_workerd, args.json_out), ("worker", True, Path("evidence.json")))

    def test_fixture_bytes_and_optional_workerd_report(self):
        raw = (parity.ROOT / parity.FIXTURE).read_bytes().replace(b"\n", b"\r\n")
        seen = []
        provenance = {
            "native_cli": {"binary_sha256": "0" * 64, "version": "baozi 0.2.0"},
            "python": {"module_path": "baozi3d/__init__.py", "version": "0.2.0"},
            "wasm_node": {"wasm_sha256": "1" * 64},
            "workerd": {"wasm_sha256": "1" * 64, "version": "workerd 2026-08-15"},
        }
        omit_status_counts = False

        def measure(*args, **kwargs):
            folder = kwargs["cwd"]
            if folder == parity.ROOT:
                return type("GitResult", (), {"stdout": b"abc123\n"})()
            self.assertEqual((folder / "fixture.bzi").read_bytes(), raw)
            return type("PythonResult", (), {"stdout": b"{}"})()

        def assemble(_, _binary, workspace, runtime, _failures):
            seen.append(runtime)
            self.assertEqual((workspace / "fixture.bzi").read_bytes(), raw)
            reading = sample_reading()
            reading["provenance"] = provenance[runtime]
            if omit_status_counts and runtime == "python":
                del reading["variants"]["default"]["contacts"]["status_counts"]
            previews = {(variant, mode): image(pixels={(1, 1): (28, 31, 43, 255)})
                        for variant in parity.VARIANTS for mode in parity.VIEWS}
            return reading, previews

        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            fixture = root / parity.FIXTURE
            fixture.parent.mkdir(parents=True)
            fixture.write_bytes(raw)
            report = root / "report.json"
            with (patch.object(parity, "ROOT", root.resolve()), patch.object(parity.shutil, "which", return_value=None),
                  patch.object(parity, "run_command", side_effect=measure), patch.object(parity, "native_driver"),
                  patch.object(parity, "wasm_driver"), patch.object(parity, "assemble_evidence", side_effect=assemble)):
                self.assertEqual(parity.main(["--json-out", str(report)]), 0)
                result = json.loads(report.read_bytes())
                self.assertEqual(seen, ["native_cli", "python", "wasm_node"])
                self.assertEqual(result["fixture_sha256"], parity.sha256(raw))
                self.assertEqual(result["checkout_commit"], "abc123")
                self.assertNotIn("git_commit", result)
                self.assertIn("workerd", result["skipped"])
                self.assertTrue(result["passed"])
                self.assertFalse(result["qualified"])
                self.assertEqual(result["status"], "partial")
                self.assertEqual(len(result["comparisons"]), 3)
                self.assertEqual(parity.main(["--require-workerd", "--json-out", str(report)]), 1)
                result = json.loads(report.read_bytes())
                self.assertFalse(result["passed"])
                self.assertFalse(result["qualified"])
                self.assertEqual(result["status"], "failed")
                self.assertEqual(result["failures"][0]["runtime"], "workerd")
                required = ["--require-workerd", "--workerd-bin", "worker", "--json-out", str(report)]
                self.assertEqual(parity.main(required), 0)
                result = json.loads(report.read_bytes())
                self.assertTrue(result["passed"])
                self.assertTrue(result["qualified"])
                self.assertEqual(result["status"], "qualified")
                self.assertEqual(len(result["comparisons"]), 6)
                self.assertTrue(all(row["passed"] for row in result["comparisons"]))
                self.assertEqual({key: value["provenance"] for key, value in result["runtimes"].items()}, provenance)

                omit_status_counts = True
                self.assertEqual(parity.main(required), 1)
                result = json.loads(report.read_bytes())
                self.assertFalse(result["passed"])
                self.assertFalse(result["qualified"])
                self.assertEqual(result["status"], "failed")
                self.assertEqual(result["failures"], [
                    {"class": "B", "runtime": "python", "variant": "default", "reason": "'status_counts'"},
                ])

    def test_workerd_output_requires_a_complete_unique_sequence(self):
        first = b'test: BAOZI_PORTABLE_V1 0/2 "{\\\"key\\\":"\n'
        second = b'BAOZI_PORTABLE_V1 1/2 "1}"\n'
        self.assertEqual(json.loads(parity.worker_evidence(second + first)), {"key": 1})
        for bad in (first, first + first + second, first + b'BAOZI_PORTABLE_V1 3/2 "extra"\n'):
            with self.subTest(bad=bad), self.assertRaises(parity.VerificationError):
                parity.worker_evidence(bad)


if __name__ == "__main__":
    unittest.main()
