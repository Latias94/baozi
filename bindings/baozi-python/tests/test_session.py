"""Exercise session requests and store operations through the Python binding."""

import base64
import errno
import hashlib
import json
import math
import os
import struct
import tempfile
import threading
import time
import tracemalloc
import unittest
from collections import UserDict
from collections.abc import Mapping
from concurrent.futures import Future
from pathlib import Path

from baozi3d import (
    BaoziCancelledError,
    BaoziInvalidInputError,
    BaoziLimitExceededError,
    BaoziSessionError,
    CancellationToken,
    Session,
    load_bytes,
    model,
)


STATUS = '{"tool":"history","action":"status"}'
READ_STATUS = {"tool": "history", "action": "status"}
TRIANGLE = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n"


def expected_head(head):
    return {"exact": {key: head[key] for key in ("store_instance_id", "commit_seq", "recipe_rev")}}


def edit(request_id, *ops, expected="force_latest", **options):
    return {"tool": "edit", "request_id": request_id, "expected_head": expected, "ops": ops, **options}


def replace_recipe(defs=None, roots=()):
    return {"op": "replace_recipe", "recipe": {"schema_version": 1, "defs": defs or {}, "roots": roots}}


def history(action, request_id, **fields):
    return {"tool": "history", "action": action, "request_id": request_id,
            "expected_head": "force_latest", **fields}


def external_triangle():
    return replace_recipe({"mesh": {"op": "external_part", "logical_ref": "triangle.obj"}}, [{"source": "mesh"}])


