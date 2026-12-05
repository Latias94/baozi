#!/usr/bin/env python3
"""Validate a Baozi delivery cohort with independent applications.

By default, build a small cohort with the Baozi CLI. Use --export-dir to keep its
assets and manifest, or --cohort-dir to validate a prepared directory containing
manifest.json. The version 1 manifest lists cases with unique `id` and relative
`path` fields. USDZ cases can declare `arkit_eligible`. GLB cases declare `class`
(geometry-only, textured or draco-required) and `expected` mesh and material
counts, uv0/uv1 presence, bounds_m (min and max), and image MIME types and sizes.
"""

import argparse
import base64
from contextlib import ExitStack
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import zlib


REPO = Path(__file__).resolve().parents[1]
TOOLS = ("usdchecker", "threejs", "gltf-validator", "blender", "f3d", "godot")
USD_SUFFIXES = (".usda", ".usdc", ".usdz")
CLASSES = ("geometry-only", "textured", "draco-required")
MANIFEST = "manifest.json"


class OracleError(Exception):
    """A failed export, malformed case, or failed external check."""


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--baozi-bin", help="Baozi executable (default: BAOZI_BIN or PATH)")
    source.add_argument("--cohort-dir", type=Path, help="Read a previously exported cohort")
    parser.add_argument("--export-dir", type=Path, help="Keep the generated cohort in this directory")
    parser.add_argument("--three-dir", type=Path, help="Path to the installed Three.js package")
    parser.add_argument("--require", action="append", choices=TOOLS, default=[], metavar="TOOL",
                        help="Fail if TOOL is unavailable or has no cases. Repeat per tool. "
                             "Choices: " + ", ".join(TOOLS))
    parser.add_argument("--timeout", type=float, default=30, metavar="SECONDS",
                        help="Timeout for each command, including tool probes (default: 30)")
    parser.add_argument("--json", action="store_true", help="Write a structured report to stdout")
    args = parser.parse_args(argv)
    if args.cohort_dir is not None and args.export_dir is not None:
        parser.error("--export-dir applies only when building the cohort")
    if not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("--timeout must be finite and positive")
    return args


def executable(name, variable=None):
    value = os.environ.get(variable, name) if variable else name
    found = shutil.which(os.path.expanduser(value)) if value else None
    return str(Path(found).resolve()) if found else None


def three_dir(explicit):
    path = explicit if explicit is not None else Path(os.environ.get(
        "BAOZI_THREE_PATH", REPO / "web/demo/app/node_modules/three"
    ))
    path = path.expanduser().resolve()
    return path if (path / "examples/jsm/loaders/GLTFLoader.js").is_file() else None


def baozi_bin(explicit):
    requested = explicit if explicit is not None else os.environ.get("BAOZI_BIN")
    if requested is not None:
        return executable(requested)
    target = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "target"))
    return (executable("baozi") or executable(str(target / "debug/baozi"))
            or executable(str(target / "release/baozi")))


def command(argv, timeout, *, check=True):
    try:
        result = subprocess.run(argv, capture_output=True, text=True, encoding="utf-8",
                                errors="replace", timeout=timeout, check=False)
    except subprocess.TimeoutExpired as error:
        raise OracleError(f"{Path(argv[0]).name} timed out after {timeout:g}s") from error
    if check and result.returncode:
        output = (result.stderr.strip() + "\n" + result.stdout.strip()).strip()
        raise OracleError(f"{Path(argv[0]).name} exited {result.returncode}: {output[-4000:]}")
    return result


def version(exe, timeout):
    result = command([exe, "--version"], timeout, check=False)
    text = result.stdout.strip() or result.stderr.strip()
    if result.returncode == 0 and text:
        return text.splitlines()[0]
    if Path(exe).stem in ("usdcat", "usdchecker"):
        # Some upstream OpenUSD releases have no --version flag.
        command([exe, "--help"], timeout)
        return "version unavailable"
    raise OracleError(f"{Path(exe).name} failed its --version probe: {text}")


USDA_FIXTURE = '''#usda 1.0
(
    defaultPrim = "Root"
    metersPerUnit = 0.01
    upAxis = "Z"
)
def Xform "Root" {
    double3 xformOp:translate = (100, 200, 300)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    def Mesh "Plate" {
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (200, 0, 0), (200, 100, 50), (0, 100, 50)]
        int[] faceVertexCounts = [3, 3]
        int[] faceVertexIndices = [0, 1, 2, 0, 2, 3]
        texCoord2f[] primvars:st = [(0, 0), (1, 0), (1, 1), (0, 1)] (interpolation = "vertex")
    }
}
'''

OBJ_FIXTURE = """mtllib plate.mtl
o Plate
v -2 1 -1
v 2 1 -1
v 2 3 0
v -2 3 0
vt 0 0
vt 1 0
vt 1 1
vt 0 1
usemtl paint
f 1/1 2/2 3/3
usemtl trim
f 1/1 3/3 4/4
"""
MTL_FIXTURE = "newmtl paint\nKd 1 1 1\nmap_Kd paint.png\nnewmtl trim\nKd 0 0 1\n"


def fixture_png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes([0, 220, 31, 48, 41, 140, 220,
                                                  0, 32, 211, 104, 245, 211, 53])))
            + chunk(b"IEND", b""))


