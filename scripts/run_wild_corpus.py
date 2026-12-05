"""Run Baozi's import and GPU export paths against a local asset corpus."""

from __future__ import annotations

import argparse
from collections import Counter
from concurrent import futures
import html
import json
import os
from pathlib import Path, PureWindowsPath
import re
import shutil
import signal
import stat
import struct
import subprocess
import sys
import tempfile
from threading import Thread
import time
from typing import NamedTuple
import unicodedata
from xml.parsers import expat


SUFFIXES = {".gltf", ".glb", ".vrm", ".fbx", ".dae", ".usd", ".usda", ".usdc",
            ".usdz", ".3mf", ".obj", ".ply", ".stl", ".bvh", ".urdf", ".mjcf", ".xml"}
MAX_STDOUT = 2 * 1024 * 1024
MAX_STDERR = 256 * 1024
XML_HEADER_BYTES = 64 * 1024
MAX_LABELS = 64
PANIC = re.compile(rb"(?m)^(?:thread ['\"].* panicked at\b|fatal runtime error: .*panic)")
REJECTION = re.compile(rb"(?m)^error: (import|postprocess|export) ")
CLI_ERROR = re.compile(rb"(?m)^error: ")
INPUT_REJECTION = re.compile(
    rb"(?:invalid\b|unsupported\b|non-finite evaluated |no registered format recognized "
    rb"|no importer registered for format ID |more than one format matched: "
    rb"|asset path (?:is empty|contains a NUL byte|traverses above its root|has an incomplete root prefix)"
    rb"|asset is outside the filesystem root|path is unsupported by this asset backend"
    rb"|OBJ (?:contains no geometry|element has (?:too few vertices|a partial \w+ channel)))",
    re.IGNORECASE,
)
LIMIT_REJECTION = re.compile(rb"[\w ._-]+ limit exceeded(?: \(\d+ > \d+\))?(?: \(node: .*\))?\Z")
IMPORT_LIMIT_REJECTION = re.compile(
    rb"could not (?:open or read|resolve) .+: [\w ._-]+ limit exceeded \(\d+ > \d+\)(?: \(node: .*\))?\Z"
)
PREVIEW_REJECTION = re.compile(rb"preview \w+ budget exceeded: requested \d+, limit \d+\Z")
BUILD_REJECTION = re.compile(
    rb"(?:(?:invalid recipe|unsupported schema version|precision collapse|budget exceeded|non-manifold input"
    rb"|singular transform|scene validation): |unsupported build output format: "
    rb"|missing socket: cannot resolve BottomCenter on empty bounds\b)"
)
EXPORT_REJECTION = re.compile(rb"(?:no registered exporter matches |.* \[(?:gltf|export)\.[\w.-]+\]\Z)")
IMPORT_INTERNAL_ERROR = re.compile(
    rb"(?:format ID .+ is already registered|the primary stream has already been taken)\Z"
)
POSTPROCESS_IMAGE_REJECTION = re.compile(rb"(?:PNG|JPEG|WebP|TGA|BMP|DDS): ")
EXTERNAL_SCENE_REJECTION = re.compile(
    rb"(?:invalid external scene: |external mesh \d+ primitive \d+: |external scene (?:unit scale|up and front axes) must )"
)
RUNTIME_FAILURE = re.compile(
    rb"(?:^|: )(?:encode|write|read|open) |"
    rb"\b(?:allocation (?:failed|error)|memory allocation|out of memory|not enough memory"
    rb"|(?:could not|cannot|failed to|unable to) (?:allocate|reserve|encode|write|open|read)\b"
    rb"|(?:encod(?:er|ing)|writ(?:er|ing)) (?:failed|error)|I/O error|permission denied"
    rb"|os error \d+|cancelled)\b",
    re.IGNORECASE,
)
DIAGNOSTIC = re.compile(
    rb"(?m)^(?:import|postprocess|export): (?:info|warning|error)\[([a-zA-Z0-9_.-]{1,80})\]:"
)
LABEL = re.compile(r"[a-zA-Z0-9_.-]{1,80}")
ID_ENTITY_KINDS = {"node", "mesh", "mesh_instance", "material", "skin", "image", "animation_clip",
                   "camera", "light", "material_variant", "sampler", "texture"}
OUTPUT_MIN_FIELDS = {f"output_min_{label}": label for label in (
    "nodes", "meshes", "primitives", "vertices", "triangles", "materials", "images", "skins", "animations", "variants",
)}
MODES = ("lenient", "strict")
OUTPUTS = {"glb": b"glTF", "usdz": b"PK\x03\x04"}
STEPS = tuple(f"{step}_{mode}" for mode in MODES for step in ("inspect", *OUTPUTS))
DELIVERY_TARGETS = ("bevy", "unity", "web")
EXTENDED_STEPS = ("lint", "render", *(f"target_{target}" for target in DELIVERY_TARGETS), "kitbash_part")
PREVIEW_MODES = ("clay", "normals")
PREVIEW_COUNTS = ("covered_pixel_count", "backfacing_pixel_count", "skipped_degenerate_triangles")
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
GLB_HEADER = struct.Struct("<4sIII4s")
FAILURES = ("panic", "crash", "timeout", "output_limit", "error")
STATUSES = ("ok", "rejected", *FAILURES, "skipped")
FIDELITY_SCHEMA = "baozi-corpus-fidelity/v1"
VALIDATOR_SCRIPT = """
const fs = require('node:fs');
const path = require('node:path');
const { createRequire } = require('node:module');
const { pathToFileURL } = require('node:url');
const [origin, moduleName, file] = process.argv.slice(1);

async function validate() {
    const fromOrigin = createRequire(path.join(origin, 'baozi-validator.cjs'));
    let module;
    try {
        module = fromOrigin(moduleName);
    } catch (error) {
        if (error.code !== 'ERR_REQUIRE_ESM' && error.code !== 'ERR_REQUIRE_ASYNC_MODULE') throw error;
        module = await import(pathToFileURL(fromOrigin.resolve(moduleName)).href);
    }
    const validator = typeof module.validateBytes === 'function' ? module : module.default;
    const bytes = fs.readFileSync(file);
    const { issues } = await validator.validateBytes(bytes, { uri: file });
    process.stdout.write(JSON.stringify([issues.numErrors, issues.numWarnings]));
}

validate().catch(() => { process.exitCode = 1; });
"""


