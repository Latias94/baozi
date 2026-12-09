"""Verify scale and byte parity, and collect advisory multi-format measurements."""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import filecmp
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

from generate_scale_workloads import (
    HEIGHT, ROW, SCALES, TILE_COLUMNS, TRIANGLES_PER_TILE, WRITERS, generate,
)


ROOT = Path(__file__).resolve().parents[1]
CARGO = ["cargo", "+1.97.1"]
CARGO_FLAGS = ["--locked", "-p", "baozi"]
OBJ_FLAGS = [*CARGO_FLAGS, "--no-default-features", "--features", "format-obj"]
SYSTEM_TIME = Path("/usr/bin/time")
PROFILE_SCHEMA = "baozi-scale-profile/v1"
TIME_ALERT = {"relative": 0.25, "floor": 0.005}
RSS_ALERT = {"relative": 0.20, "floor": 4 * 1024**2}
ALERT_METRICS = {
    "import_only": ("import_seconds", "peak_rss_bytes"),
    "serial": ("conditioning_seconds", "export_seconds", "peak_rss_bytes"),
    "parallel": ("conditioning_seconds", "export_seconds", "peak_rss_bytes"),
}
COMPARATORS = {"assimp": "fbx", "ufbx_oracle": "fbx", "gltfpack": "glb"}


def probe_executable(build_log: Path, name: str) -> str:
    """Read Cargo's executable path instead of guessing a target-directory layout."""
    executables = set()
    with build_log.open(encoding="utf-8") as stream:
        for line in stream:
            message = json.loads(line)
            target = message.get("target", {})
            if (
                message.get("reason") == "compiler-artifact"
                and target.get("name") == name
                and "bench" in target.get("kind", [])
                and message.get("executable")
            ):
                executables.add(message["executable"])
    if len(executables) != 1:
        raise RuntimeError(f"expected one scale probe executable, found {len(executables)}")
    executable = executables.pop()
    if not Path(executable).is_file():
        raise RuntimeError(f"scale probe executable is missing: {executable}")
    return executable


def read_peak_rss(path: Path, mac_time: bool) -> int | None:
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
        if mac_time:
            match = re.search(r"^\s*(\d+) +maximum resident set size$", text, re.MULTILINE)
            value = int(match[1]) if match else 0
        else:
            value = 1024 * int(text.strip())
        return value if value > 0 else None
    except (OSError, ValueError):
        return None


def sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cpu_model() -> str | None:
    try:
        if sys.platform == "darwin":
            return subprocess.check_output(
                ["sysctl", "-n", "machdep.cpu.brand_string"], text=True, timeout=5,
            ).strip()
        if sys.platform == "linux":
            match = re.search(
                r"^model name\s*:\s*(.+)$",
                Path("/proc/cpuinfo").read_text(), re.MULTILINE,
            )
            return match[1] if match else None
    except (OSError, subprocess.SubprocessError):
        pass
    return None


def summarize(samples: list[dict]) -> dict:
    medians = {}
    for metric in samples[0].keys() - {"command"}:
        values = [sample[metric] for sample in samples]
        medians[metric] = statistics.median(values) if None not in values else None
    return {"samples": samples, "median": dict(sorted(medians.items()))}


