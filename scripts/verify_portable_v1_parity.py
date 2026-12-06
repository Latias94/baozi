"""Verify the portable-v1 fixture across builds made from this checkout (Python 3.9+)."""

from __future__ import annotations

import argparse
import base64
from dataclasses import dataclass
import hashlib
from importlib.metadata import version
from itertools import combinations
import json
import math
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib


ROOT = Path(__file__).resolve().parents[1]
FIXTURE = Path("crates/baozi-model/tests/fixtures/portable_v1_bracket.bzi")
PREVIEW = Path("bindings/baozi-wasm/pkg/flavors/preview")
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
VIEWS = ("clay", "shaded")
SIZE = 256
BOUNDS_TOLERANCE = 1e-5
MASK_IOU_MIN = 0.999
CHANNEL_DELTA_MAX = 1
CONTACT_CONFIG = {"enabled": True, "near_gap_threshold_meters": 0.03, "fail_on_unknown": True}
CONTACT_STATUSES = ("contact", "disjoint", "intersecting", "near_gap", "unknown")
SCENE_COUNTS = (
    "mesh_count", "instance_count", "material_count", "stored_vertices", "stored_triangles",
    "evaluated_vertices", "evaluated_triangles",
)
ROUNDTRIP_COUNTS = ("mesh_count", "instance_count", "stored_triangles", "evaluated_triangles")
VARIANTS = ("default", "overrides")
OVERRIDES = {"bolt_count": 6, "width": 0.15}  # Session request values use meters.
PARAM_PROBES = {"width": "120mm", "bolt_count": "4", "tilt": "30deg", "has_brace": "true"}
UNDECLARED_PARAM = "undeclared_parity_probe"
CONTACT_ENDPOINTS = ["/base_plate", "/top_cap"]
ARTIFACTS = ("part.glb", *(f"{mode}.png" for mode in VIEWS))
MARKER = "BAOZI_PORTABLE_V1 "


class VerificationError(ValueError):
    """A runtime response or measurement violated its contract."""


def require(condition: bool, message: str) -> None:
    if not condition:
        raise VerificationError(message)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def run_command(args, *, cwd=None, timeout=90, input_bytes=None, allow_check_failure=False) -> subprocess.CompletedProcess:
    result = subprocess.run(args, cwd=cwd, capture_output=True, timeout=timeout, check=False, input=input_bytes)
    if result.returncode and not (allow_check_failure and result.returncode == 1):
        detail = (result.stderr or result.stdout)[-3000:].decode("utf-8", errors="replace").strip()
        # CLI verification failures may emit a detailed session receipt on stdout.
        if result.stdout:
            try:
                receipt = json.loads(result.stdout)
                detail = receipt.get("gate_failures") or detail
            except (ValueError, AttributeError):
                pass
        raise VerificationError(f"{Path(args[0]).name} exited {result.returncode}: {detail}")
    return result


def checked_receipt(receipt, *, commit=None):
    require(receipt["gate_failures"] == [], f"session gate failures: {receipt['gate_failures']}")
    if commit is not None:
        require(receipt["committed"] is True and receipt["head"]["commit_seq"] == commit,
                f"session did not commit sequence {commit}")
    return receipt


def normalize_check(check, names, *, passed, dropped, param_names_source):
    require(type(passed) is bool and isinstance(check["diagnostics"], list)
            and type(dropped) is int and dropped >= 0, "invalid check report")
    require(len(names) == len(set(names)), "duplicate check parameter name")
    return {"passed": passed, "param_names": sorted(names),
            "param_names_source": param_names_source, "diagnostics_count": len(check["diagnostics"]) + dropped}


def require_undeclared_rejected(check: dict, *, passed: bool) -> None:
    require(passed is False and any(
        item["severity"] == "error" and f"params.{UNDECLARED_PARAM}: unknown parameter override" in item["message"]
        for item in check["diagnostics"]
    ), f"expected rejection of undeclared parameter {UNDECLARED_PARAM}")


def command_version(binary: str, workspace: Path) -> str:
    reported = run_command([binary, "--version"], cwd=workspace).stdout.decode("utf-8").strip()
    require(bool(reported), f"{Path(binary).name} did not report a version")
    return reported