class Asset(NamedTuple):
    path: Path
    root: int
    name: str
    size_bytes: int
    identity: tuple[tuple[int, int] | Path, int, int] | str


class Expectation(NamedTuple):
    root: int | None
    path: str
    format: str
    steps: list[str]
    counts: dict[str, int]
    output_minimums: dict[str, int]
    features: list[str]
    diagnostics: dict[str, list[str]]
    validate_glb: bool
    glb_preset: str


def is_label(value):
    return isinstance(value, str) and LABEL.fullmatch(value) is not None

def is_count(value):
    return type(value) is int and 0 <= value < 2**64

def unique_labels(values):
    return (isinstance(values, list) and all(map(is_label, values))
            and len(set(values)) == len(values))

def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def load_expectations(path, root_count):
    required = {"path", "format", "steps"}
    allowed = required | {"root", "counts", "features", "diagnostics", "validate_glb", "glb_preset"} | OUTPUT_MIN_FIELDS.keys()
    data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object)
    if not isinstance(data, dict) or data.keys() != {"schema", "assets"} or data["schema"] != FIDELITY_SCHEMA:
        raise ValueError(f"expected schema {FIDELITY_SCHEMA} and an assets list")
    if not isinstance(data["assets"], list) or not data["assets"]:
        raise ValueError("assets must be a non-empty list")

    expectations, selectors = [], set()
    for index, row in enumerate(data["assets"], start=1):
        if not isinstance(row, dict) or not required <= row.keys() <= allowed:
            raise ValueError(f"asset {index} has invalid or missing fields")
        name, format_id, steps = (row[key] for key in ("path", "format", "steps"))
        root = row.get("root")
        counts = row.get("counts", {})
        features = row.get("features", [])
        diagnostics = row.get("diagnostics", {})
        validate_glb, preset = row.get("validate_glb", False), row.get("glb_preset", "gpu")
        if (not isinstance(name, str) or "\0" in name or "\\" in name
                or any(part in {"", ".", ".."} or PureWindowsPath(part).drive for part in name.split("/"))):
            raise ValueError(f"asset {index} path must be a normalized relative path")
        try:
            os.fsencode(name)
        except UnicodeEncodeError as error:
            raise ValueError(f"asset {index} path cannot be represented in the filesystem encoding") from error
        if "root" in row and (type(root) is not int or not 1 <= root <= root_count):
            raise ValueError(f"asset {index} root must be an input index from 1 to {root_count}")
        if (root, name) in selectors:
            raise ValueError(f"asset {index} has a duplicate selector")
        if not is_label(format_id):
            raise ValueError(f"asset {index} has an invalid format ID")
        if not unique_labels(steps) or not steps or not set(steps) <= set(STEPS):
            raise ValueError(f"asset {index} steps must name distinct supported steps")
        has_glb = any(step.startswith("glb_") for step in steps)
        output_minimums = {label: row[key] for key, label in OUTPUT_MIN_FIELDS.items() if key in row}
        if output_minimums and not has_glb:
            raise ValueError(f"asset {index} output minimums require a GLB step")
        for label, minimum in output_minimums.items():
            if not is_count(minimum):
                raise ValueError(f"asset {index} output_min_{label} must be a nonnegative integer")
        if not isinstance(counts, dict) or not all(is_label(key) and is_count(value) for key, value in counts.items()):
            raise ValueError(f"asset {index} counts must map labels to nonnegative integers")
        if not unique_labels(features):
            raise ValueError(f"asset {index} features must be a list of distinct labels")
        if not isinstance(diagnostics, dict) or not all(
            step in steps and unique_labels(codes) for step, codes in diagnostics.items()
        ):
            raise ValueError(f"asset {index} diagnostics must map required steps to lists of distinct codes")
        if type(validate_glb) is not bool:
            raise ValueError(f"asset {index} validate_glb must be a boolean")
        if validate_glb and not (has_glb and any(step.startswith("inspect_") for step in steps)):
            raise ValueError(f"asset {index} validate_glb requires inspect and GLB steps")
        if preset not in ("gpu", "none"):
            raise ValueError(f"asset {index} glb_preset must be 'gpu' or 'none'")
        selectors.add((root, name))
        expectations.append(Expectation(root, name, format_id, steps, counts, output_minimums,
                                        features, diagnostics, validate_glb, preset))
    return expectations


def raise_walk_error(error):
    raise error

def is_junction(path):
    native = getattr(os.path, "isjunction", None)
    if native is not None:
        return native(path)
    if os.name != "nt":
        return False
    info = path.lstat()
    return (info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT != 0
            and info.st_reparse_tag == stat.IO_REPARSE_TAG_MOUNT_POINT)


class FirstXmlElement(Exception):
    pass

def mjcf_xml(path):
    def stop_at_root(name, _attrs):
        raise FirstXmlElement(name)

    with path.open("rb") as stream:
        header = stream.read(XML_HEADER_BYTES)
    parser = expat.ParserCreate()
    parser.StartElementHandler = stop_at_root
    try:
        parser.Parse(header, False)
    except FirstXmlElement as root:
        return root.args[0] == "mujoco"
    except (expat.ExpatError, LookupError, ValueError):
        pass
    return False


