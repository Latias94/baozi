"""Exercise BZI tooling and lossless session templates through the Python API."""

import base64
import json
import math
import re
import struct
import threading
import time
from collections import UserDict
from functools import lru_cache
from pathlib import Path
from typing import Optional, get_type_hints

import numpy as np
import pytest

from baozi3d import (
    BaoziCancelledError, BaoziLimitExceededError, BaoziModelError, BaoziSessionError,
    CancellationToken, Session, load_bytes, model,
)


FLANGE = """bzi 1
option up_axis = +Y
# Machine the flange and its optional boss.
param outer_r: length = 45mm [40mm..100mm]
param bolt_count: uint = 6 [4..12]
param with_boss: bool = true
fn ring(x: length, z: length, radius: length, clockwise: bool) -> [[length; 2]] {
    [for j in 0..32 {
        let a = (if clockwise { -360deg } else { 360deg }) * j / 32
        [x + radius * cos(a), z + radius * sin(a)]
    }]
}
fn section(count: uint) -> profile {
    profile {outer: ring(0, 0, outer_r, false), holes: [for i in 0..count {
        let a = 360deg * i / count
        ring(31mm * cos(a), 31mm * sin(a), 3mm, true)
    }]}
}
part plate(count: uint) -> shape {
    extrude {profile: section(count), height: 10mm}
}
flange = plate(bolt_count)
root {source: flange, name: flange}
if with_boss {
    boss = cylinder(14mm, 10mm, 32) | translate(0, 10mm, 0)
    root {source: boss, name: boss}
}
assert bolt_count >= 5, "at least five bolts"
"""

M8_BEVEL_FIXTURE = (
    Path(__file__).resolve().parents[3] / "crates/baozi-model/tests/fixtures/m8_bevel_l_bracket.bzi"
)


def test_bevel_pipe_lowers_like_the_record_form():
    call = "stock | bevel_edges(all, 3mm, 3)"
    source = f"""bzi 1
stock = box(40mm, 20mm, 30mm)
part = {call}
root {{source: part}}
"""
    record = "bevel_edges {source: stock, selector: all, width: 3mm, segments: 3}"
    assert model.compile_recipe_text(source).recipe_digest == model.compile_recipe_text(
        source.replace(call, record),
    ).recipe_digest


@pytest.mark.parametrize(("params", "digest", "vertices", "glb_vertices", "triangles"), [
    ({}, "384f51dbffbf407ae4ebb421cde364ef2253f468f50e60784acdd96b13ffe478", 256, 848, 504),
    (
        {"bevel_w": 0.004, "segs": 2},
        "b8a8848623501b7625a6f3d43f5b0c4d0d07405bca9c212f9873ab2661d3c325", 112, 344, 216,
    ),
], ids=["default", "overrides"])
def test_m8_bevel_fixture_builds_watertight_glb(params, digest, vertices, glb_vertices, triangles):
    source = M8_BEVEL_FIXTURE.read_text(encoding="utf-8")
    checked = model.check_recipe_bzi(source, params=params)
    assert checked["diagnostics"] == []
    assert checked["stats"]["usage"]["csg_ops"] == 0
    built = model.compile_recipe_text(source, params=params)
    assert built.recipe_digest == checked["lowered_digest"] == digest
    quality = built.scene.quality()
    assert len(built.scene.meshes) == 2
    assert quality.is_watertight
    assert (quality.vertex_count, quality.triangle_count) == (vertices, triangles)

    exported = load_bytes("bevel.glb", built.scene.export_bytes("glb").bytes, mode="strict").scene
    assert len(exported.meshes) == 2
    quality = exported.quality()
    assert quality.is_watertight
    assert (quality.vertex_count, quality.triangle_count) == (glb_vertices, triangles)


def test_m8_bevel_fixture_rejects_in_range_collision():
    source = M8_BEVEL_FIXTURE.read_text(encoding="utf-8")
    params = {"bevel_w": 0.006}
    checked = model.check_recipe_bzi(source, params=params)
    assert checked["lowered_digest"] is not None, checked["diagnostics"]
    with pytest.raises(BaoziModelError, match="bevel leaves insufficient clearance") as failure:
        model.compile_recipe_text(source, params=params)
    assert failure.value.code == "model.invalid_recipe"