def try_exclusive_lock(file):
    # Lock the same file region as the native store and let close release it.
    try:
        if os.name == "nt":
            import msvcrt

            msvcrt.locking(file.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(file.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError as error:
        if error.errno not in (errno.EACCES, errno.EAGAIN):
            raise
        return False
    return True


class SessionTests(unittest.TestCase):
    def test_in_memory_and_read_only(self):
        session = Session.in_memory()
        initial = session.head()
        self.assertRegex(initial.pop("store_instance_id"), r"^[0-9a-f]{64}$")
        self.assertEqual(initial, {"commit_seq": 0, "recipe_rev": None, "commit_id": None})
        receipt_json = session.execute_json(STATUS)
        self.assertNotIn("\n", receipt_json)
        self.assertNotIn(": ", receipt_json)
        self.assertEqual(session.execute(UserDict(READ_STATUS)), json.loads(receipt_json))

        request = edit("write", replace_recipe())
        with self.assertRaises(BaoziSessionError) as denied:
            session.execute(request, read_only=True)
        self.assertEqual(denied.exception.code, "session.read_only")
        self.assertTrue(session.execute(request)["committed"])

        reader = Session.in_memory(read_only=True)
        self.assertEqual(reader.execute(STATUS)["head"]["commit_seq"], 0)
        with self.assertRaises(BaoziSessionError) as denied:
            reader.execute(request, read_only=False)
        self.assertEqual(denied.exception.code, "session.read_only")

    def test_persistent_lifecycle_gc_and_recovery(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory).resolve() / "session"
            session = Session.init(path)
            with self.assertRaises(BaoziInvalidInputError) as exists:
                Session.init(str(path))
            self.assertEqual(exists.exception.code, "session.invalid_request")

            request = edit("base", replace_recipe())
            applied = session.execute(request)
            self.assertTrue(applied["committed"], applied["gate_failures"])
            head = session.head()
            self.assertEqual(head["commit_id"], applied["head"]["head_commit"])
            self.assertRegex(head["commit_id"], r"^[0-9a-f]{64}$")
            reopened = Session.open(str(path))
            reader = Session.open(path, read_only=True)
            self.assertEqual(reopened.head(), head)
            self.assertEqual(reader.head(), head)
            self.assertEqual(reader.execute(READ_STATUS)["head"], applied["head"])
            for operation in (lambda: reader.execute(request, read_only=False), reader.gc, reader.recover):
                with self.assertRaises(BaoziSessionError) as denied:
                    operation()
                self.assertEqual(denied.exception.code, "session.read_only")

            stale_file = path / "tmp" / "abandoned"
            stale_file.write_bytes(b"discard")
            self.assertEqual(reopened.gc()["removed_temps"], 1)
            self.assertFalse(stale_file.exists())
            self.assertFalse(reopened.recover()["recreated"])
            recovered = reopened.recover(recreate=True)
            self.assertTrue(recovered["recreated"])
            self.assertNotEqual(recovered["head"]["store_instance_id"], head["store_instance_id"])
            self.assertEqual(recovered["head"]["recipe_rev"], head["recipe_rev"])
            self.assertEqual(session.head(), reopened.head())
            with self.assertRaises(BaoziSessionError) as stale:
                reopened.execute(edit("stale", replace_recipe(), expected=expected_head(head)))
            self.assertEqual(stale.exception.code, "session.store_instance_mismatch")
            self.assertFalse(reopened.execute(request)["replayed"])

            (path / "FORMAT").write_text("corrupt", encoding="utf-8")
            with self.assertRaises(BaoziSessionError) as corrupt:
                Session.open(path)
            self.assertEqual(corrupt.exception.code, "session.store_corrupted")

    def test_describe_exposes_registry_schemas_and_examples(self):
        registry = Session.describe()
        self.assertEqual(set(registry), {"tools", "edit_ops", "node_ops", "topics"})
        self.assertEqual({tool["name"] for tool in registry["tools"]}, {"edit", "history", "query", "build"})
        self.assertIn("replace_recipe", {op["name"] for op in registry["edit_ops"]})
        for name, fields in [("box", {"size": "length_meters"}), ("subdivide", {"levels": "count"})]:
            with self.subTest(name=name):
                filtered = Session.describe(name)
                self.assertEqual(filtered["tools"], [])
                self.assertEqual(filtered["edit_ops"], [])
                (op,) = filtered["node_ops"]
                self.assertIn(op, registry["node_ops"])
                self.assertEqual(op["name"], name)
                self.assertEqual(op["example"]["op"], name)
                for path, dimension in fields.items():
                    self.assertIn(path, op["schema"]["required"])
                    self.assertIn((path, dimension), {(field["path"], field["dimension"]) for field in op["fields"]})
        with self.assertRaises(BaoziSessionError) as missing:
            Session.describe("no_such_op")
        self.assertEqual(missing.exception.code, "session.not_found")

    def test_raw_json_keeps_duplicate_keys_and_decimal_lexemes(self):
        session = Session.in_memory()
        initial = session.head()
        with self.assertRaises(BaoziInvalidInputError) as duplicate:
            session.execute_json('{"tool":"history","tool":"history","action":"status"}')
        self.assertEqual(duplicate.exception.code, "session.invalid_request")

        prefix = ('{"tool":"edit","request_id":"raw","expected_head":"force_latest",'
                  '"ops":[{"op":"replace_recipe","recipe":')
        duplicate_recipe = prefix + '{"schema_version":1,"schema_version":1}}]}'
        for execute in (lambda text: json.loads(session.execute_json(text)), session.execute):
            rejected = execute(duplicate_recipe)
            self.assertFalse(rejected["committed"])
            self.assertEqual(rejected["gate_failures"][0]["code"], "invalid_recipe")
            self.assertEqual(session.head(), initial)

        source = (prefix + '{"schema_version":1,"defs":{"body":{"op":"box","size":[0.9007199254740993,1,1]}},'
                  '"roots":[{"source":"body"}]}}]}')
        applied = json.loads(session.execute_json(source))
        self.assertTrue(applied["committed"], applied["gate_failures"])
        revision = session.execute({"tool": "query", "action": "inspect"})["data"]["revision"]
        self.assertIn("0.9007199254740993", revision["recipe_canonical_json"])
        self.assertTrue(session.execute(source)["replayed"])
        with self.assertRaises(BaoziSessionError) as conflict:
            session.execute(source.replace("0.9007199254740993", "0.90071992547409930"))
        self.assertEqual(conflict.exception.code, "session.idempotency_conflict")

    def test_batch_history_cas_and_idempotency(self):
        session = Session.in_memory()
        initial = session.head()
        first = edit("first", replace_recipe({"body": {"op": "box", "size": [1, 1, 1]}}, [{"source": "body"}]),
                     {"op": "patch_def_field", "name": "body", "path": "/size/0", "value": 2},
                     {"op": "set_name", "name": "First"}, expected=expected_head(initial))
        a = session.execute(first)
        self.assertTrue(a["committed"], a["gate_failures"])
        self.assertEqual(a["head"]["commit_seq"], 1)
        recipe = session.execute({"tool": "query", "action": "inspect"})["data"]["recipe"]
        self.assertEqual(recipe["name"], "First")
        self.assertEqual(recipe["defs"]["body"]["size"], [2, 1, 1])

        stale = dict(first, request_id="stale")
        with self.assertRaises(BaoziSessionError) as conflict:
            session.execute(stale)
        self.assertEqual(conflict.exception.code, "session.head_conflict")
        self.assertIsNone(conflict.exception.original_commit_seq)
        self.assertIsNone(conflict.exception.original_commit_id)
        checkpoint = session.execute(history("checkpoint_create", "checkpoint", name="first"))
        self.assertTrue(checkpoint["committed"])
        self.assertEqual(checkpoint["head"]["recipe_rev"], a["head"]["recipe_rev"])
        replay = session.execute(first)
        self.assertTrue(replay["replayed"])
        self.assertEqual(replay["head"], a["head"])
        self.assertEqual(replay["current_head"], checkpoint["head"])
        with self.assertRaises(BaoziSessionError) as conflict:
            session.execute(dict(first, ops=[{"op": "set_name", "name": "Changed intent"}]))
        self.assertEqual(conflict.exception.code, "session.idempotency_conflict")

        b = session.execute(edit("second", {"op": "set_name", "name": "Second"}))
        c = session.execute(edit("third", {"op": "set_name", "name": "Third"}))
        self.assertTrue(b["committed"] and c["committed"])
        for seq, prior in enumerate((b["head"], a["head"], initial), start=5):
            undo = session.execute(history("undo", f"undo-{seq}"))
            self.assertTrue(undo["committed"], undo["gate_failures"])
            self.assertEqual(undo["head"]["commit_seq"], seq)
            self.assertEqual(undo["head"]["recipe_rev"], prior["recipe_rev"])

        # The recipe is empty again, but the stale genesis baseline still fails CAS.
        with self.assertRaises(BaoziSessionError) as conflict:
            session.execute(stale)
        self.assertEqual(conflict.exception.code, "session.head_conflict")
        restored = session.execute(history("rollback", "restore", target={"checkpoint": "first"}))
        self.assertTrue(restored["committed"], restored["gate_failures"])
        self.assertEqual(restored["head"]["recipe_rev"], a["head"]["recipe_rev"])
        self.assertEqual(restored["head"]["commit_seq"], 8)

    def test_contact_gate_keeps_head_and_witnesses(self):
        session = Session.in_memory()
        contact = {"enabled": True, "fail_on_unknown": False}

        def place(request_id, x, **config):
            return session.execute(edit(
                request_id,
                replace_recipe({"box": {"op": "box", "size": [1, 1, 1]}}, [
                    {"source": "box", "name": "a"},
                    {"source": "box", "name": "b", "transform": {"translate": [x, 0.2, 0.1]}},
                ]),
                verify={"contact_config": {**contact, **config}},
            ))

        near = place("near", 1.002)
        self.assertTrue(near["committed"], near["gate_failures"])
        baseline = session.head()
        rejected = place("overlap", 0.8)
        self.assertFalse(rejected["committed"])
        self.assertEqual(rejected["head"], near["head"])
        self.assertEqual(session.head(), baseline)
        (gate,) = [failure for failure in rejected["gate_failures"] if failure["code"] == "contact.intersecting"]
        (finding,) = [item for item in rejected["changed_findings"] if item["code"] == "contact.intersecting"]
        for key in ("witness_a", "witness_b"):
            self.assertEqual(len(gate[key]), 3)
            self.assertTrue(all(math.isfinite(axis) for axis in gate[key]))
            self.assertEqual(gate[key], finding[key])

        incomplete = place("incomplete", 0.8, max_candidate_pairs=0)
        self.assertFalse(incomplete["committed"])
        self.assertFalse(incomplete["finding_set_complete"])
        self.assertIn("contact.budget_incomplete", {failure["code"] for failure in incomplete["gate_failures"]})
        self.assertEqual(session.head(), baseline)

    def test_inline_asset_and_chunked_artifact(self):
        session = Session.in_memory()
        receipt = session.execute(edit(
            "inline", external_triangle(), asset_ingest={"files": {"triangle.obj": list(TRIANGLE)}},
            verify={"strict": False},
            outputs={"exports": [{"filename": "triangle.glb"}]},
        ))
        self.assertTrue(receipt["committed"], receipt["gate_failures"])
        summary = session.execute({"tool": "query", "action": "summary"})
        self.assertEqual(summary["data"]["locked_file_count"], 1)
        (artifact,) = receipt["artifacts"]
        read = {"tool": "query", "action": "read_artifact", "store_instance_id": artifact["store_instance_id"],
                "artifact_id": artifact["artifact_id"]}
        first = session.execute(dict(read, offset=0, max_bytes=7))["artifact_chunk"]
        rest = session.execute(dict(read, offset=7, max_bytes=artifact["byte_len"]))["artifact_chunk"]
        self.assertFalse(first["eof"])
        self.assertTrue(rest["eof"])
        start = base64.b64decode(first["data_base64"])
        data = start + base64.b64decode(rest["data_base64"])
        self.assertEqual(len(start), 7)
        self.assertTrue(start.startswith(b"glTF"))
        self.assertEqual(len(data), first["total_bytes"])
        self.assertEqual(hashlib.sha256(data).hexdigest(), artifact["sha256"])
        self.assertEqual(rest["sha256"], artifact["sha256"])

    def test_import_policy_selects_the_gltf_strict_preset(self):
        seed = Path(__file__).resolve().parents[3] / "fuzz/corpus/gltf_import/triangle_data_uri.gltf"
        document = json.loads(seed.read_bytes())
        document["accessors"][0].update(min=[0, 0, 0], max=[1, 1, 0])
        document["nodes"][0]["rotation"] = [0.0, 0.0, 0.0, 0.994]
        name = "near-unit.gltf"
        session = Session.in_memory()

        def apply(preset, strict=True):
            return session.execute(edit(
                preset, replace_recipe({"mesh": {"op": "external_part", "logical_ref": name}}, [{"source": "mesh"}]),
                asset_ingest={"files": {name: list(json.dumps(document).encode())}},
                import_policy={"strict": strict, "gltf_strict_preset": preset}, verify={"strict": False},
            ))

        accepted = apply("khronos_validator")
        self.assertTrue(accepted["committed"], accepted["gate_failures"])
        revision = session.execute({"tool": "query", "action": "inspect"})["data"]["revision"]
        self.assertEqual(revision["import_policy"]["gltf_strict_preset"], "khronos_validator")
        baseline = session.head()
        exact = apply("exact")
        self.assertFalse(exact["committed"])
        (failure,) = exact["gate_failures"]
        self.assertEqual(failure["code"], "compile_failed")
        self.assertIn("unit quaternion", failure["message"])
        with self.assertRaisesRegex(BaoziInvalidInputError, "gltf_strict_preset requires strict imports"):
            apply("exact", strict=False)
        self.assertEqual(session.head(), baseline)

    def test_cleanup_receipt_bzi_checkout_and_per_export_compression(self):
        session = Session.in_memory()
        recipe = replace_recipe({
            "mesh": {"op": "external_part", "logical_ref": "triangle.obj"},
            "cleaned": {"op": "condition_external", "source": "mesh", "steps": [
                {"step": "fix_infacing_normals"}, {"step": "recompute_normals"},
            ]},
        }, [{"source": "cleaned"}])
        receipt = session.execute(edit(
            "clean-and-export", recipe, asset_ingest={"files": {"triangle.obj": list(TRIANGLE)}},
            verify={"strict": False},
            outputs={
                "checkout_recipe": {"filename": "recipe.bzi", "format": "bzi"},
                "delivery": {"compress": "meshopt"},
                "exports": [{"filename": "plain.glb", "compress": "none"},
                            {"filename": "packed.glb", "compress": "meshopt"}],
            },
        ))
        self.assertTrue(receipt["committed"], receipt["gate_failures"])
        (report,) = receipt["data"]["cleanup"]
        self.assertEqual((report["def_name"], report["logical_ref"]), ("cleaned", "triangle.obj"))
        skipped, recomputed = report["steps"]
        self.assertEqual((skipped["status"], recomputed["status"]), ("skipped", "applied"))
        self.assertEqual((recomputed["triangles_before"], recomputed["triangles_after"]), (1, 1))
        (warning,) = skipped["diagnostics"]
        self.assertEqual(warning["code"], "fix_normals.skipped_open_shell")
        self.assertEqual(warning["source_mesh"], 0)

        artifacts = {artifact["filename"]: artifact for artifact in receipt["artifacts"]}

        def read_artifact(name):
            artifact = artifacts[name]
            chunk = session.execute({
                "tool": "query", "action": "read_artifact", "store_instance_id": artifact["store_instance_id"],
                "artifact_id": artifact["artifact_id"], "max_bytes": artifact["byte_len"],
            })["artifact_chunk"]
            self.assertTrue(chunk["eof"])
            return base64.b64decode(chunk["data_base64"])

        checkout = read_artifact("recipe.bzi").decode()
        self.assertTrue(checkout.startswith("bzi 1\n"))
        revision = session.execute({"tool": "query", "action": "inspect"})["data"]["revision"]
        self.assertEqual(model.parse_bzi_to_recipe_json(checkout), revision["recipe_canonical_json"])

        for filename, compressed in [("plain.glb", False), ("packed.glb", True)]:
            with self.subTest(filename=filename):
                data = read_artifact(filename)
                self.assertEqual(data[:4], b"glTF")
                length = struct.unpack_from("<I", data, 12)[0]
                document = json.loads(data[20:20 + length])
                self.assertEqual("EXT_meshopt_compression" in document.get("extensionsUsed", []), compressed)
                scene = load_bytes(filename, data, mode="strict").scene
                self.assertEqual(scene.quality().triangle_count, 1)

    def test_host_roots_are_forwarded_from_constructor_and_call(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            assets = root / "assets"
            exports = root / "exports"
            assets.mkdir()
            exports.mkdir()
            (assets / "triangle.obj").write_bytes(TRIANGLE)
            path = root / "session"

            def request(request_id, filename):
                return edit(request_id, external_triangle(), asset_ingest={"asset_root": str(assets)},
                            outputs={"checkout_recipe": {"filename": filename}},
                            materialize={"output_dir": str(exports)})

            session = Session.init(path, asset_root=assets, export_root=str(exports))
            applied = session.execute(request("defaults", "first.bzi"))
            self.assertTrue(applied["committed"], applied["gate_failures"])
            self.assertTrue((exports / "first.bzi").is_file())

            session = Session.open(path, asset_root=root / "unused", export_root=root / "unused")
            applied = session.execute(request("override", "second.bzi"), asset_root=str(assets), export_root=exports)
            self.assertTrue(applied["committed"], applied["gate_failures"])
            self.assertEqual((exports / "second.bzi").read_bytes(), (exports / "first.bzi").read_bytes())

    def test_request_budget_counts_utf8_bytes(self):
        session = Session.in_memory()
        max_bytes = 16 * 1024 * 1024
        # The unpaired surrogate would raise UnicodeEncodeError if encoding ran first.
        for oversized in (" " * max_bytes + "\ud800", "é" * (max_bytes // 2 + 1)):
            with self.assertRaises(BaoziLimitExceededError) as limit:
                session.execute_json(oversized)
            self.assertEqual(limit.exception.code, "session.budget_exceeded")
        self.assertEqual(session.head()["commit_seq"], 0)

    def test_request_utf8_encoding_has_bounded_temporary_allocations(self):
        session = Session.in_memory()
        # Five million code points fit the admission check, but require 20 MiB of UTF-8.
        oversized = "😀" * (5 * 1024 * 1024)
        # JSON escaping can also expand a string past the budget.
        escaped = "\0" * ((16 * 1024 * 1024) // 6 + 1)
        for label, execute, request in (
            ("raw", session.execute_json, oversized),
            ("raw via execute", session.execute, oversized),
            ("mapping UTF-8", session.execute, {"value": oversized}),
            ("mapping escapes", session.execute, {"value": escaped}),
        ):
            with self.subTest(input=label):
                tracemalloc.start()
                try:
                    before, _ = tracemalloc.get_traced_memory()
                    tracemalloc.reset_peak()
                    with self.assertRaises(BaoziLimitExceededError) as limit:
                        execute(request)
                    _, peak = tracemalloc.get_traced_memory()
                finally:
                    tracemalloc.stop()
                self.assertEqual(limit.exception.code, "session.budget_exceeded")
                # Allow allocator and exception overhead while ruling out a full UTF-8 copy.
                self.assertLess(peak - before, 4 * 1024 * 1024)
        self.assertEqual(session.head()["commit_seq"], 0)

    def test_execute_traverses_mapping_items_directly(self):
        class ItemMapping(Mapping):
            def __init__(self, data):
                self.data = data
                self.key_iterations = 0

            def __len__(self):
                return len(self.data)

            def __iter__(self):
                self.key_iterations += 1
                return iter(self.data)

            def __getitem__(self, key):
                return self.data[key]

            def items(self):
                return iter(self.data.items())

        session = Session.in_memory()
        request = ItemMapping(READ_STATUS)
        self.assertEqual(session.execute(request), session.execute(STATUS))
        self.assertEqual(request.key_iterations, 0)

        recipe = ItemMapping({"schema_version": 1, "defs": {}, "roots": []})
        receipt = session.execute(edit("mapping", {"op": "replace_recipe", "recipe": recipe}))
        self.assertTrue(receipt["committed"], receipt["gate_failures"])
        self.assertEqual(recipe.key_iterations, 0)

    def test_execute_stops_traversal_at_the_request_budget(self):
        class LazyMapping(Mapping):
            def __init__(self, payload):
                self.payload = payload
                self.reads = 0

            def __len__(self):
                return 1000

            def __iter__(self):
                return (str(index) for index in range(len(self)))

            def __getitem__(self, key):
                self.reads += 1
                if self.reads > 8:
                    raise AssertionError("read past the request byte budget")
                return self.payload

        session = Session.in_memory()
        payload = "x" * (2 * 1024 * 1024)
        lazy = LazyMapping(payload)
        for request in (
            lazy,
            {"values": [payload] * 8 + [object()]},
            {**{str(index): payload for index in range(8)}, "unvisited": object()},
        ):
            with self.assertRaises(BaoziLimitExceededError) as limit:
                session.execute(request)
            self.assertEqual(limit.exception.code, "session.budget_exceeded")
        self.assertEqual(lazy.reads, 8)
        self.assertEqual(session.head()["commit_seq"], 0)

    def test_execute_rejects_non_string_keys_at_every_depth(self):
        session = Session.in_memory()
        for request in (
            {1: "x"},
            edit("invalid-key", replace_recipe({1: {"op": "box", "size": [1, 1, 1]}})),
            {"nested": UserDict({False: "x"})},
        ):
            with self.assertRaises(BaoziInvalidInputError) as invalid:
                session.execute(request)
            self.assertEqual(invalid.exception.code, "session.invalid_request")
        self.assertEqual(session.head()["commit_seq"], 0)

    def test_surrogates_preserve_the_unicode_encoding_error(self):
        session = Session.in_memory()
        for execute, request in (
            (session.execute_json, "\ud800"),
            (session.execute, " " * (4 * 1024 * 1024) + "\ud800"),
            (session.execute, {"value": "x" * 16_384 + "\ud800"}),
            (session.execute, {"\ud800": 1}),
        ):
            with self.assertRaises(BaoziInvalidInputError) as invalid:
                execute(request)
            self.assertEqual(invalid.exception.code, "session.invalid_request")
            self.assertIsInstance(invalid.exception.__cause__, UnicodeEncodeError)
        self.assertEqual(session.head()["commit_seq"], 0)

    def test_execute_rejects_cycles_and_excessive_nesting(self):
        session = Session.in_memory()
        circular_dict = {}
        circular_dict["self"] = circular_dict
        circular_list = []
        circular_list.append(circular_list)
        circular_mapping = UserDict()
        circular_mapping["self"] = circular_mapping
        nested = None
        for _ in range(300):
            nested = [nested]
        for request in (circular_dict, {"list": circular_list}, circular_mapping, {"deep": nested}):
            with self.assertRaises(BaoziInvalidInputError) as invalid:
                session.execute(request)
            self.assertEqual(invalid.exception.code, "session.invalid_request")
        self.assertEqual(session.head()["commit_seq"], 0)

    def test_execute_rejects_non_json_values(self):
        session = Session.in_memory()
        for number in (float("nan"), float("inf"), -float("inf")):
            with self.assertRaisesRegex(BaoziInvalidInputError, "finite") as invalid:
                session.execute({"value": number})
            self.assertEqual(invalid.exception.code, "session.invalid_request")
        for value in (object(), {1}, b"bytes", bytearray()):
            with self.subTest(value=type(value).__name__):
                with self.assertRaises(BaoziInvalidInputError) as invalid:
                    session.execute({"value": value})
                self.assertEqual(invalid.exception.code, "session.invalid_request")
        self.assertEqual(session.head()["commit_seq"], 0)

    def test_mapping_preserves_python_interrupt_and_memory_errors(self):
        class BrokenItems(UserDict):
            def items(self):
                yield "tool", "history"
                raise failure

        session = Session.in_memory()
        for failure in (KeyboardInterrupt(), MemoryError("mapping allocation failed")):
            with self.assertRaises(type(failure)) as raised:
                session.execute(BrokenItems(READ_STATUS))
            self.assertIs(raised.exception, failure)

    def test_mapping_scalar_encoding_preserves_raw_recipe_intent(self):
        session = Session.in_memory()
        shared = [1.0, 0.25, 1.5]
        request = edit("scalars", replace_recipe({"box": {"op": "box", "size": shared}}, [
            {"source": "box", "transform": {"scale": shared, "translate": [1e-7, 0, -0.0]}},
        ]))
        request["ops"][0]["recipe"]["name"] = '雪😀"\\\n\t\x00'
        applied = session.execute(request)
        self.assertTrue(applied["committed"], applied["gate_failures"])
        raw = json.dumps(request, ensure_ascii=False, separators=(",", ":"))
        self.assertTrue(json.loads(session.execute_json(raw))["replayed"])

    def test_expired_receipt_exposes_original_commit_identity(self):
        session = Session.in_memory()
        first = history("checkpoint_create", "first", name="mark")
        original = session.execute(first)
        self.assertTrue(original["committed"])
        # SessionBudget retains 1,024 complete receipts, then keeps their tombstones.
        for index in range(1023):
            receipt = session.execute(history("checkpoint_create", str(index), name="mark", overwrite=True))
            self.assertTrue(receipt["committed"])
        self.assertTrue(session.execute(first)["replayed"])
        self.assertTrue(session.execute(history("checkpoint_create", "prune", name="mark", overwrite=True))["committed"])
        head = session.head()
        with self.assertRaises(BaoziSessionError) as expired:
            session.execute(first)
        self.assertEqual(expired.exception.code, "session.idempotency_expired")
        self.assertEqual(expired.exception.original_commit_seq, original["head"]["commit_seq"])
        self.assertEqual(expired.exception.original_commit_id, original["head"]["head_commit"])
        self.assertEqual(session.head(), head)
        for error in (BaoziSessionError("plain"), BaoziInvalidInputError("invalid")):
            self.assertIsNone(error.original_commit_seq)
            self.assertIsNone(error.original_commit_id)

    def assert_maintenance_locked(self, path):
        deadline = time.monotonic() + 4
        while time.monotonic() < deadline:
            with (path / "MAINT.lock").open("r+b") as maint_lock:
                if not try_exclusive_lock(maint_lock):
                    return
            time.sleep(0.01)
        self.fail("session operation did not enter the native lock wait while Python could run")

    def test_open_can_cancel_a_lock_wait(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory).resolve() / "session"
            initial = Session.init(path).head()
            for read_only in (False, True):
                with self.subTest(read_only=read_only):
                    token = CancellationToken()
                    outcome = Future()

                    def open_session():
                        try:
                            outcome.set_result(Session.open(path, read_only=read_only, cancellation=token))
                        except BaseException as error:
                            outcome.set_exception(error)

                    with (path / "COMMIT.lock").open("r+b") as commit_lock:
                        self.assertTrue(try_exclusive_lock(commit_lock))
                        worker = threading.Thread(target=open_session, daemon=True)
                        worker.start()
                        try:
                            # Observing MAINT proves open acquired it and is waiting for COMMIT.
                            self.assert_maintenance_locked(path)
                        finally:
                            token.cancel()
                            worker.join(timeout=3)
                        self.assertFalse(worker.is_alive(), "open did not exit after cancellation")
                        with self.assertRaises(BaoziCancelledError) as cancelled:
                            outcome.result(timeout=0)
                        self.assertEqual(cancelled.exception.code, "session.cancelled")
                    self.assertEqual(Session.open(path, read_only=read_only).head(), initial)

    def test_concurrent_calls_can_cancel_a_lock_wait(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory).resolve() / "session"
            session = Session.init(path)
            token = CancellationToken()
            outcome = Future()

            def wait_for_commit_lock():
                try:
                    outcome.set_result(session.execute_json(STATUS, cancellation=token, lock_timeout_ms=8000))
                except BaseException as error:
                    outcome.set_exception(error)

            with (path / "COMMIT.lock").open("r+b") as commit_lock:
                self.assertTrue(try_exclusive_lock(commit_lock))
                worker = threading.Thread(target=wait_for_commit_lock, daemon=True)
                worker.start()
                try:
                    # Once the worker holds MAINT, it is inside the native call waiting for COMMIT.
                    self.assert_maintenance_locked(path)

                    with self.assertRaises(BaoziSessionError) as blocked:
                        session.execute_json(STATUS, lock_timeout_ms=0)
                    self.assertEqual(blocked.exception.code, "session.lock_timeout")
                    other = CancellationToken()
                    other.cancel()
                    for operation in (session.head, session.gc, session.recover):
                        with self.assertRaises(BaoziCancelledError) as cancelled_call:
                            operation(cancellation=other)
                        self.assertEqual(cancelled_call.exception.code, "session.cancelled")
                finally:
                    token.cancel()
                    worker.join(timeout=3)

                self.assertFalse(worker.is_alive(), "session request did not exit after cancellation")
                with self.assertRaises(BaoziCancelledError) as cancelled:
                    outcome.result(timeout=0)
                self.assertEqual(cancelled.exception.code, "session.cancelled")
            self.assertEqual(session.head()["commit_seq"], 0)
