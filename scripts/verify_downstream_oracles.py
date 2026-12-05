#!/usr/bin/env python3
"""Validate a Baozi delivery cohort with independent applications.

By default, build a small cohort with the Baozi CLI. Use --export-dir to keep its
assets and manifest, or --cohort-dir to validate a prepared directory containing
manifest.json. The version 1 manifest lists cases with unique `id` and relative
`path` fields. USDZ cases can declare `arkit_eligible`. GLB cases declare `class`
(geometry-only, textured or draco-required) and `expected` mesh and material
counts, uv0/uv1 presence, and bounds_m (min and max). Each expected primitive
identifies `mesh` and `primitive` indices, its `triangles` count, mesh-local
`uv_probes` (position and UVs in channel order), and `texture_bindings` by glTF
slot (image index and channel). The independent `images` list gives MIME type,
size, and row-major RGBA8 pixels for PNG or RGB8 pixels and per-channel tolerance
for JPEG. Animated cases can additionally specify the named clip, rotor track,
marker and skin probes under `expected.animation`, and material factors per draw.
Cached `visual_diff` rows map both compared case IDs to SHA-256 hashes under `assets`.
Rows with `loss_codes` also record `asset_sha256` for the exported file. The built-in
IDs `m4/glb`, `m4/usdz`, and `m4/universal/glb` require fixed expectations and loss
records. Each M4 GLB permits at most one `NODE_SKINNED_MESH_NON_ROOT` warning.

The Universal M4 GLB uses `build` to write an intermediate f32 glTF with exactly
one position precision diagnostic, then `convert --strict --loss-policy strict`
to produce the final GLB with empty import, postprocess, and export diagnostics.
"""

import argparse
import base64
from contextlib import ExitStack
import hashlib
import json
import math
import os
from pathlib import Path
import re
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
DRACO_EXTENSION = "KHR_draco_mesh_compression"
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
M4_UNIVERSAL_GLB = "m4/universal/glb"
M4_LOSS_CODES = {
    "m4/glb": ("gltf.position_precision",),
    "m4/usdz": ("usd.clearcoat_normal", "usd.material_factors", "usd.position_precision", "usd.tangent_frame"),
    M4_UNIVERSAL_GLB: (),
}
M4_GLB_WARNINGS = ("NODE_SKINNED_MESH_NON_ROOT",)
M4_SAMPLE_TIMES = (0, 0.0625, 0.25, 0.5, 0.75, 1)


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


def redact_paths(text, paths=()):
    absolute = {path for path in map(Path, paths) if path.is_absolute()}
    for path in sorted(absolute, key=lambda path: len(str(path)), reverse=True):
        text = text.replace(path.as_uri(), "<path>").replace(str(path), "<path>")
    prefix = r"(?:file:(?=/)|[A-Za-z]:[/\\]|\\\\|/)"
    text = re.sub(rf"""(?P<quote>['"]){prefix}(?:(?!(?P=quote))[^\r\n])*(?P=quote)""",
                  r"\g<quote><path>\g<quote>", text)
    return re.sub(rf"""(?<![\w:./\\]){prefix}[^\s'"<>()\[\]{{}},;]*""", "<path>", text)


def command(argv, timeout, *, check=True, input_text=None):
    try:
        result = subprocess.run(argv, capture_output=True, text=True, encoding="utf-8",
                                errors="replace", timeout=timeout, check=False, input=input_text)
    except subprocess.TimeoutExpired as error:
        raise OracleError(f"{Path(argv[0]).name} timed out after {timeout:g}s") from error
    if check and result.returncode:
        output = redact_paths((result.stderr.strip() + "\n" + result.stdout.strip()).strip(), argv)
        raise OracleError(f"{Path(argv[0]).name} exited {result.returncode}: {output[-4000:]}")
    return result


def version(exe, timeout):
    result = command([exe, "--version"], timeout, check=False)
    text = redact_paths(result.stdout.strip() or result.stderr.strip(), [exe])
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
PAINT_RGBA = [220, 31, 48, 255, 41, 140, 220, 255, 32, 211, 104, 255, 245, 211, 53, 255]
# The source swatches encoded with libjpeg (quality 85, 4:4:4) and independently decoded as RGB.
PAINT_JPEG_RGB = [218, 25, 28, 56, 148, 211, 37, 221, 97, 232, 212, 89]


def fixture_png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    pixels = bytes(value for index, value in enumerate(PAINT_RGBA) if index % 4 != 3)
    return (PNG_SIGNATURE
            + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"\0" + pixels[:6] + b"\0" + pixels[6:]))
            + chunk(b"IEND", b""))


PNG_LAYOUTS = {0: (1, (1, 2, 4, 8, 16)), 2: (3, (8, 16)), 3: (1, (1, 2, 4, 8)),
               4: (2, (8, 16)), 6: (4, (8, 16))}
ADAM7 = ((0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4),
         (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2))


def png_chunks(data):
    offset = len(PNG_SIGNATURE)
    while offset + 12 <= len(data):
        length, kind = struct.unpack_from(">I4s", data, offset)
        end = offset + 8 + length
        if end + 4 > len(data):
            raise OracleError("truncated PNG chunk")
        if zlib.crc32(data[offset + 4:end]) != struct.unpack_from(">I", data, end)[0]:
            raise OracleError(f"invalid PNG {kind!r} CRC")
        yield kind, data[offset + 8:end]
        offset = end + 4
        if kind == b"IEND" and length == 0 and offset == len(data):
            return
    raise OracleError("invalid or missing PNG IEND")


def unfilter_png(row, previous, pixel_bytes, filter_type):
    if filter_type == 0:
        return
    if filter_type > 4:
        raise OracleError("invalid PNG row filter")
    for index, value in enumerate(row):
        left = row[index - pixel_bytes] if index >= pixel_bytes else 0
        above = previous[index]
        if filter_type == 1:
            predictor = left
        elif filter_type == 2:
            predictor = above
        elif filter_type == 3:
            predictor = (left + above) // 2
        else:
            corner = previous[index - pixel_bytes] if index >= pixel_bytes else 0
            estimate = left + above - corner
            a, b, c = abs(estimate - left), abs(estimate - above), abs(estimate - corner)
            predictor = left if a <= b and a <= c else above if b <= c else corner
        row[index] = (value + predictor) & 255


