import contextlib
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts import verify_downstream_oracles as runner


class DownstreamOraclesTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)

    def manifest(self, *cases, **metadata):
        (self.root / "manifest.json").write_text(
            json.dumps({"schema_version": 1, "cases": cases, **metadata}), encoding="utf-8"
        )

    def report(self, *args):
        stdout = io.StringIO()
        with contextlib.redirect_stdout(stdout):
            code = runner.main(["--cohort-dir", str(self.root), "--json", *args])
        return code, json.loads(stdout.getvalue())

    def test_cli_parsing(self):
        args = runner.parse_args([
            "--baozi-bin", "my-baozi", "--three-dir", "vendor/three", "--export-dir", "out",
            "--timeout", "1.5", "--require", "usdchecker", "--require", "threejs", "--json",
        ])
        self.assertEqual(args.require, ["usdchecker", "threejs"])
        self.assertEqual(args.baozi_bin, "my-baozi")
        self.assertEqual(args.three_dir, Path("vendor/three"))
        self.assertEqual(args.export_dir, Path("out"))
        self.assertEqual(args.timeout, 1.5)
        self.assertTrue(args.json)
        for invalid in [
            ["--require", "invented"], ["--timeout", "nan"], ["--timeout", "0"],
            ["--cohort-dir", "cohort", "--baozi-bin", "baozi"],
        ]:
            with self.subTest(args=invalid), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    runner.parse_args(invalid)
                self.assertEqual(error.exception.code, 2)

    def test_missing_required_tool_fails_closed_and_json_lists_skips(self):
        (self.root / "stage.usda").write_text("#usda 1.0\n", encoding="utf-8")
        self.manifest({"id": "stage", "path": "stage.usda"})
        with patch.dict(os.environ, {"PATH": ""}, clear=True):
            code, report = self.report("--require", "usdchecker")
        self.assertNotEqual(code, 0)
        self.assertEqual(report["schema_version"], 1)
        self.assertEqual(report["status"], "failed")
        self.assertEqual(report["cohort"]["cases"], 1)
        self.assertEqual(set(report["tools"]), set(runner.TOOLS))
        usd = report["tools"]["usdchecker"]
        self.assertEqual((usd["status"], usd["planned"], usd["executed"]), ("failed", 1, 0))
        self.assertIn("usdchecker", usd["reason"])
        for name in ("threejs", "gltf-validator", "blender", "f3d", "godot"):
            self.assertEqual(report["tools"][name]["status"], "skipped")
            self.assertTrue(report["tools"][name]["reason"])

    def test_missing_manifest_cell_fails_even_with_optional_tools(self):
        self.manifest({"id": "lost-layer", "path": "lost.usdc"})
        with patch.dict(os.environ, {"PATH": ""}, clear=True):
            code, report = self.report()
        self.assertNotEqual(code, 0)
        self.assertIn("lost-layer", report["errors"][0])
        self.assertIn("lost.usdc", report["errors"][0])

    def test_missing_declared_manifest_row_fails(self):
        self.manifest(required_cells=["lost-row"])
        code, report = self.report("--require", "usdchecker")
        self.assertNotEqual(code, 0)
        self.assertEqual(report["errors"], ["missing declared cells: lost-row"])

    def test_required_tool_with_zero_cases_fails(self):
        (self.root / "unused.gltf").write_text('{"asset":{"version":"2.0"}}', encoding="utf-8")
        self.manifest({"id": "json-only", "path": "unused.gltf"})
        code, report = self.report("--require", "usdchecker")
        self.assertNotEqual(code, 0)
        usd = report["tools"]["usdchecker"]
        self.assertEqual((usd["status"], usd["executed"]), ("failed", 0))
        self.assertIn("no applicable cases", usd["reason"])

    def test_timeouts_fail_required_checks(self):
        (self.root / "stage.usda").write_text("#usda 1.0\n", encoding="utf-8")
        self.manifest({"id": "stage", "path": "stage.usda"})
        with patch.object(runner, "executable", return_value="probe"), patch.object(
            runner.subprocess, "run", side_effect=runner.subprocess.TimeoutExpired("probe", 0.01)
        ):
            code, report = self.report("--require", "usdchecker", "--timeout", "0.01")
        self.assertNotEqual(code, 0)
        usd = report["tools"]["usdchecker"]
        self.assertEqual(usd["status"], "failed")
        self.assertIn("timed out", usd["reason"])

    def test_live_usdchecker_and_usdcat(self):
        if not (runner.executable("usdchecker", "BAOZI_USDCHECKER")
                and runner.executable("usdcat", "BAOZI_USDCAT")):
            self.skipTest("usdchecker and usdcat are unavailable")
        (self.root / "valid.usda").write_text(runner.USDA_FIXTURE, encoding="utf-8")
        self.manifest({"id": "valid", "path": "valid.usda"})
        code, report = self.report("--require", "usdchecker")
        usd = report["tools"]["usdchecker"]
        self.assertEqual(code, 0, report)
        self.assertEqual((usd["status"], usd["executed"], usd["passed"]), ("passed", 1, 1))
        self.assertEqual(usd["cases"][0]["checks"], ["loadOnly", "strict"])
        self.assertTrue(usd["version"]["usdchecker"])

    def test_live_threejs_measures_scene_and_rejects_a_broken_texture(self):
        file = self.textured_case(image_count=1)
        write_textured_glb(file, runner.fixture_png())
        code, report = self.report("--require", "threejs")
        three = report["tools"]["threejs"]
        self.assertEqual(code, 0, report)
        self.assertEqual(three["executed"], 1)
        row = three["cases"][0]
        self.assertEqual(row["bounds_m"], [[2, 3, 4], [4, 4, 4]])
        self.assertEqual(row["texture_bindings"], 1)
        self.assertGreater(row["textures"][0]["payload_bytes"], 0)
        self.assertEqual((row["textures"][0]["width"], row["textures"][0]["height"]), (2, 2))

        write_textured_glb(file, runner.fixture_png()[:33])
        code, report = self.report("--require", "threejs")
        self.assertNotEqual(code, 0)
        self.assertIn("PNG", report["tools"]["threejs"]["cases"][0]["reason"])

    def test_live_threejs_rejects_an_unbound_expected_image(self):
        file = self.textured_case(image_count=2)
        png = runner.fixture_png()
        write_textured_glb(file, png, png)
        code, report = self.report("--require", "threejs")
        self.assertNotEqual(code, 0)
        self.assertIn("material binding", report["tools"]["threejs"]["cases"][0]["reason"])

    def textured_case(self, image_count):
        if not runner.executable("node", "BAOZI_NODE") or runner.three_dir(None) is None:
            self.skipTest("Node and Three.js are unavailable")
        file = self.root / "textured.glb"
        truth = runner.expected(1, [[2, 3, 4], [4, 4, 4]], mime="image/png")
        truth["images"] *= image_count
        self.manifest({"id": "paint", "path": file.name, "class": "textured", "expected": truth})
        return file


def write_textured_glb(file, *images):
    document, payload = runner.textured_gltf()
    document["images"] = []
    document["textures"] = []
    for index, png in enumerate(images):
        payload += b"\0" * (-len(payload) % 4)
        view = len(document["bufferViews"])
        document["bufferViews"].append({"buffer": 0, "byteOffset": len(payload), "byteLength": len(png)})
        document["images"].append({"bufferView": view, "mimeType": "image/png"})
        document["textures"].append({"source": index})
        payload += png
    document["buffers"] = [{"byteLength": len(payload)}]
    runner.write_glb(file, document, payload)


if __name__ == "__main__":
    unittest.main()