def baseline_alerts(report: dict, path: Path | None) -> dict:
    def comparable_metrics(profile: dict) -> dict:
        return {
            (case["format"], case["triangles"], case["input_sha256"], mode, metric):
                track["median"].get(metric)
            for case in profile["cases"]
            for mode, track in case["modes"].items()
            for metric in ALERT_METRICS[mode]
        }

    result = {
        "path": str(path) if path else None,
        "status": "no_baseline",
        "thresholds": {"time_seconds": TIME_ALERT, "rss_bytes": RSS_ALERT},
        "compared_metrics": 0,
        "alerts": [],
    }
    if path is None:
        return result
    try:
        previous = json.loads(path.read_text(encoding="utf-8"))
        if (
            previous.get("schema") != report["schema"]
            or previous.get("status") != "completed"
            or previous.get("cohort") != report["cohort"]
        ):
            return {**result, "status": "incompatible",
                    "reason": "report schema, completion status or measurement cohort differs"}
        earlier = comparable_metrics(previous)
    except (AttributeError, KeyError, OSError, TypeError, ValueError) as error:
        return {**result, "status": "unavailable", "reason": str(error)}
    result["source_revision"] = previous.get("source_revision")
    for (fmt, triangles, digest, mode, metric), current in comparable_metrics(report).items():
        before = earlier.get((fmt, triangles, digest, mode, metric))
        if not all(type(value) in (float, int) and 0 < value < math.inf
                   for value in (current, before)):
            continue
        result["compared_metrics"] += 1
        if current <= before:
            continue
        cut = RSS_ALERT if metric == "peak_rss_bytes" else TIME_ALERT
        limit = before + max(before * cut["relative"], cut["floor"])
        if current > limit:
            result["alerts"].append({
                "format": fmt, "triangles": triangles, "mode": mode, "metric": metric,
                "current": current, "baseline": before, "threshold": limit,
                "increase_percent": round(100 * (current / before - 1), 1),
            })
    result["status"] = "compared" if result["compared_metrics"] else "no_matching_metrics"
    return result


def publish_alerts(comparison: dict) -> None:
    print(f"Baseline: {comparison['status']} ({comparison['compared_metrics']} metrics, "
          f"{len(comparison['alerts'])} alerts)", flush=True)
    annotation = "::warning title=Scale regression::" if os.getenv("GITHUB_ACTIONS") else ""
    for alert in comparison["alerts"]:
        print(f"{annotation}{alert['format']} {alert['triangles']} {alert['mode']} "
              f"{alert['metric']}: +{alert['increase_percent']:.1f}% "
              f"({alert['baseline']} → {alert['current']})", flush=True)