def test_check_flange_matches_parser_and_compiler():
    report = model.check_recipe_bzi(FLANGE)
    assert report["lowered_digest"] == model.compile_recipe_text(FLANGE).recipe_digest
    assert report["dropped_diagnostics"] == 0
    assert report["max_dropped_severity"] is None
    assert all(row["severity"] != "error" for row in report["diagnostics"])
    stats = report["stats"]
    assert stats["part_instantiations"] == 1
    assert stats["fn_calls"] == 8
    assert stats["loop_iterations"] == 7 * 32 + 6
    assert stats["eval_steps"] > 0
    assert stats["usage"]["nodes"] > 0
    assert stats["usage"]["triangles"] == 0

    params = UserDict({"outer_r": 0.09, "bolt_count": 8, "with_boss": False})
    typed = model.check_recipe_bzi(FLANGE, params=params)
    cli = model.check_recipe_bzi(FLANGE, cli_params=[("outer_r", "90mm")])
    assert typed["lowered_digest"] == model.compile_recipe_text(FLANGE, params=params).recipe_digest
    assert cli["lowered_digest"] == model.compile_recipe_text(
        FLANGE, params={"outer_r": 0.09},
    ).recipe_digest
    assert len({report["lowered_digest"], typed["lowered_digest"], cli["lowered_digest"]}) == 3
    with pytest.raises(ValueError, match="mutually exclusive"):
        model.check_recipe_bzi(FLANGE, params=params, cli_params=[("outer_r", "90mm")])


def test_check_cli_length_rejects_malformed_number():
    source = """bzi 1
param outer_r: length = 45mm [10mm..100mm]
flange = cylinder(outer_r, 10mm, 32)
root {source: flange}
"""
    report = model.check_recipe_bzi(source, cli_params=[("outer_r", "1x2mm")])
    assert report["lowered_digest"] is None
    assert any(row["severity"] == "error" and "outer_r" in row["message"]
               for row in report["diagnostics"])
    expected = model.compile_recipe_text(source, params={"outer_r": 0.012}).recipe_digest
    for value in ("12mm", "1.2e1mm"):
        assert model.check_recipe_bzi(source, cli_params=[("outer_r", value)])["lowered_digest"] == expected


def test_bzi_report_type_hints_can_be_resolved():
    diagnostic = get_type_hints(model.TextDiagnostic)
    assert diagnostic["byte_span"] == Optional[model.TextByteSpan]
    for name in ("line", "column"):
        assert diagnostic[name] == Optional[int]
    assert diagnostic["hint"] == Optional[str]

    report = get_type_hints(model.TextCheckReport)
    assert report["max_dropped_severity"] == Optional[diagnostic["severity"]]
    assert report["lowered_digest"] == Optional[str]
    assert report["diagnostics"] == list[model.TextDiagnostic]


@pytest.mark.parametrize(("body", "code"), [
    ("if false { let wrong = 10mm + 45deg }\n", "bzi.dimension_mismatch"),
    ("assert false, \"bolt spacing\"\n", "bzi.assertion_failed"),
    ("fn f() -> int { g() }\nfn g() -> int { f() }\n", "bzi.recursive_call"),
])
def test_check_errors_and_zero_diagnostic_retention(body, code):
    source = "\ufeff# café\r\nbzi 1\r\n" + body
    report = model.check_recipe_bzi(source)
    assert report["lowered_digest"] is None
    error = next(row for row in report["diagnostics"] if row["code"] == code)
    assert error["severity"] == "error"
    assert error["line"] >= 3 and error["column"] >= 1
    span = error["byte_span"]
    assert span is not None and len("\ufeff# café\r\nbzi 1\r\n".encode()) <= span["start"] < span["end"]
    assert "hint" in error
    assert error["loop_iterations"] == []

    hidden = model.check_recipe_bzi(source, text_budget={"max_diagnostics": 0})
    assert hidden["diagnostics"] == []
    assert hidden["dropped_diagnostics"] == len(report["diagnostics"])
    assert hidden["max_dropped_severity"] == "error"
    assert hidden["lowered_digest"] is None


def test_check_retains_signed_and_unsigned_loop_context():
    source = """bzi 1
param end: uint = 18446744073709551615
for ix in -1..1 {
    for j in 18446744073709551614..end { assert ix >= 0, "negative iteration" }
}
"""
    report = model.check_recipe_bzi(source)
    error = next(row for row in report["diagnostics"] if row["code"] == "bzi.assertion_failed")
    assert "negative iteration" in error["message"]
    assert error["loop_iterations"] == [("ix", -1), ("j", 2**64 - 2)]


