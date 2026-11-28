"""Compare lockstep patch releases with their latest published canonical baseline."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import tomllib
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
    with urlopen(request, timeout=15) as response:
        return [json.loads(line) for line in response]


def check_packages(baseline: str, packages: list[dict]) -> None:
    rustdoc_libraries = []
    for package in sorted(packages, key=lambda item: item["name"]):
        if package["publish"] is not None and "crates-io" not in package["publish"]:
            continue
        kinds = {kind for target in package["targets"] for kind in target["kind"]}
        if kinds.isdisjoint({"lib", "proc-macro"}):
            continue
        crate = package["name"]
        published = next(
            (row for row in index_rows(crate) if row["vers"] == baseline and not row["yanked"]),
            None,
        )
        if published is None:
            raise SystemExit(f"canonical lockstep baseline is missing {crate} {baseline}")
        before = {**published.get("features", {}), **published.get("features2", {})}
        after = package["features"]
        for label, difference in (
            ("removed features", before.keys() - after.keys()),
            ("removed default features", set(before.get("default", ())) - set(after.get("default", ()))),
            ("added default features", set(after.get("default", ())) - set(before.get("default", ()))),
        ):
            if difference:
                raise SystemExit(f"{crate}: {label}: {', '.join(sorted(difference))}")
        if "lib" in kinds:
            rustdoc_libraries.append(crate)
        else:
            print(f"{crate}: baseline checked, proc-macro API covered by a consumer test")
    for crate in rustdoc_libraries:
        subprocess.run(
            ["cargo", "semver-checks", "check-release", "--baseline-version", baseline,
             "--package", crate, "--all-features"],
            cwd=ROOT, check=True,
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    options = parser.add_mutually_exclusive_group(required=True)
    options.add_argument("--baseline", action="store_true", help="print workflow baseline output")
    options.add_argument("--check", metavar="VERSION", help="check all published libraries")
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
    check_packages(args.check, metadata["packages"])


if __name__ == "__main__":
    main()