def collect(artifact_root: Path, arguments: argparse.Namespace, report: dict) -> None:
    environment = os.environ.copy()
    environment.setdefault("CARGO_BUILD_JOBS", "1")
    environment["CARGO_TERM_COLOR"] = "never"
    environment["CRITERION_HOME"] = str(artifact_root / "criterion")
    environment["LC_ALL"] = "C"
    linux_time = sys.platform == "linux" and SYSTEM_TIME.is_file()
    mac_time = sys.platform == "darwin" and SYSTEM_TIME.is_file()
    rss_method = "gnu-time-kib" if linux_time else "darwin-time-bytes" if mac_time else None
    report["rss_tool"] = str(SYSTEM_TIME) if rss_method else None
    report["cohort"] = {
        "system": platform.system(), "machine": platform.machine(), "cpu_model": cpu_model(),
        "logical_cpus": os.cpu_count(), "runner_image_os": os.getenv("ImageOS"),
        "repeats": arguments.repeats, "parallel_threads": arguments.threads,
        "rss_method": rss_method,
    }
    report["host"] = {"release": platform.release(), "runner_image": os.getenv("ImageVersion")}

    def run(name: str, command: list[str], timeout: int) -> dict:
        record = {
            "name": name,
            "argv": command,
            "timeout_seconds": timeout,
            "stdout": f"{name}.stdout.log",
            "stderr": f"{name}.stderr.log",
            "returncode": None,
        }
        report["commands"].append(record)
        print(f"{name}: logs in {artifact_root / record['stdout']}", flush=True)
        started = time.perf_counter()
        try:
            with (
                (artifact_root / record["stdout"]).open("xb") as stdout,
                (artifact_root / record["stderr"]).open("xb") as stderr,
            ):
                result = subprocess.run(
                    command, cwd=ROOT, env=environment, stdout=stdout, stderr=stderr,
                    timeout=timeout, check=True,
                )
                record["returncode"] = result.returncode
        except subprocess.CalledProcessError as error:
            record["returncode"] = error.returncode
            raise
        except (OSError, subprocess.TimeoutExpired) as error:
            record["error"] = str(error)
            raise
        finally:
            record["elapsed_seconds"] = round(time.perf_counter() - started, 6)
        return record

    def measure(name: str, command: list[str], timeout: int) -> dict:
        rss_path = artifact_root / f"{name}.rss-kib.txt"
        if linux_time:
            command = [str(SYSTEM_TIME), "-f", "%M", "-o", str(rss_path), "--", *command]
        elif mac_time:
            command = [str(SYSTEM_TIME), "-l", *command]
        record = run(name, command, timeout)
        if mac_time:
            rss_path = artifact_root / record["stderr"]
        peak = read_peak_rss(rss_path, mac_time) if rss_method else None
        record["peak_rss_bytes"] = peak
        record["rss_unavailable_reason"] = None if peak else (
            "time did not report a positive peak RSS" if rss_method else
            "requires Linux or macOS /usr/bin/time"
        )
        return record

    def text(record: dict) -> str:
        return (artifact_root / record["stdout"]).read_text(encoding="utf-8", errors="replace")

    def build(name: str, bench: str, flags: list[str]) -> str:
        record = run(name, [
            *CARGO, "bench", *flags, "--bench", bench, "--no-run", "--message-format=json",
        ], 900)
        return probe_executable(artifact_root / record["stdout"], bench)

    def observe(name: str, command: list[str]) -> dict:
        record = measure(name, command, 600)
        metrics = dict(line.split("=", 1) for line in text(record).splitlines())
        return {
            "command": name, "peak_rss_bytes": record["peak_rss_bytes"],
            **{key: float(value) if key.endswith("_seconds") else int(value)
               for key, value in metrics.items()},
        }

    version = run("rustc", ["rustc", CARGO[1], "--version"], 30)
    report["cohort"]["rustc"] = text(version).strip()
    tools = {name: getattr(arguments, name) for name in COMPARATORS if getattr(arguments, name)}
    report["comparators"] = {
        name: {"path": binary, "sha256": sha256(Path(binary))} for name, binary in tools.items()
    }
    for name, flags in (("assimp", ["version"]), ("gltfpack", ["-v"])):
        if name in tools:
            try:
                version = run(f"{name}-version", [tools[name], *flags], 30)
                report["comparators"][name]["version"] = text(version).strip()
            except (OSError, subprocess.SubprocessError) as error:
                report["comparators"][name]["version_error"] = str(error)

    if "obj" in arguments.formats:
        run("contract", [
            *CARGO, "nextest", "run", *OBJ_FLAGS, "--test", "integration",
            "-E", "test(obj_scale_preserves_shared_positions)",
        ], 900)
        run("criterion", [
            *CARGO, "bench", *OBJ_FLAGS, "--bench", "import_baseline", "--",
            "obj_face_import_scale", "--noplot", "--warm-up-time", "1",
            "--measurement-time", "3", "--sample-size", "20", "--nresamples", "2000",
        ], 900)
        repeated = build("probe-build", "import_scale_probe", OBJ_FLAGS)
        for scale in ("idle", "1", "10", "100", "1000"):
            measure(f"probe-{scale}", [repeated, scale], 180)

    bench = "conditioning_scale_probe"
    serial = build("conditioning-serial-build", bench, [*CARGO_FLAGS, "--features", "export"])
    parallel = build("conditioning-parallel-build", bench,
                     [*CARGO_FLAGS, "--features", "export,parallel"])
    with tempfile.TemporaryDirectory(dir=artifact_root) as storage:
        work = Path(storage)
        output = {mode: work / f"{mode}.glb" for mode in ("serial", "parallel")}
        for triangles in arguments.triangles:
            count = str(triangles)
            tiles = triangles // TRIANGLES_PER_TILE
            for fmt, source in generate(work, triangles, arguments.formats).items():
                prefix = f"{fmt}-{triangles}"
                case = {
                    "format": fmt, "triangles": triangles, "input_bytes": source.stat().st_size,
                    "input_sha256": sha256(source), "modes": {}, "comparisons": {},
                }
                samples = {mode: [] for mode in ALERT_METRICS}
                commands = {
                    "import_only": [serial, count, "1", str(source)],
                    "serial": [serial, count, "1", str(source), str(output["serial"])],
                    "parallel": [parallel, count, str(arguments.threads), str(source),
                                 str(output["parallel"])],
                }
                for repeat in range(arguments.repeats):
                    order = ("serial", "parallel") if repeat % 2 == 0 else ("parallel", "serial")
                    for mode in ("import_only", *order):
                        observation = observe(f"{prefix}-{mode}-{repeat + 1}", commands[mode])
                        if observation["import_meshes"] != (1 if fmt in ("ply", "stl") else tiles):
                            raise RuntimeError(f"{prefix}: unexpected imported mesh count")
                        samples[mode].append(observation)
                    if not filecmp.cmp(output["serial"], output["parallel"], shallow=False):
                        raise RuntimeError(f"{prefix}: serial and parallel GLB bytes differ")
                    filecmp.clear_cache()
                case["modes"] = {mode: summarize(rows) for mode, rows in samples.items()}
                medians = case["modes"]
                case["conditioning_speedup"] = (
                    medians["serial"]["median"]["conditioning_seconds"]
                    / medians["parallel"]["median"]["conditioning_seconds"]
                )
                case["byte_identical"] = True
                case["output_sha256"] = sha256(output["serial"])
                report["cases"].append(case)

                for name, expected_fmt in COMPARATORS.items():
                    if name not in tools or fmt != expected_fmt:
                        continue
                    plain = work / "uncompressed.glb"
                    packed = work / "gltfpack.glb"
                    try:
                        if name == "gltfpack":
                            run(f"{prefix}-uncompressed", [*commands["serial"][:-1],
                                str(plain), "plain"], 600)
                            command = [tools[name], "-i", str(plain), "-o", str(packed), "-c",
                                       "-ce", "ext", "-kn", "-si", "1", "-vpf",
                                       "-vp", "16", "-vn", "16", "-v"]
                        elif name == "assimp":
                            command = [tools[name], "info", str(source), "-r"]
                        else:
                            command = [tools[name], str(source)]
                        rows = []
                        for repeat in range(arguments.repeats):
                            record = measure(f"{prefix}-{name}-{repeat + 1}", command, 600)
                            row = {
                                "command": record["name"], "wall_seconds": record["elapsed_seconds"],
                                "peak_rss_bytes": record["peak_rss_bytes"],
                                **comparison_metrics(name, text(record), triangles, packed),
                            }
                            rows.append(row)
                        comparison = {"status": "completed", **summarize(rows)}
                        if name == "gltfpack":
                            run(f"{prefix}-gltfpack-roundtrip", [serial, count, "1", str(packed)], 600)
                            uncompressed = plain.stat().st_size
                            baozi_bytes = medians["serial"]["median"]["output_bytes"]
                            comparison.update({
                                "uncompressed_bytes": uncompressed,
                                "baozi_meshopt_bytes": baozi_bytes,
                                "baozi_raw_to_compressed": uncompressed / baozi_bytes,
                                "gltfpack_raw_to_compressed":
                                    uncompressed / comparison["median"]["output_bytes"],
                            })
                    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
                        comparison = {"status": "failed", "reason": str(error)}
                        print(f"{prefix} {name} comparison failed: {error}", file=sys.stderr)
                    case["comparisons"][name] = comparison
                source.unlink()