@pytest.mark.parametrize("entry", [model.parse_bzi_to_recipe_json, model.compile_recipe_text])
def test_bzi_exception_retains_signed_loop_indices(entry):
    source = "bzi 1\nfor i in -1..1 { assert i >= 0, \"negative iteration\" }\n"
    with pytest.raises(BaoziModelError, match=r"negative iteration.*loop iterations \[-1\]"):
        entry(source)


def test_compile_bzi_can_cancel_active_expansion():
    # Keep optimized lowering active long enough for the cancellation thread to run even on fast CPUs.
    definitions = "\n".join(f"        piece_{kind}_{{i}}_{{j}} = box(size, 1m, 1m)" for kind in range(8))
    cols = 16
    while True:
        source = f"""bzi 1
param size: length = 1m
for i in 0..240 {{
    for j in 0..{cols} {{
{definitions}
    }}
}}
assert false, "expansion reached the end"
"""
        nodes = 240 * cols * 8
        budget = {"max_nodes": nodes + 2048, "max_recipe_bytes": max(8 << 20, nodes * 512)}
        text_budget = {"max_eval_steps": max(262_144, nodes * 16)}
        started = time.perf_counter()
        with pytest.raises(BaoziModelError, match="expansion reached the end"):
            model.compile_recipe_text(source, budget=budget, text_budget=text_budget)
        baseline = time.perf_counter() - started
        if baseline >= 0.08 or cols >= 128:
            break
        cols *= 2
    delay = max(0.002, min(0.15, baseline * 0.25))

    token = CancellationToken()
    ready = threading.Event()

    class Overrides(UserDict):
        def __getitem__(self, key):
            # Override extraction runs just before the compiler releases the GIL.
            ready.set()
            return super().__getitem__(key)

    def cancel():
        ready.wait()
        time.sleep(delay)
        token.cancel()

    worker = threading.Thread(target=cancel)
    worker.start()
    try:
        with pytest.raises(BaoziCancelledError) as failure:
            model.compile_recipe_text(
                source,
                params=Overrides(size=1.0),
                budget=budget,
                text_budget=text_budget,
                cancellation=token,
            )
        assert failure.value.code == "model.cancelled"
    finally:
        ready.set()
        worker.join()


def test_check_static_lints_do_not_prevent_lowering():
    source = """bzi 1
param unused: float = 1.0
let label = "outer"
let equals = 0.5 == 0.5
if false { let label = "inner" }
use = box(1m,1m,1m)
"""
    report = model.check_recipe_bzi(source)
    assert report["lowered_digest"] is not None
    codes = {row["code"] for row in report["diagnostics"]}
    assert {"bzi.unused_param", "bzi.shadowed_binding", "bzi.float_equality",
            "bzi.reserved_keyword"} <= codes
    hidden = model.check_recipe_bzi(source, text_budget={"max_diagnostics": 0})
    assert hidden["max_dropped_severity"] == "warning"
    assert hidden["lowered_digest"] == report["lowered_digest"]


@pytest.mark.parametrize("text_budget", [
    {"max_call_depth": 0},
    {"max_part_instantiations": 0},
    {"max_fn_calls": 0},
    {"max_eval_steps": 0},
    {"max_def_name_bytes": 1},
    {"max_tokens": 1},
    {"max_source_bytes": 1},
])
def test_check_text_budget_is_forwarded(text_budget):
    report = model.check_recipe_bzi(FLANGE, text_budget=text_budget)
    assert report["lowered_digest"] is None
    assert any(row["code"] == "bzi.budget_exceeded" for row in report["diagnostics"])


@pytest.mark.parametrize("budget", [
    {}, {"max_recipe_bytes": 16}, {"max_memory_bytes": 16},
])
def test_source_budget_rejects_large_input(budget):
    source = "a" * (1024 * 1024)
    max_source_bytes = 1024 * 1024 if budget else 16
    limits = {"max_source_bytes": max_source_bytes}
    report = model.check_recipe_bzi(source, budget=budget, text_budget=limits)
    assert report["lowered_digest"] is None
    assert [(row["code"], row["severity"]) for row in report["diagnostics"]] == [
        ("bzi.budget_exceeded", "error"),
    ]
    hidden = model.check_recipe_bzi(source, budget=budget, text_budget={**limits, "max_diagnostics": 0})
    assert hidden["lowered_digest"] is None
    assert hidden["diagnostics"] == []
    assert hidden["dropped_diagnostics"] == 1
    assert hidden["max_dropped_severity"] == "error"
    with pytest.raises(BaoziLimitExceededError):
        model.format_source_bzi(source, budget=budget, text_budget=limits)