def native_build(binary: str, store: Path, folder: Path, build: dict) -> None:
    for render in build.get("renders", ()):
        require_geometry_only(render)
    # The CLI's MCP build tool accepts the same session request as the bindings.
    request = {"jsonrpc": "2.0"}
    frames = (
        {**request, "id": "init", "method": "initialize", "params": {
            "protocolVersion": "2025-03-26", "capabilities": {},
            "clientInfo": {"name": "portable-v1", "version": "1"},
        }},
        {**request, "method": "notifications/initialized"},
        {**request, "id": "build", "method": "tools/call", "params": {
            "name": "build", "arguments": {**build, "materialize": {"output_dir": str(folder)}},
        }},
    )
    payload = "".join(json.dumps(frame) + "\n" for frame in frames).encode("utf-8")
    output = run_command([binary, "mcp", "--session", store, "--export-root", folder],
                         cwd=store.parent, input_bytes=payload).stdout
    responses = {frame["id"]: frame for line in output.splitlines() if (frame := json.loads(line))}
    require("result" in responses.get("init", {}), "MCP build initialization failed")
    response = responses.get("build", {})
    result = response.get("result")
    message = response.get("error", {}).get("message", "missing or unsuccessful build response")
    require(isinstance(result, dict) and result.get("isError") is False, f"MCP build: {message}")
    receipt = checked_receipt(json.loads(result["content"][0]["text"]))
    for artifact in receipt["artifacts"]:
        name = artifact["filename"]
        require(name in ARTIFACTS, f"unexpected MCP build artifact {name}")
        check_artifact((folder / name).read_bytes(), artifact)


def native_driver(binary: str, workspace: Path) -> dict:
    fixture = workspace / "fixture.bzi"
    store = workspace / "session"

    def cli(*args, allow_check_failure=False):
        return run_command([binary, *args], cwd=workspace, allow_check_failure=allow_check_failure).stdout

    def session(*args, commit=None):
        return checked_receipt(json.loads(cli(*args, "--session", store, "--json")), commit=commit)

    check = json.loads(cli("check", fixture, "--json", allow_check_failure=True))["files"][0]
    # The CLI check DTO does not list parameters. Exercise the parser with each declared name
    # and require the complete default set to lower to the same recipe.
    probes = [item for name, value in PARAM_PROBES.items() for item in ("--param", f"{name}={value}")]
    probe = json.loads(cli("check", fixture, *probes, "--json"))["files"][0]
    require(probe["passed"] is True and probe["lowered_digest"] == check["lowered_digest"],
            "CLI check did not accept the fixture's declared defaults")
    unknown = json.loads(cli("check", fixture, "--param", f"{UNDECLARED_PARAM}=1", "--json",
                             allow_check_failure=True))["files"][0]
    require_undeclared_rejected(unknown, passed=unknown["passed"])
    evidence = {
        "check": normalize_check(check, PARAM_PROBES, passed=check["passed"],
                                 dropped=check["dropped_diagnostics"],
                                 param_names_source="probed_and_undeclared_rejected"),
        "provenance": {"binary_sha256": sha256(Path(binary).read_bytes()), "version": command_version(binary, workspace)},
        "formatted_sha256": sha256(cli("fmt", "--stdout", fixture)),
        "variants": {},
    }
    session("apply", fixture, "--init", commit=1)
    build = driver_requests()["build"]
    for variant in VARIANTS:
        if variant == "overrides":
            session("session", "edit", "--set", "param.bolt_count=6", "--set", "param.width=150mm", commit=2)
        inspection = session("session", "inspect")
        lint = json.loads(cli("session", "lint", "--check-contacts", "--near-gap", "0.03",
                              "--session", store, "--json", allow_check_failure=True))
        folder = workspace / variant
        folder.mkdir()
        # Keep the strict contact query separate from GLB export, which quantizes positions to f32.
        native_build(binary, store, folder, build)
        evidence["variants"][variant] = {
            "recipe_digest": inspection["data"]["revision"]["recipe_digest"],
            "lint": lint,
        }
    return evidence


def driver_requests() -> dict:
    return {
        "edit": {"request_id": "portable-v1-default", "expected_head": "force_latest"},
        "override": {"request_id": "portable-v1-override", "expected_head": "force_latest", "ops": [
            {"op": "set_param", "name": name, "value": value} for name, value in OVERRIDES.items()
        ]},
        "inspect": {"action": "inspect"},
        "lint": {"action": "lint", "verify": {"pose": {"kind": "rest"}, "contact_config": CONTACT_CONFIG}},
        "build": {"pose": {"kind": "rest"}, "exports": [{"filename": "part.glb"}], "renders": [
            {"filename": f"{mode}.png", "mode": mode, "view": "iso", "size": SIZE,
             "show_grid": False, "show_overlay": False} for mode in VIEWS
        ]},
    }


def require_geometry_only(render: dict) -> None:
    require(render.get("show_grid") is False and render.get("show_overlay") is False,
            "Class C requires show_grid=false and show_overlay=false")


def check_artifact(data: bytes, handle: dict) -> None:
    require(data and len(data) == handle["byte_len"] and sha256(data) == handle["sha256"],
            f"readback size or digest mismatch for {handle['filename']}")


