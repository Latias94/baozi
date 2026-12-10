"""Independent public registry readback verifier for Baozi releases."""

from __future__ import annotations

import argparse
import json
import sys
import time
import urllib.error
import urllib.request

from check_registry_state import PUBLISH_ORDER
from release_version import canonical_version


USER_AGENT = "baozi-release-readback (https://github.com/Latias94/baozi)"


def _get_json(url: str) -> dict | None:
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=20) as response:
            return json.loads(response.read().decode("utf-8"))
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise


def _sparse_index_prefix(crate: str) -> str:
    lower = crate.lower()
    if len(lower) == 1:
        return "1"
    if len(lower) == 2:
        return "2"
    if len(lower) == 3:
        return f"3/{lower[0]}"
    return f"{lower[:2]}/{lower[2:4]}"


def _crate_in_sparse_index(crate: str, version: str) -> bool:
    url = f"https://index.crates.io/{_sparse_index_prefix(crate)}/{crate.lower()}"
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=20) as response:
            for line in response:
                row = json.loads(line.decode("utf-8"))
                if row.get("vers") == version and not row.get("yanked", False):
                    return True
            return False
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return False
        raise


def check_crates(
    version: str,
    *,
    crates: tuple[str, ...],
    confirmed: set[str] | None = None,
) -> tuple[bool, str]:
    missing: list[str] = []
    for crate in crates:
        if confirmed is not None and crate in confirmed:
            continue
        # Probe Fastly sparse index CDN first so we avoid unnecessary crates.io API calls
        # before the crate is even indexed.
        if not _crate_in_sparse_index(crate, version):
            missing.append(crate)
            continue
        data = _get_json(f"https://crates.io/api/v1/crates/{crate}/{version}")
        api_ok = bool(
            data
            and data.get("version", {}).get("num") == version
            and not data.get("version", {}).get("yanked", False)
        )
        if not api_ok:
            missing.append(crate)
            continue
        if confirmed is not None:
            confirmed.add(crate)
    if missing:
        preview = ", ".join(missing[:5])
        suffix = f" (+{len(missing) - 5} more)" if len(missing) > 5 else ""
        return False, f"crates.io pending ({len(missing)}/{len(crates)}): {preview}{suffix}"
    return True, f"crates.io ready ({len(crates)}/{len(crates)} crates at {version})"


def check_pypi(version: str, *, min_files: int = 5) -> tuple[bool, str]:
    data = _get_json(f"https://pypi.org/pypi/baozi3d/{version}/json")
    if not data:
        return False, f"PyPI baozi3d {version} not yet published (404)"
    files = data.get("urls", [])
    if len(files) < min_files:
        return False, f"PyPI baozi3d {version} has {len(files)}/{min_files} files"
    return True, f"PyPI baozi3d {version} ready ({len(files)} files)"


def check_npm(version: str) -> tuple[bool, str]:
    data = _get_json(f"https://registry.npmjs.org/@baozi3d%2Fwasm/{version}")
    if not data or data.get("version") != version:
        return False, f"npm @baozi3d/wasm {version} not yet published"
    return True, f"npm @baozi3d/wasm {version} ready"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--crates", action="store_true", help="Verify all 25 crates on crates.io")
    parser.add_argument("--pypi", action="store_true", help="Verify baozi3d on PyPI")
    parser.add_argument("--npm", action="store_true", help="Verify @baozi3d/wasm on npm")
    parser.add_argument("--pypi-min-files", type=int, default=5)
    parser.add_argument("--timeout", type=int, default=2400)
    parser.add_argument("--interval", type=int, default=20)
    args = parser.parse_args(argv)

    version = canonical_version(args.version, allow_v_prefix=True)
    checks = []
    confirmed_crates: set[str] = set()
    if args.crates:
        all_crates = (*PUBLISH_ORDER, "baozi-bevy")
        checks.append(
            (
                "crates.io",
                lambda: check_crates(version, crates=all_crates, confirmed=confirmed_crates),
            )
        )
    if args.pypi:
        checks.append(("PyPI", lambda: check_pypi(version, min_files=args.pypi_min_files)))
    if args.npm:
        checks.append(("npm", lambda: check_npm(version)))
    if not checks:
        print("wait_registry_readback: select at least one of --crates, --pypi, --npm", file=sys.stderr)
        return 2

    deadline = time.monotonic() + max(1, args.timeout)
    while True:
        all_ok = True
        statuses: list[str] = []
        for label, probe in checks:
            try:
                ok, detail = probe()
            except Exception as error:
                ok, detail = False, f"{label} transient error: {error}"
            statuses.append(detail)
            if not ok:
                all_ok = False
        print(" | ".join(statuses), flush=True)
        if all_ok:
            print(f"All selected public registries confirmed for {version}")
            return 0
        if time.monotonic() >= deadline:
            print(f"Timed out waiting for public registry readback of {version}", file=sys.stderr)
            return 1
        time.sleep(max(1, args.interval))


if __name__ == "__main__":
    raise SystemExit(main())