def file_identity(path, info):
    if not info.st_ino:
        return os.path.normcase(str(path.resolve()))
    parent = path.parent.stat()
    directory = (parent.st_dev, parent.st_ino) if parent.st_ino else path.parent.resolve()
    return directory, info.st_dev, info.st_ino

def spelled_path(path, info):
    """Recover the directory entry spelling for a successful case-insensitive lookup."""
    name = unicodedata.normalize("NFC", path.name).casefold()
    alias = path
    with os.scandir(path.parent) as entries:
        for entry in entries:
            if entry.name == path.name:
                return path
            if ((not info.st_ino or entry.inode() == info.st_ino)
                    and unicodedata.normalize("NFC", entry.name).casefold() == name):
                alias = path.with_name(entry.name)
    return alias

def asset_candidate(path, base, number, info):
    if stat.S_ISREG(info.st_mode) and (path.suffix.lower() != ".xml" or mjcf_xml(path)):
        return Asset(path, number, path.relative_to(base).as_posix(), info.st_size, file_identity(path, info))
    return None


def candidates(root):
    if root.is_file():
        yield root.parent, root
        return
    if not root.is_dir():
        raise OSError(f"not a regular file or directory: {root}")
    for directory, folders, files in os.walk(root, onerror=raise_walk_error, followlinks=False):
        directory = Path(directory)
        folders[:] = sorted(name for name in folders if not is_junction(directory / name))
        for name in sorted(files):
            yield root, directory / name

def scan_assets(roots):
    for number, root in enumerate(roots, start=1):
        for base, path in candidates(root):
            if path.suffix.lower() in SUFFIXES and (asset := asset_candidate(path, base, number, path.lstat())):
                yield asset

def select_assets(roots, max_assets, max_file_bytes, *, targets=None):
    selected, seen = [], set()
    scope = {"roots": len(roots), "oversized": 0, "asset_limit_reached": False}
    assets = scan_assets(roots) if targets is None else targets
    for asset in assets:
        if asset.identity in seen:
            continue
        seen.add(asset.identity)
        if asset.size_bytes > max_file_bytes:
            scope["oversized"] += 1
            continue
        if len(selected) == max_assets:
            scope["asset_limit_reached"] = True
            break
        selected.append(asset)
    return selected, scope


def find_asset(root, number, name):
    *folders, leaf = name.split("/")
    if Path(leaf).suffix.lower() not in SUFFIXES:
        return None
    try:
        explicit = root.is_file()
        if explicit and (folders or root.suffix.lower() not in SUFFIXES):
            return None
        base = root.parent if explicit else root
        path = base
        for part in folders:
            path /= part
            if not stat.S_ISDIR((info := path.lstat()).st_mode) or is_junction(path):
                return None
            path = spelled_path(path, info)
        path /= leaf
        if not stat.S_ISREG((info := path.lstat()).st_mode):
            return None
        path = spelled_path(path, info)
        if explicit:
            if file_identity(path, info) != file_identity(root, root_info := root.lstat()):
                return None
            path, info = root, root_info
        return asset_candidate(path, base, number, info)
    except OSError:
        return None

def match_expectation(expectation, roots):
    numbers = (expectation.root,) if expectation.root is not None else range(1, len(roots) + 1)
    matches = {}
    for number in numbers:
        if asset := find_asset(roots[number - 1], number, expectation.path):
            matches.setdefault(asset.identity, asset)
    return list(matches.values())

def asset_order(asset):
    *folders, leaf = asset.name.split("/")
    return asset.root, folders, leaf


def kill_process_group(process):
    if os.name == "posix":
        try:
            os.killpg(process.pid, signal.SIGKILL)
            return
        except ProcessLookupError:
            return
        except OSError:
            pass
    try:
        process.kill()
    except ProcessLookupError:
        pass

def start_reader(stream, limit, process):
    result = futures.Future()

    def read():
        data = bytearray()
        try:
            with stream:
                while chunk := stream.read(min(64 * 1024, limit + 1 - len(data))):
                    data.extend(chunk)
                    if len(data) > limit:
                        kill_process_group(process)
                        break
            output = bytes(memoryview(data)[:limit]), len(data) > limit
        except Exception as error:
            result.set_exception(error)
        else:
            result.set_result(output)

    # A descendant outside the group can still hold a pipe open after cleanup.
    Thread(target=read, daemon=True).start()
    return result