@pytest.mark.parametrize("source", ["a" * 16 + "\ud800", "😀" * 8 + "\ud800"])
def test_source_budget_precedes_full_utf8_encoding(source):
    # Full encoding would reject the trailing surrogate before seeing the budget.
    limits = {"max_source_bytes": 16}
    report = model.check_recipe_bzi(source, text_budget=limits)
    assert [row["code"] for row in report["diagnostics"]] == ["bzi.budget_exceeded"]
    with pytest.raises(BaoziLimitExceededError):
        model.format_source_bzi(source, text_budget=limits)


def test_source_budget_allows_exact_utf8_size():
    source = "bzi 1\n# café 😀\n"
    limits = {"max_source_bytes": len(source.encode())}
    assert model.check_recipe_bzi(source, text_budget=limits)["lowered_digest"] is not None
    assert model.format_source_bzi(source, text_budget=limits) == source


def test_check_template_budget_is_forwarded():
    report = model.check_recipe_bzi(FLANGE, template_budget={"max_params": 0})
    assert report["lowered_digest"] is None
    assert any(row["code"] == "bzi.budget_exceeded" for row in report["diagnostics"])


@pytest.mark.parametrize("kwargs", [
    {"params": {"outer_r": 0.09}},
    {"cli_params": [("outer_r", "90mm")]},
])
def test_check_bounds_override_copies(kwargs):
    with pytest.raises(BaoziLimitExceededError, match="parameter overrides"):
        model.check_recipe_bzi(FLANGE, template_budget={"max_override_bytes": 7}, **kwargs)


@pytest.mark.parametrize("kind", ["params", "cli_params"])
@pytest.mark.parametrize("suffix", ["", "\ud800"])
def test_check_bounds_multibyte_override_copies(kind, suffix):
    value = "😀" * 524_288 + suffix
    overrides = {"outer_r": value} if kind == "params" else [("outer_r", value)]
    with pytest.raises(BaoziLimitExceededError, match="parameter overrides"):
        model.check_recipe_bzi(FLANGE, template_budget={"max_override_bytes": 1_048_576},
                               **{kind: overrides})


def test_check_allows_overrides_at_exact_utf8_size():
    source = 'bzi 1\nparam label: string = "default"\n'
    value = "é😀"
    budget = {"max_override_bytes": len("label".encode()) + len(value.encode())}
    typed = model.check_recipe_bzi(source, params={"label": value}, template_budget=budget)
    cli = model.check_recipe_bzi(source, cli_params=[("label", value)], template_budget=budget)
    assert typed["lowered_digest"] is not None
    assert cli["lowered_digest"] == typed["lowered_digest"]