def python_driver(workspace: Path) -> None:
    import baozi3d

    source = (workspace / "fixture.bzi").read_bytes().decode("utf-8")
    sess = baozi3d.Session.in_memory()
    requests = driver_requests()

    def request(tool, payload, *, commit=None):
        return checked_receipt(sess.execute({"tool": tool, **payload}), commit=commit)

    def passed(check):
        return check["max_dropped_severity"] != "error" and all(
            diagnostic["severity"] != "error" for diagnostic in check["diagnostics"]
        )

    check = baozi3d.model.check_recipe_bzi(source)
    probes = baozi3d.model.check_recipe_bzi(source, cli_params=list(PARAM_PROBES.items()))
    require(passed(probes) and probes["lowered_digest"] == check["lowered_digest"],
            "Python check did not accept the fixture's declared defaults")
    unknown = baozi3d.model.check_recipe_bzi(source, cli_params=[(UNDECLARED_PARAM, "1")])
    require_undeclared_rejected(unknown, passed=passed(unknown))
    evidence = {
        "check": normalize_check(check, PARAM_PROBES, passed=passed(check), dropped=check["dropped_diagnostics"],
                                 param_names_source="probed_and_undeclared_rejected"),
        "provenance": {"module_path": str(Path(baozi3d.__file__).resolve()), "version": version("baozi3d")},
        "formatted_sha256": sha256(baozi3d.model.format_source_bzi(source).encode("utf-8")),
        "variants": {},
    }
    request("edit", {**requests["edit"], "ops": [{"op": "replace_recipe", "recipe": source}]}, commit=1)
    for variant in VARIANTS:
        if variant == "overrides":
            request("edit", requests["override"], commit=2)
        inspection = request("query", requests["inspect"])
        lint = sess.execute({"tool": "query", **requests["lint"]})
        build = request("build", requests["build"])
        folder = workspace / variant
        folder.mkdir()
        for name in ARTIFACTS:
            (handle,) = [handle for handle in build["artifacts"] if handle["filename"] == name]
            offset = 0
            data = bytearray()
            while True:
                result = request("query", {"action": "read_artifact", "offset": offset, "max_bytes": 65536,
                                           "artifact_id": handle["artifact_id"],
                                           "store_instance_id": handle["store_instance_id"]})["artifact_chunk"]
                chunk = base64.b64decode(result["data_base64"], validate=True)
                require(chunk and result["offset"] == offset and result["sha256"] == handle["sha256"]
                        and result["total_bytes"] == handle["byte_len"], f"invalid Python artifact chunk for {name}")
                data.extend(chunk)
                offset += len(chunk)
                require(offset <= handle["byte_len"] and result["eof"] is (offset == handle["byte_len"]),
                        f"invalid Python artifact EOF for {name}")
                if result["eof"]:
                    break
            check_artifact(data, handle)
            (folder / name).write_bytes(data)
        evidence["variants"][variant] = {"recipe_digest": inspection["data"]["revision"]["recipe_digest"], "lint": lint}
    print(json.dumps(evidence))


JS_DRIVER = r'''
export function measure(api, fixture, requests) {
  const source = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(fixture);
  const check = JSON.parse(api.checkRecipeBzi(source, {}));
  const formatted = api.formatSourceBzi(source, {});
  const Session = api.SessionHandle ?? api.WasmSession;
  const session = new Session({});
  function request(tool, payload, commit) {
    const receipt = JSON.parse(session[tool](JSON.stringify(payload)));
    const lint = tool === "query" && payload.action === "lint";
    if (!Array.isArray(receipt.gate_failures) || (!lint && receipt.gate_failures.length) ||
        (commit !== undefined && (!receipt.committed || receipt.head.commit_seq !== commit))) {
      throw new Error(`${tool} rejected: ${JSON.stringify(receipt.gate_failures)}`);
    }
    return receipt;
  }
  function artifactBytes(build, name) {
    const matches = build.artifacts.filter(({ filename }) => filename === name);
    if (matches.length !== 1) throw new Error(`expected one artifact: ${name}`);
    const [handle] = matches;
    let offset = 0;
    const chunks = [];
    for (;;) {
      const chunk = session.readArtifactChunk(handle.artifact_id, handle.store_instance_id, offset, 65536);
      if (!(chunk.bytes instanceof Uint8Array) || !chunk.bytes.length || chunk.offset !== offset ||
          chunk.sha256 !== handle.sha256 || chunk.totalBytes !== handle.byte_len) {
        throw new Error(`invalid binary chunk for ${name}`);
      }
      offset += chunk.bytes.length;
      if (offset > handle.byte_len || chunk.eof !== (offset === handle.byte_len)) {
        throw new Error(`invalid binary chunk EOF for ${name}`);
      }
      chunks.push(String.fromCharCode(...chunk.bytes));
      if (chunk.eof) break;
    }
    return { handle, base64: btoa(chunks.join("")) };
  }
  request("edit", {...requests.edit, ops: [{op: "replace_recipe", recipe: source}]}, 1);
  const variants = {};
  for (const variant of ["default", "overrides"]) {
    if (variant === "overrides") request("edit", requests.override, 2);
    const inspected = request("query", requests.inspect);
    const lint = request("query", requests.lint);
    const build = request("build", requests.build);
    const files = ["part.glb", ...requests.build.renders.map(({ filename }) => filename)];
    variants[variant] = {
      recipe_digest: inspected.data.revision.recipe_digest,
      lint,
      artifacts: Object.fromEntries(files.map(name => [name, artifactBytes(build, name)])),
    };
  }
  session.free();
  return { check, formatted, variants };
}
'''