def comparison_metrics(name: str, stdout: str, triangles: int, packed: Path) -> dict:
    if name == "assimp":
        faces = re.search(r"^Faces:\s+(\d+)$", stdout, re.MULTILINE)
        seconds = re.search(r"import took approx\. ([0-9.]+) seconds", stdout)
        if not faces or int(faces[1]) != triangles or not seconds:
            raise RuntimeError("Assimp did not report the expected faces and import time")
        return {"import_seconds": float(seconds[1])}
    if name == "ufbx_oracle":
        data = json.loads(stdout)
        if not isinstance(data, dict):
            raise RuntimeError("ufbx oracle output must be a JSON object")
        tiles = triangles // TRIANGLES_PER_TILE
        for field, expected, number_types in (
            ("draws", tiles, (int,)),
            ("faces", triangles, (int,)),
            ("unit_meters", 1, (int, float)),
        ):
            actual = data.get(field)
            if type(actual) not in number_types or actual != expected:
                raise RuntimeError(f"ufbx oracle expected {field}={expected}, got {actual!r}")
        expected_bounds = (
            0, 0, 0,
            min(tiles, TILE_COLUMNS) * ROW - 1,
            ((tiles - 1) // TILE_COLUMNS + 1) * ROW - 1,
            HEIGHT,
        )
        bounds = data.get("rest")
        tolerance = 1e-5
        if (
            not isinstance(bounds, list)
            or len(bounds) != len(expected_bounds)
            or not all(
                type(actual) in (int, float) and bound - tolerance <= actual <= bound + tolerance
                for actual, bound in zip(bounds, expected_bounds)
            )
        ):
            raise RuntimeError("ufbx oracle did not report the expected rest bounds")
        return {}
    with packed.open("rb") as stream:
        header = stream.read(20)
        document = json.loads(stream.read(int.from_bytes(header[12:16], "little")))
    if "EXT_meshopt_compression" not in document.get("extensionsUsed", []):
        raise RuntimeError("gltfpack output does not use EXT_meshopt_compression")
    return {"output_bytes": packed.stat().st_size}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    default_root = Path("target/scale-artifacts") / datetime.now(timezone.utc).strftime(
        "%Y%m%dT%H%M%S%fZ"
    )
    parser.add_argument(
        "--artifact-root", type=Path, default=default_root,
        help="new output directory, relative to the repository or absolute (default: %(default)s)",
    )
    parser.add_argument(
        "--threads", type=int, default=min(8, os.cpu_count() or 1),
        help="host pool size for the parallel probe (default: %(default)s)",
    )
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--triangles", type=int, nargs="+", default=SCALES)
    parser.add_argument("--formats", nargs="+", choices=WRITERS, default=tuple(WRITERS))
    parser.add_argument(
        "--baseline", type=Path, action="append", default=[],
        help="prior report.json for soft alerts (repeat in newest-first order)",
    )
    parser.add_argument("--assimp", help="optional Assimp CLI")
    parser.add_argument("--ufbx-oracle", help="optional pinned FBX conformance oracle executable")
    parser.add_argument("--gltfpack", help="optional gltfpack executable")
    arguments = parser.parse_args()
    if arguments.threads < 1 or arguments.repeats < 1:
        parser.error("--threads and --repeats must be positive")
    if any(count <= 0 or count % TRIANGLES_PER_TILE for count in arguments.triangles):
        parser.error(f"--triangles must be positive multiples of {TRIANGLES_PER_TILE}")
    if (len(set(arguments.formats)) != len(arguments.formats) or
            len(set(arguments.triangles)) != len(arguments.triangles)):
        parser.error("--formats and --triangles cannot contain duplicates")
    for name in COMPARATORS:
        value = getattr(arguments, name)
        if value:
            binary = shutil.which(value)
            if binary is None:
                parser.error(f"{value} is not an executable")
            setattr(arguments, name, str(Path(binary).resolve()))
    artifact_root = (ROOT / arguments.artifact_root).resolve()
    try:
        artifact_root.mkdir(parents=True, exist_ok=False)
    except OSError as error:
        parser.error(f"cannot create a new artifact directory: {error}")

    report = {
        "schema": PROFILE_SCHEMA,
        "status": "failed",
        "source_revision": os.getenv("GITHUB_SHA"),
        "started_at": datetime.now(timezone.utc).isoformat(),
        "measurement_note": (
            "Only Baozi contract, command success and byte parity are required. Timing, "
            "RSS and optional comparator outcomes are advisory. Import includes native file "
            "I/O; probe phase timings exclude fixture generation and output writes."
        ),
        "rss_tool": None,
        "commands": [],
        "cases": [],
    }
    exit_code = 1
    try:
        collect(artifact_root, arguments, report)
        report["status"] = "completed"
        for path in arguments.baseline or [None]:
            comparison = baseline_alerts(report, path)
            if "baseline" not in report or comparison["status"] == "compared":
                report["baseline"] = comparison
            if comparison["status"] == "compared":
                break
        publish_alerts(report["baseline"])
        exit_code = 0
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        report["error"] = f"{type(error).__name__}: {error}"
        print(f"scale profile failed: {error}", file=sys.stderr)
    except KeyboardInterrupt:
        report["error"] = "interrupted"
        exit_code = 130
    finally:
        report["finished_at"] = datetime.now(timezone.utc).isoformat()
        report_path = artifact_root / "report.json"
        report_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(f"Scale report: {report_path}", flush=True)
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
