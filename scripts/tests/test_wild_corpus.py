import contextlib
from concurrent import futures
import io
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import stat
import struct
import sys
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_wild_corpus as corpus


FAKE_BAOZI = r"""
import json
from pathlib import Path
import struct
import sys

def glb(**fields):
    body = json.dumps({"asset": {"version": "2.0"}, **fields}).encode()
    body += b" " * (-len(body) % 4)
    return struct.pack("<4sIII4s", b"glTF", 2, 20 + len(body), len(body), b"JSON") + body

operation, *arguments = sys.argv[1:]
separator = arguments.index("--")
flags = arguments[:separator]
source, *outputs = map(Path, arguments[separator + 1:])
assert source.is_absolute() and source.is_file()
strict = "--strict" in flags

if operation in {"lint", "render", "build"} or "--target" in flags:
    assert "--json" in flags
    asset = source
    if operation == "build":
        assert not outputs and source.parent == Path.cwd()
        recipe = json.loads(source.read_bytes())
        assert recipe["schema_version"] == 1
        placement, = recipe["roots"]
        assembly = recipe["defs"][placement["source"]]
        assert assembly["op"] == "place_on_top" and placement["ground"]
        assert recipe["defs"][assembly["target"]]["op"] == "box"
        part = recipe["defs"][assembly["child"]]
        assert part["op"] == "external_part"
        root = Path(flags[flags.index("--asset-root") + 1])
        asset = root / part["logical_ref"]
        assert asset.is_file() and asset.parent == root and root != Path.cwd()
        outputs = [Path(flags[flags.index("--out") + 1])]
    kind = asset.read_text()
    if kind == "panic":
        if operation == "lint":
            raise SystemExit(101)
        print("thread 'main' panicked at protected path", file=sys.stderr)
        sys.exit(f"error: {operation} protected rejection")
    if kind == "crash":
        import os, signal
        os.kill(os.getpid(), signal.SIGTERM)
    if kind == "timeout":
        import time
        time.sleep(10)
    if kind == "rejected":
        if operation == "lint":
            sys.exit(f"error: audit {asset}: invalid evaluation data: invalid surface corner count")
        if operation == "render":
            sys.exit(f"error: render {asset} (clay): preview vertices budget exceeded: requested 2000001, limit 2000000")
        if operation == "build":
            sys.exit(f"error: external asset error: {asset.name}: OBJ contains no geometry (node: part)")
        if flags[1] == "bevy":
            sys.exit(f"error: postprocess {asset}: unsupported position encoding")
        if flags[1] == "unity":
            sys.exit(f"error: export {outputs[0]}: converted double-precision coordinates to the glTF 32-bit float range [gltf.position_precision]")
        sys.exit(f"error: import {asset}: no registered format recognized {asset}")
    if kind == "precision" and operation == "build":
        sys.exit("error: precision collapse: primitive 0, vertex 2: local position exceeds f32 range")
    if kind == "external-error" and operation == "build":
        sys.exit("error: external asset error: invalid external scene: non-finite value in positions")
    if kind == "empty-bounds" and operation == "build":
        sys.exit("error: missing socket: cannot resolve BottomCenter on empty bounds (node: assembly)")
    if kind == "import-budget":
        if operation == "build":
            sys.exit(f"error: external asset error: {asset.name}: could not open or read {asset.name}: asset snapshot bytes limit exceeded (202 > 200) (node: part)")
        sys.exit(f"error: import {asset}: could not open or read {asset}: file bytes limit exceeded (202 > 200)")
    if kind == "runtime-error":
        if operation == "lint":
            sys.exit(f"error: audit {asset}: could not allocate an evaluation buffer")
        if operation == "render":
            sys.exit(f"error: render {asset} (clay): cannot encode PNG: I/O error: out of memory")
        if operation == "build":
            sys.exit(f"error: external asset error: {asset.name}: could not open or read {asset.name}: Permission denied (os error 13) (node: part)")
        if flags[1] == "bevy":
            sys.exit(f"error: postprocess {asset}: could not reserve post-processing memory: memory allocation failed because the memory allocator returned an error")
        if flags[1] == "unity":
            sys.exit(f'error: export {outputs[0]}: could not write "unity.glb": Permission denied (os error 13)')
        sys.exit(f"error: import {asset}: could not reserve 24 additional elements for glTF accessors")
    if operation == "lint":
        assert flags == ["--json"] and not outputs
        if kind == "bad-report":
            print("{}")
            sys.exit()
        failed = kind == "lint-threshold"
        print(json.dumps({"passed": not failed, "summary": {"errors": int(failed), "warnings": 2},
                          "metrics": {"is_watertight": False}, "input": str(asset)}))
        sys.exit(int(failed))
    destination, = outputs
    assert destination.parent == Path.cwd() and destination.parent != asset.parent
    if operation == "render":
        assert flags == ["--mode", "clay,normals", "--size", "256", "--json"]
        rows = []
        for mode in ("clay", "normals"):
            path = destination.with_stem(f"{destination.stem}-{mode}")
            if mode != "normals" or kind != "bad-output":
                path.write_bytes(b"\x89PNG\r\n\x1a\npreview")
            rows.append({"mode": mode, "path": str(path), "coverage": {
                "covered_pixel_count": 7 if mode == "clay" else 9,
                "backfacing_pixel_count": 3, "skipped_degenerate_triangles": 1,
            }})
        print(json.dumps({"outputs": rows if kind != "bad-report" else rows[:1]}))
    else:
        if operation == "convert":
            assert flags[0] == "--target" and flags[1] in {"bevy", "unity", "web"}
        assert destination.suffix == ".glb"
        destination.write_bytes(b"glTF" if kind == "bad-output" else glb())
        print(json.dumps({"output": str(destination)}))
    sys.exit()

if operation == "inspect" and source.parent == Path.cwd() and source.suffix == ".glb":
    assert set(flags) == {"--json", "--strict"} and not outputs
    payload = source.read_bytes()
    counts = dict(meshes=2, triangles=2, vertices=6, skins=1, animations=1, materials=1)
    fields = json.loads(payload[20:])
    if "scenes" in fields:
        counts = dict.fromkeys(counts, 0)
    elif fields.get("test_case") == "thin-output" and source.stem == "strict":
        counts.update(meshes=1, triangles=1, skins=0, animations=0, materials=0)
    elif fields.get("test_case") == "rejected-output":
        sys.exit("error: import " + str(source) + ": GLB reimport rejected")
    else:
        assert fields["mode"] == source.stem
    print(json.dumps({"format": "gltf", "counts": counts, "diagnostics": []}))
    sys.exit()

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
        format_id = source.suffix.lower().removeprefix(".")
        if format_id == "xml":
            format_id = "mjcf"
        elif format_id not in {"bvh", "urdf", "mjcf"}:
            format_id = "gltf"
        features = {"skins": [{"kind": "skin", "id": 0}]}
        if source.stem == "mode-count" and strict:
            features["skins"] = []
        if source.stem == "many-labels":
            features.update({f"a{i:02}": [{"kind": "scene"}] for i in range(65)})
        print(json.dumps({
            "format": format_id,
            "counts": {"vertices": 3, "meshes": 1 if source.stem == "mode-count" and strict else 2},
            "features": features,
            "diagnostics": [{"code": "sample.notice", "message": "protected message"}],
        }))
else:
    assert operation == "convert"
    destination, = outputs
    assert destination.parent == Path.cwd() and destination.parent != source.parent
    preset = flags[flags.index("--preset") + 1]
    if source.stem == "precision" and destination.suffix == ".glb":
        assert preset in {"gpu", "none"}
    else:
        assert preset == "gpu"
    assert flags[flags.index("--loss-policy") + 1] == "lenient"
    if source.stem == "strict-convert-reject" and strict:
        sys.exit("error: import " + str(source) + ": strict conversion rejection")
    if source.stem == "recoverable" and destination.suffix == ".usdz":
        sys.exit("error: export " + str(destination) + ": test rejection")
    if source.stem == "export-panic" and destination.suffix == ".glb":
        raise SystemExit(101)
    if source.stem == "large-stderr" and destination.suffix == ".usdz":
        sys.stderr.write("x" * 1024)
    if source.stem == "precision" and destination.suffix == ".glb" and preset == "none":
        print("export: warning[gltf.position_precision]: protected export message", file=sys.stderr)
    if source.stem != "missing-output":
        mode = "strict" if strict else "lenient"
        if destination.suffix == ".glb":
            if source.stem == "empty-output":
                payload = glb(scene=0, scenes=[{}])
            else:
                payload = glb(mode=mode, test_case=source.stem)
        else:
            payload = b"PK\x03\x04" + mode.encode()
        destination.write_bytes(payload)
"""


