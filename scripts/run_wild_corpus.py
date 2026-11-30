"""Run Baozi's import and GPU export paths against a local asset corpus."""

from __future__ import annotations

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import html
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from typing import NamedTuple


SUFFIXES = {".gltf", ".glb", ".vrm", ".fbx", ".dae", ".usd", ".usda", ".usdc",
            ".usdz", ".3mf", ".obj", ".ply", ".stl"}
MAX_STDOUT = 2 * 1024 * 1024
MAX_STDERR = 256 * 1024
MAX_LABELS = 64
PANIC = re.compile(rb"(?m)^(?:thread ['\"].* panicked at\b|fatal runtime error: .*panic)")
REJECTION = re.compile(rb"(?m)^error: (import|postprocess|export) ")
DIAGNOSTIC = re.compile(
    rb"(?m)^(?:import|postprocess|export): (?:info|warning|error)\[([a-zA-Z0-9_.-]{1,80})\]:"
)
LABEL = re.compile(r"[a-zA-Z0-9_.-]{1,80}")
MODES = ("lenient", "strict")
OUTPUTS = {"glb": b"glTF", "usdz": b"PK\x03\x04"}
STEPS = tuple(f"{step}_{mode}" for mode in MODES for step in ("inspect", *OUTPUTS))
FAILURES = ("panic", "crash", "timeout", "output_limit", "error")
STATUSES = ("ok", "rejected", *FAILURES, "skipped")


class Asset(NamedTuple):
    path: Path
    root: int
    name: str
    size_bytes: int


def raise_walk_error(error):
    raise error


def is_junction(path):
    native = getattr(os.path, "isjunction", None)
    if native is not None:
        return native(path)
    if os.name != "nt":
        return False
    info = path.lstat()
    return (
        info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT != 0
        and info.st_reparse_tag == stat.IO_REPARSE_TAG_MOUNT_POINT
    )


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


def select_assets(roots, max_assets, max_file_bytes):
    selected = []
    seen = set()
    scope = {"roots": len(roots), "oversized": 0, "asset_limit_reached": False}
    for number, root in enumerate(roots, start=1):
        for base, path in candidates(root):
            if path.suffix.lower() not in SUFFIXES or path in seen:
                continue
            info = path.lstat()
            if not stat.S_ISREG(info.st_mode):
                continue
            if info.st_size > max_file_bytes:
                scope["oversized"] += 1
                continue
            if len(selected) == max_assets:
                scope["asset_limit_reached"] = True
                return selected, scope
            seen.add(path)
            selected.append(Asset(path, number, path.relative_to(base).as_posix(), info.st_size))
    return selected, scope


def read_limited(stream, limit, process):
    data = bytearray()
    while chunk := stream.read(min(64 * 1024, limit + 1 - len(data))):
        data.extend(chunk)
        if len(data) > limit:
            process.kill()
            data.pop()
            return bytes(data), True
    return bytes(data), False


def run_command(command, directory, timeout, max_stdout_bytes=MAX_STDOUT, max_stderr_bytes=MAX_STDERR):
    timed_out = False
    try:
        with subprocess.Popen(
            command, cwd=directory, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, env=os.environ | {"RUST_BACKTRACE": "0"},
        ) as process, ThreadPoolExecutor(max_workers=2) as readers:
            out = readers.submit(read_limited, process.stdout, max_stdout_bytes, process)
            err = readers.submit(read_limited, process.stderr, max_stderr_bytes, process)
            try:
                process.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                timed_out = True
            finally:
                if process.returncode is None:
                    process.kill()
                    process.wait()
            stdout, out_limit = out.result()
            stderr, err_limit = err.result()
    except OSError:
        return {"status": "error", "reason": "subprocess_io"}, b"", b""

    code = process.returncode
    result = {} if timed_out or out_limit or err_limit else {"exit_code": code}
    if code == 101 or PANIC.search(stderr):
        result["status"] = "panic"
    elif timed_out:
        result["status"] = "timeout"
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
    return dict(sorted(
        (name, count) for name, count in items
        if LABEL.fullmatch(name) and type(count) is int and 0 <= count < 2**64
    )[:MAX_LABELS])


