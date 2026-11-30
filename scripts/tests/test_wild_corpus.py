import contextlib
import io
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_wild_corpus as corpus


FAKE_BAOZI = r"""
import json
from pathlib import Path
import sys

operation, *arguments = sys.argv[1:]
separator = arguments.index("--")
flags = arguments[:separator]
source, *outputs = map(Path, arguments[separator + 1:])
assert source.is_absolute() and source.is_file()
strict = "--strict" in flags

if source.stem == "recoverable" and strict:
    sys.exit("error: import " + str(source) + ": test rejection")
if source.stem == "panic":
    print("thread 'main' (123) panicked at protected path", file=sys.stderr)

if operation == "inspect":
    assert not outputs
    assert {"--json", "--features"}.issubset(flags)
    if source.stem == "bad-json":
        print("{}")
    elif source.stem == "large-stdout":
        sys.stdout.write("x" * 1024)
    else:
        if source.suffix.lower() == ".gltf":
            assert source.with_name("mesh data.bin").read_bytes() == b"sidecar"
        print(json.dumps({
            "format": "gltf",
            "counts": {"vertices": 3},
            "features": {"skins": [{"kind": "skin", "id": 0}]},
            "diagnostics": [{"code": "sample.notice", "message": "protected message"}],
        }))
else:
    assert operation == "convert"
    destination, = outputs
    assert destination.parent == Path.cwd() and destination.parent != source.parent
    assert flags[flags.index("--preset") + 1] == "gpu"
    assert flags[flags.index("--loss-policy") + 1] == "lenient"
    if source.stem == "strict-convert-reject" and strict:
        sys.exit("error: import " + str(source) + ": strict conversion rejection")
    if source.stem == "recoverable" and destination.suffix == ".usdz":
        sys.exit("error: export " + str(destination) + ": test rejection")
    if source.stem == "export-panic" and destination.suffix == ".glb":
        raise SystemExit(101)
    if source.stem == "large-stderr" and destination.suffix == ".usdz":
        sys.stderr.write("x" * 1024)
    if source.stem != "missing-output":
        destination.write_bytes({".glb": b"glTF", ".usdz": b"PK\x03\x04"}[destination.suffix])
"""


class WildCorpusTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.base = Path(directory.name).resolve()
        self.assets = self.base / "external assets"
        self.assets.mkdir()
        self.reports = self.base / "reports"
        self.fake = self.base / "fake.py"
        self.fake.write_text(FAKE_BAOZI, encoding="utf-8")
        self.asset("mesh data.bin", b"sidecar")

    def asset(self, name, contents=b"fixture"):
        path = self.assets / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(contents)
        return path

    def run_harness(self, *arguments, roots=None):
        run_command = corpus.run_command

        def run_fake(command, directory, timeout, *limits):
            return run_command(
                [sys.executable, str(self.fake), *command[1:]], directory, timeout, *limits,
            )

        inputs = [str(self.assets), *arguments] if roots is None else [*arguments, "--", *roots]
        with patch.object(corpus, "run_command", side_effect=run_fake):
            with contextlib.redirect_stdout(io.StringIO()):
                status = corpus.main([
                    "--baozi", sys.executable, "--report-dir", str(self.reports), *inputs,
                ])
        report = json.loads((self.reports / "report.json").read_bytes())
        markdown = (self.reports / "report.md").read_text(encoding="utf-8")
        return status, report, markdown

    def test_reports_are_deterministic_and_ordinary_rejections_are_not_crashes(self):
        self.asset("nested/recoverable.dae")
        self.asset("nested/strict-convert-reject.dae")
        self.asset("mesh model.GLTF")
        status, report, markdown = self.run_harness()

        self.assertEqual(status, 0)
        self.assertEqual([row["path"] for row in report["assets"]], [
            "mesh model.GLTF", "nested/recoverable.dae", "nested/strict-convert-reject.dae",
        ])
        good, partial, strict_conversion = [row["steps"] for row in report["assets"]]
        self.assertEqual(good["inspect_strict"]["features"], {"skins": 1})
        self.assertEqual(good["inspect_lenient"]["diagnostics"], {"sample.notice": 1})
        for mode in ("lenient", "strict"):
            for extension in ("glb", "usdz"):
                self.assertEqual(good[f"{extension}_{mode}"]["status"], "ok")
        self.assertEqual(partial["inspect_strict"]["stage"], "import")
        self.assertEqual(partial["usdz_lenient"]["stage"], "export")
        self.assertEqual(partial["glb_strict"]["status"], "skipped")
        self.assertEqual(strict_conversion["glb_lenient"]["status"], "ok")
        self.assertEqual(strict_conversion["glb_strict"]["stage"], "import")
        self.assertEqual(strict_conversion["usdz_strict"]["stage"], "import")
        self.assertEqual(report["totals"]["rejected"], 4)
        self.assertEqual(report["totals"]["panic"], 0)
        self.assertIn("recoverable.dae", markdown)
        first = (self.reports / "report.json").read_bytes()
        self.assertEqual(self.run_harness(), (status, report, markdown))
        self.assertEqual((self.reports / "report.json").read_bytes(), first)
        self.assertNotIn(os.fsencode(self.base), first)
        self.assertNotIn(b"protected message", first)
        self.assertFalse((self.assets / "lenient.glb").exists())

    def test_selection_limits_report_scope_and_skip_large_inputs(self):
        self.asset("a-big.obj", b"x" * 17)
        self.asset("b-ok.OBJ")
        self.asset("c-next.fbx")
        self.asset("not-a-model.txt")
        status, report, _ = self.run_harness("--max-assets", "1", "--max-file-bytes", "16")
        self.assertEqual(status, 0)
        self.assertEqual([row["path"] for row in report["assets"]], ["b-ok.OBJ"])
        self.assertTrue(report["selection"]["asset_limit_reached"])
        self.assertEqual(report["selection"]["oversized"], 1)

    def test_empty_selection_cannot_pass_and_explicit_files_are_deduplicated(self):
        status, report, _ = self.run_harness()
        self.assertEqual((status, report["assets"]), (1, []))
        file = self.asset("model.obj")
        status, report, _ = self.run_harness(str(file), "--max-assets", "1")
        self.assertEqual(status, 0)
        self.assertEqual(len(report["assets"]), 1)
        self.assertEqual(report["assets"][0]["root"], 1)
        self.assertFalse(report["selection"]["asset_limit_reached"])

    def test_nested_symlinks_are_not_selected(self):
        outside = self.base / "outside"
        outside.mkdir()
        asset = outside / "elsewhere.obj"
        asset.write_bytes(b"outside")
        try:
            (self.assets / "linked.obj").symlink_to(asset)
            (self.assets / "linked-dir").symlink_to(outside, target_is_directory=True)
        except (OSError, NotImplementedError) as error:
            self.skipTest(f"symlinks unavailable: {error}")
        self.asset("local.obj")
        status, report, _ = self.run_harness()
        self.assertEqual(status, 0)
        self.assertEqual([row["path"] for row in report["assets"]], ["local.obj"])

    def test_legacy_walk_prunes_windows_junctions(self):
        self.asset("junction/ignored.obj")
        self.asset("normal/model.obj")
        mount_point = 0xA0000003
        original_lstat = Path.lstat

        def windows_lstat(path):
            if path.name == "junction":
                return SimpleNamespace(
                    st_file_attributes=stat.FILE_ATTRIBUTE_REPARSE_POINT, st_reparse_tag=mount_point,
                )
            if path.name == "normal":
                return SimpleNamespace(st_file_attributes=0)
            return original_lstat(path)

        legacy_os = SimpleNamespace(name="nt", path=SimpleNamespace(), walk=os.walk)
        with patch.object(corpus, "os", legacy_os), \
                patch.object(Path, "walk", side_effect=AssertionError("Python 3.12 API"), create=True), \
                patch.object(Path, "lstat", autospec=True, side_effect=windows_lstat), \
                patch.object(stat, "IO_REPARSE_TAG_MOUNT_POINT", mount_point, create=True):
            selected, _ = corpus.select_assets([self.assets], 100, 100)
        self.assertEqual([asset.name for asset in selected], ["normal/model.obj"])

    def test_dash_prefixed_asset_and_markdown_backtick(self):
        file = self.asset("-mesh`name.obj")
        previous = Path.cwd()
        try:
            os.chdir(self.assets)
            status, report, markdown = self.run_harness(roots=[file.name])
        finally:
            os.chdir(previous)
        self.assertEqual(status, 0)
        self.assertEqual(report["assets"][0]["path"], file.name)
        self.assertIn("<code>-mesh&#96;name.obj</code>", markdown)

    def test_custom_stdout_and_stderr_limits_apply_to_inspect_and_convert(self):
        self.asset("large-stderr.obj")
        self.asset("large-stdout.obj")
        status, report, _ = self.run_harness(
            "--max-stdout-bytes", "512", "--max-stderr-bytes", "32",
        )
        self.assertEqual(status, 1)
        self.assertEqual(report["limits"]["stdout_bytes"], 512)
        self.assertEqual(report["limits"]["stderr_bytes"], 32)
        large_stderr, large_stdout = [row["steps"] for row in report["assets"]]
        for mode in corpus.MODES:
            self.assertEqual(large_stderr[f"inspect_{mode}"]["status"], "ok")
            self.assertEqual(large_stderr[f"glb_{mode}"]["status"], "ok")
            self.assertEqual(large_stderr[f"usdz_{mode}"]["status"], "output_limit")
            self.assertEqual(large_stdout[f"inspect_{mode}"]["status"], "output_limit")
            self.assertEqual(large_stdout[f"glb_{mode}"]["status"], "skipped")
        self.assertEqual(report["totals"]["output_limit"], 4)

    def test_panic_with_success_exit_is_fatal_and_reports_survive(self):
        self.asset("export-panic.obj")
        self.asset("panic.obj")
        status, report, markdown = self.run_harness()
        self.assertEqual(status, 1)
        self.assertEqual(report["totals"]["panic"], 4)
        export_panic, inspect_panic = [row["steps"] for row in report["assets"]]
        self.assertEqual(inspect_panic["inspect_lenient"]["exit_code"], 0)
        self.assertEqual(export_panic["glb_strict"]["status"], "panic")
        self.assertEqual(export_panic["usdz_strict"]["status"], "ok")
        self.assertNotIn("protected path", markdown)

    def test_invalid_inspect_and_missing_conversion_payload_fail_the_run(self):
        self.asset("bad-json.obj")
        self.asset("missing-output.obj")
        status, report, _ = self.run_harness()
        self.assertEqual(status, 1)
        invalid, missing = [row["steps"] for row in report["assets"]]
        self.assertEqual(invalid["inspect_lenient"]["reason"], "invalid_inspect_json")
        self.assertEqual(missing["usdz_lenient"]["reason"], "invalid_export_output")
        self.assertEqual(report["totals"]["error"], 6)

    def test_native_exit_timeout_and_capture_limit_are_distinct(self):
        cases = [
            ("raise SystemExit(101)", "panic", 3),
            ("raise SystemExit(2)", "error", 3),
            ("import time; time.sleep(8)", "timeout", 0.2),
            ("import sys; sys.stderr.write('x' * 1_000_000)", "output_limit", 3),
            ("print('x' * 3_000_000)", "output_limit", 3),
        ]
        if os.name == "posix":
            cases.append(("import os, signal; os.kill(os.getpid(), signal.SIGTERM)", "crash", 3))
        for source, expected, timeout in cases:
            with self.subTest(status=expected, command=source):
                result, stdout, stderr = corpus.run_command(
                    [sys.executable, "-c", source], self.base, timeout,
                )
                self.assertEqual(result["status"], expected)
                self.assertLessEqual(len(stdout), corpus.MAX_STDOUT)
                self.assertLessEqual(len(stderr), corpus.MAX_STDERR)


if __name__ == "__main__":
    unittest.main()