NODE_ENTRY = '''
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { measure } from "./measure.mjs";
const api = await import(pathToFileURL(process.argv[2]));
const fixture = readFileSync("fixture.bzi");
const requests = JSON.parse(readFileSync("requests.json", "utf-8"));
console.log(JSON.stringify(measure(api, fixture, requests)));
'''

WORKER_ENTRY = '''
import * as api from "./preview/workerd.js";
import wasm from "./preview/wasm/baozi_wasm_bg.wasm";
import fixture from "./fixture.bzi";
import requests from "./requests.json";
import { measure } from "./measure.mjs";
export default {
  test() {
    globalThis.fetch = () => { throw new Error("portable-v1 qualification requires zero fetches"); };
    api.initSync(wasm);
    const body = JSON.stringify(measure(api, fixture, JSON.parse(requests)));
    const length = 8192;
    const total = Math.ceil(body.length / length);
    for (let index = 0; index < total; index++) {
      console.log(`BAOZI_PORTABLE_V1 ${index}/${total} ${JSON.stringify(body.slice(index * length, (index + 1) * length))}`);
    }
  }
};
'''


def wasm_driver(preview: Path, workspace: Path, *, workerd=None) -> dict:
    (workspace / "measure.mjs").write_text(JS_DRIVER, encoding="utf-8")
    (workspace / "requests.json").write_text(json.dumps(driver_requests()), encoding="utf-8")
    if workerd:
        raw = run_worker(workerd, preview, workspace)
    else:
        (workspace / "entry.mjs").write_text(NODE_ENTRY, encoding="utf-8")
        raw = run_command(["node", "entry.mjs", preview / "node.js"], cwd=workspace).stdout
    evidence = json.loads(raw)
    check = evidence["check"]
    evidence["check"] = normalize_check(check, [entry["name"] for entry in check["params"]],
                                        passed=check["passed"], dropped=check["droppedDiagnostics"],
                                        param_names_source="reported")
    wasm_root = workspace / "preview" if workerd else preview
    evidence["provenance"] = {"wasm_sha256": sha256((wasm_root / "wasm/baozi_wasm_bg.wasm").read_bytes())}
    if workerd:
        evidence["provenance"]["version"] = command_version(workerd, workspace)
    evidence["formatted_sha256"] = sha256(evidence.pop("formatted").encode("utf-8"))
    for variant in VARIANTS:
        folder = workspace / variant
        folder.mkdir()
        artifacts = evidence["variants"][variant].pop("artifacts")
        for name in ARTIFACTS:
            artifact = artifacts[name]
            data = base64.b64decode(artifact["base64"], validate=True)
            check_artifact(data, artifact["handle"])
            (folder / name).write_bytes(data)
    return evidence


def run_worker(workerd: str, preview: Path, workspace: Path) -> str:
    (workspace / "worker.mjs").write_text(WORKER_ENTRY, encoding="utf-8")
    modules = {"worker.mjs": "esModule", "measure.mjs": "esModule", "fixture.bzi": "data",
               "requests.json": "text", "preview/wasm/baozi_wasm_bg.wasm": "wasm"}
    for file in sorted(preview.rglob("*.js")):
        relative = file.relative_to(preview)
        if relative.name in {"node.js", "bundler.js", "baozi_wasm_bg.js"} or "nodejs" in relative.parts or "bundler" in relative.parts:
            continue
        modules[f"preview/{relative.as_posix()}"] = "esModule"
    for name in modules:
        if name.startswith("preview/"):
            target = workspace / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(preview / name[len("preview/"):], target)
    entries = ",\n".join(f"(name = {json.dumps(name)}, {kind} = embed {json.dumps(name)})"
                          for name, kind in modules.items())
    (workspace / "workerd.capnp").write_text(f'''
using Workerd = import "/workerd/workerd.capnp";
const config :Workerd.Config = (services = [
  (name = "portable-v1", worker = (
    compatibilityDate = "2025-03-26", modules = [{entries}]
  ))
]);
''', encoding="utf-8")
    config = run_command([workerd, "compile", "--config-only", "workerd.capnp"], cwd=workspace).stdout
    result = run_command([workerd, "test", "--binary", "-"], cwd=workspace, input_bytes=config)
    return worker_evidence(result.stdout + b"\n" + result.stderr)


def worker_evidence(logs: bytes) -> str:
    chunks = {}
    total = None
    for line in logs.decode("utf-8").splitlines():
        _, marker, record = line.partition(MARKER)
        if not marker:
            continue
        header, separator, payload = record.partition(" ")
        require(separator and re.fullmatch(r"\d+/\d+", header), "invalid workerd evidence header")
        index, length = map(int, header.split("/"))
        require(0 <= index < length and index not in chunks and total in (None, length),
                "invalid workerd evidence chunk sequence")
        total = length
        chunks[index] = json.loads(payload)
        require(isinstance(chunks[index], str), "invalid workerd evidence chunk payload")
    require(total and len(chunks) == total, "incomplete workerd evidence")
    return "".join(chunks[index] for index in range(total))