def textured_gltf():
    payload = struct.pack("<20f", 0, 0, 0, 2, 0, 0, 2, 1, 0, 0, 1, 0, 0, 0, 1, 0, 1, 1, 0, 1)
    document = {
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "translation": [2, 3, 4]}],
        "buffers": [{"uri": "plate.bin", "byteLength": len(payload)}],
        "bufferViews": [{"buffer": 0, "byteLength": 48, "target": 34962},
                        {"buffer": 0, "byteOffset": 48, "byteLength": 32, "target": 34962}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3",
                       "min": [0, 0, 0], "max": [2, 1, 0]},
                      {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2"}],
        "images": [{"uri": "paint.png"}], "textures": [{"source": 0}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "meshes": [{"primitives": [{"mode": 6, "material": 0,
                                    "attributes": {"POSITION": 0, "TEXCOORD_0": 1}}]}],
    }
    return document, payload


def write_glb(path, document, payload):
    data = json.dumps(document, sort_keys=True, separators=(",", ":")).encode()
    data += b" " * (-len(data) % 4)
    payload += b"\0" * (-len(payload) % 4)
    chunks = struct.pack("<I4s", len(data), b"JSON") + data
    chunks += struct.pack("<I4s", len(payload), b"BIN\0") + payload
    path.write_bytes(struct.pack("<4sII", b"glTF", 2, 12 + len(chunks)) + chunks)


def write_draco_case(path):
    # Draco encoder 1.5.7 output for the two triangles of the textured fixture.
    payload = base64.b64decode(
        "RFJBQ08CAgEBAAAABAIBAgAAAR//ARH/AREC/wAAAAAAAQAJAwAAAAEDCQIAAQAAAAAA"
        "AAAAAAAAAAAAAABAAACAPwAAAAAAAAAAAACAPwAAAAAAAABAAAAAAAAAAAAAAAAAAAAA"
        "AAAAgD8AAIA/AAAAAAAAgD8AAIA/AAAAAA=="
    )
    extension = "KHR_draco_mesh_compression"
    document, _ = textured_gltf()
    del document["images"], document["textures"]
    document["materials"] = [{"name": "plate"}]
    document["buffers"] = [{"byteLength": len(payload)}]
    document["bufferViews"] = [{"buffer": 0, "byteLength": len(payload)}]
    for accessor in document["accessors"]:
        del accessor["bufferView"]
    document["accessors"].append({"componentType": 5123, "count": 6, "type": "SCALAR"})
    document["meshes"][0]["primitives"][0].update({
        "mode": 4, "indices": 2,
        "extensions": {extension: {"bufferView": 0, "attributes": {"POSITION": 0, "TEXCOORD_0": 1}}},
    })
    document.update(extensionsUsed=[extension], extensionsRequired=[extension])
    write_glb(path, document, payload)


def tray_recipe():
    def rect(x, z):
        return {"outer": [[-x, -z], [x, -z], [x, z], [-x, z]]}

    def paint(source, material):
        return dict(op="paint_material", source=source, selector="all", material=material)

    def shift(source, translate):
        return dict(op="transform", source=source, transform={"translate": translate})

    return {
        "schema_version": 1,
        "materials": {name: {"base_color": color} for name, color in (
            ("body", [0, 0, 1, 1]), ("foot", [1, 0, 0, 1]), ("trim", [1, 1, 0, 1])
        )},
        "defs": {
            "stock": dict(op="sweep", profile=rect(2, 1.5),
                          path={"points": [[0, 0, 0], [0, 2.5, 0]], "up_hint": [1, 0, 0]}),
            "shell": dict(op="shell", source="stock", thickness=0.3125, direction="inward",
                          open_faces={"facing": {"dir": [0, 1, 0], "angle_tol_deg": 1}},
                          assertion={"exact_count": 2}),
            "body": paint("shell", "body"),
            "loft": dict(op="loft", sections=[
                {"profile": rect(0.75, 0.5625), "transform": {"translate": [0, y, 0]}, "seam_index": 0}
                for y in (0, 1)
            ], resample_segments=4),
            "taper": dict(op="deform", source="loft",
                          deform={"kind": "taper", "axis": "y", "scale_start": [1, 1],
                                  "scale_end": [0.75, 0.875]}),
            "painted_foot": paint("taper", "foot"),
            "foot": shift("painted_foot", [0.375, -0.75, 0.25]),
            "cutter": dict(op="box", size=[1.5, 1.25, 0.75]),
            "bevel": dict(op="bevel_edges", source="cutter", selector="all", width=0.0625,
                          assertion={"exact_count": 12}),
            "painted_cutter": paint("bevel", "trim"),
            "hole": shift("painted_cutter", [2.0625, 1.75, -0.125]),
            "tray": dict(op="boolean", left="body", right="foot", operation="union"),
            "drilled": dict(op="boolean", left="tray", right="hole", operation="difference"),
        },
        "roots": [{"source": "drilled", "transform": {
            "translate": [2, 0.625, -1.5], "rotate_deg": [0, 90, 0],
        }}],
    }


def expected(meshes, bounds, *, uv1=False, mime=None):
    images = [{"mime": mime, "width": 2, "height": 2}] if mime else []
    return {"meshes": meshes, "materials": meshes, "uv0": True, "uv1": uv1,
            "bounds_m": bounds, "images": images}


def export_cohort(root, baozi, timeout):
    root.mkdir(parents=True, exist_ok=True)
    inputs = root / "inputs"
    inputs.mkdir()
    (inputs / "tray.json").write_text(json.dumps(tray_recipe(), sort_keys=True), encoding="utf-8")
    (inputs / "plate.usda").write_text(USDA_FIXTURE, encoding="utf-8")
    (inputs / "plate.obj").write_text(OBJ_FIXTURE, encoding="utf-8")
    (inputs / "plate.mtl").write_text(MTL_FIXTURE, encoding="utf-8")
    (inputs / "paint.png").write_bytes(fixture_png())
    document, payload = textured_gltf()
    (inputs / "textured.gltf").write_text(json.dumps(document), encoding="utf-8")
    (inputs / "plate.bin").write_bytes(payload)
    fixtures = (
        ("tray", "tray.json", expected(3, [[0.5, -0.125, -3.5], [3.5, 3.125, 0.5]], uv1=True)),
        ("gltf_paint", "textured.gltf", expected(1, [[2, 3, 4], [4, 4, 4]], mime="image/png")),
        ("obj_paint", "plate.obj", expected(2, [[-2, 1, -1], [2, 3, 0]], mime="image/jpeg")),
        ("usd_cm", "plate.usda", expected(1, [[1, 3, -3], [3, 3.5, -2]])),
    )
    cases = []
    visual_diff = []
    for name, source, truth in fixtures:
        folder = root / name
        folder.mkdir()
        glb = folder / "asset.glb"
        source_path = inputs / source
        jpeg = ["--texture-format", "jpeg"] if name == "obj_paint" else []
        argv = (["build", source_path, "--out", glb, "--pack-uvs", "--uv-destination", "new:1"]
                if name == "tray" else ["convert", source_path, glb, *jpeg])
        command([baozi, *argv], timeout)
        cases.append({"id": name + "/glb", "path": glb.relative_to(root).as_posix(),
                      "class": "textured" if truth["images"] else "geometry-only", "expected": truth})
        stage_source = glb if name == "tray" else source_path
        for suffix in USD_SUFFIXES:
            stage = folder / ("asset" + suffix)
            command([baozi, "convert", stage_source, stage], timeout)
            cases.append({"id": name + "/" + suffix[1:], "path": stage.relative_to(root).as_posix(),
                          "arkit_eligible": suffix == ".usdz"})
        for layout in ("embedded", "separate"):
            output = folder / (layout + ".gltf")
            command([baozi, "convert", glb, output, "--gltf-buffer", layout, "--gltf-images", layout], timeout)
            cases.append({"id": name + "/" + layout, "path": output.relative_to(root).as_posix()})
        diff = command([baozi, "diff", glb, folder / "embedded.gltf", "--visual-only", "--visual-mode",
                        "albedo", "--visual-view", "iso", "--visual-size", "96", "--json"], timeout)
        report = json.loads(diff.stdout)
        if report.get("scope") != ["visual"] or report.get("visual", {}).get("verdict") != "match":
            raise OracleError(f"{name}: visual-only comparison did not match")
        visual_diff.append({"id": name, "verdict": "match"})
    draco = root / "draco.glb"
    write_draco_case(draco)
    cases.append({"id": "draco/glb", "path": draco.name, "class": "draco-required",
                  "expected": expected(1, [[2, 3, 4], [4, 4, 4]])})
    manifest = {"schema_version": 1, "cases": cases, "required_cells": [case["id"] for case in cases],
                "visual_diff": visual_diff}
    (root / MANIFEST).write_text(json.dumps(manifest, sort_keys=True, indent=2) + "\n", encoding="utf-8")


def read_cohort(root):
    raw = (root / MANIFEST).read_bytes()
    manifest = json.loads(raw)
    if manifest.get("schema_version") != 1 or not isinstance(manifest.get("cases"), list):
        raise OracleError("expected manifest schema_version 1 with a cases list")
    cases = []
    ids, paths = set(), set()
    for row in manifest["cases"]:
        case_id, name = row["id"], row["path"]
        if not isinstance(case_id, str) or not case_id or case_id in ids:
            raise OracleError(f"invalid or duplicate case ID: {case_id!r}")
        relative = Path(name)
        path = (root / relative).resolve()
        if (relative.is_absolute() or ".." in relative.parts or path == root
                or not path.is_relative_to(root) or path in paths):
            raise OracleError(f"{case_id}: invalid or duplicate path {name!r}")
        if not path.is_file() or path.stat().st_size == 0:
            raise OracleError(f"{case_id}: missing or empty cell {name}")
        suffix = path.suffix.lower()
        if suffix not in (*USD_SUFFIXES, ".glb", ".gltf"):
            raise OracleError(f"{case_id}: unsupported format {suffix}")
        if row.get("arkit_eligible", False) and suffix != ".usdz":
            raise OracleError(f"{case_id}: ARKit eligibility requires USDZ")
        if suffix == ".glb" and (row.get("class") not in CLASSES or not isinstance(row.get("expected"), dict)):
            raise OracleError(f"{case_id}: GLB requires a class and explicit expected results")
        ids.add(case_id)
        paths.add(path)
        cases.append({**row, "file": path})
    missing = set(manifest.get("required_cells", [])) - ids
    if missing:
        raise OracleError("missing declared cells: " + ", ".join(sorted(missing)))
    return cases, {"cases": len(cases), "manifest_sha256": hashlib.sha256(raw).hexdigest(),
                   "visual_diff": manifest.get("visual_diff", [])}


def probe(tool, args):
    timeout = args.timeout
    if tool == "usdchecker":
        checker = executable("usdchecker", "BAOZI_USDCHECKER")
        cat = executable("usdcat", "BAOZI_USDCAT")
        if not (checker and cat):
            return None, "usdchecker and usdcat are unavailable or incomplete"
        return (checker, cat), {"usdchecker": version(checker, timeout), "usdcat": version(cat, timeout)}
    if tool in ("threejs", "gltf-validator"):
        node = executable("node", "BAOZI_NODE")
        if tool == "threejs":
            module = three_dir(args.three_dir)
            description = "Three.js (--three-dir, BAOZI_THREE_PATH or the web demo install)"
        else:
            configured = os.environ.get("BAOZI_GLTF_VALIDATOR")
            module = Path(configured).expanduser().resolve() if configured else None
            description = "gltf-validator (BAOZI_GLTF_VALIDATOR)"
        if not node or module is None or not (module / "package.json").is_file():
            return None, f"Node.js and {description} are required"
        module_version = json.loads((module / "package.json").read_text(encoding="utf-8"))["version"]
        return (node, module), {"node": version(node, timeout), tool: module_version}
    exe = executable(tool, "BAOZI_" + tool.upper())
    if not exe and tool == "godot" and "BAOZI_GODOT" not in os.environ:
        exe = executable("godot4")
    if not exe:
        return None, f"{tool} executable is unavailable"
    return (exe,), {tool: version(exe, timeout)}


def applicable(tool, case):
    suffix = case["file"].suffix.lower()
    if tool == "usdchecker":
        return suffix in USD_SUFFIXES
    if tool == "gltf-validator":
        return suffix in (".glb", ".gltf")
    return suffix == ".glb" and (tool == "threejs" or case["class"] != "draco-required")


def check_case(tool, tools, case, timeout, scratch):
    file = case["file"]
    if tool == "usdchecker":
        checker, cat = tools
        command([cat, "--loadOnly", file], timeout)
        command([checker, "--strict", file], timeout)
        checks = ["loadOnly", "strict"]
        if case.get("arkit_eligible"):
            command([checker, "--arkit", file], timeout)
            checks.append("arkit")
        return {"checks": checks}
    if tool == "threejs":
        node, module = tools
        result = command([node, "--input-type=module", "-e", THREE_JS, module, file,
                          case["class"], json.dumps(case["expected"])], timeout)
        return json.loads(result.stdout)
    if tool == "gltf-validator":
        node, module = tools
        result = command([node, "-e", KHRONOS_JS, module, file], timeout)
        return json.loads(result.stdout)
    exe, = tools
    return check_import(tool, exe, file, timeout, scratch)


KHRONOS_JS = r"""
const fs = require('node:fs');
const path = require('node:path');
const [moduleDir, file] = process.argv.slice(1);
const root = fs.realpathSync(path.dirname(file));
const external = new Set();
function relative(file) {
  const name = path.relative(root, file);
  if (!name || name === '..' || name.startsWith('..' + path.sep) || path.isAbsolute(name)) {
    throw new Error('Resource outside asset directory: ' + file);
  }
  return name.split(path.sep).join('/');
}
require(moduleDir).validateBytes(new Uint8Array(fs.readFileSync(file)), {
  uri: path.basename(file),
  maxIssues: 0,
  externalResourceFunction: async uri => {
    const name = decodeURIComponent(uri);
    if (/[:\\?#]/.test(name) || path.isAbsolute(name)) throw new Error('Non-local resource: ' + uri);
    const candidate = path.resolve(root, name);
    const key = relative(candidate);
    const resolved = fs.realpathSync(candidate);
    relative(resolved);
    const buffer = await fs.promises.readFile(resolved);
    external.add(key);
    return new Uint8Array(buffer);
  }
}).then(report => {
  const {numErrors, numWarnings, messages} = report.issues;
  if (numErrors !== 0 || messages.some(issue => issue.code === 'IO_ERROR')) {
    throw new Error(JSON.stringify(report.issues));
  }
  console.log(JSON.stringify({num_errors: numErrors, num_warnings: numWarnings, external: [...external].sort()}));
}).catch(error => { console.error(error); process.exitCode = 1; });
"""


THREE_JS = r"""
import assert from 'node:assert/strict';
import { resolveObjectURL } from 'node:buffer';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { Worker } from 'node:worker_threads';
import { inflateSync } from 'node:zlib';

const [moduleDir, file, kind, expectedJson] = process.argv.slice(1);
const expected = JSON.parse(expectedJson);
const moduleUrl = path => pathToFileURL(join(moduleDir, path)).href;
globalThis.self = globalThis;
const { Box3 } = await import(moduleUrl('build/three.module.js'));
const { GLTFLoader } = await import(moduleUrl('examples/jsm/loaders/GLTFLoader.js'));

function glbChunks(bytes) {
  assert.ok(bytes.length >= 20 && bytes.toString('ascii', 0, 4) === 'glTF', 'Expected a GLB');
  assert.equal(bytes.readUInt32LE(4), 2, 'GLB version');
  assert.equal(bytes.readUInt32LE(8), bytes.length, 'GLB length');
  const jsonEnd = 20 + bytes.readUInt32LE(12);
  assert.ok(jsonEnd <= bytes.length && bytes.toString('ascii', 16, 20) === 'JSON', 'GLB JSON chunk');
  const document = JSON.parse(bytes.toString('utf8', 20, jsonEnd));
  if (jsonEnd === bytes.length) return [document, Buffer.alloc(0)];
  const start = jsonEnd + 8;
  assert.ok(start <= bytes.length && bytes.toString('ascii', jsonEnd + 4, start) === 'BIN\0', 'GLB BIN chunk');
  const end = start + bytes.readUInt32LE(jsonEnd);
  assert.ok(end <= bytes.length, 'Truncated GLB BIN chunk');
  return [document, bytes.subarray(start, end)];
}

function imageBytes(document, binary, index) {
  const image = document.images?.[index];
  assert.ok(image, `Missing image ${index}`);
  if (image.bufferView !== undefined) {
    const view = document.bufferViews[image.bufferView];
    assert.ok(view?.buffer === 0 && !document.buffers[0].uri, `Image ${index} is outside the GLB BIN chunk`);
    const start = view.byteOffset ?? 0;
    const end = start + view.byteLength;
    assert.ok(Number.isSafeInteger(start) && start >= 0 && Number.isSafeInteger(end) && end > start &&
              end <= document.buffers[0].byteLength && end <= binary.length, `Invalid image ${index} bufferView`);
    return [image.mimeType, binary.subarray(start, end)];
  }
  const data = /^data:(image\/(?:png|jpeg));base64,([A-Za-z0-9+/]+={0,2})$/.exec(image.uri ?? '');
  assert.ok(data, `Image ${index} is missing embedded PNG/JPEG data`);
  return [data[1], Buffer.from(data[2], 'base64')];
}

function boundedPixels(width, height, format) {
  assert.ok(width > 0 && height > 0 && width * height <= 32 * 1024 * 1024, `${format}: invalid image size`);
}

function crc32(bytes) {
  let crc = -1;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ ((crc & 1) ? 0xedb88320 : 0);
  }
  return (crc ^ -1) >>> 0;
}

function paeth(a, b, c) {
  const pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c);
  return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
}

function decodePng(bytes) {
  assert.ok(bytes.length >= 33 && bytes.subarray(0, 8).equals(Buffer.from('89504e470d0a1a0a', 'hex')) &&
            bytes.readUInt32BE(8) === 13 && bytes.toString('ascii', 12, 16) === 'IHDR', 'Invalid PNG IHDR');
  const width = bytes.readUInt32BE(16), height = bytes.readUInt32BE(20);
  boundedPixels(width, height, 'PNG');
  const depth = bytes[24], color = bytes[25], interlace = bytes[28];
  const channels = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 }[color];
  const depths = { 0: [1, 2, 4, 8, 16], 2: [8, 16], 3: [1, 2, 4, 8], 4: [8, 16], 6: [8, 16] }[color];
  assert.ok(depths?.includes(depth) && bytes[26] === 0 && bytes[27] === 0 && interlace <= 1, 'Invalid PNG layout');
  const idat = [];
  let ended = false, palette = false;
  for (let offset = 8; offset + 12 <= bytes.length;) {
    const length = bytes.readUInt32BE(offset), start = offset + 8, end = start + length;
    const kind = bytes.toString('ascii', offset + 4, start);
    assert.ok(end + 4 <= bytes.length, 'Truncated PNG chunk');
    assert.equal(crc32(bytes.subarray(offset + 4, end)), bytes.readUInt32BE(end), `PNG ${kind} CRC`);
    if (kind === 'IDAT') idat.push(bytes.subarray(start, end));
    if (kind === 'PLTE') palette = length > 0 && length % 3 === 0 && length <= 768;
    offset = end + 4;
    if (kind === 'IEND') {
      ended = length === 0 && offset === bytes.length;
      break;
    }
  }
  assert.ok(ended && idat.some(chunk => chunk.length) && (color !== 3 || palette), 'Missing PNG pixel payload or IEND');
  const passes = interlace ? [[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4],
                              [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]] : [[0, 0, 1, 1]];
  const rows = passes.map(([x, y, dx, dy]) => {
    const columns = Math.max(0, Math.ceil((width - x) / dx));
    return [Math.ceil(columns * channels * depth / 8), Math.max(0, Math.ceil((height - y) / dy))];
  }).filter(([stride, lines]) => stride && lines);
  const size = rows.reduce((sum, [stride, lines]) => sum + (stride + 1) * lines, 0);
  const data = inflateSync(Buffer.concat(idat), { maxOutputLength: size });
  assert.equal(data.length, size, 'PNG scanline payload length');
  const pixels = Buffer.alloc(rows.reduce((sum, [stride, lines]) => sum + stride * lines, 0));
  const bytesPerPixel = Math.ceil(channels * depth / 8);
  let input = 0, output = 0;
  for (const [stride, lines] of rows) {
    for (let y = 0; y < lines; y++) {
      const filter = data[input++];
      assert.ok(filter <= 4, 'Invalid PNG row filter');
      for (let x = 0; x < stride; x++) {
        const a = x < bytesPerPixel ? 0 : pixels[output - bytesPerPixel];
        const b = y === 0 ? 0 : pixels[output - stride];
        const c = x < bytesPerPixel || y === 0 ? 0 : pixels[output - stride - bytesPerPixel];
        pixels[output++] = data[input++] + [0, a, b, (a + b) >>> 1, paeth(a, b, c)][filter];
      }
    }
  }
  return { width, height, data: pixels };
}

async function decodeJpeg(bytes) {
  assert.ok(bytes.length >= 8 && bytes.readUInt16BE(0) === 0xffd8 &&
            bytes.readUInt16BE(bytes.length - 2) === 0xffd9, 'Invalid JPEG SOI/EOI');
  let width, height, scan = false;
  for (let offset = 2; offset + 4 < bytes.length;) {
    assert.equal(bytes[offset++], 0xff, 'Invalid JPEG marker');
    while (bytes[offset] === 0xff) offset++;
    const marker = bytes[offset++];
    const length = bytes.readUInt16BE(offset);
    assert.ok(length >= 2 && offset + length < bytes.length, 'Truncated JPEG segment');
    if ([0xc0, 0xc1, 0xc2].includes(marker)) {
      assert.ok(length >= 8, 'Invalid JPEG SOF');
      height = bytes.readUInt16BE(offset + 3);
      width = bytes.readUInt16BE(offset + 5);
    }
    if (marker === 0xda) {
      scan = offset + length < bytes.length - 2;
      break;
    }
    offset += length;
  }
  assert.ok(scan, 'Missing JPEG scan payload');
  boundedPixels(width, height, 'JPEG SOF');
  // Three ships the PDF.js JPEG decoder for its TIFF loader.
  const { default: UTIF } = await import(moduleUrl('examples/jsm/libs/utif.module.js'));
  const decoder = new UTIF.JpegDecoder();
  decoder.parse(bytes);
  assert.deepEqual([decoder.width, decoder.height], [width, height], 'JPEG decoded size');
  const data = decoder.getData({ width, height, forceRGB: true, isSourcePDF: false });
  assert.equal(data.length, width * height * 3, 'JPEG pixel payload length');
  return { width, height, data };
}

const decoded = new Map();
async function bitmap(mime, bytes) {
  const digest = createHash('sha256').update(bytes).digest('hex');
  const key = `${mime}:${digest}`;
  if (!decoded.has(key)) {
    assert.ok(mime === 'image/png' || mime === 'image/jpeg', `Unsupported image MIME type: ${mime}`);
    const pixels = mime === 'image/png' ? decodePng(bytes) : await decodeJpeg(bytes);
    assert.ok(pixels.data.length > 0, 'Empty decoded pixel payload');
    decoded.set(key, { ...pixels, key });
  }
  return decoded.get(key);
}

// Keep GLTFLoader's Blob URL, ImageBitmapLoader and Texture paths active under Node.
globalThis.createImageBitmap = async blob => bitmap(blob.type, Buffer.from(await blob.arrayBuffer()));

function dracoWorkerSupport(reject) {
  globalThis.Worker = class {
    constructor(url) {
      this.ready = resolveObjectURL(url).text().then(code => {
        const shim = `const { parentPort } = require('node:worker_threads');
          globalThis.self = globalThis;
          globalThis.onmessage = null;
          globalThis.postMessage = (data, transfer) => parentPort.postMessage(data, transfer);
          parentPort.on('message', data => globalThis.onmessage({data}));`;
        const worker = new Worker(shim + '\n' + code, { eval: true, execArgv: [] });
        worker.on('message', data => this.onmessage({ data }));
        worker.on('error', reject);
        return worker;
      });
      this.ready.catch(reject);
    }
    postMessage(data, transfer) { this.ready.then(worker => worker.postMessage(data, transfer)).catch(reject); }
    terminate() { this.ready.then(worker => worker.terminate()).catch(reject); }
  };
}

const materialSlots = {
  KHR_materials_anisotropy: { anisotropyTexture: 'anisotropyMap' },
  KHR_materials_clearcoat: { clearcoatTexture: 'clearcoatMap', clearcoatRoughnessTexture: 'clearcoatRoughnessMap',
                            clearcoatNormalTexture: 'clearcoatNormalMap' },
  KHR_materials_iridescence: { iridescenceTexture: 'iridescenceMap', iridescenceThicknessTexture: 'iridescenceThicknessMap' },
  KHR_materials_sheen: { sheenColorTexture: 'sheenColorMap', sheenRoughnessTexture: 'sheenRoughnessMap' },
  KHR_materials_specular: { specularTexture: 'specularIntensityMap', specularColorTexture: 'specularColorMap' },
  KHR_materials_transmission: { transmissionTexture: 'transmissionMap' },
  KHR_materials_volume: { thicknessTexture: 'thicknessMap' },
  EXT_materials_bump: { bumpTexture: 'bumpMap' },
};

function bindings(definition) {
  const pbr = definition?.pbrMetallicRoughness ?? {};
  const slots = [['map', pbr.baseColorTexture], ['normalMap', definition?.normalTexture],
                 ['aoMap', definition?.occlusionTexture], ['emissiveMap', definition?.emissiveTexture],
                 ['roughnessMap', pbr.metallicRoughnessTexture], ['metalnessMap', pbr.metallicRoughnessTexture]];
  for (const [extension, properties] of Object.entries(materialSlots)) {
    for (const [property, slot] of Object.entries(properties)) {
      slots.push([slot, definition?.extensions?.[extension]?.[property]]);
    }
  }
  return slots.filter(([, info]) => info !== undefined);
}

function verifyUv(mesh, name, required) {
  const uv = mesh.geometry.getAttribute(name);
  assert.equal(!!uv, required, `${mesh.name}: ${name} presence`);
  if (uv) {
    assert.ok(uv.itemSize === 2 && uv.count === mesh.geometry.attributes.position.count, `Invalid ${name} shape`);
    for (let i = 0; i < uv.count; i++) {
      assert.ok(Number.isFinite(uv.getX(i)) && Number.isFinite(uv.getY(i)), `Non-finite ${name}`);
    }
  }
}

async function verify() {
  const bytes = await readFile(file);
  const [document, binary] = glbChunks(bytes);
  const dracoRequired = document.extensionsRequired?.includes('KHR_draco_mesh_compression') ?? false;
  assert.equal(dracoRequired, kind === 'draco-required', 'Draco-required classification');
  const textures = document.textures ?? [];
  const images = new Map();
  for (const texture of textures) {
    if (!images.has(texture.source)) images.set(texture.source, await bitmap(...imageBytes(document, binary, texture.source)));
  }
  const dimensions = [...images].sort(([a], [b]) => a - b).map(([image, pixels]) => ({
    image, mime: document.images[image].mimeType ?? pixels.key.split(':')[0],
    width: pixels.width, height: pixels.height, payload_bytes: pixels.data.length,
  }));
  assert.deepEqual(dimensions.map(({mime, width, height}) => ({mime, width, height})), expected.images, 'Embedded images');
  if (kind !== 'draco-required') assert.equal(images.size > 0, kind === 'textured', 'Texture classification');

  const loader = new GLTFLoader();
  let draco;
  let rejectWorker;
  const workerFailure = new Promise((_, reject) => { rejectWorker = reject; });
  if (dracoRequired || document.extensionsUsed?.includes('KHR_draco_mesh_compression')) {
    dracoWorkerSupport(rejectWorker);
    const { DRACOLoader } = await import(moduleUrl('examples/jsm/loaders/DRACOLoader.js'));
    draco = new DRACOLoader().setWorkerLimit(1);
    // Use the installed decoder files with the same DRACOLoader worker protocol.
    draco._loadLibrary = async (name, type) => {
      const data = await readFile(join(moduleDir, 'examples/jsm/libs/draco/gltf', name));
      return type === 'text' ? data.toString('utf8') : new Uint8Array(data).buffer;
    };
    loader.setDRACOLoader(draco);
  }
  try {
    const result = await Promise.race([loader.parseAsync(new Uint8Array(bytes).buffer, ''), workerFailure]);
    assert.ok(result.scene, 'GLTFLoader returned no scene');
    const textureImages = textures.map(texture => images.get(texture.source));
    for (const [index, pixels] of textureImages.entries()) {
      const texture = await result.parser.getDependency('texture', index);
      assert.equal(texture?.image?.key, pixels.key, `Texture ${index} was dropped or loaded from the wrong image`);
    }
    const materials = new Set();
    const boundImages = new Set();
    let meshes = 0, textureBindings = 0;
    result.scene.traverse(mesh => {
      if (!mesh.isMesh) return;
      meshes++;
      assert.ok(mesh.material?.isMaterial, `${mesh.name}: missing material`);
      materials.add(mesh.material);
      verifyUv(mesh, 'uv', expected.uv0);
      verifyUv(mesh, 'uv1', expected.uv1);
      const source = result.parser.associations.get(mesh);
      const primitive = document.meshes[source?.meshes]?.primitives[source?.primitives];
      assert.ok(primitive, `${mesh.name}: missing glTF primitive association`);
      for (const [slot, info] of bindings(document.materials?.[primitive.material])) {
        const texture = mesh.material[slot];
        const channel = info.extensions?.KHR_texture_transform?.texCoord ?? info.texCoord ?? 0;
        assert.ok(texture?.isTexture && texture.image?.key === textureImages[info.index]?.key &&
                  texture.channel === channel && mesh.geometry.hasAttribute(channel ? `uv${channel}` : 'uv'),
                  `${mesh.name}: missing or incorrect ${slot} binding to texture ${info.index} on UV${channel}`);
        boundImages.add(textures[info.index].source);
        textureBindings++;
      }
    });
    assert.equal(meshes, expected.meshes, 'Scene mesh count');
    assert.equal(materials.size, expected.materials, 'Scene material count');
    assert.ok(meshes > 0, 'Scene has no drawables');
    for (const image of images.keys()) {
      assert.ok(boundImages.has(image), `Image ${image} has no material binding in the scene`);
    }
    result.scene.updateMatrixWorld(true);
    const box = new Box3().setFromObject(result.scene, true);
    const bounds = [box.min.toArray(), box.max.toArray()];
    assert.ok(bounds.every((point, side) => point.every((value, axis) =>
      Number.isFinite(value) && Math.abs(value - expected.bounds_m[side][axis]) <= 1e-5)),
      `World bounds ${JSON.stringify(bounds)} differ from ${JSON.stringify(expected.bounds_m)}`);
    return {meshes, materials: materials.size, uv0: expected.uv0, uv1: expected.uv1, bounds_m: bounds,
            textures: dimensions, texture_bindings: textureBindings};
  } finally {
    draco?.dispose();
  }
}

try { console.log(JSON.stringify(await verify())); }
catch (error) { console.error(error); process.exitCode = 1; }
"""


BLENDER_IMPORT = """
import bpy, sys
bpy.ops.wm.read_factory_settings(use_empty=True)
assert not bpy.context.scene.objects
result = bpy.ops.import_scene.gltf(filepath=sys.argv[-1])
assert 'FINISHED' in result
assert any(obj.type == 'MESH' and len(obj.data.vertices) for obj in bpy.context.scene.objects)
"""

GODOT_IMPORT = """extends SceneTree

func _initialize():
    var scene = load("res://asset.glb")
    if not scene is PackedScene:
        quit(1)
        return
    var root = scene.instantiate()
    var meshes = root.find_children("*", "MeshInstance3D", true, false)
    if root is MeshInstance3D:
        meshes.append(root)
    var loaded = meshes.any(func(node): return node.mesh != null and node.mesh.get_surface_count() > 0)
    root.free()
    quit(0 if loaded else 1)
"""


def check_import(tool, exe, file, timeout, scratch):
    if tool == "blender":
        command([exe, "--background", "--factory-startup", "--python-exit-code", "1",
                 "--python-expr", BLENDER_IMPORT, "--", file], timeout)
        return {"checks": ["mesh import"]}
    with tempfile.TemporaryDirectory(prefix=tool + "-", dir=scratch) as folder:
        root = Path(folder)
        if tool == "f3d":
            render = root / "render.png"
            result = command([exe, "--no-config", "--resolution=128,128", "--output=" + str(render), file], timeout)
            if (not render.is_file() or render.stat().st_size <= 33
                    or not render.read_bytes().startswith(b"\x89PNG\r\n\x1a\n")
                    or "error:" in (result.stdout + result.stderr).lower()):
                raise OracleError("F3D did not load the GLB and produce a PNG render")
            return {"checks": ["GLB render"]}
        (root / "project.godot").write_text('config_version=5\n[application]\nconfig/name="Oracle"\n', encoding="utf-8")
        (root / "verify.gd").write_text(GODOT_IMPORT, encoding="utf-8")
        shutil.copyfile(file, root / "asset.glb")
        args = [exe, "--headless", "--path", root]
        command([*args, "--editor", "--import"], timeout)
        command([*args, "--script", "verify.gd"], timeout)
        return {"checks": ["PackedScene mesh import"]}


def tool_report(tool, args, cases, scratch):
    required = tool in args.require
    selected = [case for case in cases if applicable(tool, case)]
    report = {"status": "skipped", "required": required, "version": None, "planned": len(selected),
              "executed": 0, "passed": 0, "failed": 0, "cases": []}
    if not selected:
        report.update(status="failed" if required else "skipped", reason="no applicable cases")
        return report
    try:
        settings, info = probe(tool, args)
        if settings is None:
            report.update(status="failed" if required else "skipped", reason=info)
            return report
        report["version"] = info
    except (OracleError, OSError, ValueError, KeyError) as error:
        report.update(status="failed", reason=str(error))
        return report
    for case in selected:
        row = {"id": case["id"], "path": case["path"], "status": "passed"}
        if "class" in case:
            row["class"] = case["class"]
        report["executed"] += 1
        try:
            row.update(check_case(tool, settings, case, args.timeout, scratch))
        except (OracleError, OSError, ValueError) as error:
            row.update(status="failed", reason=str(error))
        report[row["status"]] += 1
        report["cases"].append(row)
    report["status"] = "failed" if report["failed"] else "passed"
    return report


def main(argv=None):
    args = parse_args(argv)
    report = {"schema_version": 1, "status": "failed", "cohort": None, "tools": {}, "errors": []}
    with ExitStack() as stack:
        scratch = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="baozi-oracles-"))).resolve()
        try:
            if args.cohort_dir is None:
                baozi = baozi_bin(args.baozi_bin)
                if baozi is None:
                    raise OracleError("Baozi executable is unavailable; set --baozi-bin or BAOZI_BIN")
                root = args.export_dir.expanduser().resolve() if args.export_dir else scratch / "cohort"
                export_cohort(root, baozi, args.timeout)
                source = "built-in"
            else:
                root = args.cohort_dir.expanduser().resolve()
                source = "pre-generated"
            cases, cohort = read_cohort(root)
            report["cohort"] = {"source": source, **cohort}
        except (OracleError, OSError, ValueError, TypeError, KeyError, AttributeError) as error:
            report["errors"].append(str(error))
        else:
            report["tools"] = {tool: tool_report(tool, args, cases, scratch) for tool in TOOLS}
            if all(tool["status"] != "failed" for tool in report["tools"].values()):
                report["status"] = "passed"
    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True, allow_nan=False))
    else:
        for error in report["errors"]:
            print(error)
        for name, tool in report["tools"].items():
            print(f"{name}: {tool['status']} ({tool['passed']}/{tool['planned']}) {tool.get('reason', '')}")
            for row in tool["cases"]:
                if row["status"] == "failed":
                    print(f"  {row['id']}: {row['reason']}")
    return int(report["status"] == "failed")


if __name__ == "__main__":
    raise SystemExit(main())