def test_check_needs_no_external_asset_io(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    source = """bzi 1
external = external_part("missing.glb")
piece = box(1m,1m,1m)
joined = external | attach_socket {target_socket: anchor(top_center), child: piece, child_socket: anchor(bottom_center)}
root {source: joined}
"""
    report = model.check_recipe_bzi(source)
    assert report["lowered_digest"] is not None, report["diagnostics"]
    assert not list(tmp_path.iterdir())
    with pytest.raises(BaoziModelError, match="missing.glb"):
        model.compile_recipe_text(source)


def test_format_source_preserves_comment_anchors_units_and_frozen_bytes():
    frozen = "$ # before (\r\n(1 + # ) is inside a comment\n2)"
    source = ("\ufeff# lead\r\nbzi 1\r\n"
              f"p=box(10mm # before comma\r\n,2cm,{frozen}) # trailing\r\n"
              "| // pipe argument\r\ntranslate(1mm,2mm,3mm)\r\n"
              'assert false,"do not evaluate"\r\n// eof')
    output = model.format_source_bzi(source)
    assert output != source
    assert output.startswith("\ufeff# lead\r\nbzi 1\r\n")
    assert re.search(r"10mm # before comma\r\n\s*,", output)
    assert "2cm" in output and "translate(1mm, 2mm, 3mm)" in output
    assert frozen in output
    # The leading pipe is indented and both comments stay anchored to their tokens.
    assert ") # trailing\r\n  | // pipe argument" in output
    assert output.endswith("// eof\r\n")
    assert model.format_source_bzi(output) == output


def test_format_source_reports_syntax_location():
    with pytest.raises(BaoziModelError, match=r"\b2:\d+:"):
        model.format_source_bzi("bzi 1\np=box(1m,,1m)")


def test_format_source_honors_model_and_text_budgets():
    with pytest.raises(BaoziLimitExceededError):
        model.format_source_bzi(FLANGE, budget={"max_recipe_bytes": 5})
    with pytest.raises(BaoziLimitExceededError):
        model.format_source_bzi(FLANGE, text_budget={"max_formatted_bytes": 5})


def edit(session, request_id, *ops, **options):
    receipt = session.execute({
        "tool": "edit", "request_id": request_id, "expected_head": "force_latest",
        "ops": ops, **options,
    })
    assert receipt["committed"], receipt["gate_failures"]
    return receipt


def replace(source, **params):
    return {"op": "replace_recipe", "recipe": source, "params": params}


def set_param(name, value):
    return {"op": "set_param", "name": name, "value": value}


def uint(value):
    return {"kind": "uint", "value": value}


def revision(session):
    return session.execute({"tool": "query", "action": "inspect"})["data"]["revision"]


def read_artifact(session, receipt, filename):
    artifact = next(row for row in receipt["artifacts"] if row["filename"] == filename)
    chunk = session.execute({
        "tool": "query", "action": "read_artifact", "store_instance_id": artifact["store_instance_id"],
        "artifact_id": artifact["artifact_id"], "max_bytes": artifact["byte_len"],
    })["artifact_chunk"]
    assert chunk["eof"]
    return base64.b64decode(chunk["data_base64"], validate=True)


def checkout(session, recipe_format):
    filename = f"template.{recipe_format}"
    receipt = session.execute({
        "tool": "build",
        "checkout_recipe": {"filename": filename, "template": True, "format": recipe_format},
    })
    assert not receipt["gate_failures"]
    return read_artifact(session, receipt, filename).decode("utf-8")


def check_flange_geometry(session, receipt, bolt_count, with_boss):
    scene = load_bytes("flange.glb", read_artifact(session, receipt, "flange.glb"), mode="strict").scene
    meshes = scene.meshes
    nodes = {node.id: node for node in scene.nodes}

    @lru_cache(maxsize=None)
    def world_transform(node_id):
        node = nodes[node_id]
        local = np.array(node.local_transform, dtype=np.float64).T  # Stored in columns.
        return local if node.parent is None else world_transform(node.parent) @ local

    world_triangles = []
    for node in nodes.values():
        transform = world_transform(node.id)
        for mesh_id in node.meshes:
            for primitive in meshes[mesh_id].primitives:
                positions = primitive.positions().astype(np.float64)
                positions = positions @ transform[:3, :3].T + transform[:3, 3]
                indices = primitive.indices()
                corners = positions if indices is None else positions[indices]
                world_triangles.append(corners.reshape(-1, 3, 3))
    world_triangles = np.concatenate(world_triangles)
    triangles = world_triangles[:, :, [0, 2]]
    origin = triangles[:, 0]
    first, second = triangles[:, 1] - origin, triangles[:, 2] - origin

    def cross(lhs, rhs):
        return lhs[..., 0] * rhs[..., 1] - lhs[..., 1] * rhs[..., 0]

    area = cross(first, second)
    valid = np.abs(area) > 1e-15

    origin, first, second, area = origin[valid], first[valid], second[valid], area[valid]
    y0, y1, y2 = world_triangles[valid, :, 1].T

    def top_y(radius, angle):
        point = np.array([radius * math.cos(angle), radius * math.sin(angle)]) - origin
        along_first = cross(point, second) / area
        along_second = cross(first, point) / area
        hits = ((along_first >= -1e-10) & (along_second >= -1e-10)
                & (along_first + along_second <= 1 + 1e-10))
        return np.max(y0[hits] + along_first[hits] * (y1[hits] - y0[hits])
                      + along_second[hits] * (y2[hits] - y0[hits]), initial=-np.inf)

    deck_y = top_y(0.025, 0)
    assert deck_y == pytest.approx(0.005)
    assert top_y(0, 0) - deck_y == pytest.approx(0.010 if with_boss else 0.0)

    def covered(radius, angle):
        return np.isfinite(top_y(radius, angle))

    samples = [covered(0.031, math.tau * (index + 0.37) / 720) for index in range(720)]
    assert sum(not hit and samples[index - 1] for index, hit in enumerate(samples)) == bolt_count
    for index in range(bolt_count):
        angle = math.tau * index / bolt_count
        assert not covered(0.031, angle)
        assert covered(0.025, angle) and covered(0.037, angle)


def test_session_reexpands_flange_and_checks_out_both_template_formats():
    session = Session.in_memory()
    # glTF exports use f32 positions while the compiled profile uses f64.
    delivery = {"outputs": {"exports": [{"filename": "flange.glb"}]}, "verify": {"strict": False}}
    initial = edit(session, "six", replace(FLANGE), **delivery)
    check_flange_geometry(session, initial, 6, True)
    initial_digest = revision(session)["recipe_digest"]
    assert initial_digest == model.check_recipe_bzi(FLANGE)["lowered_digest"]

    updated = edit(session, "eight", set_param("bolt_count", uint(8)),
                   set_param("with_boss", False), **delivery)
    check_flange_geometry(session, updated, 8, False)
    summary = session.execute({"tool": "query", "action": "summary"})["data"]
    assert summary["template_attached"] is True
    assert revision(session)["recipe_digest"] != initial_digest
    assert checkout(session, "bzi").removeprefix(FLANGE).splitlines() == [
        "override bolt_count = uint(8)", "override with_boss = false",
    ]

    restored = edit(session, "defaults", set_param("bolt_count", uint(6)),
                    set_param("with_boss", True), **delivery)
    check_flange_geometry(session, restored, 6, True)
    assert revision(session)["recipe_digest"] == initial_digest
    text = checkout(session, "bzi")
    assert text.removeprefix(FLANGE).splitlines() == [
        "override bolt_count = uint(6)", "override with_boss = true",
    ]
    envelope = json.loads(checkout(session, "json"))
    assert envelope == {"template_bzi": FLANGE,
                        "param_overrides": {"bolt_count": uint(6), "with_boss": True}}

    for operation in (replace(text), replace(envelope["template_bzi"], **envelope["param_overrides"])):
        fresh = Session.in_memory()
        edit(fresh, "reapply", operation)
        assert revision(fresh)["recipe_digest"] == initial_digest
        assert revision(fresh)["param_overrides"] == {
            "bolt_count": uint(6), "with_boss": {"kind": "bool", "value": True},
        }


def test_session_bzi_checkout_round_trips_subnormal_and_negative_zero():
    session = Session.in_memory()
    source = ("\ufeffbzi 1\r\nparam n: uint = 1\r\nparam tiny: length = 0mm\r\n"
              "param zero: float = 0\r\noverride n = uint( # keep\r\n 1)\r\n# EOF")
    edit(session, "source", replace(source))
    edit(session, "bits", set_param("n", uint(8)),
         set_param("tiny", 5e-324), set_param("zero", -0.0))
    text = checkout(session, "bzi")
    assert text.startswith("\ufeff") and "\n" not in text.replace("\r\n", "")
    for fragment in ("uint( # keep\r\n 8)", "# EOF\r\n", "float(5e-324)", "float(-0.0)"):
        assert fragment in text
    fresh = Session.in_memory()
    edit(fresh, "reapply", replace(text))
    original, replayed = revision(session), revision(fresh)
    assert original["recipe_digest"] == replayed["recipe_digest"]
    for key in ("param_overrides", "resolved_params"):
        for observed in (original[key], replayed[key]):
            assert observed["n"] == uint(8)
            assert observed["tiny"]["kind"] == observed["zero"]["kind"] == "float"
            assert struct.pack(">d", observed["tiny"]["value"]).hex() == "0000000000000001"
            assert struct.pack(">d", observed["zero"]["value"]).hex() == "8000000000000000"


@pytest.mark.parametrize("first_is_bzi", [True, False])
def test_session_replay_normalizes_bzi_escapes_but_not_json_object_intent(first_is_bzi):
    session = Session.in_memory()
    bzi = replace("bzi 1\n# café")
    recipe_json = replace({"schema_version": 1})
    first, second = (bzi, recipe_json) if first_is_bzi else (recipe_json, bzi)
    receipt = edit(session, "same", first)
    assert receipt["replayed"] is False
    head = session.head()
    request = {"tool": "edit", "request_id": "same", "expected_head": "force_latest", "ops": [bzi]}
    raw = json.dumps(request, ensure_ascii=True).replace(r"\n", r"\u000a")
    if first_is_bzi:
        replayed = json.loads(session.execute_json(raw))
        assert replayed["replayed"] is True
        assert replayed["head"] == receipt["head"]
    request["ops"] = [second]
    with pytest.raises(BaoziSessionError) as conflict:
        session.execute(request)
    assert conflict.value.code == "session.idempotency_conflict"
    assert session.head() == head