@dataclass(frozen=True)
class Image:
    width: int
    height: int
    rgba: bytes


def paeth(left: int, up: int, diagonal: int) -> int:
    estimate = left + up - diagonal
    a, b, c = abs(estimate - left), abs(estimate - up), abs(estimate - diagonal)
    if a <= b and a <= c:
        return left
    return up if b <= c else diagonal


def decode_png(data: bytes) -> Image:
    require(data.startswith(PNG_SIGNATURE), "invalid PNG signature")
    offset = len(PNG_SIGNATURE)
    header = None
    compressed = bytearray()
    idat_started = idat_finished = False
    ended = False
    while offset + 12 <= len(data):
        size, kind = struct.unpack_from(">I4s", data, offset)
        end = offset + 8 + size
        require(end + 4 <= len(data), "truncated PNG chunk")
        payload = data[offset + 8:end]
        crc, = struct.unpack_from(">I", data, end)
        require(zlib.crc32(kind + payload) == crc, f"invalid PNG CRC for {kind!r}")
        offset = end + 4
        if kind == b"IHDR":
            require(header is None and offset == 33 and size == 13, "invalid PNG IHDR")
            header = struct.unpack(">IIBBBBB", payload)
        else:
            require(header is not None, "expected PNG IHDR first")
            if kind == b"IDAT":
                require(not idat_finished, "PNG IDAT chunks must be contiguous")
                idat_started = True
                compressed.extend(payload)
            elif kind == b"IEND":
                require(size == 0, "invalid PNG IEND")
                ended = True
                break
            elif kind == b"tRNS" or not (kind[0] & 32):
                raise VerificationError(f"unsupported PNG chunk {kind!r}")
            elif idat_started:
                idat_finished = True
    require(header is not None and compressed and ended and offset == len(data), "incomplete PNG")
    width, height, bits, color_type, compression, filtering, interlace = header
    require(0 < width * height <= 1024 * 1024, "unsupported PNG dimensions")
    require(bits == 8 and color_type in (2, 6) and (compression, filtering, interlace) == (0, 0, 0),
            "expected non-interlaced 8-bit RGB or RGBA PNG")
    channels = 3 if color_type == 2 else 4
    stride = width * channels
    length = height * (stride + 1)
    decoder = zlib.decompressobj()
    rows = decoder.decompress(compressed, length + 1)
    require(len(rows) == length and decoder.eof and not decoder.unused_data, "invalid PNG scanline length")
    previous = bytearray(stride)
    rgba = bytearray()
    for offset in range(0, length, stride + 1):
        selector = rows[offset]
        require(selector <= 4, f"unsupported PNG row filter {selector}")
        row = bytearray(rows[offset + 1:offset + 1 + stride])
        if selector:
            for index in range(stride):
                left = row[index - channels] if index >= channels else 0
                up = previous[index]
                diagonal = previous[index - channels] if index >= channels else 0
                if selector == 1:
                    predictor = left
                elif selector == 2:
                    predictor = up
                elif selector == 3:
                    predictor = (left + up) // 2
                else:
                    predictor = paeth(left, up, diagonal)
                row[index] = (row[index] + predictor) & 255
        if channels == 4:
            rgba.extend(row)
        else:
            for index in range(0, stride, channels):
                rgba.extend(row[index:index + channels])
                rgba.append(255)
        previous = row
    return Image(width, height, bytes(rgba))