def inspect_summary(stdout):
    data = json.loads(stdout)
    format_id = data["format"]
    if not isinstance(format_id, str) or not LABEL.fullmatch(format_id):
        raise ValueError("invalid format ID")
    if not isinstance(data["diagnostics"], list):
        raise ValueError("invalid diagnostics")
    if not all(isinstance(ids, list) for ids in data["features"].values()):
        raise ValueError("invalid feature IDs")
    return {
        "format": format_id,
        "counts": labeled_counts(data["counts"].items()),
        "features": labeled_counts((name, len(ids)) for name, ids in data["features"].items()),
        "diagnostics": labeled_counts(Counter(item["code"] for item in data["diagnostics"]).items()),
    }


def valid_export(path, signature):
    try:
        if stat.S_ISREG(path.lstat().st_mode):
            with path.open("rb") as stream:
                return stream.read(len(signature)) == signature
    except OSError:
        pass
    return False


def run_asset(baozi, asset, timeout, max_stdout_bytes, max_stderr_bytes):
    steps = {}
    with tempfile.TemporaryDirectory(prefix="baozi-wild-") as temporary:
        directory = Path(temporary).resolve()
        for mode in MODES:
            flags = ["--strict"] if mode == "strict" else []
            inspection, stdout, _ = run_command(
                [baozi, "inspect", "--json", "--features", *flags, "--", str(asset.path)],
                directory, timeout, max_stdout_bytes, max_stderr_bytes,
            )
            if inspection["status"] == "ok":
                try:
                    inspection.update(inspect_summary(stdout))
                except (AttributeError, KeyError, RecursionError, TypeError, ValueError):
                    inspection.update(status="error", reason="invalid_inspect_json")
            steps[f"inspect_{mode}"] = inspection
            for extension, signature in OUTPUTS.items():
                export = {"status": "skipped"}
                if inspection["status"] == "ok":
                    output = directory / f"{mode}.{extension}"
                    export, _, stderr = run_command(
                        [baozi, "convert", "--preset", "gpu", "--loss-policy", "lenient", *flags,
                         "--", str(asset.path), str(output)],
                        directory, timeout, max_stdout_bytes, max_stderr_bytes,
                    )
                    codes = Counter(code.decode("ascii") for code in DIAGNOSTIC.findall(stderr))
                    if codes:
                        export["diagnostics"] = labeled_counts(codes.items())
                    if export["status"] == "ok" and not valid_export(output, signature):
                        export.update(status="error", reason="invalid_export_output")
                steps[f"{extension}_{mode}"] = export
    return {"root": asset.root, "path": asset.name, "size_bytes": asset.size_bytes, "steps": steps}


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
    columns = ("Root", "Path", *(step.replace("_", " ") for step in STEPS))
    lines.extend(("", "| " + " | ".join(columns) + " |", "| " + " | ".join(
        "---" for _ in columns
    ) + " |"))
    for asset in report["assets"]:
        name = html.escape(json.dumps(asset["path"])[1:-1]).replace("|", "&#124;").replace("`", "&#96;")
        values = (str(asset["root"]), f"<code>{name}</code>",
                  *(asset["steps"][step]["status"] for step in STEPS))
        lines.append("| " + " | ".join(values) + " |")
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
                        help="seconds allowed per CLI command (default: 30)")
    argv = list(sys.argv[1:] if argv is None else argv)
    separator = argv.index("--") if "--" in argv else len(argv)
    args = parser.parse_intermixed_args(argv[:separator])
    args.roots.extend(Path(path) for path in argv[separator + 1:])
    if not args.roots:
        parser.error("provide at least one local directory or asset file")
    executable = shutil.which(args.baozi)
    if executable is None:
        parser.error("Baozi executable not found; build baozi-cli and pass --baozi")
    try:
        executable = str(Path(executable).resolve(strict=True))
        roots = [root.resolve(strict=True) for root in args.roots]
        assets, scope = select_assets(roots, args.max_assets, args.max_file_bytes)
        args.report_dir.mkdir(parents=True, exist_ok=True)
    except OSError as error:
        parser.error(str(error))

    rows = [
        run_asset(executable, asset, args.timeout, args.max_stdout_bytes, args.max_stderr_bytes)
        for asset in assets
    ]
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
    (args.report_dir / "report.json").write_bytes(
        (json.dumps(report, indent=2, sort_keys=True) + "\n").encode("utf-8"),
    )
    (args.report_dir / "report.md").write_bytes(markdown(report).encode("utf-8"))
    print(f"Checked {len(rows)} asset(s). Gate {'passed' if passed else 'failed'}.")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