FIDELITY_SCHEMA = "baozi-corpus-fidelity/v1"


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
        environment = patch.dict(os.environ)
        environment.start()
        self.addCleanup(environment.stop)
        os.environ.pop("BAOZI_GLTF_VALIDATOR", None)

    def asset(self, name, contents=b"fixture"):
        path = self.assets / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(contents)
        return path

    def run_harness(self, *arguments, roots=None):
        run_command = corpus.run_command

        def run_fake(command, directory, timeout, *limits):
            if command[1] in {"inspect", "convert", "lint", "render", "build"}:
                command = [sys.executable, "-B", str(self.fake), *command[1:]]
            return run_command(command, directory, timeout, *limits)

        inputs = [str(self.assets), *arguments] if roots is None else [*arguments, "--", *map(str, roots)]
        with patch.object(corpus, "run_command", side_effect=run_fake):
            with contextlib.redirect_stdout(io.StringIO()):
                status = corpus.main([
                    "--baozi", sys.executable, "--report-dir", str(self.reports), *inputs,
                ])
        report = json.loads((self.reports / "report.json").read_bytes())
        markdown = (self.reports / "report.md").read_text(encoding="utf-8")
        return status, report, markdown

    def manifest(self, *rows):
        path = self.base / "expect.json"
        path.write_text(json.dumps({"schema": FIDELITY_SCHEMA, "assets": rows}), encoding="utf-8")
        return str(path)

    def validator(self, body, filename="validator module.cjs"):
        if not shutil.which("node"):
            self.skipTest("Node.js is required for the offline validator tests")
        path = self.base / filename
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            """const fs = require('node:fs');
exports.validateBytes = async (bytes) => {
    const mode = fs.existsSync('strict.glb') ? 'strict' : 'lenient';
    if (!(bytes instanceof Uint8Array) || Buffer.from(bytes).subarray(0, 4).toString() !== 'glTF' ||
        JSON.parse(Buffer.from(bytes).subarray(20).toString()).mode !== mode) {
        throw new Error('wrong payload or working directory');
    }
""" + body + "\n};\n",
            encoding="utf-8",
        )
        return str(path)

    def assert_cli_error(self, message, *arguments, roots=None):
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr), self.assertRaises(SystemExit) as raised:
            self.run_harness(*arguments, roots=roots)
        self.assertEqual(raised.exception.code, 2)
        self.assertIn(message, stderr.getvalue())
        self.assertFalse(self.reports.exists())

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
        self.assertEqual(report.keys(), {"schema", "passed", "limits", "selection", "totals", "assets"})
        self.assertEqual(good["glb_lenient"], {"status": "ok", "exit_code": 0})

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

    def test_extended_steps_report_metrics_and_keep_legacy_results(self):
        self.asset("nested/mesh & model.obj", b"ok")
        spec = self.manifest({"path": "nested/mesh & model.obj", "format": "gltf", "steps": ["inspect_lenient"]})
        _, legacy, _ = self.run_harness("--expect", spec, "--fidelity-only")
        self.assertFalse((self.reports / "report.html").exists())
        status, report, markdown = self.run_harness("--extended", "--expect", spec, "--fidelity-only")

        self.assertEqual(status, 0)
        self.assertEqual(report["fidelity"], legacy["fidelity"])
        steps = report["assets"][0]["steps"]
        self.assertEqual({step: steps[step] for step in corpus.STEPS}, legacy["assets"][0]["steps"])
        self.assertEqual(steps["lint"], dict(status="ok", exit_code=0, errors=0, warnings=2, is_watertight=False))
        self.assertEqual(steps["render"]["coverage"], {
            "clay": dict(covered_pixel_count=7, backfacing_pixel_count=3, skipped_degenerate_triangles=1),
            "normals": dict(covered_pixel_count=9, backfacing_pixel_count=3, skipped_degenerate_triangles=1),
        })
        html_report = (self.reports / "report.html").read_text(encoding="utf-8")
        self.assertIn("nested/mesh &amp; model.obj", html_report)
        self.assertNotIn(str(self.base), html_report)
        self.assertNotIn(os.fsencode(self.base), (self.reports / "report.json").read_bytes())
        for step in ("lint", "render", "target_bevy", "target_unity", "target_web", "kitbash_part"):
            self.assertEqual(steps[step]["status"], "ok", step)
            self.assertEqual(report["extended_totals"][step]["ok"], 1)
            self.assertIn(f"| {step} | 1 |", markdown)
            self.assertIn(f"<th scope=\"row\">{step}</th><td>1</td>", html_report)

    def test_extended_structured_rejections_pass_and_keep_lint_metrics(self):
        for name in ("rejected", "lint-threshold", "precision", "external-error", "empty-bounds"):
            self.asset(f"{name}.obj", name.encode())
        status, report, _ = self.run_harness("--extended")

        self.assertEqual(status, 0)
        by_path = {row["path"]: row["steps"] for row in report["assets"]}
        for step, stage in dict(lint="audit", render="render", target_bevy="postprocess", target_unity="export",
                                target_web="import", kitbash_part="build").items():
            self.assertEqual(by_path["rejected.obj"][step], dict(status="rejected", exit_code=1, stage=stage))
        self.assertEqual(by_path["lint-threshold.obj"]["lint"], dict(
            status="rejected", exit_code=1, stage="lint", errors=1, warnings=2, is_watertight=False,
        ))
        for name in ("precision", "external-error", "empty-bounds"):
            self.assertEqual(by_path[f"{name}.obj"]["kitbash_part"], dict(status="rejected", exit_code=1, stage="build"))
        self.assertEqual(report["totals"]["rejected"], 10)

    def test_extended_runtime_errors_fail_the_gate(self):
        self.asset("runtime.obj", b"runtime-error")
        status, report, _ = self.run_harness("--extended")

        self.assertEqual(status, 1)
        steps = report["assets"][0]["steps"]
        for step in corpus.EXTENDED_STEPS:
            with self.subTest(step=step):
                self.assertEqual(steps[step]["status"], "error")
                self.assertEqual(steps[step]["exit_code"], 1)

    def test_extended_rejection_classifies_parser_and_corrupt_image_errors_without_masking_runtime_bugs(self):
        source = Path("fixtures/bad.stl")
        out = Path("out.glb")
        for op, msg, expected in (
            ("lint", b"import fixtures/bad.stl: STL contains no facets", "import"),
            ("lint", b"import fixtures/bad.stl: COLLADA: duplicate XML ID at bad.dae (bytes 10..10)", "import"),
            ("lint", b"import fixtures/bad.stl: glTF node hierarchy contains a cycle", "import"),
            ("lint", b"import fixtures/bad.stl: missing PLY vertex element", "import"),
            ("convert", b"postprocess fixtures/bad.stl: PNG: CRC error: expected 0x1 have 0x2", "postprocess"),
            ("build", b"external asset error: bad.stl: STL contains no facets (node: part)", "build"),
            # Runtime, internal, and postprocess validation bugs must stay errors (None).
            ("lint", b"import fixtures/bad.stl: could not open or read bad.stl: No such file or directory (os error 2)", None),
            ("lint", b"import fixtures/bad.stl: format ID \"stl\" is already registered", None),
            ("lint", b"import fixtures/bad.stl: the primary stream has already been taken", None),
            ("convert", b"postprocess fixtures/bad.stl: post-processing produced an invalid scene: bad index", None),
            ("convert", b"postprocess fixtures/bad.stl: PNG: I/O error: failed to fill whole buffer", None),
            ("build", b"external asset error: bad.stl: could not reserve 12 additional elements for vertices", None),
        ):
            with self.subTest(op=op, msg=msg):
                self.assertEqual(corpus.extended_rejection(op, source, out, msg), expected)

    def test_extended_import_budget_exits_are_rejections(self):
        self.asset("large.obj", b"import-budget")
        status, report, _ = self.run_harness("--extended")

        self.assertEqual(status, 0)
        steps = report["assets"][0]["steps"]
        for step in corpus.EXTENDED_STEPS:
            self.assertEqual(steps[step]["status"], "rejected", step)

    def test_kitbash_rejects_backslash_basename_before_creating_a_recipe(self):
        self.reports.mkdir()
        with patch.object(corpus, "run_extended_glb") as run_glb:
            result = corpus.run_kitbash(sys.executable, PurePosixPath(r"/assets/a\b.obj"), self.reports, (1,))

        self.assertEqual(result, {"status": "rejected", "stage": "path", "reason": "invalid_asset_basename"})
        run_glb.assert_not_called()
        self.assertFalse((self.reports / "kitbash.json").exists())

    def test_extended_html_escapes_surrogate_filenames_and_preserves_unicode(self):
        self.asset("model.obj")
        name = "模型 & \udcff.obj"
        candidate = corpus.asset_candidate

        def with_surrogate_name(*args):
            asset = candidate(*args)
            return asset._replace(name=name) if asset is not None else None

        with patch.object(corpus, "asset_candidate", side_effect=with_surrogate_name):
            status, report, _ = self.run_harness("--extended")

        self.assertEqual(status, 0)
        self.assertEqual(report["assets"][0]["path"], name)
        self.assertIn(r"模型 &amp; \udcff.obj", (self.reports / "report.html").read_text(encoding="utf-8"))

    def test_extended_panics_fail_even_with_structured_stderr(self):
        self.asset("extended-panic.obj", b"panic")
        status, report, _ = self.run_harness("--extended")

        self.assertEqual(status, 1)
        self.assertEqual(report["totals"]["panic"], 6)
        for step, counts in report["extended_totals"].items():
            self.assertEqual(counts["panic"], 1, step)
            self.assertEqual(counts["rejected"], 0, step)

    def test_extended_rejects_incomplete_reports_and_invalid_artifacts(self):
        self.asset("incomplete.obj", b"bad-report")
        self.asset("unwritten.obj", b"bad-output")
        status, report, _ = self.run_harness("--extended")

        self.assertEqual(status, 1)
        incomplete, unwritten = (row["steps"] for row in report["assets"])
        self.assertEqual(incomplete["lint"]["reason"], "invalid_lint_json")
        self.assertEqual(incomplete["render"]["reason"], "invalid_render_json")
        self.assertEqual(unwritten["render"]["reason"], "invalid_render_output")
        for step in ("target_bevy", "target_unity", "target_web", "kitbash_part"):
            self.assertEqual(unwritten[step], {"status": "error", "exit_code": 0, "reason": "invalid_export_output"})

    def test_glb_header_requires_version_length_and_nonempty_json_chunk(self):
        file = self.base / "header.glb"
        for label, version, length, chunk_length, chunk_type in (
            ("valid", 2, 24, 4, b"JSON"),
            ("version", 1, 24, 4, b"JSON"),
            ("declared length", 2, 20, 4, b"JSON"),
            ("chunk type", 2, 24, 4, b"BIN\0"),
            ("empty chunk", 2, 24, 0, b"JSON"),
            ("oversized chunk", 2, 24, 8, b"JSON"),
        ):
            with self.subTest(label=label):
                file.write_bytes(struct.pack("<4sIII4s", b"glTF", version, length, chunk_length, chunk_type) + b"{}  ")
                self.assertEqual(corpus.valid_export(file, b"glTF"), label == "valid")

    def test_extended_timeouts_and_crashes_fail(self):
        self.asset("extended-timeout.obj", b"timeout")
        if os.name == "posix":
            self.asset("extended-crash.obj", b"crash")
        status, report, _ = self.run_harness("--extended", "--timeout", "1")

        self.assertEqual(status, 1)
        self.assertEqual(report["totals"]["timeout"], 6)
        if os.name == "posix":
            self.assertEqual(report["totals"]["crash"], 6)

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
        spec = self.manifest(*[
            {"path": path, "format": "gltf", "steps": ["inspect_lenient"]}
            for path in ("local.obj", "linked.obj", "linked-dir/elsewhere.obj")
        ])
        status, report, _ = self.run_harness("--expect", spec, "--fidelity-only")
        self.assertEqual(status, 1)
        local, *missing = report["fidelity"]["assets"]
        self.assertTrue(local["passed"])
        self.assertEqual([entry["issues"] for entry in missing], [[{"reason": "missing_asset"}]] * 2)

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

    def test_future_timeout_does_not_have_to_be_the_builtin_timeout(self):
        class LegacyFutureTimeout(Exception):
            pass

        with patch.object(futures, "TimeoutError", LegacyFutureTimeout), \
                patch.object(futures.Future, "result", side_effect=LegacyFutureTimeout):
            result, _, _ = corpus.run_command([sys.executable, "-c", "pass"], self.base, 3)
        self.assertEqual(result["status"], "timeout")

    @unittest.skipUnless(os.name == "posix", "requires POSIX process groups")
    def test_pipe_readers_share_deadline_after_leader_exits(self):
        marker = self.base / "survived"
        descendant = f"import time; time.sleep(1.5); open({str(marker)!r}, 'w').close()"
        for inherited_pipe, closed_pipe in (("stdout", "stderr"), ("stderr", "stdout")):
            with self.subTest(pipe=inherited_pipe):
                source = (f"import subprocess, sys, time; "
                          f"subprocess.Popen([sys.executable, '-c', {descendant!r}], "
                          f"{closed_pipe}=subprocess.DEVNULL); time.sleep(0.85)")
                start = time.monotonic()
                result, _, _ = corpus.run_command([sys.executable, "-c", source], self.base, 1.2)
                self.assertEqual(result["status"], "timeout")
                self.assertLess(time.monotonic() - start, 1.8)
        time.sleep(0.5)
        self.assertFalse(marker.exists())

    def test_xml_header_probe_selects_only_mjcf_in_both_modes(self):
        prefix = (b'\xef\xbb\xbf<?xml version="1.0"?>\n<!-- <note/> -->\n'
                  b'<!DOCTYPE mujoco [<!ELEMENT mujoco ANY>]>\n')
        element = b'<mujoco model="scene"/>'
        self.asset("scene.XML", prefix.ljust(64 * 1024 - len(element)) + element)
        self.asset("notes.xml", b"<!-- <mujoco/> --><note><mujoco/></note>")
        self.asset("late.xml", b" " * (64 * 1024) + b"<mujoco/>")
        spec = self.manifest({"path": "scene.XML", "format": "mjcf", "steps": ["inspect_strict"]})
        for options in ((), ("--fidelity-only",)):
            with self.subTest(options=options):
                status, report, _ = self.run_harness("--expect", spec, *options)
                self.assertEqual(status, 0)
                self.assertEqual([row["path"] for row in report["assets"]], ["scene.XML"])
        for name in ("notes.xml", "late.xml"):
            self.assertIsNone(corpus.find_asset(self.assets, 1, name))

    def test_file_identity_deduplicates_only_hard_links_in_the_same_directory(self):
        original = self.asset("motion.bvh")
        oversized = self.asset("big.bvh", b"x" * 30)
        other = self.base / "links"
        other.mkdir()
        try:
            os.link(original, self.assets / "z-motion.bvh")
            os.link(original, other / original.name)
            os.link(oversized, other / oversized.name)
        except OSError as error:
            self.skipTest(f"hard links unavailable: {error}")
        expected = {"path": original.name, "format": "bvh", "steps": ["inspect_strict"]}
        spec = self.manifest(expected)
        roots = [self.assets, other, self.assets]
        status, report, _ = self.run_harness("--expect", spec, "--fidelity-only", roots=roots)
        self.assertEqual(status, 1)
        self.assertEqual(report["fidelity"]["assets"][0]["issues"],
                         [{"reason": "ambiguous_asset", "roots": [1, 2]}])
        spec = self.manifest({**expected, "root": 2})
        for options, omitted_oversized, selected_roots in (((), 2, [1, 2]), (("--fidelity-only",), 0, [2])):
            status, report, _ = self.run_harness(
                "--expect", spec, "--max-file-bytes", "16", *options, roots=roots,
            )
            self.assertEqual(status, 0)
            self.assertEqual(report["selection"]["oversized"], omitted_oversized)
            self.assertEqual([(row["root"], row["path"]) for row in report["assets"]],
                             [(root, "motion.bvh") for root in selected_roots])
            self.assertEqual(report["fidelity"]["assets"][0]["matched"], {"root": 2, "path": "motion.bvh"})

    def test_file_identity_falls_back_to_path_when_inode_is_unavailable(self):
        first = self.asset("first.obj")
        second = self.asset("second.obj")
        original_lstat = Path.lstat

        def without_inode(path):
            info = original_lstat(path)
            return SimpleNamespace(st_mode=info.st_mode, st_size=info.st_size, st_dev=info.st_dev, st_ino=0)

        with patch.object(Path, "lstat", autospec=True, side_effect=without_inode):
            selected, scope = corpus.select_assets([self.assets, first, second], 2, 100)
            self.assertEqual([asset.path for asset in selected], [first, second])
            self.assertFalse(scope["asset_limit_reached"])
            self.assertIsNone(corpus.find_asset(first, 1, second.name))
            self.assertEqual(corpus.find_asset(first, 1, first.name), selected[0])

    def test_case_insensitive_selectors_preserve_disk_spelling(self):
        actual = self.asset("Motion/MOTION.BVH")
        if not (self.assets / "motion/motion.bvh").exists():
            self.skipTest("requires a case-insensitive filesystem")
        selected, _ = corpus.select_assets([actual.parent, self.assets / "motion"], 10, 100)
        self.assertEqual([asset.path for asset in selected], [actual])
        for root, selector, spelling in ((self.assets, "motion/motion.bvh", "Motion/MOTION.BVH"),
                                         (actual, "motion.bvh", "MOTION.BVH")):
            spec = self.manifest({"path": selector, "format": "bvh", "steps": ["inspect_strict"]})
            for options in ((), ("--fidelity-only",)):
                with self.subTest(root=root, options=options):
                    status, report, _ = self.run_harness("--expect", spec, *options, roots=[root])
                    self.assertEqual(status, 0)
                    self.assertEqual(report["assets"][0]["path"], spelling)
                    self.assertEqual(report["fidelity"]["assets"][0]["matched"]["path"], spelling)

    def test_inspect_counts_and_feature_entries_require_typed_values(self):
        valid = {"format": "gltf", "counts": {"meshes": 0}, "diagnostics": [],
                 "features": {"metadata": [{"kind": "scene"}], "skins": [{"kind": "skin", "id": 0}]}}
        self.assertEqual(corpus.inspect_summary(json.dumps(valid))["counts"], {"meshes": 0})
        for invalid in (True, "0", -1, 1.5):
            with self.subTest(count=invalid), self.assertRaises(ValueError):
                corpus.inspect_summary(json.dumps(valid | {"counts": {"meshes": invalid}}))
        for invalid in (0, {}, {"kind": ""}, {"kind": 2}, {"kind": []}, {"kind": "node"},
                        {"kind": "unknown", "id": 0}, {"kind": "scene", "id": 0},
                        {"kind": "node", "id": True}, {"kind": "node", "id": -1},
                        {"kind": "node", "id": "1"}, {"kind": "node", "id": 1.0},
                        {"kind": "node", "id": 2**32}):
            with self.subTest(feature=invalid), self.assertRaises(ValueError):
                corpus.inspect_summary(json.dumps(valid | {"features": {"skins": [invalid]}}))

    def test_fidelity_requires_count_keys_even_for_zero_minimums(self):
        self.asset("model.obj")
        spec = self.manifest({"path": "model.obj", "format": "gltf", "steps": ["inspect_lenient", "glb_lenient"],
                              "counts": {"vertices": 0, "nonexistent": 0}, "output_min_variants": 0})
        status, report, _ = self.run_harness("--expect", spec)
        self.assertEqual(status, 1)
        self.assertEqual(report["fidelity"]["assets"][0]["issues"], [
            {"reason": "output_missing_count", "step": "glb_lenient", "label": "variants"},
            {"reason": "missing_count", "step": "inspect_lenient", "label": "nonexistent"},
        ])

    def test_e6_selection_accepts_bvh_urdf_and_mjcf_suffixes(self):
        self.asset("motion.BVH")
        self.asset("robot.urdf")
        self.asset("arm.MJCF")
        status, report, _ = self.run_harness()
        self.assertEqual(status, 0)
        self.assertEqual({row["path"]: row["steps"]["inspect_strict"]["format"]
                          for row in report["assets"]}, {
            "arm.MJCF": "mjcf", "motion.BVH": "bvh", "robot.urdf": "urdf",
        })

    def test_validator_env_bare_module_and_cli_relative_path(self):
        self.asset("model.obj")
        self.validator(
            "return {issues: {numErrors: 0, numWarnings: mode === 'strict' ? 2 : 1}, "
            "privateText: 'protected validator message'};",
            "node_modules/baozi-fake-validator/index.js",
        )
        relative_module = "modules/clean module.cjs"
        self.validator("return {issues: {numErrors: 0, numWarnings: 0}};", relative_module)
        self.validator("throw new Error('local file shadowed a bare package');", "baozi-fake-validator")
        os.environ["BAOZI_GLTF_VALIDATOR"] = "baozi-fake-validator"
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(self.base)
        cases = [((), (1, 2)), (("--gltf-validator", relative_module), (0, 0))]
        for options, warnings in cases:
            with self.subTest(options=options):
                status, report, markdown = self.run_harness("--require-gltf-validator", *options)
                self.assertEqual(status, 0)
                steps = report["assets"][0]["steps"]
                for mode, count in zip(corpus.MODES, warnings):
                    glb = steps[f"glb_{mode}"]
                    self.assertEqual(glb["validator_status"], "ok")
                    self.assertEqual((glb["validator_errors"], glb["validator_warnings"]), (0, count))
                    self.assertNotIn("validator_status", steps[f"usdz_{mode}"])
                self.assertNotIn("protected validator message", json.dumps(report) + markdown)

    def test_esm_validator_resolves_node_before_changing_directories(self):
        node = shutil.which("node")
        if node is None:
            self.skipTest("Node.js is required for the offline validator tests")
        self.asset("model.obj")
        module = self.base / "validator #.mjs"
        module.write_text(
            "await Promise.resolve();\n"
            "export default {async validateBytes(bytes) {\n"
            "    if (bytes.subarray(0, 4).toString() !== 'glTF') throw new Error();\n"
            "    return {issues: {numErrors: 0, numWarnings: 3}};\n"
            "}};\n", encoding="utf-8",
        )
        bin_dir = self.base / "relative-bin"
        bin_dir.mkdir()
        try:
            (bin_dir / Path(node).name).symlink_to(Path(node).resolve())
        except OSError as error:
            self.skipTest(f"symlinks unavailable: {error}")
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(self.base)
        os.environ["PATH"] = bin_dir.name
        status, report, _ = self.run_harness("--gltf-validator", module.name)
        self.assertEqual(status, 0)
        self.assertEqual(report["assets"][0]["steps"]["glb_strict"]["validator_warnings"], 3)

    def test_validator_reports_counts_or_classifies_bounded_execution_failures(self):
        self.asset("model.obj")
        cases = [
            ("console.error('protected raw log'); return {issues: {numErrors: 3, numWarnings: 1}};",
             (), "ok", (3, 1)),
            ("throw new Error('protected thrown message');", (), "error", (None, None)),
            ("process.stdout.write('protected malformed stdout'); "
             "return {issues: {numErrors: 0, numWarnings: 0}};", (), "invalid_output", (None, None)),
            ("await new Promise(resolve => setTimeout(resolve, 8000));",
             ("--timeout", "1"), "timeout", (None, None)),
            ("process.stdout.write('protected stdout'.repeat(1024));",
             ("--max-stdout-bytes", "512"), "output_limit", (None, None)),
            ("process.stderr.write('protected stderr'.repeat(1024));",
             ("--max-stderr-bytes", "64"), "output_limit", (None, None)),
        ]
        for body, options, execution, counts in cases:
            with self.subTest(execution=execution, options=options):
                module = self.validator(body)
                status, report, markdown = self.run_harness("--gltf-validator", module, *options)
                self.assertEqual(status, 1)
                self.assertEqual(report["totals"]["error"], 2)
                self.assertEqual(report["totals"]["timeout"], 0)
                steps = report["assets"][0]["steps"]
                for mode in corpus.MODES:
                    glb = steps[f"glb_{mode}"]
                    self.assertEqual((glb["status"], glb["reason"]), ("error", "gltf_validator_errors"))
                    self.assertEqual(glb["validator_status"], execution)
                    self.assertEqual((glb["validator_errors"], glb["validator_warnings"]), counts)
                    self.assertEqual(steps[f"usdz_{mode}"]["status"], "ok")
                self.assertNotIn("protected", json.dumps(report) + markdown)
                self.assertNotIn(str(self.base), json.dumps(report) + markdown)

    def test_require_validator_rejects_missing_configuration_before_baozi_lookup(self):
        self.assert_cli_error("BAOZI_GLTF_VALIDATOR", "--require-gltf-validator", "--baozi", "absent-baozi")

    def test_configured_validator_does_not_run_for_invalid_export(self):
        self.asset("missing-output.obj")
        status, report, _ = self.run_harness("--gltf-validator", "no-such-validator")
        self.assertEqual(status, 1)
        for mode in corpus.MODES:
            step = report["assets"][0]["steps"][f"glb_{mode}"]
            self.assertEqual(step["reason"], "invalid_export_output")
            self.assertNotIn("validator_status", step)

    def test_missing_configured_validator_fails_successful_exports(self):
        self.asset("model.obj")
        module = str(self.base / "missing-validator.cjs")
        status, report, _ = self.run_harness("--gltf-validator", module, "--require-gltf-validator")
        self.assertEqual(status, 1)
        for mode in corpus.MODES:
            step = report["assets"][0]["steps"][f"glb_{mode}"]
            self.assertEqual((step["status"], step["reason"]), ("error", "gltf_validator_errors"))
            self.assertIsNone(step["validator_errors"])
            self.assertIsNone(step["validator_warnings"])

    def test_fidelity_checks_required_steps_diagnostics_and_glb_validation(self):
        self.asset("precision.obj")
        spec = self.manifest({
            "path": "precision.obj", "format": "gltf", "steps": ["inspect_lenient", "glb_lenient", "glb_strict"],
            "counts": {"meshes": 2}, "features": ["skins"],
            "diagnostics": {"inspect_lenient": ["sample.notice"], "glb_lenient": ["gltf.position_precision"]},
            "validate_glb": True, "glb_preset": "none",
        })
        status, report, _ = self.run_harness("--expect", spec)
        self.assertEqual(status, 1)
        self.assertEqual([(issue["reason"], issue["step"]) for issue in report["fidelity"]["assets"][0]["issues"]],
                         [("glb_validation_required", "glb_lenient"), ("glb_validation_required", "glb_strict")])
        validator = self.validator("return {issues: {numErrors: 0, numWarnings: 1}};")
        status, report, markdown = self.run_harness("--expect", spec, "--gltf-validator", validator)
        self.assertEqual(status, 0)
        self.assertTrue(report["fidelity"]["passed"])
        self.assertTrue(report["fidelity"]["assets"][0]["passed"])
        self.assertIn("Fidelity **PASS**", markdown)
        self.assertNotIn("protected export message", json.dumps(report) + markdown)

    def test_fidelity_rejects_well_formed_empty_glb_without_explicit_minimums(self):
        self.asset("empty-output.obj")
        spec = self.manifest({"path": "empty-output.obj", "format": "gltf",
                              "steps": ["glb_lenient", "glb_strict"]})
        status, report, _ = self.run_harness("--expect", spec)
        self.assertEqual(status, 1)
        self.assertEqual(report["fidelity"]["assets"][0]["issues"],
                         [{"reason": "empty_glb", "step": f"glb_{mode}"} for mode in corpus.MODES])
        for mode in corpus.MODES:
            step = report["assets"][0]["steps"][f"glb_{mode}"]
            self.assertEqual(step["status"], "ok")
            self.assertEqual(step["output_inspect"]["status"], "ok")
            self.assertEqual(step["output_inspect"]["counts"]["triangles"], 0)

    def test_fidelity_compares_output_minimums_in_each_required_glb_mode(self):
        self.asset("thin-output.obj")
        minimums = dict(meshes=2, triangles=2, skins=1, animations=1, materials=1)
        actual = dict(meshes=1, triangles=1, skins=0, animations=0, materials=0)
        spec = self.manifest({"path": "thin-output.obj", "format": "gltf",
                              "steps": ["glb_lenient", "glb_strict"],
                              **{f"output_min_{label}": count for label, count in minimums.items()}})
        status, report, markdown = self.run_harness("--expect", spec)
        self.assertEqual(status, 1)
        issues = report["fidelity"]["assets"][0]["issues"]
        self.assertEqual({issue["label"] for issue in issues}, set(minimums))
        for issue in issues:
            self.assertEqual((issue["reason"], issue["step"]), ("output_count_below_minimum", "glb_strict"))
            self.assertEqual(issue["expected"], minimums[issue["label"]])
            self.assertEqual(issue["actual"], actual[issue["label"]])
        self.assertIn("output_count_below_minimum (glb_strict", markdown)

    def test_fidelity_fails_when_required_glb_cannot_be_strictly_reimported(self):
        self.asset("rejected-output.obj")
        spec = self.manifest({"path": "rejected-output.obj", "format": "gltf", "steps": ["glb_lenient"]})
        status, report, _ = self.run_harness("--expect", spec)
        self.assertEqual(status, 1)
        self.assertEqual(report["fidelity"]["assets"][0]["issues"], [
            {"reason": "output_inspect_status", "step": "glb_lenient", "expected": "ok", "actual": "rejected"},
        ])
        steps = report["assets"][0]["steps"]
        self.assertEqual(steps["glb_lenient"]["output_inspect"]["status"], "rejected")
        self.assertNotIn("output_inspect", steps["glb_strict"])

    def test_fidelity_precision_diagnostics_require_the_matched_glb_preset_override(self):
        self.asset("precision.ply")
        other = self.base / "other"
        other.mkdir()
        (other / "precision.ply").write_bytes(b"fixture")
        expected = {
            "root": 2, "path": "precision.ply", "format": "gltf",
            "steps": ["inspect_lenient", "glb_lenient", "glb_strict"],
            "diagnostics": {"glb_lenient": ["gltf.position_precision"], "glb_strict": ["gltf.position_precision"]},
        }
        roots = [self.assets, other]
        status, report, _ = self.run_harness("--expect", self.manifest(expected), roots=roots)
        self.assertEqual(status, 1)
        self.assertEqual([issue["reason"] for issue in report["fidelity"]["assets"][0]["issues"]],
                         ["missing_diagnostic", "missing_diagnostic"])
        status, report, markdown = self.run_harness(
            "--expect", self.manifest({**expected, "glb_preset": "none"}), roots=roots,
        )
        self.assertEqual(status, 0)
        default, override = [asset["steps"] for asset in report["assets"]]
        for mode in corpus.MODES:
            self.assertNotIn("preset", default[f"glb_{mode}"])
            self.assertNotIn("diagnostics", default[f"glb_{mode}"])
            self.assertEqual(override[f"glb_{mode}"]["preset"], "none")
            self.assertEqual(override[f"glb_{mode}"]["diagnostics"], {"gltf.position_precision": 1})
            self.assertNotIn("preset", override[f"usdz_{mode}"])
        self.assertIn("preset none", markdown)

    def test_fidelity_fails_every_selected_mode_and_preserves_bounded_summaries(self):
        self.asset("mode-count.obj")
        self.asset("many-labels.obj")
        self.asset("recoverable.dae")
        spec = self.manifest(
            {"path": "mode-count.obj", "format": "gltf", "steps": ["inspect_lenient", "inspect_strict", "glb_lenient"],
             "counts": {"meshes": 2}, "features": ["skins"], "diagnostics": {"glb_lenient": ["missing.code"]}},
            {"path": "many-labels.obj", "format": "gltf", "steps": ["inspect_lenient"], "features": ["skins"]},
            {"path": "recoverable.dae", "format": "dae", "steps": ["glb_lenient", "inspect_strict"]},
            {"path": "missing|`<asset>\n.obj", "format": "gltf", "steps": ["inspect_lenient"]},
        )
        status, report, markdown = self.run_harness("--expect", spec)
        self.assertEqual(status, 1)
        fidelity = report["fidelity"]
        self.assertFalse(fidelity["passed"])
        mismatch, many_labels, rejection, missing = fidelity["assets"]
        self.assertEqual({(issue["reason"], issue["step"]) for issue in mismatch["issues"]}, {
            ("count_below_minimum", "inspect_strict"), ("missing_feature", "inspect_strict"),
            ("missing_diagnostic", "glb_lenient"),
        })
        self.assertTrue(many_labels["passed"])
        self.assertNotIn("skins", report["assets"][0]["steps"]["inspect_lenient"]["features"])
        self.assertEqual(rejection["issues"][0]["reason"], "step_status")
        self.assertEqual(rejection["issues"][0]["actual"], "rejected")
        self.assertEqual(missing["issues"][0]["reason"], "missing_asset")
        self.assertIn("Fidelity **FAIL**", markdown)
        self.assertIn(r"missing&#124;&#96;&lt;asset&gt;\n.obj", markdown)

    def test_fidelity_export_only_uses_required_conversion_modes_for_inspection(self):
        self.asset("mode-count.obj")
        spec = self.manifest({"path": "mode-count.obj", "format": "obj", "steps": ["glb_strict"],
                              "counts": {"meshes": 2}})
        status, report, _ = self.run_harness("--expect", spec)
        self.assertEqual(status, 1)
        self.assertEqual({(issue["reason"], issue["step"]) for issue in report["fidelity"]["assets"][0]["issues"]}, {
            ("format_mismatch", "inspect_strict"), ("count_below_minimum", "inspect_strict"),
        })

    def test_fidelity_only_targets_five_operands_before_asset_limit(self):
        self.asset("panic.obj")
        motion = self.asset("nested/motion.bvh")
        roots = [self.assets, *(self.base / f"root-{number}" for number in (2, 3, 4)), motion]
        for root in roots[1:4]:
            root.mkdir()
        (roots[2] / "robot.urdf").write_bytes(b"fixture")
        (roots[3] / "arm.mjcf").write_bytes(b"fixture")
        spec = self.manifest(
            {"root": 5, "path": "motion.bvh", "format": "bvh", "steps": ["inspect_strict"]},
            {"root": 3, "path": "robot.urdf", "format": "urdf", "steps": ["inspect_lenient"]},
            {"path": "arm.mjcf", "format": "mjcf", "steps": ["inspect_lenient"]},
        )
        with patch.object(corpus, "candidates", side_effect=AssertionError("walked unrelated assets")):
            status, report, _ = self.run_harness("--expect", spec, "--fidelity-only", "--max-assets", "3", roots=roots)
            self.assertEqual(status, 0)
            self.assertEqual(report["selection"], {"roots": 5, "oversized": 0, "asset_limit_reached": False})
            self.assertEqual([(row["root"], row["path"]) for row in report["assets"]],
                             [(3, "robot.urdf"), (4, "arm.mjcf"), (5, "motion.bvh")])
            status, report, _ = self.run_harness("--expect", spec, "--fidelity-only", "--max-assets", "2", roots=roots)
            self.assertEqual(status, 1)
            self.assertTrue(report["selection"]["asset_limit_reached"])
            self.assertEqual(report["fidelity"]["assets"][0]["issues"][0]["reason"], "asset_limit_reached")

    def test_fidelity_reports_ambiguous_duplicate_oversized_and_truncated_rows(self):
        self.asset("a.obj")
        self.asset("large.obj", b"x" * 65)
        self.asset("last.obj")
        self.asset("same.obj")
        other = self.base / "second"
        other.mkdir()
        (other / "same.obj").write_bytes(b"fixture")
        spec = self.manifest(*[
            {**selector, "format": "gltf", "steps": ["inspect_lenient"]}
            for selector in ({"path": "a.obj"}, {"root": 1, "path": "a.obj"}, {"path": "large.obj"},
                             {"path": "last.obj"}, {"path": "same.obj"})
        ])
        for options in ((), ("--fidelity-only",)):
            with self.subTest(options=options):
                status, report, _ = self.run_harness(
                    "--expect", spec, "--max-file-bytes", "64", "--max-assets", "1", *options,
                    roots=[self.assets, other],
                )
                self.assertEqual(status, 1)
                self.assertEqual([row["issues"][0]["reason"] for row in report["fidelity"]["assets"]], [
                    "duplicate_asset", "duplicate_asset", "oversized_asset", "asset_limit_reached", "ambiguous_asset",
                ])

    def test_invalid_fidelity_manifest_and_fidelity_only_flag_are_usage_errors(self):
        self.assert_cli_error("--expect", "--fidelity-only")
        valid = {"path": "model.obj", "format": "gltf", "steps": ["inspect_lenient"]}
        cases = [
            ((), "assets"), ((valid, valid), "duplicate selector"),
            (({**valid, "extra": 1},), "fields"),
            (({**valid, "path": "../model.obj"},), "relative path"),
            (({**valid, "path": "C:/model.obj"},), "relative path"),
            (({**valid, "root": True},), "root"), (({**valid, "root": 2},), "root"),
            (({**valid, "steps": ["unknown"]},), "steps"),
            (({**valid, "counts": {"meshes": True}},), "counts"),
            (({**valid, "output_min_triangles": 1},), "output minimums require a GLB step"),
            (({**valid, "steps": ["glb_lenient"], "output_min_meshes": True},), "output_min_meshes"),
            (({**valid, "steps": ["glb_lenient"], "output_min_triangles": -1},), "output_min_triangles"),
            (({**valid, "steps": ["glb_lenient"], "output_min_skin": 1},), "fields"),
            (({**valid, "diagnostics": {"usdz_strict": ["sample.notice"]}},), "diagnostics"),
            (({**valid, "validate_glb": True},), "inspect and GLB"),
            (({**valid, "steps": ["glb_lenient"], "validate_glb": True},), "inspect and GLB"),
            (({**valid, "glb_preset": "fast"},), "glb_preset"),
        ]
        for rows, message in cases:
            with self.subTest(rows=rows):
                self.assert_cli_error(message, "--expect", self.manifest(*rows))

    def test_manifest_checks_filesystem_encoding(self):
        path = self.manifest({"path": "model.obj", "format": "gltf", "steps": ["inspect_strict"]})
        failure = UnicodeEncodeError("test", "model.obj", 0, 1, "unencodable filename")
        with patch.object(corpus.os, "fsencode", side_effect=failure), self.assertRaisesRegex(ValueError, "filesystem encoding"):
            corpus.load_expectations(Path(path), 1)

    def test_manifest_rejects_duplicate_json_keys(self):
        spec = self.base / "duplicate.json"
        spec.write_text(
            '{"schema":"baozi-corpus-fidelity/v1","assets":[{"path":"a.obj","format":"gltf",'
            '"steps":["inspect_lenient"],"counts":{"vertices":1,"vertices":2}}]}', encoding="utf-8",
        )
        self.assert_cli_error("duplicate JSON key", "--expect", str(spec))

    def test_unusable_manifest_path_is_a_miss(self):
        self.asset("model.obj")
        spec = self.manifest(*[
            {"path": name, "format": "gltf", "steps": ["inspect_lenient"]}
            for name in ("a" * 5000 + ".obj", "model.obj")
        ])
        status, report, _ = self.run_harness("--expect", spec, "--fidelity-only")
        self.assertEqual(status, 1)
        missing, found = report["fidelity"]["assets"]
        self.assertEqual(missing["issues"], [{"reason": "missing_asset"}])
        self.assertTrue(found["passed"])

    @unittest.skipUnless(os.name == "posix", "requires /dev/null")
    def test_nonregular_roots_are_usage_errors_in_both_modes(self):
        spec = self.manifest({"path": "model.obj", "format": "gltf", "steps": ["inspect_lenient"]})
        for options in ((), ("--fidelity-only",)):
            with self.subTest(options=options):
                self.assert_cli_error("not a regular file or directory", "--expect", spec, *options,
                                      roots=[self.assets, "/dev/null"])


if __name__ == "__main__":
    unittest.main()