def foreground_mask(image: Image) -> bytearray:
    stride = image.width * 4
    first, last = image.rgba[:3], image.rgba[-stride:-stride + 3]
    require(image.rgba[stride - 4:stride - 1] == first and image.rgba[-4:-1] == last,
            "preview corners disagree on the background RGB")
    # The fixed single view uses an opaque, vertical RGB gradient. Interpolate between
    # its corner colors so the gradient itself cannot count as foreground.
    span = max(image.height - 1, 1)
    mask = bytearray()
    for y in range(image.height):
        background = bytes((a * (span - y) + b * y + span // 2) // span for a, b in zip(first, last))
        start = y * stride
        mask.extend(image.rgba[index:index + 3] != background for index in range(start, start + stride, 4))
    return mask


def compare_images(left: Image, right: Image) -> dict:
    require((left.width, left.height) == (right.width, right.height), "preview dimensions differ")
    first, second = foreground_mask(left), foreground_mask(right)
    intersection = sum(a & b for a, b in zip(first, second))
    union = sum(a | b for a, b in zip(first, second))
    delta = -1
    worst = 0
    for index, (a, b) in enumerate(zip(left.rgba, right.rgba)):
        difference = abs(a - b)
        if difference > delta:
            delta, worst = difference, index
    pixel, channel = divmod(worst, 4)
    y, x = divmod(pixel, left.width)
    return {"foreground_pixels": [sum(first), sum(second)], "intersection_pixels": intersection,
            "union_pixels": union, "mask_iou": intersection / union if union else 0.0,
            "max_channel_delta": delta, "worst_pixel": {"x": x, "y": y, "channel": "RGBA"[channel]}}


def valid_count(value) -> bool:
    return type(value) is int and value >= 0


def valid_digest(value) -> bool:
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def bounds_delta(left: dict, right: dict) -> float:
    differences = []
    for axis in ("bounds_min_meters", "bounds_max_meters"):
        a, b = left[axis], right[axis]
        require(all(isinstance(row, list) and len(row) == 3 and all(
            type(value) in (int, float) and math.isfinite(value) for value in row
        ) for row in (a, b)), f"invalid {axis}")
        differences.extend(abs(i - j) for i, j in zip(a, b))
    return max(differences)


def scene_metrics(lint: dict) -> dict:
    result = {key: lint[key] for key in (*SCENE_COUNTS, "is_watertight", "bounds_min_meters", "bounds_max_meters")}
    require(all(valid_count(result[key]) for key in SCENE_COUNTS) and result["mesh_count"] > 0
            and result["instance_count"] > 0 and type(result["is_watertight"]) is bool, "invalid scene metrics")
    bounds_delta(result, result)
    require(all(lo <= hi for lo, hi in zip(result["bounds_min_meters"], result["bounds_max_meters"])),
            "inverted scene bounds")
    return result


def contact_pair(lint: dict) -> dict:
    matches = []
    for finding in lint["new_findings"]:
        subject = finding["subject"]
        if subject["kind"] != "contact":
            continue
        a, b = subject["a"]["node_path_or_id"], subject["b"]["node_path_or_id"]
        if sorted((a, b)) == CONTACT_ENDPOINTS:
            matches.append({"endpoints": CONTACT_ENDPOINTS, "verdict": finding["code"],
                            "gap_meters": finding["metric"]})
    require(len(matches) == 1, f"expected one base_plate / top_cap contact verdict, got {len(matches)}")
    return matches[0]


def check_contacts(contacts: dict, pair: dict) -> None:
    count, statuses = contacts["body_count"], contacts["status_counts"]
    require(valid_count(count) and count > 0, "contact audit contains no bodies")
    require(contacts["budget_incomplete"] is False and contacts["mating_budget_exceeded"] is False
            and type(contacts["unexamined_pairs"]) is int and contacts["unexamined_pairs"] == 0,
            "contact audit exhausted a budget or left pairs unexamined")
    require(isinstance(statuses, dict) and set(statuses) == set(CONTACT_STATUSES)
            and all(valid_count(value) for value in statuses.values()),
            "contact audit returned invalid status counts")
    require(statuses["unknown"] == 0 and statuses["intersecting"] == 0,
            f"contact audit returned unknown or intersecting pairs: {statuses}")
    require(sum(statuses.values()) == count * (count - 1) // 2 and statuses["near_gap"] > 0,
            "contact audit did not account for every pair and a near gap")
    gap = pair["gap_meters"]
    require(pair["endpoints"] == CONTACT_ENDPOINTS and pair["verdict"] == "contact.near_gap"
            and type(gap) in (int, float) and 0.019 - BOUNDS_TOLERANCE <= gap <= 0.019 + BOUNDS_TOLERANCE,
            f"expected a 0.019 m base_plate / top_cap near gap, got {pair}")


def assemble_evidence(raw: dict, binary: str, workspace: Path, runtime: str, failures: list) -> tuple:
    evidence = {"check": raw["check"], "formatted_sha256": raw["formatted_sha256"],
                "provenance": raw["provenance"], "variants": {}}
    images = {}
    renders = driver_requests()["build"]["renders"]
    for variant in VARIANTS:
        record = raw["variants"][variant]
        row = evidence["variants"][variant] = {"recipe_digest": record["recipe_digest"]}
        folder = workspace / variant
        try:
            lint = checked_receipt(record["lint"])
            row["scene"] = scene_metrics(lint["data"]["lint"])
            row["contacts"] = lint["data"]["lint"]["contacts"]
            row["contact_pair"] = contact_pair(lint)
        except (ValueError, TypeError, KeyError) as exc:
            failure(failures, "B", runtime, str(exc), variant)
        try:
            glb = folder / "part.glb"
            require(glb.read_bytes()[:4] == b"glTF", "exported artifact is missing GLB magic")
            imported = json.loads(run_command([binary, "lint", glb, "--strict", "--json"], cwd=workspace).stdout)
            row["glb_reimport"] = scene_metrics(imported["metrics"])
        except (ValueError, TypeError, KeyError, OSError, subprocess.TimeoutExpired) as exc:
            failure(failures, "C", runtime, f"GLB re-import: {exc}", variant)
        row["previews"] = {}
        for render in renders:
            mode = render["mode"]
            try:
                require_geometry_only(render)
                payload = (folder / render["filename"]).read_bytes()
                image = decode_png(payload)
                require((image.width, image.height) == (SIZE, SIZE), f"expected a {SIZE}x{SIZE} PNG")
                count = sum(foreground_mask(image))
                row["previews"][mode] = {"rgba8_sha256": sha256(image.rgba), "foreground_pixels": count}
                images[variant, mode] = image
                require(count > 0, "empty preview foreground")
            except (ValueError, OSError, zlib.error) as exc:
                failure(failures, "C", runtime, f"{mode}: {exc}", variant)
    return evidence, images


def failure(failures: list, category: str, runtime: str, reason: str, variant=None) -> None:
    item = {"class": category, "runtime": runtime, "reason": reason}
    if variant is not None:
        item["variant"] = variant
    failures.append(item)


def compare_evidence(runtimes: dict, images: dict, failures: list) -> list:
    comparisons = []
    valid_contacts = {}
    for name, reading in runtimes.items():
        check = reading["check"]
        if (check["passed"] is not True or check["param_names"] != sorted(PARAM_PROBES)
                or not valid_count(check["diagnostics_count"]) or not valid_digest(reading["formatted_sha256"])):
            failure(failures, "A", name, f"invalid fixture check or formatter digest: {check}")
        variants = reading["variants"]
        for variant, row in variants.items():
            if not valid_digest(row["recipe_digest"]):
                failure(failures, "A", name, "invalid canonical recipe digest", variant)
            try:
                check_contacts(row["contacts"], row["contact_pair"])
            except (ValueError, TypeError, KeyError) as exc:
                failure(failures, "B", name, str(exc), variant)
                row.pop("contacts", None)
                row.pop("contact_pair", None)
            else:
                valid_contacts[name, variant] = (row["contacts"]["body_count"], row["contacts"]["status_counts"])
            if "scene" in row and "glb_reimport" in row:
                scene, imported = row["scene"], row["glb_reimport"]
                row["glb_source_bounds_max_delta_meters"] = bounds_delta(scene, imported)
                fields = (*ROUNDTRIP_COUNTS, "is_watertight")
                if (any(scene[key] != imported[key] for key in fields)
                        or row["glb_source_bounds_max_delta_meters"] > BOUNDS_TOLERANCE):
                    failure(failures, "C", name, "GLB round trip changed mesh/triangle counts, watertightness or bounds", variant)
        if variants["default"]["recipe_digest"] == variants["overrides"]["recipe_digest"]:
            failure(failures, "A", name, "overrides did not change the canonical recipe digest")

    for left, right in combinations(runtimes, 2):
        a, b = runtimes[left], runtimes[right]
        pair = f"{left} / {right}"
        failure_count = len(failures)
        comparison = {"runtimes": [left, right], "variants": {}}
        comparisons.append(comparison)
        if any(a["check"][key] != b["check"][key] for key in ("passed", "param_names", "diagnostics_count")):
            failure(failures, "A", pair, "check differs")
        if a["formatted_sha256"] != b["formatted_sha256"]:
            failure(failures, "A", pair, "formatted_sha256 differs")
        for variant in VARIANTS:
            first, second = a["variants"][variant], b["variants"][variant]
            row = comparison["variants"][variant] = {"previews": {}}
            if first["recipe_digest"] != second["recipe_digest"]:
                failure(failures, "A", pair, "canonical recipe digests differ", variant)
            for field, category in (("scene", "B"), ("glb_reimport", "C")):
                if field not in first or field not in second:
                    continue
                row[f"{field}_bounds_max_delta_meters"] = bounds_delta(first[field], second[field])
                for key in (*SCENE_COUNTS, "is_watertight"):
                    if first[field][key] != second[field][key]:
                        failure(failures, category, pair, f"{field}.{key} differs", variant)
                if row[f"{field}_bounds_max_delta_meters"] > BOUNDS_TOLERANCE:
                    failure(failures, category, pair, f"{field} AABB differs beyond tolerance", variant)
            first_contacts, second_contacts = (valid_contacts.get((name, variant)) for name in (left, right))
            if first_contacts is not None and second_contacts is not None and first_contacts != second_contacts:
                failure(failures, "B", pair, "contact body or status counts differ", variant)
            for mode in VIEWS:
                image_a, image_b = (images[name].get((variant, mode)) for name in (left, right))
                if image_a is None or image_b is None:
                    failure(failures, "C", pair, f"missing {mode} preview for comparison", variant)
                    continue
                metrics = row["previews"][mode] = compare_images(image_a, image_b)
                if min(metrics["foreground_pixels"]) == 0 or metrics["mask_iou"] < MASK_IOU_MIN:
                    failure(failures, "C", pair, f"{mode} foreground mask IoU below {MASK_IOU_MIN}", variant)
                if metrics["max_channel_delta"] > CHANNEL_DELTA_MAX:
                    failure(failures, "C", pair, f"{mode} RGBA8 channel delta exceeds {CHANNEL_DELTA_MAX}", variant)
        comparison["passed"] = len(failures) == failure_count
    return comparisons


def executable(value: str) -> str:
    path = value if Path(value).is_file() else shutil.which(value)
    return str(Path(path).absolute()) if path else value  # Preserve virtual environment symlinks.


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baozi-bin", default="baozi", help="path to the native CLI from this checkout")
    parser.add_argument("--python", default=sys.executable, help="Python interpreter with this checkout's baozi3d installed")
    parser.add_argument("--wasm-preview-dir", type=Path, default=ROOT / PREVIEW, help="built preview flavor directory")
    parser.add_argument("--workerd-bin", help="real workerd executable (default: search PATH)")
    parser.add_argument("--require-workerd", action="store_true", help="fail unless real workerd also qualifies")
    parser.add_argument("--json-out", type=Path, default=Path("portable-v1-evidence.json"), help="evidence report path")
    return parser.parse_args(argv)


def qualify(args) -> dict:
    report = {"schema_version": 1, "profile": "portable-v1", "fixture": FIXTURE.as_posix(),
              "contact_config": CONTACT_CONFIG, "overrides": {"bolt_count": 6, "width": "150mm"},
              "preview": {"pose": "rest", "view": "iso", "width": SIZE, "height": SIZE, "modes": VIEWS,
                          "show_grid": False, "show_overlay": False},
              "thresholds": {"bounds_meters": BOUNDS_TOLERANCE, "mask_iou": MASK_IOU_MIN,
                             "rgba8_channel_delta": CHANNEL_DELTA_MAX},
              "runtimes": {}, "failures": [], "skipped": {}}
    failures = report["failures"]
    workerd = executable(args.workerd_bin) if args.workerd_bin else shutil.which("workerd")
    if not workerd:
        if args.require_workerd:
            failure(failures, "runtime", "workerd", "required workerd executable not found on PATH")
        else:
            report["skipped"]["workerd"] = "workerd executable not found on PATH"
    report["checkout_commit"] = run_command(["git", "rev-parse", "HEAD"], cwd=ROOT).stdout.decode("ascii").strip()
    source = (ROOT / FIXTURE).read_bytes()
    text = source.decode("utf-8")
    report["fixture_sha256"] = sha256(source)
    # Keep the named CLI/Python probes exhaustive for this fixture's top-level declarations.
    require(sorted(re.findall(r"(?m)^param[ \t]+([a-zA-Z_]\w*)[ \t]*:", text.lstrip("\ufeff"))) == sorted(PARAM_PROBES),
            "the fixture's declarations differ from the portable-v1 parameter probes")
    binary, python = executable(args.baozi_bin), executable(args.python)
    preview = args.wasm_preview_dir.resolve()
    drivers = {
        "native_cli": lambda folder: native_driver(binary, folder),
        "python": lambda folder: json.loads(run_command([python, "-B", "-c", (
            "from pathlib import Path; import runpy, sys; "
            "runpy.run_path(sys.argv[1])['python_driver'](Path(sys.argv[2]))"
        ), str(Path(__file__).resolve()), str(folder)], cwd=folder).stdout),
        "wasm_node": lambda folder: wasm_driver(preview, folder),
    }
    if workerd:
        drivers["workerd"] = lambda folder: wasm_driver(preview, folder, workerd=workerd)
    images = {}
    with tempfile.TemporaryDirectory(prefix="baozi-portable-v1-") as temp:
        for name, driver in drivers.items():
            folder = Path(temp).resolve() / name
            folder.mkdir()
            (folder / "fixture.bzi").write_bytes(source)
            try:
                report["runtimes"][name], images[name] = assemble_evidence(driver(folder), binary, folder, name, failures)
            except (ValueError, TypeError, KeyError, OSError, subprocess.TimeoutExpired) as exc:
                failure(failures, "runtime", name, str(exc))
    comparisons = report["comparisons"] = compare_evidence(report["runtimes"], images, failures)
    complete = len(report["runtimes"]) == 4 and len(comparisons) == 6 and all(row["passed"] for row in comparisons)
    if args.require_workerd and not complete and not failures:
        failure(failures, "runtime", "qualification", "expected four runtimes and six comparisons")
    report["passed"] = not failures
    report["qualified"] = complete and report["passed"]
    report["status"] = "failed" if failures else "qualified" if complete else "partial"
    return report


def main(argv=None) -> int:
    args = parse_args(argv)
    try:
        report = qualify(args)
        args.json_out.write_text(json.dumps(report, indent=2, sort_keys=True, allow_nan=False) + "\n", encoding="utf-8")
    except (ValueError, OSError, subprocess.TimeoutExpired) as exc:
        print(f"portable-v1: {exc}", file=sys.stderr)
        return 1
    print(f"portable-v1 evidence: {args.json_out}")
    for item in report["failures"]:
        variant = f" ({item['variant']})" if "variant" in item else ""
        print(f"{item['class']} {item['runtime']}{variant}: {item['reason']}", file=sys.stderr)
    passed = report["qualified"] if args.require_workerd else report["passed"]
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