def png_rgba_row(row, columns, depth, color, channels, palette, transparent):
    if depth == 8 and color == 6:
        return row
    maximum = (1 << depth) - 1
    count = columns * channels
    if depth == 8:
        samples = row
    elif depth == 16:
        samples = struct.unpack(f">{count}H", row)
    else:
        samples = [(row[bit // 8] >> (8 - depth - bit % 8)) & maximum for bit in range(0, count * depth, depth)]
    rgba = bytearray()
    for start in range(0, count, channels):
        pixel = tuple(samples[start:start + channels])
        if color == 3:
            index = pixel[0]
            if index >= len(palette) // 3:
                raise OracleError("PNG palette index out of range")
            rgba.extend(palette[3 * index:3 * index + 3])
            rgba.append(transparent[index] if transparent is not None and index < len(transparent) else 255)
            continue
        values = [(value * 255 + maximum // 2) // maximum for value in pixel]
        rgba.extend(values[:3] if color in (2, 6) else values[:1] * 3)
        rgba.append(values[-1] if color in (4, 6) else 0 if pixel == transparent else 255)
    return rgba


def decode_png(data):
    """Decode row-major RGBA8, scaling sample depths and preserving straight alpha."""
    if len(data) < 33 or not data.startswith(PNG_SIGNATURE) or data[8:16] != b"\0\0\0\rIHDR":
        raise OracleError("invalid PNG IHDR")
    width, height, depth, color, compression, filter_method, interlace = struct.unpack_from(">IIBBBBB", data, 16)
    channels, depths = PNG_LAYOUTS.get(color, (0, ()))
    if (not 0 < width * height <= 32 * 1024 * 1024 or depth not in depths
            or compression or filter_method or interlace not in (0, 1)):
        raise OracleError("invalid PNG layout")
    parts = []
    palette = transparent = None
    for kind, contents in png_chunks(data):
        if kind == b"IDAT":
            parts.append(contents)
        elif kind == b"PLTE":
            if (palette is not None or parts or color in (0, 4) or not 0 < len(contents) <= 768
                    or len(contents) % 3 or (color == 3 and len(contents) > 3 * (1 << depth))):
                raise OracleError("invalid PNG palette")
            palette = contents
        elif kind == b"tRNS":
            if transparent is not None or parts:
                raise OracleError("invalid PNG transparency")
            if color == 3 and palette and 0 < len(contents) <= len(palette) // 3:
                transparent = contents
            elif color in (0, 2) and len(contents) == 2 * channels:
                transparent = struct.unpack(f">{channels}H", contents)
                if max(transparent) >= 1 << depth:
                    raise OracleError("PNG transparency sample out of range")
            else:
                raise OracleError("invalid PNG transparency")
    if not parts or (color == 3 and palette is None):
        raise OracleError("missing PNG pixel payload or palette")

    passes = []
    for x, y, dx, dy in ADAM7 if interlace else ((0, 0, 1, 1),):
        columns = (width - x + dx - 1) // dx
        lines = (height - y + dy - 1) // dy
        if columns > 0 and lines > 0:
            stride = (columns * channels * depth + 7) // 8
            passes.append((x, y, dx, dy, columns, lines, stride))
    size = sum((stride + 1) * lines for _, _, _, _, _, lines, stride in passes)
    decoder = zlib.decompressobj()
    try:
        scanlines = decoder.decompress(b"".join(parts), size + 1)
    except zlib.error as error:
        raise OracleError(f"invalid PNG compression: {error}") from error
    if len(scanlines) != size or not decoder.eof or decoder.unused_data:
        raise OracleError("invalid PNG scanline payload length")

    rgba = bytearray(width * height * 4)
    pixel_bytes = (channels * depth + 7) // 8
    offset = 0
    for x, y, dx, dy, columns, lines, stride in passes:
        previous = bytearray(stride)
        for line in range(lines):
            row = bytearray(scanlines[offset + 1:offset + 1 + stride])
            unfilter_png(row, previous, pixel_bytes, scanlines[offset])
            offset += stride + 1
            previous = row
            pixels = png_rgba_row(row, columns, depth, color, channels, palette, transparent)
            target = ((y + line * dy) * width + x) * 4
            if dx == 1:
                rgba[target:target + len(pixels)] = pixels
            else:
                for source in range(0, len(pixels), 4):
                    rgba[target:target + 4] = pixels[source:source + 4]
                    target += 4 * dx
    return width, height, rgba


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
        "extensions": {DRACO_EXTENSION: {"bufferView": 0, "attributes": {"POSITION": 0, "TEXCOORD_0": 1}}},
    })
    document.update(extensionsUsed=[DRACO_EXTENSION], extensionsRequired=[DRACO_EXTENSION])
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


def expected(bounds, *primitives, uv1=False, images=()):
    return {"meshes": len(primitives), "materials": len(primitives), "uv0": True, "uv1": uv1,
            "bounds_m": bounds, "images": list(images), "primitives": list(primitives)}


def primitive_expectation(index, triangles, *probes, bindings=None):
    return {"mesh": 0, "primitive": index, "triangles": triangles, "texture_bindings": bindings or {},
            "uv_probes": [{"position": position, "uvs": uvs} for position, *uvs in probes]}


def plate_expectation(*, textured=False):
    bindings = {"baseColorTexture": {"image": 0, "channel": 0}} if textured else {}
    images = [{"mime": "image/png", "width": 2, "height": 2, "rgba": PAINT_RGBA}] if textured else []
    plate = primitive_expectation(0, 2, ([2, 1, 0], [1, 1]), ([0, 1, 0], [0, 1]), bindings=bindings)
    return expected([[2, 3, 4], [4, 4, 4]], plate, images=images)


def m4_expectation(*, universal=False):
    orange, blue = [255, 137, 0, 255], [0, 188, 255, 255]

    def png(width, height, rgba):
        return dict(mime="image/png", width=width, height=height, rgba=rgba)

    images = [png(2, 2, orange + blue + blue + orange)]
    slots = {"baseColorTexture": 0}
    blade_bindings = {}
    if not universal:
        images.extend([
            png(2, 1, [0, 255, 0, 255, 255, 0, 0, 255]),
            png(1, 4, [128, 170, 248, 255] + [128, 85, 248, 255] * 2 + [128, 170, 248, 255]),
        ])
        slots.update(emissiveTexture=1, normalTexture=2)
        blade_bindings["normalTexture"] = {"image": 2, "channel": 0}
    slots.update(metallicRoughnessTexture=len(images), occlusionTexture=len(images))
    images.append(png(1, 1, [51, 102, 204, 255]))
    bindings = {slot: {"image": index, "channel": 0} for slot, index in slots.items()}
    coating = {"color": [0.75, 0.5, 0.25], "metalness": 0.5, "roughness": 0.75, "ior": 1.375}
    if universal:
        coating.update(emissive=[0, 0, 0], emissiveIntensity=1, transmission=0, clearcoat=0, clearcoatRoughness=0)
    else:
        coating.update(emissive=[0.25, 0.5, 0.125], emissiveIntensity=3, transmission=0.25,
                       clearcoat=0.5, clearcoatRoughness=0.25)
    tip = [1, 0.25, 0.25]
    beacon = [0.25, 0.25, 0.25]
    primitives = [
        dict(primitive_expectation(0, 48, ([0, 0, 1], [1, 1]), bindings=bindings), factors=coating),
        dict(primitive_expectation(0, 12, (tip, [2, 0.5]), bindings=blade_bindings), mesh=1),
        dict(primitive_expectation(0, 12, (tip, [2, 0.5])), mesh=2),
        dict(primitive_expectation(0, 12, (beacon, [0.5, 0.5])), mesh=3),
    ]
    truth = expected([[-4, -1, -1], [3.25, 1, 2.25]], *primitives, images=images)
    degrees = 360 if universal else -360
    tracks = ["Elbow.scale", "Rotor.quaternion"]
    marker, skinned = [], []
    for time in M4_SAMPLE_TIMES:
        # The front socket translates the hub by +2 Z, and the tip is +2 X from the hub.
        x, y = rotate_z(2, 0.25, math.radians(degrees * time))
        marker.append([x, y, 2.25])
        # The tip is blended equally between Base and Elbow. Elbow scales linearly
        # from 1 to 1.25 and back every half second, around its +0.25 X joint origin.
        phase = time % 0.5
        scale = 1 + min(phase, 0.5 - phase)
        bend = 0 if universal else math.pi / 3 * math.sin(math.tau * time)
        x, y = rotate_z(0.75 * scale, 0.25 * scale, bend)
        skinned.append([-2.375 + x / 2, 0.125 + y / 2, 0.125 + 0.125 * scale])

    def probe(draw, vertex, frames):
        # Keep the saved truth stable across platform libm implementations.
        return {"draw": draw, "vertex": vertex,
                "world": [[round(value, 12) for value in point] for point in frames]}

    animation = {
        "clip": "Showcase", "rotor": "Rotor", "key_times": [step / 8 for step in range(9)],
        "sample_times": list(M4_SAMPLE_TIMES), "spin": {"axis": [0, 0, 1], "degrees": degrees},
        "tracks": tracks, "marker": probe("1:0", tip, marker),
        "skin": dict(probe("2:0", tip, skinned), joints=["Base", "Elbow"]),
    }
    if not universal:
        tracks.extend(["Elbow.quaternion", "Orbiter.position"])
        # The beacon translates around (2, 0, 0) in +Y rotation, retaining its orientation.
        angles = [math.pi / 2 * time for time in M4_SAMPLE_TIMES]
        orbiter = [[2.25 + math.cos(angle), 0.25, 0.25 - math.sin(angle)] for angle in angles]
        animation["orbiter"] = probe("3:0", beacon, orbiter)
    truth["animation"] = animation
    return truth


def rotate_z(x, y, angle):
    sine, cosine = math.sin(angle), math.cos(angle)
    return cosine * x - sine * y, sine * x + cosine * y


def m4_universal_recipe(fixture):
    recipe = json.loads(fixture.read_bytes())
    recipe["motions"] = [motion for motion in recipe["motions"] if motion["kind"] == "spin"]
    spin, = recipe["motions"]
    spin["angle_deg"] = 360
    recipe["textures"] = {name: recipe["textures"][name] for name in ("albedo", "orm")}
    for material in recipe["materials"].values():
        for field in ("normal_texture", "emissive_texture", "emissive", "emissive_strength",
                      "transmission", "clearcoat", "clearcoat_roughness"):
            material.pop(field, None)
    return recipe


def export_loss_codes(diagnostics, expected_codes, label):
    if not isinstance(diagnostics, list) or any(
        not isinstance(row, dict) or not isinstance(row.get("code"), str) for row in diagnostics
    ):
        raise OracleError(f"{label}: invalid export diagnostics")
    observed = sorted(row["code"] for row in diagnostics)
    if observed != list(expected_codes):
        raise OracleError(f"{label}: expected loss codes {list(expected_codes)}, got {observed}")
    return observed


def export_m4(root, baozi, timeout):
    fixture = REPO / "tools/consumers/semantic-oracle/fixtures/m4-showcase.json"
    recipe = root / "inputs/m4-showcase.json"
    shutil.copyfile(fixture, recipe)
    folder = root / "m4"
    folder.mkdir()
    for case_id, losses in M4_LOSS_CODES.items():
        universal = case_id == M4_UNIVERSAL_GLB
        extension = case_id.rsplit("/", 1)[1]
        file = folder / ("universal.glb" if universal else "showcase." + extension)
        if universal:
            universal_recipe = recipe.with_name("m4-universal.json")
            universal_recipe.write_text(json.dumps(m4_universal_recipe(recipe)), encoding="utf-8")
            # The CLI exposes no standalone position narrowing pass. Serialize the
            # Universal scene to f32 glTF, then require Strict re-import and export.
            intermediate = recipe.with_name("m4-universal-f32.gltf")
            result = command([baozi, "build", universal_recipe, "--out", intermediate, "--json"], timeout)
            export_loss_codes(json.loads(result.stdout)["diagnostics"], ("gltf.position_precision",),
                              f"{case_id} f32 normalization")
            result = command([baozi, "convert", intermediate, file, "--strict", "--loss-policy", "strict", "--json"],
                             timeout)
            diagnostics = json.loads(result.stdout)["diagnostics"]
            if diagnostics.get("import") != [] or diagnostics.get("postprocess") != []:
                raise OracleError(f"{case_id}: expected empty import and postprocess diagnostics")
            diagnostics = diagnostics["export"]
        else:
            result = command([baozi, "build", recipe, "--out", file, "--json"], timeout)
            diagnostics = json.loads(result.stdout)["diagnostics"]
        observed = export_loss_codes(diagnostics, losses, case_id)
        row = {"id": case_id, "path": file.relative_to(root).as_posix(),
               "loss_codes": observed, "asset_sha256": file_sha256(file)}
        if extension == "glb":
            row.update({"class": "textured", "expected": m4_expectation(universal=universal)})
        else:
            row["arkit_eligible"] = True
        yield row


def file_sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for block in iter(lambda: file.read(65536), b""):
            digest.update(block)
    return digest.hexdigest()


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
    tray = expected(
        [[0.5, -0.125, -3.5], [3.5, 3.125, 0.5]],
        primitive_expectation(0, 80, ([-2, 0, -1.5], [-2, 1.5], [0.00390625, 0.34765625])),
        primitive_expectation(1, 16, ([-0.375, -0.75, -0.3125], [5.25, 0], [0.99609363, 0.00390625])),
        primitive_expectation(2, 36, ([2, 1.1875, -0.5], [0.6875, 0], [0.24999779, 0.8984375])),
        uv1=True,
    )
    obj = expected(
        [[-2, 1, -1], [2, 3, 0]],
        primitive_expectation(0, 1, ([2, 1, -1], [1, 1]),
                              bindings={"baseColorTexture": {"image": 0, "channel": 0}}),
        primitive_expectation(1, 1, ([-2, 3, 0], [0, 0]), ([2, 3, 0], [1, 0])),
        images=[{"mime": "image/jpeg", "width": 2, "height": 2, "rgb": PAINT_JPEG_RGB, "tolerance": 16}],
    )
    usd = expected([[1, 3, -3], [3, 3.5, -2]],
                   primitive_expectation(0, 2, ([2, 0, 0], [1, 1]), ([2, 0.5, -1], [1, 0])))
    fixtures = (("tray", "tray.json", tray), ("gltf_paint", "textured.gltf", plate_expectation(textured=True)),
                ("obj_paint", "plate.obj", obj), ("usd_cm", "plate.usda", usd))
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
        embedded = folder / "embedded.gltf"
        assets = {name + "/glb": file_sha256(glb), name + "/embedded": file_sha256(embedded)}
        diff = command([baozi, "diff", glb, embedded, "--visual-only", "--visual-mode",
                        "albedo", "--visual-view", "iso", "--visual-size", "96", "--json"], timeout)
        report = json.loads(diff.stdout)
        if report.get("scope") != ["visual"] or report.get("visual", {}).get("verdict") != "match":
            raise OracleError(f"{name}: visual-only comparison did not match")
        visual_diff.append({"id": name, "verdict": "match", "assets": assets})
    draco = root / "draco.glb"
    write_draco_case(draco)
    cases.append({"id": "draco/glb", "path": draco.name, "class": "draco-required",
                  "expected": plate_expectation()})
    cases.extend(export_m4(root, baozi, timeout))
    manifest = {"schema_version": 1, "cases": cases, "required_cells": [case["id"] for case in cases],
                "visual_diff": visual_diff}
    (root / MANIFEST).write_text(json.dumps(manifest, sort_keys=True, indent=2) + "\n", encoding="utf-8")


def read_glb_document(stream):
    header = stream.read(20)
    if len(header) != 20:
        raise OracleError("truncated GLB header")
    magic, version, length, json_length, kind = struct.unpack("<4sIII4s", header)
    if (magic != b"glTF" or version != 2 or length != os.fstat(stream.fileno()).st_size
            or kind != b"JSON" or not 0 < json_length <= length - len(header)):
        raise OracleError("invalid GLB header or JSON chunk")
    document = json.loads(stream.read(json_length))
    for index, buffer in enumerate(document.get("buffers", [])):
        uri = buffer.get("uri")
        if "uri" in buffer and (not isinstance(uri, str) or not uri.lower().startswith("data:")):
            raise OracleError(f"GLB buffer {index} has an external URI")
    return document


def glb_image_bytes(stream, document, image, binary_start, binary_length):
    if "bufferView" in image:
        view_index = image["bufferView"]
        views = document.get("bufferViews", [])
        if type(view_index) is not int or not 0 <= view_index < len(views):
            raise OracleError("invalid GLB image bufferView index")
        view = views[view_index]
        buffers = document.get("buffers", [])
        start, size = view.get("byteOffset", 0), view["byteLength"]
        if (view["buffer"] != 0 or not buffers or "uri" in buffers[0]
                or type(start) is not int or type(size) is not int or start < 0 or size <= 0
                or start + size > min(buffers[0]["byteLength"], binary_length)):
            raise OracleError("GLB image is outside the BIN buffer")
        stream.seek(binary_start + start)
        data = stream.read(size)
        if len(data) != size:
            raise OracleError("truncated GLB image bufferView")
        return image.get("mimeType"), data
    match = re.fullmatch(r"data:(image/(?:png|jpeg));base64,([A-Za-z0-9+/]+={0,2})", image.get("uri", ""))
    if not match:
        raise OracleError("GLB image requires embedded PNG or JPEG data")
    return match[1], base64.b64decode(match[2], validate=True)


def glb_images(path, *, decode_pixels=True):
    images = []
    with path.open("rb") as stream:
        document = read_glb_document(stream)
        header = stream.read(8)
        binary_length = struct.unpack_from("<I", header)[0] if header[4:] == b"BIN\0" else 0
        binary_start = stream.tell()
        for image in document.get("images", []):
            mime, data = glb_image_bytes(stream, document, image, binary_start, binary_length)
            if mime not in ("image/png", "image/jpeg"):
                raise OracleError(f"unsupported embedded image MIME type: {mime}")
            result = {"mime": mime, "key": mime + ":" + hashlib.sha256(data).hexdigest()}
            if mime == "image/png" and decode_pixels:
                width, height, rgba = decode_png(data)
                result.update(width=width, height=height, rgba=base64.b64encode(rgba).decode("ascii"))
            images.append(result)
    return images


def verify_visual_cache(rows, cases):
    if not isinstance(rows, list):
        raise OracleError("expected visual_diff to be a list")
    files = {case["id"]: case["file"] for case in cases}
    verified = []
    for row in rows:
        name = row["id"]
        assets = row.get("assets")
        if row.get("verdict") != "match" or not isinstance(assets, dict) or len(assets) != 2:
            raise OracleError(f"{name}: cached visual diff requires a match and two asset SHA-256 hashes")
        for case_id, digest in assets.items():
            path = files.get(case_id)
            if path is None or file_sha256(path) != digest:
                raise OracleError(f"{name}: stale visual diff for {case_id}")
        verified.append({"id": name, "verdict": "match", "assets": assets})
    return verified


def verify_m4_expected(value, reference, field):
    if isinstance(reference, dict):
        if not isinstance(value, dict):
            raise OracleError(f"{field}: expected an object")
        if value.keys() != reference.keys():
            raise OracleError(f"{field}: expected fields {sorted(reference)}, got {sorted(value)}")
        for key, expected_value in reference.items():
            verify_m4_expected(value[key], expected_value, f"{field}.{key}")
    elif isinstance(reference, list):
        if not isinstance(value, list) or len(value) != len(reference):
            raise OracleError(f"{field}: expected an array of length {len(reference)}")
        for index, expected_value in enumerate(reference):
            verify_m4_expected(value[index], expected_value, f"{field}[{index}]")
    elif value != reference or isinstance(value, bool) != isinstance(reference, bool):
        raise OracleError(f"{field}: expected {reference!r}, got {value!r}")


def verify_loss_record(row, path):
    case_id = row["id"]
    expected_codes = M4_LOSS_CODES.get(case_id)
    if expected_codes is None and "loss_codes" not in row and "asset_sha256" not in row:
        return
    codes = row.get("loss_codes")
    if not isinstance(codes, list) or any(not isinstance(code, str) or not code.strip() for code in codes):
        raise OracleError(f"{case_id}: loss_codes must be an array of non-empty strings")
    if expected_codes is not None and sorted(codes) != list(expected_codes):
        raise OracleError(f"{case_id}: expected loss codes {list(expected_codes)}, got {codes}")
    digest = row.get("asset_sha256")
    if not isinstance(digest, str) or re.fullmatch(r"[0-9a-f]{64}", digest) is None:
        raise OracleError(f"{case_id}: loss record requires a valid asset_sha256")
    if file_sha256(path) != digest:
        raise OracleError(f"{case_id}: stale loss record for asset SHA-256")


def read_cohort(root):
    raw = (root / MANIFEST).read_bytes()
    manifest = json.loads(raw)
    if (not isinstance(manifest, dict) or type(manifest.get("schema_version")) is not int
            or manifest["schema_version"] != 1 or not isinstance(manifest.get("cases"), list)):
        raise OracleError("expected manifest schema_version 1 with a cases list")
    cases = []
    ids, paths = set(), set()
    for row in manifest["cases"]:
        if not isinstance(row, dict):
            raise OracleError("expected each case to be an object")
        case_id, name = row.get("id"), row.get("path")
        if not isinstance(case_id, str) or not case_id or case_id in ids:
            raise OracleError(f"invalid or duplicate case ID: {case_id!r}")
        if not isinstance(name, str) or not name:
            raise OracleError(f"{case_id}: expected a relative file path")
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
        if case_id in M4_LOSS_CODES:
            expected_suffix = "." + case_id.rsplit("/", 1)[1]
            if suffix != expected_suffix:
                raise OracleError(f"{case_id}: expected the {expected_suffix} format")
            if suffix == ".glb":
                if row.get("class") != "textured":
                    raise OracleError(f"{case_id}: expected textured GLB class")
                verify_m4_expected(row.get("expected"), m4_expectation(universal=case_id == M4_UNIVERSAL_GLB),
                                   f"{case_id} expected")
            elif row.get("arkit_eligible") is not True:
                raise OracleError(f"{case_id}: expected ARKit eligibility")
        if row.get("arkit_eligible", False) and suffix != ".usdz":
            raise OracleError(f"{case_id}: ARKit eligibility requires USDZ")
        allowed = row.get("allowed_gltf_warnings")
        if allowed is not None and (not isinstance(allowed, list) or any(
            not isinstance(code, str) or not code.strip() for code in allowed
        )):
            raise OracleError(f"{case_id}: invalid allowed_gltf_warnings")
        verify_loss_record(row, path)
        if suffix == ".glb":
            if row.get("class") not in CLASSES or not isinstance(row.get("expected"), dict):
                raise OracleError(f"{case_id}: GLB requires a class and explicit expected results")
            try:
                with path.open("rb") as stream:
                    read_glb_document(stream)
            except (OracleError, ValueError, TypeError, AttributeError) as error:
                raise OracleError(f"{case_id}: {error}") from error
        ids.add(case_id)
        paths.add(path)
        cases.append({**row, "file": path})
    required = manifest.get("required_cells", [])
    if not isinstance(required, list) or any(not isinstance(case_id, str) or not case_id for case_id in required):
        raise OracleError("expected required_cells to be an array of case IDs")
    missing = set(required) - ids
    if missing:
        raise OracleError("missing declared cells: " + ", ".join(sorted(missing)))
    if not cases:
        raise OracleError("empty cohort")
    return cases, {"cases": len(cases), "manifest_sha256": hashlib.sha256(raw).hexdigest(),
                   "visual_diff": verify_visual_cache(manifest.get("visual_diff", []), cases)}


def probe(tool, args, *, arkit_eligible=False):
    timeout = args.timeout
    if tool == "usdchecker":
        checker = executable("usdchecker", "BAOZI_USDCHECKER")
        cat = executable("usdcat", "BAOZI_USDCAT")
        if not (checker and cat):
            return None, "usdchecker and usdcat are unavailable or incomplete"
        versions = {"usdchecker": version(checker, timeout), "usdcat": version(cat, timeout)}
        supports_arkit = False
        if arkit_eligible:
            help_text = command([checker, "--help"], timeout)
            supports_arkit = bool(re.search(r"(?m)^\s*(?:-\w,\s*)?--arkit\b",
                                            help_text.stdout + "\n" + help_text.stderr))
        return (checker, cat, supports_arkit), versions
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
        checker, cat, supports_arkit = tools
        command([cat, "--loadOnly", file], timeout)
        command([checker, "--strict", file], timeout)
        result = {"checks": ["loadOnly", "strict"]}
        if case.get("arkit_eligible") and supports_arkit:
            command([checker, "--arkit", "--strict", file], timeout)
            result["checks"].append("arkit")
        elif case.get("arkit_eligible"):
            result["arkit_skipped"] = "usdchecker does not support --arkit"
        return result
    if tool == "threejs":
        node, module = tools
        truth = case["expected"]
        evidence = {"expected": truth, "images": glb_images(file, decode_pixels="animation" not in truth)}
        result = command([node, "--input-type=module", "-e", THREE_JS, module, file,
                          case["class"]], timeout, input_text=json.dumps(evidence))
        return json.loads(result.stdout)
    if tool == "gltf-validator":
        node, module = tools
        allowed = (M4_GLB_WARNINGS if case["id"] in ("m4/glb", M4_UNIVERSAL_GLB)
                   else case.get("allowed_gltf_warnings"))
        result = command([node, "-e", KHRONOS_JS, module, file, json.dumps(allowed)], timeout)
        return json.loads(result.stdout)
    exe, = tools
    return check_import(tool, exe, file, timeout, scratch)


KHRONOS_JS = r"""
const fs = require('node:fs');
const path = require('node:path');
const [moduleDir, file, allowedJson] = process.argv.slice(1);
const allowed = JSON.parse(allowedJson ?? 'null');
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
  const result = {num_errors: numErrors, num_warnings: numWarnings, external: [...external].sort()};
  if (allowed !== null) {
    const remaining = [...allowed];
    const warnings = messages.filter(issue => issue.severity === 1).map(issue => issue.code);
    if (warnings.length !== numWarnings) throw new Error('Incomplete glTF validator warning list');
    for (const code of warnings) {
      const index = remaining.indexOf(code);
      if (index < 0) throw new Error(`Unexpected glTF validator warning ${code}`);
      remaining.splice(index, 1);
    }
    result.warning_codes = warnings;
  }
  console.log(JSON.stringify(result));
}).catch(error => { console.error(error); process.exitCode = 1; });
"""


THREE_JS = r"""
import assert from 'node:assert/strict';
import { resolveObjectURL } from 'node:buffer';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { Worker } from 'node:worker_threads';
import * as zlib from 'node:zlib';

const [moduleDir, file, kind] = process.argv.slice(1);
const {expected, images} = JSON.parse(readFileSync(0, 'utf8'));
const dracoExtension = 'KHR_draco_mesh_compression';
const moduleUrl = path => pathToFileURL(join(moduleDir, path)).href;
globalThis.self = globalThis;
const { AnimationMixer, Box3, LoopOnce, Quaternion, QuaternionKeyframeTrack, Vector3 } =
  await import(moduleUrl('build/three.module.js'));
const { GLTFLoader } = await import(moduleUrl('examples/jsm/loaders/GLTFLoader.js'));

const crc32 = zlib.crc32 ?? (bytes => {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) {
      crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
});

function decodeProceduralPng(bytes) {
  assert.ok(bytes.length >= 33 && bytes.subarray(0, 16).equals(
    Buffer.from('89504e470d0a1a0a0000000d49484452', 'hex')), 'Invalid procedural PNG IHDR');
  const width = bytes.readUInt32BE(16), height = bytes.readUInt32BE(20);
  const channels = bytes[25] === 2 ? 3 : bytes[25] === 6 ? 4 : 0;
  assert.ok(width > 0 && height > 0 && width * height <= 32 * 1024 * 1024 && channels &&
            bytes[24] === 8 && bytes[26] === 0 && bytes[27] === 0 && bytes[28] === 0,
            'Expected non-interlaced 8-bit RGB(A) procedural PNG');
  const parts = [];
  let palette = false, idatEnded = false, ended = false;
  let transparent;
  for (let offset = 8; offset + 12 <= bytes.length;) {
    const length = bytes.readUInt32BE(offset);
    const end = offset + 8 + length;
    assert.ok(end + 4 <= bytes.length, 'Truncated PNG chunk');
    const type = bytes.toString('latin1', offset + 4, offset + 8);
    const data = bytes.subarray(offset + 8, end);
    assert.equal(crc32(bytes.subarray(offset + 4, end)), bytes.readUInt32BE(end), `PNG ${type} CRC`);
    if (type !== 'IDAT' && parts.length) idatEnded = true;
    switch (type) {
      case 'IHDR':
        assert.equal(offset, 8, 'Duplicate PNG IHDR');
        break;
      case 'PLTE':
        assert.ok(!palette && !transparent && !parts.length && length > 0 && length <= 768 && length % 3 === 0,
                  'Invalid or misplaced PNG PLTE');
        palette = true;
        break;
      case 'tRNS':
        assert.ok(channels === 3 && !transparent && !parts.length && length === 6, 'Invalid or misplaced PNG tRNS');
        transparent = [data.readUInt16BE(0), data.readUInt16BE(2), data.readUInt16BE(4)];
        assert.ok(transparent.every(value => value <= 255), 'PNG tRNS sample out of range');
        break;
      case 'IDAT':
        assert.ok(!idatEnded, 'Non-consecutive PNG IDAT chunks');
        parts.push(data);
        break;
      case 'IEND':
        assert.ok(length === 0 && end + 4 === bytes.length, 'Invalid PNG IEND');
        ended = true;
        break;
      case 'tEXt': case 'zTXt': case 'iTXt':
        break;
      default:
        assert.fail(`Unsupported procedural PNG chunk ${type}`);
    }
    offset = end + 4;
  }
  assert.ok(ended && parts.length > 0, 'Missing PNG IDAT or IEND');
  const stride = 1 + channels * width;
  const scanlines = zlib.inflateSync(Buffer.concat(parts), {maxOutputLength: stride * height});
  assert.equal(scanlines.length, stride * height, 'PNG scanline length');
  const data = Buffer.alloc(width * height * 4);
  for (let row = 0; row < height; row++) {
    const start = row * stride;
    const filter = scanlines[start];
    assert.ok(filter <= 4, 'Invalid PNG filter');
    for (let byte = 1; byte < stride; byte++) {
      const offset = start + byte;
      const left = byte > channels ? scanlines[offset - channels] : 0;
      const above = row ? scanlines[offset - stride] : 0;
      const corner = row && byte > channels ? scanlines[offset - stride - channels] : 0;
      const pa = Math.abs(above - corner), pb = Math.abs(left - corner);
      const pc = Math.abs(left + above - 2 * corner);
      const paeth = pa <= pb && pa <= pc ? left : pb <= pc ? above : corner;
      scanlines[offset] += [0, left, above, (left + above) >> 1, paeth][filter];
    }
    for (let col = 0; col < width; col++) {
      const offset = start + 1 + col * channels;
      const target = (row * width + col) * 4;
      scanlines.copy(data, target, offset, offset + channels);
      if (channels === 3) {
        data[target + 3] = transparent?.every((value, channel) => scanlines[offset + channel] === value) ? 0 : 255;
      }
    }
  }
  return {width, height, data};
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
  assert.ok(width > 0 && height > 0 && width * height <= 32 * 1024 * 1024, 'Invalid JPEG size');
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
const imageDecodeErrors = new Map();
const imagesByDigest = new Map(images.map(image => [image.key, image]));
function pixelsMatch(actual, reference, tolerance) {
  return Array.isArray(reference) && actual.length === reference.length && reference.every((value, index) =>
    Number.isInteger(value) && value >= 0 && value <= 255 && Math.abs(actual[index] - value) <= tolerance);
}

// Keep GLTFLoader's Blob URL, ImageBitmapLoader and Texture paths active under Node.
globalThis.createImageBitmap = async blob => {
  const bytes = Buffer.from(await blob.arrayBuffer());
  const key = `${blob.type}:${createHash('sha256').update(bytes).digest('hex')}`;
  const image = imagesByDigest.get(key);
  assert.ok(image, 'GLTFLoader requested an unexpected image');
  if (!decoded.has(key)) {
    try {
      let pixels;
      if (blob.type === 'image/jpeg') {
        pixels = await decodeJpeg(bytes);
      } else if (expected.animation) {
        pixels = decodeProceduralPng(bytes);
      } else {
        pixels = {width: image.width, height: image.height, data: Buffer.from(image.rgba, 'base64')};
      }
      decoded.set(key, { ...pixels, key });
    } catch (error) {
      // GLTFLoader reports failed texture loads as null. Preserve the decoder error.
      imageDecodeErrors.set(key, error);
      throw error;
    }
  }
  return decoded.get(key);
};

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

function materialBindings(definition) {
  const pbr = definition?.pbrMetallicRoughness ?? {};
  const slots = [
    ['baseColorTexture', ['map'], pbr.baseColorTexture],
    ['normalTexture', ['normalMap'], definition?.normalTexture],
    ['occlusionTexture', ['aoMap'], definition?.occlusionTexture],
    ['emissiveTexture', ['emissiveMap'], definition?.emissiveTexture],
    ['metallicRoughnessTexture', ['roughnessMap', 'metalnessMap'], pbr.metallicRoughnessTexture],
  ];
  for (const [extension, properties] of Object.entries(materialSlots)) {
    for (const [slot, map] of Object.entries(properties)) {
      slots.push([slot, [map], definition?.extensions?.[extension]?.[slot]]);
    }
  }
  return slots;
}

function uvName(channel) {
  return channel ? `uv${channel}` : 'uv';
}

function verifyBindings(mesh, definition, truth, textures, boundImages) {
  const slots = materialBindings(definition);
  const observed = {};
  for (const [slot, , info] of slots) {
    if (info !== undefined) {
      const channel = info.extensions?.KHR_texture_transform?.texCoord ?? info.texCoord ?? 0;
      observed[slot] = {image: textures[info.index]?.source, channel};
    }
  }
  assert.deepEqual(observed, truth, `${mesh.name}: material bindings differ`);
  for (const [slot, maps] of slots) {
    const binding = truth[slot];
    if (binding === undefined) {
      assert.ok(maps.every(map => !mesh.material[map]?.isTexture), `${mesh.name}: unexpected ${slot} binding`);
      continue;
    }
    const {image, channel} = binding;
    assert.ok(images[image] && Number.isInteger(channel) && channel >= 0 &&
              mesh.geometry.hasAttribute(uvName(channel)), `${mesh.name}: invalid ${slot} image or UV channel`);
    for (const map of maps) {
      const texture = mesh.material[map];
      assert.ok(texture?.isTexture && texture.image?.key === images[image].key && texture.channel === channel,
                `${mesh.name}: missing or incorrect ${slot} binding to image ${image} on UV${channel}`);
    }
    boundImages.add(image);
  }
  return Object.keys(observed).length;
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

function matchesAttribute(attribute, index, values, size) {
  return attribute?.itemSize === size && values.length === size && values.every((value, axis) =>
    Number.isFinite(value) && Math.abs(attribute.getComponent(index, axis) - value) <= 1e-5);
}

function meshDrawRange(mesh) {
  const {geometry} = mesh;
  const positions = geometry.getAttribute('position');
  assert.equal(positions?.itemSize, 3, `${mesh.name}: position shape`);
  const indices = geometry.getIndex();
  const elements = indices?.count ?? positions.count;
  const {start, count} = geometry.drawRange;
  assert.ok(Number.isSafeInteger(start) && start >= 0 && start <= elements &&
            (count === Infinity || (Number.isSafeInteger(count) && count >= 0)), `${mesh.name}: invalid draw range`);
  return {positions, indices, start, end: Math.min(elements, start + count)};
}

function verifyTriangles(mesh, truth) {
  const {geometry} = mesh;
  const {positions, indices, start, end} = meshDrawRange(mesh);
  const triangles = (end - start) / 3;
  assert.ok(Number.isSafeInteger(triangles) && triangles > 0, `${mesh.name}: invalid triangle draw count`);
  assert.equal(triangles, truth.triangles, `${mesh.name}: triangle count`);
  assert.ok(Array.isArray(truth.uv_probes) &&
            (truth.uv_probes.length > 0 || !(expected.uv0 || expected.uv1 || Object.keys(truth.texture_bindings).length)),
            `${mesh.name}: expected position-to-UV probes`);
  const missing = new Set(truth.uv_probes);
  for (let item = start; item < end; item++) {
    const index = indices ? indices.getX(item) : item;
    assert.ok(Number.isInteger(index) && index >= 0 && index < positions.count, `${mesh.name}: invalid draw index`);
    for (const probe of missing) {
      if (matchesAttribute(positions, index, probe.position, 3) && probe.uvs.length > 0 &&
          probe.uvs.every((uv, channel) => matchesAttribute(geometry.getAttribute(uvName(channel)), index, uv, 2))) {
        missing.delete(probe);
      }
    }
  }
  assert.equal(missing.size, 0, `${mesh.name}: position-to-UV probes did not match ${JSON.stringify([...missing])}`);
  return triangles;
}

function verifyImages() {
  assert.equal(images.length, expected.images.length, 'Embedded image count');
  return images.map(({mime, key}, image) => {
    const pixels = decoded.get(key);
    assert.ok(pixels, `Image ${image} has no material binding or loaded texture`);
    const {width, height, data} = pixels;
    const reference = expected.images[image];
    assert.deepEqual([mime, width, height], [reference.mime, reference.width, reference.height], `Image ${image} layout`);
    if (mime === 'image/png') {
      assert.ok(pixelsMatch(data, reference.rgba, 0), `Image ${image}: PNG RGBA pixels differ`);
    } else {
      const tolerance = reference.tolerance;
      assert.ok(Number.isInteger(tolerance) && tolerance >= 0 && tolerance < 255, `Image ${image}: invalid JPEG tolerance`);
      assert.ok(pixelsMatch(data, reference.rgb, tolerance), `Image ${image}: JPEG RGB pixels differ`);
    }
    return {image, mime, width, height, payload_bytes: data.length};
  });
}

function assertNear(actual, reference, label) {
  assert.ok(actual.length === reference.length && actual.every((value, axis) =>
    Number.isFinite(value) && Math.abs(value - reference[axis]) <= 1e-5),
    `${label}: ${actual} != ${reference}`);
}

function drawnVertices(mesh, probe) {
  const {positions, indices, start, end} = meshDrawRange(mesh);
  const matches = new Set();
  for (let item = start; item < end; item++) {
    const index = indices ? indices.getX(item) : item;
    if (matchesAttribute(positions, index, probe.vertex, 3)) matches.add(index);
  }
  assert.ok(matches.size > 0, `${mesh.name}: no drawn probe vertex ${probe.vertex}`);
  return matches;
}

function probeWorld(mesh, vertices, reference, label) {
  let first;
  for (const index of vertices) {
    const point = mesh.localToWorld(mesh.getVertexPosition(index, new Vector3())).toArray();
    assertNear(point, reference, `${label}, vertex ${index}`);
    first ??= point;
  }
  return first;
}

function verifyRotorKeys(track, truth) {
  assert.deepEqual(Array.from(track.times), truth.key_times, 'Rotor f32 key times');
  const spin = truth.spin;
  if (spin) assert.equal(track.values.length, 4 * track.times.length, 'Rotor quaternion value count');
  const axis = spin && new Vector3().fromArray(spin.axis);
  const radians = spin ? spin.degrees * Math.PI / 180 : 0;
  const sign = track.values[3] < 0 ? -1 : 1;
  let previous;
  for (const [index, time] of track.times.entries()) {
    const rotation = new Quaternion().fromArray(track.values, index * 4);
    assert.ok(Math.abs(rotation.lengthSq() - 1) <= 1e-5, 'Non-unit rotor key');
    if (axis) {
      if (previous) {
        const delta = previous.clone().invert().multiply(rotation);
        const step = time - track.times[index - 1];
        const expectedDelta = new Quaternion().setFromAxisAngle(axis, radians * step);
        assertNear(delta.toArray(), expectedDelta.toArray(), `Signed rotor delta ending at ${time}s`);
      }
      const key = new Quaternion().setFromAxisAngle(axis, radians * time);
      assertNear(rotation.toArray(), key.toArray().map(value => sign * value), `Rotor axis and angle at ${time}s`);
    } else if (previous) {
      const dot = previous.dot(rotation);
      assert.ok(dot > 0 && dot < 0.999, 'Collapsed or sign-discontinuous rotor keys');
    }
    previous = rotation;
  }
}

function verifyAnimation(gltf, draws, truth) {
  assert.deepEqual(gltf.animations.map(clip => clip.name), [truth.clip], 'Loaded animation clips');
  const [clip] = gltf.animations;
  assert.equal(clip.duration, 1, 'Animation duration');
  if (truth.tracks) {
    assert.deepEqual(clip.tracks.map(track => track.name).sort(), [...truth.tracks].sort(), 'Loaded animation tracks');
  }
  const rotor = gltf.scene.getObjectByName(truth.rotor);
  const track = clip.tracks.find(track => track.name === `${truth.rotor}.quaternion`);
  assert.ok(rotor && track instanceof QuaternionKeyframeTrack, 'Missing rotor quaternion track');
  verifyRotorKeys(track, truth);

  const blade = draws.get(truth.marker.draw);
  assert.ok(blade && rotor.getObjectById(blade.id) === blade, 'Draw is not under the rotor pivot');
  const arm = draws.get(truth.skin.draw);
  assert.ok(arm?.isSkinnedMesh, 'Missing SkinnedMesh');
  const {bones, boneInverses} = arm.skeleton;
  assert.deepEqual(bones.map(bone => bone.name), truth.skin.joints, 'Skeleton palette');
  assert.equal(boneInverses.length, bones.length, 'Inverse bind palette length');
  assert.ok(boneInverses.every(matrix => matrix.elements.every(Number.isFinite) &&
                                        Math.abs(matrix.determinant()) > 1e-8),
            'Non-finite or singular inverse bind matrix');

  const bladeVertices = drawnVertices(blade, truth.marker);
  const armVertices = drawnVertices(arm, truth.skin);
  let orbiter, orbiterVertices;
  if (truth.orbiter) {
    orbiter = draws.get(truth.orbiter.draw);
    assert.ok(orbiter, 'Missing Orbiter draw');
    orbiterVertices = drawnVertices(orbiter, truth.orbiter);
  }
  const mixer = new AnimationMixer(gltf.scene);
  const action = mixer.clipAction(clip).setLoop(LoopOnce, 1);
  action.clampWhenFinished = true;
  action.play();
  const frames = truth.sample_times.map((time, index) => {
    mixer.setTime(time);
    gltf.scene.updateMatrixWorld(true);
    const frame = {time,
      marker: probeWorld(blade, bladeVertices, truth.marker.world[index], `Signed rotor marker at ${time}s`),
      skinned: probeWorld(arm, armVertices, truth.skin.world[index], `Skinned vertex at ${time}s`),
    };
    if (orbiter) {
      frame.orbiter = probeWorld(orbiter, orbiterVertices, truth.orbiter.world[index], `Orbiter vertex at ${time}s`);
    }
    return frame;
  });
  return {clip: clip.name, rotor_keys: track.times.length, joints: bones.length, frames};
}

async function verify() {
  const bytes = await readFile(file);
  const document = JSON.parse(bytes.toString('utf8', 20, 20 + bytes.readUInt32LE(12)));
  const dracoRequired = document.extensionsRequired?.includes(dracoExtension) ?? false;
  assert.equal(dracoRequired, kind === 'draco-required', 'Draco-required classification');
  const textures = document.textures ?? [];
  if (kind !== 'draco-required') assert.equal(images.length > 0, kind === 'textured', 'Texture classification');
  const primitives = new Map(expected.primitives.map(truth => [`${truth.mesh}:${truth.primitive}`, truth]));
  assert.ok(primitives.size > 0 && primitives.size === expected.primitives.length, 'Invalid expected primitives');

  const loader = new GLTFLoader();
  const decodedDracoBuffers = new Set();
  let dracoDecodes = 0;
  let draco;
  let rejectWorker;
  const workerFailure = new Promise((_, reject) => { rejectWorker = reject; });
  if (dracoRequired || document.extensionsUsed?.includes(dracoExtension)) {
    dracoWorkerSupport(rejectWorker);
    const { DRACOLoader } = await import(moduleUrl('examples/jsm/loaders/DRACOLoader.js'));
    draco = new DRACOLoader().setWorkerLimit(1);
    // Use the installed decoder files with the same DRACOLoader worker protocol.
    draco._loadLibrary = async (name, type) => {
      const data = await readFile(join(moduleDir, 'examples/jsm/libs/draco/gltf', name));
      return type === 'text' ? data.toString('utf8') : new Uint8Array(data).buffer;
    };
    const decodeDracoFile = draco.decodeDracoFile.bind(draco);
    draco.decodeDracoFile = (buffer, onLoad, ...options) => decodeDracoFile(buffer, geometry => {
      decodedDracoBuffers.add(buffer);
      dracoDecodes++;
      return onLoad(geometry);
    }, ...options);
    loader.setDRACOLoader(draco);
  }
  try {
    const result = await Promise.race([loader.parseAsync(new Uint8Array(bytes).buffer, ''), workerFailure]);
    assert.ok(result.scene, 'GLTFLoader returned no scene');
    for (const [index, {source}] of textures.entries()) {
      const texture = await result.parser.getDependency('texture', index);
      const key = images[source]?.key;
      if (imageDecodeErrors.has(key)) throw imageDecodeErrors.get(key);
      assert.ok(key && texture?.image?.key === key,
                `Texture ${index} was dropped or loaded from the wrong image`);
    }
    const dimensions = verifyImages();
    const materials = new Set();
    const boundImages = new Set();
    const activeDracoViews = new Set();
    const seenPrimitives = new Set();
    const draws = new Map();
    let meshes = 0, triangles = 0, textureBindings = 0;
    result.scene.traverse(mesh => {
      if (!mesh.isMesh) return;
      meshes++;
      assert.ok(mesh.material?.isMaterial, `${mesh.name}: missing material`);
      materials.add(mesh.material);
      verifyUv(mesh, 'uv', expected.uv0);
      verifyUv(mesh, 'uv1', expected.uv1);
      const source = result.parser.associations.get(mesh);
      const primitive = document.meshes?.[source?.meshes]?.primitives[source?.primitives];
      const id = `${source?.meshes}:${source?.primitives}`;
      const truth = primitives.get(id);
      assert.ok(primitive && truth, `${mesh.name}: unexpected glTF primitive ${id}`);
      seenPrimitives.add(id);
      draws.set(id, mesh);
      triangles += verifyTriangles(mesh, truth);
      textureBindings += verifyBindings(mesh, document.materials?.[primitive.material], truth.texture_bindings,
                                        textures, boundImages);
      for (const [field, value] of Object.entries(truth.factors ?? {})) {
        const actual = mesh.material[field];
        if (Array.isArray(value)) assertNear(actual?.toArray() ?? [], value, `${mesh.name}: ${field}`);
        else assertNear([actual], [value], `${mesh.name}: ${field}`);
      }
      const compression = primitive.extensions?.[dracoExtension];
      if (compression) {
        const view = document.bufferViews?.[compression.bufferView];
        assert.ok(Number.isInteger(compression.bufferView) && view?.byteLength > 0 &&
                  Number.isInteger(compression.attributes?.POSITION) && compression.attributes.POSITION >= 0,
                  `${mesh.name}: incomplete Draco primitive extension`);
        activeDracoViews.add(compression.bufferView);
      }
    });
    assert.equal(meshes, expected.meshes, 'Scene mesh count');
    assert.equal(materials.size, expected.materials, 'Scene material count');
    assert.equal(seenPrimitives.size, primitives.size, 'Expected primitives in the active scene');
    if (dracoRequired) {
      assert.ok(activeDracoViews.size > 0, 'No Draco primitive in the active scene');
      assert.ok(dracoDecodes > 0, 'DRACOLoader did not successfully decode any geometry');
    }
    for (const view of activeDracoViews) {
      assert.ok(decodedDracoBuffers.has(await result.parser.getDependency('bufferView', view)),
                `DRACOLoader did not decode active scene bufferView ${view}`);
    }
    for (const image of images.keys()) {
      assert.ok(boundImages.has(image), `Image ${image} has no material binding in the scene`);
    }
    result.scene.updateMatrixWorld(true);
    const box = new Box3().setFromObject(result.scene, true);
    const bounds = [box.min.toArray(), box.max.toArray()];
    assert.ok(bounds.every((point, side) => point.every((value, axis) =>
      Number.isFinite(value) && Math.abs(value - expected.bounds_m[side][axis]) <= 1e-5)),
      `World bounds ${JSON.stringify(bounds)} differ from ${JSON.stringify(expected.bounds_m)}`);
    const animation = expected.animation ? verifyAnimation(result, draws, expected.animation) : undefined;
    return {meshes, materials: materials.size, uv0: expected.uv0, uv1: expected.uv1, bounds_m: bounds, triangles,
            textures: dimensions, texture_bindings: textureBindings, draco_decodes: dracoDecodes, animation};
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
            result = command([exe, "--no-config", "--no-background", "--resolution=128,128",
                              "--output=" + str(render), file], timeout)
            if not render.is_file() or "error:" in (result.stdout + result.stderr).lower():
                raise OracleError("F3D did not load the GLB and produce a PNG render")
            width, height, rgba = decode_png(render.read_bytes())
            if (width, height) != (128, 128):
                raise OracleError("F3D render is not 128 by 128 pixels")
            foreground = sum(alpha > 0 for alpha in rgba[3::4])
            if not width * height // 100 <= foreground < width * height:
                raise OracleError(f"F3D render has invalid foreground occupancy ({foreground}/{width * height} pixels)")
            return {"checks": ["GLB render", "foreground occupancy"], "foreground_pixels": foreground}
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
        settings, info = probe(tool, args, arkit_eligible=any(case.get("arkit_eligible") for case in selected))
        if settings is None:
            report.update(status="failed" if required else "skipped", reason=info)
            return report
        report["version"] = info
    except (OracleError, OSError, ValueError, KeyError) as error:
        report.update(status="failed", reason=redact_paths(str(error)))
        return report
    for case in selected:
        row = {"id": case["id"], "path": case["path"], "status": "passed"}
        if "class" in case:
            row["class"] = case["class"]
        if "loss_codes" in case:
            row.update(loss_codes=case["loss_codes"], asset_sha256=case["asset_sha256"])
        report["executed"] += 1
        try:
            row.update(check_case(tool, settings, case, args.timeout, scratch))
        except (OracleError, OSError, ValueError, TypeError, KeyError, IndexError, AttributeError) as error:
            row.update(status="failed", reason=redact_paths(str(error)))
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
            report["errors"].append(redact_paths(str(error)))
        else:
            report["tools"] = {tool: tool_report(tool, args, cases, scratch) for tool in TOOLS}
            statuses = {tool["status"] for tool in report["tools"].values()}
            if statuses == {"skipped"}:
                report.update(status="skipped", errors=["no downstream tool cases executed"])
            elif "failed" not in statuses:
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
    return int(report["status"] != "passed")


if __name__ == "__main__":
    raise SystemExit(main())