def run_command(command, directory, timeout, max_stdout_bytes=MAX_STDOUT, max_stderr_bytes=MAX_STDERR):
    deadline = time.monotonic() + timeout

    def remaining():
        return max(0, deadline - time.monotonic())

    group_options = ({"start_new_session": True} if os.name == "posix"
                     else {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if os.name == "nt" else {})
    try:
        process = subprocess.Popen(
            command, cwd=directory, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, env=os.environ | {"RUST_BACKTRACE": "0"},
            **group_options,
        )
    except OSError:
        return {"status": "error", "reason": "subprocess_io"}, b"", b""

    stdout, stderr = b"", b""
    finished = False
    try:
        out = start_reader(process.stdout, max_stdout_bytes, process)
        err = start_reader(process.stderr, max_stderr_bytes, process)
        process.wait(timeout=remaining())
        stdout, out_limit = out.result(timeout=remaining())
        stderr, err_limit = err.result(timeout=remaining())
        if remaining() == 0:
            return {"status": "timeout"}, stdout, stderr
        finished = True
    except (subprocess.TimeoutExpired, futures.TimeoutError):
        return {"status": "timeout"}, stdout, stderr
    except OSError:
        return {"status": "error", "reason": "subprocess_io"}, b"", b""
    finally:
        if not finished:
            kill_process_group(process)
            process.wait()

    code = process.returncode
    result = {} if out_limit or err_limit else {"exit_code": code}
    if code == 101 or PANIC.search(stderr):
        result["status"] = "panic"
    elif out_limit or err_limit:
        result["status"] = "output_limit"
    elif code < 0 or (os.name == "nt" and code >= 0x80000000):
        result["status"] = "crash"
    elif code == 0:
        result["status"] = "ok"
    elif code == 1 and (rejection := REJECTION.search(stderr)):
        result.update(status="rejected", stage=rejection[1].decode("ascii"))
    else:
        result.update(status="error", reason="unexpected_exit")
    return result, stdout, stderr


def labeled_counts(items):
    return {name: count for name, count in items if LABEL.fullmatch(name) and is_count(count)}

def is_feature_entity(entity):
    if not isinstance(entity, dict) or not isinstance(kind := entity.get("kind"), str):
        return False
    if kind == "scene":
        return entity.keys() == {"kind"}
    return (kind in ID_ENTITY_KINDS and entity.keys() == {"kind", "id"}
            and type(entity["id"]) is int and 0 <= entity["id"] < 2**32)


def inspect_summary(stdout, *, with_features=True):
    data = json.loads(stdout)
    format_id, counts, diagnostics = (data[key] for key in ("format", "counts", "diagnostics"))
    if not is_label(format_id) or not isinstance(diagnostics, list):
        raise ValueError("invalid inspect format or diagnostics")
    if not isinstance(counts, dict) or not all(is_label(name) and is_count(count) for name, count in counts.items()):
        raise ValueError("invalid inspect counts")
    summary = {"format": format_id, "counts": counts,
               "diagnostics": labeled_counts(Counter(item["code"] for item in diagnostics).items())}
    if with_features:
        features = data["features"]
        if not isinstance(features, dict) or not all(
            is_label(name) and isinstance(entities, list) and all(map(is_feature_entity, entities))
            for name, entities in features.items()
        ):
            raise ValueError("invalid feature IDs")
        summary["features"] = {name: len(entities) for name, entities in features.items()}
    return summary

def inspect_file(baozi, path, directory, limits, *flags):
    result, stdout, _ = run_command([baozi, "inspect", "--json", *flags, "--", str(path)], directory, *limits)
    if result["status"] == "ok":
        try:
            result.update(inspect_summary(stdout, with_features="--features" in flags))
        except (AttributeError, KeyError, RecursionError, TypeError, ValueError):
            result.update(status="error", reason="invalid_inspect_json")
    return result


def valid_export(path, signature, *, require_payload=False):
    try:
        info = path.lstat()
        if stat.S_ISREG(info.st_mode) and (not require_payload or info.st_size > len(signature)):
            with path.open("rb") as stream:
                if signature == OUTPUTS["glb"]:
                    header = stream.read(GLB_HEADER.size)
                    if len(header) != GLB_HEADER.size:
                        return False
                    magic, version, length, chunk_length, chunk_type = GLB_HEADER.unpack(header)
                    return (magic == signature and version == 2 and length == info.st_size
                            and chunk_type == b"JSON" and 0 < chunk_length <= length - GLB_HEADER.size)
                return stream.read(len(signature)) == signature
    except OSError:
        pass
    return False

def configure_validator(module):
    origin = Path.cwd()
    if (Path(module).is_absolute() or module.startswith(("./", "../", ".\\", "..\\"))
            or (not module.startswith("@") and Path(module).suffix in {".js", ".cjs", ".mjs"})):
        module = str(Path(module).absolute())
    node = shutil.which("node")
    return str(Path(node).resolve(strict=True)) if node is not None else None, str(origin), module

def validate_export(output, validator, limits):
    node, origin, module = validator
    validator_status, errors, warnings = "error", None, None
    if node is not None:
        execution, stdout, _ = run_command(
            [node, "-e", VALIDATOR_SCRIPT, origin, module, output.name],
            output.parent, *limits,
        )
        validator_status = execution["status"]
    if validator_status == "ok":
        try:
            counts = json.loads(stdout)
            if not isinstance(counts, list) or len(counts) != 2 or not all(map(is_count, counts)):
                raise ValueError("invalid validator counts")
            errors, warnings = counts
        except (RecursionError, ValueError):
            validator_status = "invalid_output"
    result = {"validator_status": validator_status, "validator_errors": errors, "validator_warnings": warnings}
    if validator_status != "ok" or errors != 0:
        result.update(status="error", reason="gltf_validator_errors")
    return result


def reject_json_constant(value):
    raise ValueError(f"invalid JSON constant {value}")


def lint_summary(stdout):
    data = json.loads(stdout, object_pairs_hook=unique_object, parse_constant=reject_json_constant)
    counts = {name: data["summary"][name] for name in ("errors", "warnings")}
    watertight = data["metrics"]["is_watertight"]
    passed = data["passed"]
    if not all(map(is_count, counts.values())) or type(watertight) is not bool or type(passed) is not bool:
        raise ValueError("invalid lint summary")
    return counts | {"is_watertight": watertight}, passed


def render_summary(stdout):
    data = json.loads(stdout, object_pairs_hook=unique_object, parse_constant=reject_json_constant)
    outputs = data["outputs"]
    if not isinstance(outputs, list) or len(outputs) != len(PREVIEW_MODES):
        raise ValueError("unexpected render outputs")
    modes = {}
    for output in outputs:
        mode = output["mode"]
        counts = {name: output["coverage"][name] for name in PREVIEW_COUNTS}
        if mode not in PREVIEW_MODES or mode in modes or not all(map(is_count, counts.values())):
            raise ValueError("invalid render coverage")
        modes[mode] = counts
    return modes


def cli_path(path):
    return os.fsencode(path).decode("utf-8", "replace").encode("utf-8")


def input_rejection(detail):
    return INPUT_REJECTION.match(detail) or LIMIT_REJECTION.fullmatch(detail)


def import_rejection(detail):
    if IMPORT_LIMIT_REJECTION.fullmatch(detail):
        return True
    return (
        bool(detail)
        and not detail.startswith(b"could not open or read ")
        and not RUNTIME_FAILURE.search(detail)
        and not IMPORT_INTERNAL_ERROR.fullmatch(detail)
    )


def extended_rejection(operation, source, output, message):
    # The CLI puts both typed failures and runtime errors behind the same stage labels.
    # Match the actual command paths before interpreting the failure text.
    source = cli_path(source)
    contexts = {}
    if operation != "build":
        contexts[b"import " + source + b": "] = "import"
    if output is not None:
        contexts[b"export " + cli_path(output) + b": "] = "export"
    if operation == "lint":
        contexts[b"audit " + source + b": "] = "audit"
    elif operation == "render":
        contexts.update({b"render " + source + b" (" + mode.encode("ascii") + b"): ": "render"
                         for mode in PREVIEW_MODES})
    elif operation == "convert":
        contexts[b"postprocess " + source + b": "] = "postprocess"

    for prefix, stage in contexts.items():
        if message.startswith(prefix):
            detail = message[len(prefix):]
            if stage == "import":
                return stage if import_rejection(detail) else None
            if not RUNTIME_FAILURE.search(detail) and (
                input_rejection(detail)
                or (stage == "postprocess" and POSTPROCESS_IMAGE_REJECTION.match(detail))
                or (stage == "render" and PREVIEW_REJECTION.fullmatch(detail))
                or (stage == "export" and EXPORT_REJECTION.match(detail))
            ):
                return stage
            return None

    if operation == "build":
        if BUILD_REJECTION.match(message) and not RUNTIME_FAILURE.search(message):
            return "build"
        if message.startswith(b"external asset error: "):
            detail = message.removeprefix(b"external asset error: ")
            _, _, cause = detail.partition(b": ")
            if EXTERNAL_SCENE_REJECTION.match(detail) and not RUNTIME_FAILURE.search(detail):
                return "build"
            if import_rejection(cause):
                return "build"
    return None


def run_extended_command(baozi, operation, flags, paths, directory, limits, *, output=None):
    command = [baozi, operation, *flags, "--json", "--", *map(str, paths)]
    result, stdout, stderr = run_command(command, directory, *limits)
    if result.get("exit_code") == 1 and result["status"] in {"error", "rejected"}:
        if error := CLI_ERROR.search(stderr):
            message = stderr[error.end():].rstrip(b"\r\n")
            if stage := extended_rejection(operation, paths[0], output, message):
                result = dict(status="rejected", exit_code=1, stage=stage)
            else:
                result = dict(status="error", exit_code=1, reason="cli_error")
    return result, stdout


def run_extended_glb(baozi, operation, flags, paths, output, limits):
    result, _ = run_extended_command(baozi, operation, flags, paths, output.parent, limits, output=output)
    if result["status"] == "ok" and not valid_export(output, OUTPUTS["glb"]):
        result.update(status="error", reason="invalid_export_output")
    return result


def run_extended_steps(baozi, asset, directory, limits):
    lint, stdout = run_extended_command(baozi, "lint", [], [asset], directory, limits)
    threshold_exit = lint.get("reason") == "unexpected_exit" and lint["exit_code"] == 1
    if lint["status"] == "ok" or threshold_exit:
        try:
            summary, passed = lint_summary(stdout)
            if passed != (lint["status"] == "ok"):
                raise ValueError("lint report does not match its exit code")
        except (KeyError, RecursionError, TypeError, ValueError):
            if not threshold_exit:
                lint.update(status="error", reason="invalid_lint_json")
        else:
            lint.update(summary)
            if threshold_exit:
                lint.pop("reason")
                lint.update(status="rejected", stage="lint")

    preview = directory / "preview.png"
    render, stdout = run_extended_command(
        baozi, "render", ["--mode", ",".join(PREVIEW_MODES), "--size", "256"], [asset, preview], directory, limits,
    )
    if render["status"] == "ok":
        try:
            render["coverage"] = render_summary(stdout)
        except (KeyError, RecursionError, TypeError, ValueError):
            render.update(status="error", reason="invalid_render_json")
        else:
            if not all(valid_export(preview.with_stem(f"{preview.stem}-{mode}"), PNG_SIGNATURE, require_payload=True)
                       for mode in PREVIEW_MODES):
                render.update(status="error", reason="invalid_render_output")

    steps = {"lint": lint, "render": render}
    for target in DELIVERY_TARGETS:
        output = directory / f"{target}.glb"
        steps[f"target_{target}"] = run_extended_glb(
            baozi, "convert", ["--target", target], [asset, output], output, limits,
        )
    steps["kitbash_part"] = run_kitbash(baozi, asset, directory, limits)
    return steps


def run_kitbash(baozi, asset, directory, limits):
    name = asset.name
    if (name in {"", ".", ".."} or any(char in name for char in "\\/:\0")
            or printable_text(name) != name):
        return {"status": "rejected", "stage": "path", "reason": "invalid_asset_basename"}
    recipe = directory / "kitbash.json"
    output = directory / "kitbash.glb"
    data = {
        "schema_version": 1,
        "defs": {
            "pedestal": {"op": "box", "size": [1, 0.25, 1]},
            "part": {"op": "external_part", "logical_ref": name},
            "assembly": {"op": "place_on_top", "target": "pedestal", "child": "part"},
        },
        "roots": [{"source": "assembly", "ground": True}],
    }
    try:
        recipe.write_text(json.dumps(data), encoding="utf-8")
    except OSError:
        return {"status": "error", "reason": "recipe_io"}
    return run_extended_glb(
        baozi, "build", ["--asset-root", str(asset.parent), "--out", str(output)], [recipe], output, limits,
    )


def run_asset(baozi, asset, limits, *, validator=None, expectation=None, extended=False):
    glb_preset = expectation.glb_preset if expectation else "gpu"
    steps = {}
    with tempfile.TemporaryDirectory(prefix="baozi-wild-") as temporary:
        directory = Path(temporary).resolve()
        for mode in MODES:
            flags = ["--strict"] if mode == "strict" else []
            inspection = inspect_file(baozi, asset.path, directory, limits, "--features", *flags)
            steps[f"inspect_{mode}"] = inspection
            for extension, signature in OUTPUTS.items():
                step = f"{extension}_{mode}"
                export = {"status": "skipped"}
                if inspection["status"] == "ok":
                    output = directory / f"{mode}.{extension}"
                    preset = glb_preset if extension == "glb" else "gpu"
                    export, _, stderr = run_command(
                        [baozi, "convert", "--preset", preset, "--loss-policy", "lenient", *flags,
                         "--", str(asset.path), str(output)],
                        directory, *limits,
                    )
                    if preset != "gpu":
                        export["preset"] = preset
                    if codes := Counter(code.decode("ascii") for code in DIAGNOSTIC.findall(stderr)):
                        export["diagnostics"] = labeled_counts(codes.items())
                    if export["status"] == "ok" and not valid_export(output, signature):
                        export.update(status="error", reason="invalid_export_output")
                    if extension == "glb" and export["status"] == "ok":
                        if expectation and step in expectation.steps:
                            export["output_inspect"] = inspect_file(baozi, output, directory, limits, "--strict")
                        if validator is not None:
                            export.update(validate_export(output, validator, limits))
                steps[step] = export
        if extended:
            steps.update(run_extended_steps(baozi, asset.path, directory, limits))
    return {"root": asset.root, "path": asset.name, "size_bytes": asset.size_bytes, "steps": steps}


def bound_summaries(row):
    for step in row["steps"].values():
        for summary in (step, step.get("output_inspect", {})):
            for field in summary.keys() & {"counts", "features", "diagnostics"}:
                summary[field] = dict(sorted(summary[field].items())[:MAX_LABELS])


def count_issues(counts, minimums, step, prefix=""):
    for label, minimum in minimums.items():
        count = counts.get(label)
        if count is None:
            yield {"reason": f"{prefix}missing_count", "step": step, "label": label}
        elif count < minimum:
            yield dict(reason=f"{prefix}count_below_minimum", step=step, label=label, expected=minimum, actual=count)


def check_fidelity(expectation, steps):
    issues = []
    for name in expectation.steps:
        step = steps[name]
        if step["status"] != "ok":
            issues.append({"reason": "step_status", "step": name, "expected": "ok", "actual": step["status"]})
            continue
        for code in expectation.diagnostics.get(name, ()):
            if not step.get("diagnostics", {}).get(code, 0):
                issues.append({"reason": "missing_diagnostic", "step": name, "label": code})
        if name.startswith("glb_"):
            if expectation.validate_glb and step.get("validator_errors") != 0:
                issues.append({"reason": "glb_validation_required", "step": name})
            output = step.get("output_inspect", {"status": "missing"})
            if (status := output["status"]) != "ok":
                issues.append(dict(reason="output_inspect_status", step=name, expected="ok", actual=status))
            elif (format_id := output["format"]) != "gltf":
                issues.append(dict(reason="output_format_mismatch", step=name, expected="gltf", actual=format_id))
            else:
                counts = output["counts"]
                if not any(counts.get(label, 0) for label in OUTPUT_MIN_FIELDS.values()):
                    issues.append({"reason": "empty_glb", "step": name})
                issues.extend(count_issues(counts, expectation.output_minimums, name, prefix="output_"))

    modes = {name.rsplit("_", 1)[1] for name in expectation.steps}
    for mode in MODES:
        name = f"inspect_{mode}"
        step = steps[name]
        if mode not in modes or step["status"] != "ok":
            continue
        if step["format"] != expectation.format:
            issues.append(dict(reason="format_mismatch", step=name, expected=expectation.format, actual=step["format"]))
        issues.extend(count_issues(step["counts"], expectation.counts, name))
        for label in expectation.features:
            if not step["features"].get(label, 0):
                issues.append({"reason": "missing_feature", "step": name, "label": label})
    return issues


def fidelity_report(expectations, matches, selector_counts, checked, max_file_bytes, limit_reached):
    rows = []
    for expectation, assets in zip(expectations, matches):
        row = {"root": expectation.root, "path": expectation.path}
        if not assets:
            issues = [{"reason": "missing_asset"}]
        elif len(assets) > 1:
            issues = [{"reason": "ambiguous_asset", "roots": [asset.root for asset in assets]}]
        else:
            asset, = assets
            if selector_counts[asset.identity] > 1:
                issues = [{"reason": "duplicate_asset"}]
            elif asset.size_bytes > max_file_bytes:
                issues = [{"reason": "oversized_asset", "expected": max_file_bytes, "actual": asset.size_bytes}]
            elif asset.identity not in checked:
                issues = [{"reason": "asset_limit_reached" if limit_reached else "missing_asset"}]
            else:
                selected, issues = checked[asset.identity]
                row["matched"] = {"root": selected.root, "path": selected.name}
        rows.append(row | {"passed": not issues, "issues": issues})
    return {"schema": FIDELITY_SCHEMA, "passed": all(row["passed"] for row in rows), "assets": rows}


def markdown_code(value):
    escaped = html.escape(json.dumps(value)[1:-1]).replace("|", "&#124;").replace("`", "&#96;")
    return f"<code>{escaped}</code>"

def markdown_step(step):
    details = []
    if "preset" in step:
        details.append(f"preset {step['preset']}")
    if "validator_status" in step:
        if step["validator_status"] == "ok":
            details.append(f"validator errors {step['validator_errors']}, warnings {step['validator_warnings']}")
        else:
            details.append(f"validator {step['validator_status']}")
    return f"{step['status']} ({', '.join(details)})" if details else step["status"]

def markdown_issue(issue):
    details = [str(issue[key]) for key in ("step", "label") if key in issue]
    if "expected" in issue:
        details.append(f"expected {issue['expected']}, got {issue['actual']}")
    if "roots" in issue:
        details.append(f"roots {', '.join(map(str, issue['roots']))}")
    message = issue["reason"]
    return markdown_code(f"{message} ({', '.join(details)})" if details else message)


def markdown(report):
    scope = report["selection"]
    gate = "PASS" if report["passed"] else "FAIL"
    limited = "yes" if scope["asset_limit_reached"] else "no"
    lines = [
        "# Baozi wild corpus", "",
        f"Gate **{gate}**. Checked {len(report['assets'])} asset(s) from {scope['roots']} input(s).",
        f"Oversized matches skipped: {scope['oversized']}. Asset limit reached: {limited}.", "",
        "| Outcome | Steps |", "| --- | ---: |",
    ]
    lines.extend(f"| {status} | {report['totals'][status]} |" for status in STATUSES)
    steps = STEPS
    if (extended := report.get("extended_totals")) is not None:
        steps += EXTENDED_STEPS
        lines.extend(("", "## Extended steps", "", "| Step | " + " | ".join(STATUSES) + " |",
                      "| --- |" + " ---: |" * len(STATUSES)))
        for step, counts in extended.items():
            lines.append(f"| {step} | " + " | ".join(str(counts[status]) for status in STATUSES) + " |")
    columns = ("Root", "Path", *(step.replace("_", " ") for step in steps))
    lines.extend(("", "| " + " | ".join(columns) + " |", "| " + " | ".join(
        "---" for _ in columns
    ) + " |"))
    for asset in report["assets"]:
        values = (str(asset["root"]), markdown_code(asset["path"]),
                  *(markdown_step(asset["steps"][step]) for step in steps))
        lines.append("| " + " | ".join(values) + " |")
    if (fidelity := report.get("fidelity")) is not None:
        gate = "PASS" if fidelity["passed"] else "FAIL"
        lines.extend(("", "## Pinned asset fidelity", "", f"Fidelity **{gate}**.", "",
                      "| Root | Path | Outcome | Details |", "| --- | --- | --- | --- |"))
        for asset in fidelity["assets"]:
            root = asset["root"] if asset["root"] is not None else "any"
            status = "pass" if asset["passed"] else "fail"
            details = "<br>".join(map(markdown_issue, asset["issues"]))
            lines.append(f"| {root} | {markdown_code(asset['path'])} | {status} | {details} |")
    return "\n".join(lines) + "\n"


def printable_text(value):
    return value.encode("utf-8", "backslashreplace").decode("utf-8")


def extended_html(report):
    def cells(tag, values):
        return "".join(f"<{tag}>{html.escape(printable_text(str(value)))}</{tag}>" for value in values)

    gate = "PASS" if report["passed"] else "FAIL"
    lines = [
        "<!doctype html>", '<html lang="en">', '<meta charset="utf-8">',
        '<meta name="viewport" content="width=device-width, initial-scale=1">',
        "<style>",
        "body { font: 1rem system-ui, sans-serif; margin: 1.5rem; }",
        ".table-scroll { overflow-x: auto; }",
        "table { border-collapse: collapse; }",
        "th, td { border-bottom: 1px solid #d1d5db; padding: .4rem .75rem; text-align: left; }",
        ".counts td { font-variant-numeric: tabular-nums; text-align: right; }",
        "</style>",
        "<title>Baozi wild corpus</title>", "<h1>Baozi wild corpus</h1>",
        f"<p>Gate <strong>{gate}</strong>. Checked {len(report['assets'])} asset(s).</p>",
        "<h2>Extended steps</h2>", '<div class="table-scroll"><table class="counts">',
        "<thead><tr>" + cells("th", ("Step", *STATUSES)) + "</tr></thead>", "<tbody>",
    ]
    for step, counts in report["extended_totals"].items():
        lines.append(f'<tr><th scope="row">{step}</th>' + cells("td", (counts[s] for s in STATUSES)) + "</tr>")
    lines.extend(("</tbody></table></div>", "<h2>Assets</h2>", '<div class="table-scroll"><table>',
                  "<thead><tr>" + cells("th", ("Root", "Path", *EXTENDED_STEPS)) + "</tr></thead>", "<tbody>"))
    for asset in report["assets"]:
        values = (asset["root"], asset["path"], *(asset["steps"][step]["status"] for step in EXTENDED_STEPS))
        lines.append("<tr>" + cells("td", values) + "</tr>")
    lines.extend(("</tbody></table></div>", "</html>"))
    return "\n".join(lines) + "\n"


def positive(value):
    number = int(value)
    if number < 1:
        raise argparse.ArgumentTypeError("expected a positive integer")
    return number


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roots", nargs="*", type=Path, help="local directories or asset files")
    parser.add_argument("--baozi", default="baozi", help="built Baozi executable (default: PATH)")
    parser.add_argument("--report-dir", type=Path, required=True, help="write report.json and report.md")
    parser.add_argument("--max-assets", type=positive, default=100, help="maximum assets (default: 100)")
    parser.add_argument("--max-file-bytes", type=positive, default=128 * 1024**2,
                        help="maximum primary asset size (default: 128 MiB)")
    parser.add_argument("--max-stdout-bytes", type=positive, default=MAX_STDOUT,
                        help="maximum stdout captured per command (default: 2 MiB)")
    parser.add_argument("--max-stderr-bytes", type=positive, default=MAX_STDERR,
                        help="maximum stderr captured per command (default: 256 KiB)")
    parser.add_argument("--timeout", type=positive, default=30,
                        help="seconds allowed per command (default: 30)")
    parser.add_argument("--expect", type=Path, help="assert fidelity expectations from a JSON manifest")
    parser.add_argument("--fidelity-only", action="store_true", help="check only assets listed in --expect")
    parser.add_argument("--extended", action="store_true",
                        help="run lint, render, engine delivery, and kitbash checks and write report.html")
    parser.add_argument("--gltf-validator", help="Node validator module (default: BAOZI_GLTF_VALIDATOR)")
    parser.add_argument("--require-gltf-validator", action="store_true",
                        help="fail unless --gltf-validator or BAOZI_GLTF_VALIDATOR is configured")
    argv = list(sys.argv[1:] if argv is None else argv)
    separator = argv.index("--") if "--" in argv else len(argv)
    args = parser.parse_intermixed_args(argv[:separator])
    args.roots.extend(Path(path) for path in argv[separator + 1:])
    module = args.gltf_validator if args.gltf_validator is not None else os.environ.get("BAOZI_GLTF_VALIDATOR")
    if args.require_gltf_validator and not module:
        parser.error("configure --gltf-validator or BAOZI_GLTF_VALIDATOR")
    if args.fidelity_only and args.expect is None:
        parser.error("--fidelity-only requires --expect")
    if not args.roots:
        parser.error("provide at least one local directory or asset file")
    if (executable := shutil.which(args.baozi)) is None:
        parser.error("Baozi executable not found; build baozi-cli and pass --baozi")
    try:
        executable = str(Path(executable).resolve(strict=True))
        validator = configure_validator(module) if module else None
        roots = []
        for root in args.roots:
            root = root.resolve(strict=True)
            if stat.S_IFMT((info := root.lstat()).st_mode) not in (stat.S_IFREG, stat.S_IFDIR):
                raise OSError(f"not a regular file or directory: {root}")
            roots.append(spelled_path(root, info) if stat.S_ISREG(info.st_mode) else root)
        try:
            expectations = load_expectations(args.expect, len(roots)) if args.expect is not None else []
        except (OSError, RecursionError, ValueError) as error:
            parser.error(f"invalid fidelity manifest: {error}")
        matches = [match_expectation(expectation, roots) for expectation in expectations]
        targets = sorted({asset for group in matches for asset in group}, key=asset_order) if args.fidelity_only else None
        assets, scope = select_assets(roots, args.max_assets, args.max_file_bytes, targets=targets)
        args.report_dir.mkdir(parents=True, exist_ok=True)
    except OSError as error:
        parser.error(str(error))

    selector_counts = Counter(matched[0].identity for matched in matches if len(matched) == 1)
    expected_by_identity = {
        matched[0].identity: expectation for expectation, matched in zip(expectations, matches)
        if len(matched) == 1 and selector_counts[matched[0].identity] == 1
    }
    checked = {}
    rows = []
    limits = args.timeout, args.max_stdout_bytes, args.max_stderr_bytes
    for asset in assets:
        expectation = expected_by_identity.get(asset.identity)
        row = run_asset(executable, asset, limits, validator=validator, expectation=expectation, extended=args.extended)
        if expectation is not None:
            checked[asset.identity] = (asset, check_fidelity(expectation, row["steps"]))
        bound_summaries(row)
        rows.append(row)
    totals = Counter(step["status"] for row in rows for step in row["steps"].values())
    passed = bool(rows) and not any(totals[status] for status in FAILURES)
    report = {
        "schema": "baozi-wild-corpus/v1",
        "passed": passed,
        "limits": {"max_assets": args.max_assets, "max_file_bytes": args.max_file_bytes,
                   "timeout_seconds": args.timeout, "stdout_bytes": args.max_stdout_bytes,
                   "stderr_bytes": args.max_stderr_bytes},
        "selection": scope,
        "totals": {status: totals[status] for status in STATUSES},
        "assets": rows,
    }
    if args.extended:
        report["extended_totals"] = {}
        for step in EXTENDED_STEPS:
            counts = Counter(row["steps"][step]["status"] for row in rows)
            report["extended_totals"][step] = {status: counts[status] for status in STATUSES}
    if expectations:
        fidelity = fidelity_report(
            expectations, matches, selector_counts, checked, args.max_file_bytes, scope["asset_limit_reached"],
        )
        report.update(passed=passed and fidelity["passed"], fidelity=fidelity)
    (args.report_dir / "report.json").write_bytes((json.dumps(report, indent=2, sort_keys=True) + "\n").encode("utf-8"))
    (args.report_dir / "report.md").write_bytes(markdown(report).encode("utf-8"))
    if args.extended:
        (args.report_dir / "report.html").write_bytes(extended_html(report).encode("utf-8"))
    print(f"Checked {len(rows)} asset(s). Gate {'passed' if report['passed'] else 'failed'}.")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
