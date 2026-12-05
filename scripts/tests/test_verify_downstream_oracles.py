import base64
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import shlex
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch
import zlib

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

    def cli_tool(self, name, source):
        script = self.root / (name + ".py")
        script.write_text(source, encoding="utf-8")
        if os.name == "nt":
            launcher = script.with_suffix(".cmd")
            launcher.write_text(f'@"{sys.executable}" "{script}" %*\n', encoding="utf-8")
        else:
            launcher = script.with_suffix("")
            launcher.write_text(f"#!/bin/sh\nexec {shlex.quote(sys.executable)} {shlex.quote(str(script))} \"$@\"\n",
                                encoding="utf-8")
            launcher.chmod(0o755)
        return str(launcher)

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

    def test_empty_cohort_fails(self):
        self.manifest()
        code, report = self.report()
        self.assertNotEqual(code, 0)
        self.assertEqual(report["status"], "failed")
        self.assertEqual(report["errors"], ["empty cohort"])

    def test_all_skipped_is_not_a_pass(self):
        (self.root / "stage.usda").write_text(runner.USDA_FIXTURE, encoding="utf-8")
        self.manifest({"id": "stage", "path": "stage.usda"})
        with patch.dict(os.environ, {"PATH": ""}, clear=True):
            code, report = self.report()
        self.assertNotEqual(code, 0)
        self.assertEqual(report["status"], "skipped")
        self.assertEqual({(tool["status"], tool["executed"]) for tool in report["tools"].values()}, {("skipped", 0)})

    def test_cached_visual_match_requires_both_unchanged_assets(self):
        glb = self.root / "asset.glb"
        gltf = self.root / "embedded.gltf"
        runner.write_glb(glb, *plate_glb())
        gltf.write_text('{"asset":{"version":"2.0"}}', encoding="utf-8")
        assets = {"glb": glb, "embedded": gltf}
        cases = (
            {"id": "glb", "path": glb.name, "class": "geometry-only", "expected": runner.plate_expectation()},
            {"id": "embedded", "path": gltf.name},
        )
        cached = {"id": "plate", "verdict": "match",
                  "assets": {name: hashlib.sha256(file.read_bytes()).hexdigest() for name, file in assets.items()}}
        self.manifest(*cases, visual_diff=[cached])
        _, cohort = runner.read_cohort(self.root.resolve())
        self.assertEqual(cohort["visual_diff"], [cached])
        for name, file in assets.items():
            with self.subTest(changed=name):
                old = file.read_bytes()
                if name == "glb":
                    document, bin_data = plate_glb()
                    document["extras"] = {"modified": True}
                    runner.write_glb(file, document, bin_data)
                else:
                    file.write_bytes(old + b"\n")
                code, report = self.report()
                self.assertNotEqual(code, 0)
                self.assertEqual(report["errors"], [f"plate: stale visual diff for {name}"])
                self.assertIsNone(report["cohort"])
                file.write_bytes(old)
        self.manifest(*cases, visual_diff=[{"id": "plate", "verdict": "match"}])
        code, report = self.report()
        self.assertNotEqual(code, 0)
        self.assertIn("two asset SHA-256 hashes", report["errors"][0])

    def test_external_glb_buffers_are_rejected_before_tool_execution(self):
        file = self.root / "plate.glb"
        self.manifest({"id": "plate", "path": file.name, "class": "geometry-only",
                       "expected": runner.plate_expectation()})
        document, bin_data = plate_glb()
        (self.root / "plate.bin").write_bytes(bin_data)
        for uri in ("plate.bin", "../plate.bin", "https://example.invalid/plate.bin", file.as_uri()):
            with self.subTest(uri=uri):
                document["buffers"][0]["uri"] = uri
                runner.write_glb(file, document, bin_data)
                code, report = self.report("--require", "threejs")
                self.assertNotEqual(code, 0)
                self.assertEqual(report["errors"], ["plate: GLB buffer 0 has an external URI"])
                self.assertEqual(report["tools"], {})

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

    def test_real_case_timeout_counts_a_failed_execution(self):
        (self.root / "stage.usda").write_text(runner.USDA_FIXTURE, encoding="utf-8")
        self.manifest({"id": "stage", "path": "stage.usda"})
        checker = self.cli_tool("usdchecker", 'print("usdchecker version")\n')
        cat = self.cli_tool("usdcat", """
import pathlib
import sys
import time
if sys.argv[1:] == ['--version']:
    print('usdcat version')
else:
    assert sys.argv[1] == '--loadOnly'
    pathlib.Path(sys.argv[2]).with_suffix('.started').touch()
    time.sleep(30)
""")
        with patch.dict(os.environ, {"BAOZI_USDCHECKER": checker, "BAOZI_USDCAT": cat}):
            code, report = self.report("--require", "usdchecker", "--timeout", "5")
        self.assertNotEqual(code, 0)
        self.assertEqual(report["status"], "failed")
        usd = report["tools"]["usdchecker"]
        self.assertEqual((usd["status"], usd["executed"], usd["failed"], usd["passed"]),
                         ("failed", 1, 1, 0), usd)
        self.assertEqual(usd["version"]["usdcat"], "usdcat version")
        self.assertTrue((self.root / "stage.started").is_file())
        self.assertIn("timed out", usd["cases"][0]["reason"])

    def test_error_json_sanitizes_local_paths(self):
        folder = self.root / "relative folder"
        folder.mkdir()
        file = folder / "stage.usda"
        file.write_text(runner.USDA_FIXTURE, encoding="utf-8")
        self.manifest({"id": "stage", "path": "relative folder/stage.usda"})
        checker = self.cli_tool("usdchecker", 'print("usdchecker version")\n')
        cat = self.cli_tool("usdcat", r'''
from pathlib import Path
import sys
if sys.argv[1:] == ['--version']:
    print('usdcat version')
else:
    file = Path(sys.argv[-1])
    print(f'Could not load "{file}" ({file.as_uri()})', file=sys.stderr)
    print(f'Failed to open {file}', file=sys.stderr)
    print(r'Dependency at C:\private\user\resources\test.usd', file=sys.stderr)
    print(r'Local resource /other/private/folder/model.usd', file=sys.stderr)
    print(r'Network share \\server\share\model.usd', file=sys.stderr)
    sys.exit(1)
''')
        with patch.dict(os.environ, {"BAOZI_USDCHECKER": checker, "BAOZI_USDCAT": cat}):
            code, report = self.report("--require", "usdchecker")
        self.assertNotEqual(code, 0)
        result, = report["tools"]["usdchecker"]["cases"]
        self.assertEqual(result["path"], "relative folder/stage.usda")
        self.assertIn('Could not load "<path>" (<path>)', result["reason"])
        self.assertIn("Failed to open <path>\n", result["reason"])
        self.assertIn("Dependency at <path>", result["reason"])
        self.assertIn("Local resource <path>", result["reason"])
        self.assertIn("Network share <path>", result["reason"])
        for secret in ("relative folder", "folder/stage.usda", "private", "server"):
            self.assertNotIn(secret, result["reason"])
        self.manifest({"id": "stage", "path": str(file.resolve())})
        code, report = self.report()
        self.assertNotEqual(code, 0)
        self.assertEqual(report["errors"], ["stage: invalid or duplicate path '<path>'"])

    def test_arkit_uses_strict_warnings_when_supported(self):
        (self.root / "stage.usdz").write_bytes(b"packaged stage")
        self.manifest({"id": "stage", "path": "stage.usdz", "arkit_eligible": True})
        cat = self.cli_tool("usdcat", 'print("usdcat version")\n')
        checker_source = """
import sys
args = sys.argv[1:]
if args == ['--version']:
    print('usdchecker version')
elif args == ['--help']:
    print('Options:')
    print('  --strict   Fail on warnings')
    if {supports_arkit!r}:
        print('  --arkit    Apply ARKit checks')
elif '--arkit' in args:
    if not {supports_arkit!r}:
        sys.exit(2)
    print('ARKit compatibility warning', file=sys.stderr)
    sys.exit(1 if '--strict' in args else 0)
else:
    assert '--strict' in args
"""
        for supports_arkit in (True, False):
            with self.subTest(supports_arkit=supports_arkit):
                checker = self.cli_tool("usdchecker", checker_source.format(supports_arkit=supports_arkit))
                with patch.dict(os.environ, {"BAOZI_USDCHECKER": checker, "BAOZI_USDCAT": cat}):
                    code, report = self.report("--require", "usdchecker")
                row, = report["tools"]["usdchecker"]["cases"]
                if supports_arkit:
                    self.assertNotEqual(code, 0)
                    self.assertIn("ARKit compatibility warning", row["reason"])
                else:
                    self.assertEqual(code, 0, report)
                    self.assertEqual(row["checks"], ["loadOnly", "strict"])
                    self.assertIn("does not support --arkit", row["arkit_skipped"])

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

    def test_f3d_requires_rendered_foreground_pixels(self):
        file = self.root / "plate.glb"
        runner.write_glb(file, *plate_glb())
        self.manifest({"id": "plate", "path": file.name, "class": "geometry-only",
                       "expected": runner.plate_expectation()})
        f3d = self.cli_tool("f3d", """
from pathlib import Path
import shutil
import sys
if sys.argv[1:] == ['--version']:
    print('f3d version')
else:
    assert '--no-background' in sys.argv
    output = next(arg.split('=', 1)[1] for arg in sys.argv if arg.startswith('--output='))
    shutil.copyfile(Path(__file__).with_name('fixture.png'), output)
""")
        environment = {"BAOZI_F3D": f3d, "BAOZI_GODOT": "", "BAOZI_BLENDER": "", "BAOZI_NODE": ""}
        render = self.root / "fixture.png"
        background = bytes([8, 16, 32, 0])
        foreground = bytes([0, 0, 0, 255])
        blank = b"\0" + background * 128
        filled = b"\0" + background * 48 + foreground * 32 + background * 48
        with patch.dict(os.environ, environment):
            render.write_bytes(png(128, 128, blank * 48 + filled * 32 + blank * 48))
            code, report = self.report("--require", "f3d")
            self.assertEqual(code, 0, report)
            row, = report["tools"]["f3d"]["cases"]
            self.assertEqual(row["foreground_pixels"], 1024)
            for scanlines in (blank * 128, (b"\0" + foreground * 128) * 128):
                render.write_bytes(png(128, 128, scanlines))
                code, report = self.report("--require", "f3d")
                self.assertNotEqual(code, 0)
                row, = report["tools"]["f3d"]["cases"]
                self.assertIn("invalid foreground occupancy", row["reason"])

    def test_png_scales_low_and_high_depth_and_applies_transparency_before_scaling(self):
        examples = (
            (png(2, 1, b"\0\x40", depth=1, color=0), [0, 0, 0, 255, 255, 255, 255, 255]),
            (png(2, 1, b"\0\x60", depth=2, color=0), [85, 85, 85, 255, 170, 170, 170, 255]),
            (png(2, 1, b"\0\x5a", depth=4, color=0), [85, 85, 85, 255, 170, 170, 170, 255]),
            (png(2, 1, b"\0\x12\x21\x12\x20", depth=16, color=0, transparency=b"\x12\x20"),
             [18, 18, 18, 255, 18, 18, 18, 0]),
            (png(2, 1, b"\0" + struct.pack(">4H", 0x8080, 0x4040, 0xFFFF, 0), depth=16, color=4),
             [128, 128, 128, 64, 255, 255, 255, 0]),
            (png(2, 1, b"\0\x11\x22\x33\x44\x55\x66", color=2, transparency=struct.pack(">3H", 17, 34, 51)),
             [17, 34, 51, 0, 68, 85, 102, 255]),
        )
        for data, rgba in examples:
            with self.subTest(depth=data[24], color=data[25]):
                self.assertEqual(runner.decode_png(data), (2, 1, bytes(rgba)))

    def test_live_threejs_measures_scene_and_rejects_a_broken_texture(self):
        file = self.three_case()
        runner.write_glb(file, *plate_glb(runner.fixture_png()))
        code, report = self.report("--require", "threejs")
        three = report["tools"]["threejs"]
        self.assertEqual(code, 0, report)
        self.assertEqual(three["executed"], 1)
        row = three["cases"][0]
        self.assertEqual(row["bounds_m"], [[2, 3, 4], [4, 4, 4]])
        self.assertEqual(row["texture_bindings"], 1)
        self.assertEqual(row["triangles"], 2)
        self.assertEqual(row["textures"][0]["payload_bytes"], 16)
        self.assertEqual((row["textures"][0]["width"], row["textures"][0]["height"]), (2, 2))

        runner.write_glb(file, *plate_glb(runner.fixture_png()[:33]))
        self.assert_three_failure("PNG")

    def test_live_threejs_rejects_an_unbound_expected_image(self):
        truth = runner.plate_expectation(textured=True)
        truth["images"] *= 2
        file = self.three_case(truth=truth)
        runner.write_glb(file, *plate_glb(runner.fixture_png(), runner.fixture_png()))
        self.assert_three_failure("material binding")

    def test_live_threejs_rejects_the_wrong_texture_slot(self):
        file = self.three_case()
        document, bin_data = plate_glb(runner.fixture_png())
        material = document["materials"][0]
        material["emissiveTexture"] = material["pbrMetallicRoughness"].pop("baseColorTexture")
        runner.write_glb(file, document, bin_data)
        self.assert_three_failure("material bindings differ")

    def test_live_threejs_requires_both_slots_when_they_share_an_image(self):
        truth = runner.plate_expectation(textured=True)
        truth["primitives"][0]["texture_bindings"]["emissiveTexture"] = {"image": 0, "channel": 0}
        file = self.three_case(truth=truth)
        document, bin_data = plate_glb(runner.fixture_png())
        material = document["materials"][0]
        material["emissiveTexture"] = {"index": 0}
        runner.write_glb(file, document, bin_data)
        code, report = self.report("--require", "threejs")
        self.assertEqual(code, 0, report)
        result, = report["tools"]["threejs"]["cases"]
        self.assertEqual((len(result["textures"]), result["texture_bindings"]), (1, 2))
        del material["emissiveTexture"]
        runner.write_glb(file, document, bin_data)
        self.assert_three_failure("material bindings differ")

    def test_live_threejs_rejects_wrong_images_and_uv_channels_independently(self):
        truth = runner.plate_expectation(textured=True)
        truth["uv1"] = True
        truth["images"].append({"mime": "image/png", "width": 2, "height": 2, "rgba": [0, 0, 0, 255] * 4})
        truth["primitives"][0]["texture_bindings"]["emissiveTexture"] = {"image": 1, "channel": 1}
        file = self.three_case(truth=truth)
        black = png(2, 2, bytes(14), color=2)
        document, bin_data = plate_glb(runner.fixture_png(), black)
        document["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = 1
        material = document["materials"][0]
        material["emissiveTexture"] = {"index": 1, "texCoord": 1}
        runner.write_glb(file, document, bin_data)
        code, report = self.report("--require", "threejs")
        self.assertEqual(code, 0, report)
        material["emissiveTexture"]["texCoord"] = 0
        runner.write_glb(file, document, bin_data)
        self.assert_three_failure("material bindings differ")
        material["emissiveTexture"] = {"index": 0, "texCoord": 1}
        material["pbrMetallicRoughness"]["baseColorTexture"]["index"] = 1
        runner.write_glb(file, document, bin_data)
        self.assert_three_failure("material bindings differ")

    def test_live_threejs_rejects_a_same_size_black_png(self):
        file = self.three_case()
        runner.write_glb(file, *plate_glb(png(2, 2, bytes(14), color=2)))
        self.assert_three_failure("PNG RGBA pixels differ")

    def test_live_threejs_checks_palette_and_transparency_of_indexed_adam7_png(self):
        truth = runner.plate_expectation(textured=True)
        truth["images"][0]["rgba"] = [220, 31, 48, 0, 41, 140, 220, 128, 32, 211, 104, 255, 245, 211, 53, 255]
        file = self.three_case(truth=truth)
        palette = bytes([220, 31, 48, 41, 140, 220, 32, 211, 104, 245, 211, 53])
        # The 2-by-2 image uses Adam7 passes 1, 6 and 7, with two bits per index.
        scanlines = b"\0\x00\0\x40\0\xb0"
        transparency = bytes([0, 128])
        image = png(2, 2, scanlines, color=3, depth=2, interlace=1, palette=palette, transparency=transparency)
        runner.write_glb(file, *plate_glb(image))
        code, report = self.report("--require", "threejs")
        self.assertEqual(code, 0, report)
        for plte, trns in ((b"\x00" + palette[1:], transparency), (palette, bytes([0, 127]))):
            image = png(2, 2, scanlines, color=3, depth=2, interlace=1, palette=plte, transparency=trns)
            runner.write_glb(file, *plate_glb(image))
            self.assert_three_failure("PNG RGBA pixels differ")

    def test_live_threejs_decodes_jpeg_and_compares_rgb_with_tolerance(self):
        truth = runner.plate_expectation(textured=True)
        truth["images"] = [{"mime": "image/jpeg", "width": 2, "height": 2, "tolerance": 4,
                            "rgb": [216, 25, 28, 56, 148, 211, 37, 221, 97, 232, 212, 89]}]
        file = self.three_case(truth=truth)
        runner.write_glb(file, *plate_glb(base64.b64decode(PAINT_JPEG), mime="image/jpeg"))
        code, report = self.report("--require", "threejs")
        self.assertEqual(code, 0, report)
        result, = report["tools"]["threejs"]["cases"]
        self.assertEqual(result["textures"][0]["payload_bytes"], 12)
        runner.write_glb(file, *plate_glb(base64.b64decode(BLACK_JPEG), mime="image/jpeg"))
        self.assert_three_failure("JPEG RGB pixels differ")

    def test_live_threejs_requires_draco_in_the_active_scene_and_decodes_it(self):
        file = self.three_case(kind="draco-required")
        runner.write_draco_case(file)
        code, report = self.report("--require", "threejs")
        self.assertEqual(code, 0, report)
        result, = report["tools"]["threejs"]["cases"]
        self.assertEqual(result["draco_decodes"], 1)
        self.assertEqual(result["triangles"], 2)

        document, bin_data = plate_glb()
        document.update(extensionsUsed=[runner.DRACO_EXTENSION], extensionsRequired=[runner.DRACO_EXTENSION])
        runner.write_glb(file, document, bin_data)
        self.assert_three_failure("No Draco primitive in the active scene")

    def test_live_threejs_checks_drawn_triangles_and_position_to_uv_probes(self):
        file = self.three_case()
        document, bin_data = plate_glb(runner.fixture_png())
        primitive = document["meshes"][0]["primitives"][0]
        primitive.update(mode=4, indices=2)
        offset = len(bin_data) + (-len(bin_data) % 4)
        bin_data += bytes(offset - len(bin_data)) + struct.pack("<3H", 0, 1, 2)
        document["bufferViews"].append({"buffer": 0, "byteOffset": offset, "byteLength": 6})
        document["accessors"].append({"bufferView": len(document["bufferViews"]) - 1, "count": 3,
                                       "componentType": 5123, "type": "SCALAR"})
        document["buffers"][0]["byteLength"] = len(bin_data)
        runner.write_glb(file, document, bin_data)
        self.assert_three_failure("triangle count")

        document, bin_data = plate_glb(runner.fixture_png())
        runner.write_glb(file, document, bin_data[:48] + bytes(32) + bin_data[80:])
        self.assert_three_failure("position-to-UV probes")

    def three_case(self, *, kind="textured", truth=None):
        if not runner.executable("node", "BAOZI_NODE") or runner.three_dir(None) is None:
            message = "Node and Three.js are unavailable. Set BAOZI_THREE_PATH to the installed package."
            if os.environ.get("BAOZI_REQUIRE_THREEJS") == "1":
                self.fail(message)
            self.skipTest(message)
        file = self.root / "plate.glb"
        truth = truth if truth is not None else runner.plate_expectation(textured=kind == "textured")
        self.manifest({"id": "plate", "path": file.name, "class": kind, "expected": truth})
        return file

    def assert_three_failure(self, reason):
        code, report = self.report("--require", "threejs")
        self.assertNotEqual(code, 0)
        three = report["tools"]["threejs"]
        self.assertEqual((three["status"], three["executed"], three["failed"]), ("failed", 1, 1), report)
        self.assertIn(reason, three["cases"][0]["reason"])


def plate_glb(*images, mime="image/png"):
    document, payload = runner.textured_gltf()
    document["images"] = []
    document["textures"] = []
    if not images:
        document["materials"] = [{}]
    for index, image in enumerate(images):
        payload += b"\0" * (-len(payload) % 4)
        view = len(document["bufferViews"])
        document["bufferViews"].append({"buffer": 0, "byteOffset": len(payload), "byteLength": len(image)})
        document["images"].append({"bufferView": view, "mimeType": mime})
        document["textures"].append({"source": index})
        payload += image
    document["buffers"] = [{"byteLength": len(payload)}]
    return document, payload


def png(width, height, scanlines, *, depth=8, color=6, interlace=0, palette=None, transparency=None):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    contents = chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, depth, color, 0, 0, interlace))
    if palette is not None:
        contents += chunk(b"PLTE", palette)
    if transparency is not None:
        contents += chunk(b"tRNS", transparency)
    return b"\x89PNG\r\n\x1a\n" + contents + chunk(b"IDAT", zlib.compress(scanlines)) + chunk(b"IEND", b"")


