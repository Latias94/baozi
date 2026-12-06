"""Exercise BZI tooling and lossless session templates through the Python API."""

import base64
import json
import math
import re
import struct
from collections import UserDict

import numpy as np
import pytest

from baozi3d import BaoziLimitExceededError, BaoziModelError, BaoziSessionError, Session, load_bytes, model


FLANGE = """bzi 1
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
    assert ") # trailing\r\n| // pipe argument" in output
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
    bounds = scene.compute_bounds()
    assert bounds is not None
    assert bounds.max[1] == pytest.approx(0.015 if with_boss else 0.005)
    projected = []
    for mesh in scene.meshes:
        for primitive in mesh.primitives:
            positions = primitive.positions().astype(np.float64)
            indices = primitive.indices()
            corners = positions if indices is None else positions[indices]
            projected.append(corners.reshape(-1, 3, 3)[:, :, [0, 2]])
    triangles = np.concatenate(projected)
    origin = triangles[:, 0]
    first, second = triangles[:, 1] - origin, triangles[:, 2] - origin

    def cross(lhs, rhs):
        return lhs[..., 0] * rhs[..., 1] - lhs[..., 1] * rhs[..., 0]

    area = cross(first, second)
    valid = np.abs(area) > 1e-15

    def covered(radius, angle):
        point = np.array([radius * math.cos(angle), radius * math.sin(angle)]) - origin[valid]
        along_first = cross(point, second[valid]) / area[valid]
        along_second = cross(first[valid], point) / area[valid]
        return np.any((along_first >= -1e-10) & (along_second >= -1e-10)
                      & (along_first + along_second <= 1 + 1e-10))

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
