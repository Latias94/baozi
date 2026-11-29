"""Compare lockstep patch releases with their latest published canonical baseline."""

from __future__ import annotations

import argparse
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
from urllib.error import HTTPError
from urllib.request import Request, urlopen


ROOT = Path(__file__).resolve().parents[1]
VERSION = re.compile(r"0\.([1-9][0-9]*)\.(0|[1-9][0-9]*)")


def version_tuple(value: str) -> tuple[int, ...]:
    if not VERSION.fullmatch(value):
        raise ValueError(f"expected a stable lockstep 0.x version, got {value!r}")
    return tuple(map(int, value.split(".")))


def latest_patch_baseline(current: str, rows: list[dict]) -> str | None:
    version = version_tuple(current)
    if version[2] == 0:
        return None
    candidates = [
        row["vers"] for row in rows
        if not row["yanked"]
        and VERSION.fullmatch(row["vers"])
        and version_tuple(row["vers"])[:2] == version[:2]
        and version_tuple(row["vers"]) < version
    ]
    return max(candidates, key=version_tuple, default=None)


def index_rows(crate: str) -> list[dict]:
    request = Request(
        f"https://index.crates.io/{crate[:2]}/{crate[2:4]}/{crate}",
        headers={"User-Agent": "Baozi semver qualification"},
    )
    try:
        with urlopen(request, timeout=15) as response:
            return [json.loads(line) for line in response]
    except HTTPError as error:
        if error.code != 404:
            raise
        error.close()
        return []


def baseline_row(crate: str, baseline: str) -> dict:
    for row in index_rows(crate):
        if row["vers"] == baseline and not row["yanked"]:
            return row
    raise SystemExit(f"canonical lockstep baseline is missing {crate} {baseline}")


def check_features(package: dict, published: dict) -> None:
    crate = package["name"]
    legacy = published.get("features", {})
    extended = published.get("features2", {})
    before = {
        feature: set(legacy.get(feature, ())) | set(extended.get(feature, ()))
        for feature in legacy.keys() | extended.keys()
    }
    after = package["features"]
    removed = before.keys() - after.keys()
    if removed:
        raise SystemExit(f"{crate}: removed features: {', '.join(sorted(removed))}")
    for feature, members in sorted(before.items()):
        removed = members - set(after[feature])
        if removed:
            label = (
                "removed default features" if feature == "default"
                else f"removed members from feature {feature}"
            )
            raise SystemExit(f"{crate}: {label}: {', '.join(sorted(removed))}")
    added = set(after.get("default", ())) - before.get("default", set())
    if added:
        raise SystemExit(f"{crate}: added default features: {', '.join(sorted(added))}")


def check_packages(baseline: str, packages: list[dict]) -> dict[str, dict]:
    publishable = sorted(
        (package for package in packages
         if package["publish"] is None or "crates-io" in package["publish"]),
        key=lambda package: package["name"],
    )
    published = {package["name"]: baseline_row(package["name"], baseline) for package in publishable}
    for package in publishable:
        check_features(package, published[package["name"]])
    for package in publishable:
        if any("lib" in target["kind"] for target in package["targets"]):
            for feature_mode in ("--all-features", "--default-features"):
                subprocess.run(
                    ["cargo", "semver-checks", "check-release", "--baseline-version", baseline,
                     "--package", package["name"], feature_mode],
                    cwd=ROOT, check=True,
                )
    return published


def check_derive_consumer(baseline: str, checksum: str) -> None:
    archive_name = f"baozi-{baseline}"
    request = Request(
        f"https://static.crates.io/crates/baozi/{archive_name}.crate",
        headers={"User-Agent": "Baozi semver qualification"},
    )
    with urlopen(request, timeout=15) as response:
        packed = response.read()
    if sha256(packed).hexdigest() != checksum:
        raise SystemExit(f"{archive_name}.crate: checksum mismatch with the published index")
    example = f"{archive_name}/examples/engine_vertex_layout.rs"
    with tarfile.open(fileobj=BytesIO(packed), mode="r:gz") as archive:
        try:
            member = archive.getmember(example)
        except KeyError:
            raise SystemExit(f"{archive_name}.crate: missing {example}") from None
        if not member.isfile():
            raise SystemExit(f"{archive_name}.crate: {example} is not a regular file")
        with archive.extractfile(member) as source:
            program = source.read()

    with tempfile.TemporaryDirectory(prefix="baozi-semver-derive-") as temporary:
        consumer = Path(temporary)
        (consumer / "src").mkdir()
        (consumer / "src/main.rs").write_bytes(program)
        facade = json.dumps((ROOT / "crates/baozi").as_posix(), ensure_ascii=False)
        (consumer / "Cargo.toml").write_text(
            '[workspace]\n\n[package]\nname = "baozi-baseline-derive-consumer"\n'
            'version = "0.0.0"\nedition = "2024"\n\n'
            f'[dependencies.baozi]\npath = {facade}\ndefault-features = false\n'
            'features = ["eval-derive", "format-obj", "postprocess"]\n',
            encoding="utf-8",
        )
        shutil.copyfile(ROOT / "Cargo.lock", consumer / "Cargo.lock")
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1"], cwd=consumer,
        ))
        resolved = [Path(package["manifest_path"]).resolve()
                    for package in metadata["packages"] if package["name"] == "baozi-eval-derive"]
        if resolved != [(ROOT / "crates/baozi-eval-derive/Cargo.toml").resolve()]:
            raise SystemExit("the baseline example did not resolve the candidate baozi-eval-derive")
        print(f"Checking {archive_name}'s published vertex layout example against the candidate", flush=True)
        subprocess.run(["cargo", "run", "--locked"], cwd=consumer, check=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    options = parser.add_mutually_exclusive_group(required=True)
    options.add_argument("--baseline", action="store_true", help="print workflow baseline output")
    options.add_argument("--check", metavar="VERSION", help="check the complete published patch baseline")
    args = parser.parse_args()
    with (ROOT / "Cargo.toml").open("rb") as stream:
        current = tomllib.load(stream)["workspace"]["package"]["version"]
    version = version_tuple(current)
    if args.baseline:
        if version[2] == 0:
            print("version=")
            return
        baseline = latest_patch_baseline(current, index_rows("baozi"))
        if baseline is None:
            raise SystemExit(f"no unyanked canonical baseline for patch version {current}")
        print(f"version={baseline}")
        return

    baseline = version_tuple(args.check)
    if baseline[:2] != version[:2] or baseline >= version:
        raise SystemExit(f"{args.check} is not a patch baseline for {current}")
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"], cwd=ROOT,
    ))
    published = check_packages(args.check, metadata["packages"])
    check_derive_consumer(args.check, published["baozi"]["cksum"])


if __name__ == "__main__":
    main()