# libjpeg fixtures at quality 85 with 4:4:4 chroma.
PAINT_JPEG = (
    "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAUDBAQEAwUEBAQFBQUGBwwIBwcHBw8LCwkMEQ8SEhEPERETFhwXExQaFRERGCEY"
    "Gh0dHx8fExciJCIeJBweHx7/2wBDAQUFBQcGBw4ICA4eFBEUHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4e"
    "Hh4eHh4eHh4eHh4eHh7/wAARCAACAAIDAREAAhEBAxEB/8QAFAABAAAAAAAAAAAAAAAAAAAAB//EABwQAAICAgMAAAAAAAAA"
    "AAAAAAEFAgQAAyEiYf/EABUBAQEAAAAAAAAAAAAAAAAAAAQH/8QAHBEBAAMBAAMBAAAAAAAAAAAAAQIDBCEABQYR/9oADAMB"
    "AAIRAxEAPwBcTI0sk9KUlC8k19ZJNaHPUeZHNn0Xt6dFldeqwiKATkADwD94Hj/U4MurBRffXGc5wjKUpAslBVXqr1Xq+f/Z"
)
BLACK_JPEG = (
    "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAUDBAQEAwUEBAQFBQUGBwwIBwcHBw8LCwkMEQ8SEhEPERETFhwXExQaFRERGCEY"
    "Gh0dHx8fExciJCIeJBweHx7/2wBDAQUFBQcGBw4ICA4eFBEUHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4e"
    "Hh4eHh4eHh4eHh4eHh7/wAARCAACAAIDAREAAhEBAxEB/8QAFAABAAAAAAAAAAAAAAAAAAAACP/EABQQAQAAAAAAAAAAAAAA"
    "AAAAAAD/xAAUAQEAAAAAAAAAAAAAAAAAAAAA/8QAFBEBAAAAAAAAAAAAAAAAAAAAAP/aAAwDAQACEQMRAD8AGQP/2Q=="
)


if __name__ == "__main__":
    unittest.main()
