"""Single-source-of-truth SemVer version projection and verification for Baozi."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

from check_registry_state import PUBLISH_ORDER


ROOT = Path(__file__).resolve().parents[1]
PUBLISHABLE_CRATES = frozenset((*PUBLISH_ORDER, "baozi-bevy"))
CARGO_MANIFESTS = (
    "Cargo.toml",
    "integrations/baozi-bevy/Cargo.toml",
    "bindings/baozi-python/Cargo.toml",
    "bindings/baozi-wasm/Cargo.toml",
    "web/demo/wasm/Cargo.toml",
    "fuzz/Cargo.toml",
)
PACKAGE_JSON_FILES = (
    "bindings/baozi-wasm/package.json",
    "web/demo/app/package.json",
)
PACKAGE_LOCK_FILES = (
    "bindings/baozi-wasm/package-lock.json",
    "web/demo/app/package-lock.json",
)
PYPROJECT_FILE = "bindings/baozi-python/pyproject.toml"
REGISTRY_STATE_FILE = "docs/release/registry-state.toml"
SITE_INDEX_FILE = "web/site/index.html"

SEMVER_RE = re.compile(
    r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
    r"(?:-(alpha|beta|rc)\.(0|[1-9][0-9]*))?$"
)
INTERNAL_DEP_RE = re.compile(
    r'(?m)^(?P<prefix>(?P<crate>baozi(?:-[a-z0-9-]+)?)\s*=\s*\{[^}\n]*\bversion\s*=\s*")(?P<ver>[^"]+)(?P<suffix>")'
)
SITE_PILL_RE = re.compile(r'(<span class="version-pill">v)([^<]+)(</span>)')


def canonical_version(raw: str, *, allow_v_prefix: bool = False) -> str:
    value = raw.strip()
    if allow_v_prefix and value.startswith("v"):
        value = value[1:]
    if not SEMVER_RE.fullmatch(value):
        raise ValueError(
            f"invalid release version {raw!r}: expected X.Y.Z or X.Y.Z-(alpha|beta|rc).N"
        )
    return value


def workspace_version(root: Path = ROOT) -> str:
    data = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    return canonical_version(data["workspace"]["package"]["version"])


def _check_toml_internal_deps(path: Path, expected: str, errors: list[str]) -> None:
    text = path.read_text(encoding="utf-8")
    rel = path.relative_to(ROOT).as_posix() if path.is_relative_to(ROOT) else str(path)
    for match in INTERNAL_DEP_RE.finditer(text):
        if match.group("crate") not in PUBLISHABLE_CRATES:
            continue
        found = match.group("ver")
        if found != expected:
            errors.append(
                f"{rel}: internal dependency {match.group('crate')} version {found!r} != {expected!r}"
            )


def _rewrite_toml_internal_deps(text: str, target: str) -> str:
    def replace(match: re.Match[str]) -> str:
        if match.group("crate") not in PUBLISHABLE_CRATES:
            return match.group(0)
        return f"{match.group('prefix')}{target}{match.group('suffix')}"

    return INTERNAL_DEP_RE.sub(replace, text)


def check_versions(expected: str, *, root: Path = ROOT, check_locks: bool = False) -> list[str]:
    expected = canonical_version(expected)
    errors: list[str] = []

    root_cargo = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    ws_ver = root_cargo["workspace"]["package"]["version"]
    if ws_ver != expected:
        errors.append(f"Cargo.toml: [workspace.package].version {ws_ver!r} != {expected!r}")
    _check_toml_internal_deps(root / "Cargo.toml", expected, errors)

    for rel in (
        "integrations/baozi-bevy/Cargo.toml",
        "bindings/baozi-python/Cargo.toml",
        "bindings/baozi-wasm/Cargo.toml",
        "web/demo/wasm/Cargo.toml",
    ):
        path = root / rel
        pkg_ver = tomllib.loads(path.read_text(encoding="utf-8"))["package"]["version"]
        if pkg_ver != expected:
            errors.append(f"{rel}: [package].version {pkg_ver!r} != {expected!r}")
        _check_toml_internal_deps(path, expected, errors)

    _check_toml_internal_deps(root / "fuzz/Cargo.toml", expected, errors)

    pyproject = tomllib.loads((root / PYPROJECT_FILE).read_text(encoding="utf-8"))
    py_ver = pyproject["project"]["version"]
    if py_ver != expected:
        errors.append(f"{PYPROJECT_FILE}: [project].version {py_ver!r} != {expected!r}")

    for rel in PACKAGE_JSON_FILES:
        data = json.loads((root / rel).read_text(encoding="utf-8"))
        if data.get("version") != expected:
            errors.append(f"{rel}: version {data.get('version')!r} != {expected!r}")

    for rel in PACKAGE_LOCK_FILES:
        data = json.loads((root / rel).read_text(encoding="utf-8"))
        if data.get("version") != expected:
            errors.append(f"{rel}: top-level version {data.get('version')!r} != {expected!r}")
        root_pkg = data.get("packages", {}).get("", {})
        if root_pkg.get("version") != expected:
            errors.append(f"{rel}: packages[''].version {root_pkg.get('version')!r} != {expected!r}")

    registry = tomllib.loads((root / REGISTRY_STATE_FILE).read_text(encoding="utf-8"))
    if registry.get("version") != expected:
        errors.append(f"{REGISTRY_STATE_FILE}: version {registry.get('version')!r} != {expected!r}")
    if registry.get("tag") != f"v{expected}":
        errors.append(f"{REGISTRY_STATE_FILE}: tag {registry.get('tag')!r} != 'v{expected}'")

    site_text = (root / SITE_INDEX_FILE).read_text(encoding="utf-8")
    pill = SITE_PILL_RE.search(site_text)
    if not pill:
        errors.append(f"{SITE_INDEX_FILE}: missing version-pill span")
    elif pill.group(2) != expected:
        errors.append(f"{SITE_INDEX_FILE}: version-pill v{pill.group(2)} != v{expected}")

    if check_locks:
        standalone_pkgs = {
            "integrations/baozi-bevy/Cargo.toml": "baozi-bevy",
            "bindings/baozi-python/Cargo.toml": "baozi-python",
            "bindings/baozi-wasm/Cargo.toml": "baozi-wasm",
            "web/demo/wasm/Cargo.toml": "baozi-web-demo",
        }
        for rel in CARGO_MANIFESTS:
            lock_path = (root / rel).with_name("Cargo.lock")
            lock_rel = lock_path.relative_to(root).as_posix()
            if not lock_path.is_file():
                errors.append(f"{lock_rel}: missing Cargo.lock")
                continue
            lock_data = tomllib.loads(lock_path.read_text(encoding="utf-8"))
            checked = 0
            standalone_name = standalone_pkgs.get(rel)
            standalone_seen = False
            for pkg in lock_data.get("package", []):
                if "source" in pkg:
                    continue
                name = pkg.get("name", "")
                ver = pkg.get("version")
                if name in PUBLISHABLE_CRATES or name == standalone_name:
                    checked += 1
                    if name == standalone_name:
                        standalone_seen = True
                    if ver != expected:
                        errors.append(f"{lock_rel}: package {name} version {ver!r} != {expected!r}")
            if checked == 0:
                errors.append(f"{lock_rel}: no local Baozi packages found in lockfile")
            if standalone_name and not standalone_seen:
                errors.append(f"{lock_rel}: missing local package {standalone_name}")

    return errors


def _replace_once(path: Path, pattern: str, replacement: str) -> None:
    text = path.read_text(encoding="utf-8")
    updated, count = re.subn(pattern, replacement, text, count=1, flags=re.MULTILINE)
    if count != 1:
        raise ValueError(f"{path}: expected 1 match for {pattern!r}, found {count}")
    path.write_text(updated, encoding="utf-8", newline="\n")


def set_versions(target: str, *, root: Path = ROOT, update_locks: bool = True) -> None:
    target = canonical_version(target)

    # 1. Root Cargo.toml
    root_cargo = root / "Cargo.toml"
    _replace_once(
        root_cargo,
        r'^(\[workspace\.package\]\nversion\s*=\s*")([^"]+)(")',
        rf"\g<1>{target}\g<3>",
    )
    text = root_cargo.read_text(encoding="utf-8")
    root_cargo.write_text(_rewrite_toml_internal_deps(text, target), encoding="utf-8", newline="\n")

    # 2. Standalone Cargo manifests
    for rel in (
        "integrations/baozi-bevy/Cargo.toml",
        "bindings/baozi-python/Cargo.toml",
        "bindings/baozi-wasm/Cargo.toml",
        "web/demo/wasm/Cargo.toml",
    ):
        path = root / rel
        _replace_once(
            path,
            r'^(\[package\]\nname\s*=\s*"[^"]+"\nversion\s*=\s*")([^"]+)(")',
            rf"\g<1>{target}\g<3>",
        )
        updated = _rewrite_toml_internal_deps(path.read_text(encoding="utf-8"), target)
        path.write_text(updated, encoding="utf-8", newline="\n")

    fuzz_cargo = root / "fuzz/Cargo.toml"
    fuzz_cargo.write_text(
        _rewrite_toml_internal_deps(fuzz_cargo.read_text(encoding="utf-8"), target),
        encoding="utf-8",
        newline="\n",
    )

    # 3. pyproject.toml
    _replace_once(
        root / PYPROJECT_FILE,
        r'^(\[project\]\nname\s*=\s*"baozi3d"\nversion\s*=\s*")([^"]+)(")',
        rf"\g<1>{target}\g<3>",
    )

    # 4. package.json & package-lock.json
    for rel in PACKAGE_JSON_FILES:
        path = root / rel
        _replace_once(path, r'^(\s*"version":\s*")([^"]+)(")', rf"\g<1>{target}\g<3>")
    for rel in PACKAGE_LOCK_FILES:
        path = root / rel
        data = json.loads(path.read_text(encoding="utf-8"))
        data["version"] = target
        if "" in data.get("packages", {}):
            data["packages"][""]["version"] = target
        path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8", newline="\n")

    # 5. registry-state.toml & web/site/index.html
    reg = root / REGISTRY_STATE_FILE
    _replace_once(reg, r'^(version\s*=\s*")([^"]+)(")', rf"\g<1>{target}\g<3>")
    _replace_once(reg, r'^(tag\s*=\s*"v)([^"]+)(")', rf"\g<1>{target}\g<3>")

    site = root / SITE_INDEX_FILE
    site_text = site.read_text(encoding="utf-8")
    new_site, count = SITE_PILL_RE.subn(rf"\g<1>{target}\g<3>", site_text, count=1)
    if count != 1:
        raise ValueError(f"{SITE_INDEX_FILE}: expected 1 version-pill span, found {count}")
    site.write_text(new_site, encoding="utf-8", newline="\n")

    if update_locks:
        for rel in CARGO_MANIFESTS:
            subprocess.run(
                ["cargo", "update", "--workspace", "--offline", "--manifest-path", rel],
                cwd=root,
                check=True,
            )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    p_canon = sub.add_parser("canonical", help="Validate and print canonical SemVer")
    p_canon.add_argument("--version", required=True)
    p_canon.add_argument("--allow-v-prefix", action="store_true")

    p_check = sub.add_parser("check", help="Verify all version declarations match")
    p_check.add_argument("--version", default="", help="Expected version (defaults to Cargo.toml)")
    p_check.add_argument("--check-locks", action="store_true", help="Verify all 6 Cargo.lock files")

    p_set = sub.add_parser("set", help="Project a new version across all manifests and lockfiles")
    p_set.add_argument("--version", required=True)
    p_set.add_argument("--no-locks", action="store_true", help="Skip cargo update --workspace")

    args = parser.parse_args(argv)
    try:
        if args.command == "canonical":
            print(canonical_version(args.version, allow_v_prefix=args.allow_v_prefix))
            return 0
        if args.command == "check":
            expected = (
                canonical_version(args.version, allow_v_prefix=True)
                if args.version
                else workspace_version()
            )
            errors = check_versions(expected, check_locks=args.check_locks)
            if errors:
                for error in errors:
                    print(error, file=sys.stderr)
                return 1
            print(f"Verified all Baozi release versions match {expected}")
            return 0
        if args.command == "set":
            target = canonical_version(args.version, allow_v_prefix=False)
            set_versions(target, update_locks=not args.no_locks)
            errors = check_versions(target, check_locks=not args.no_locks)
            if errors:
                for error in errors:
                    print(error, file=sys.stderr)
                return 1
            print(f"Projected Baozi version {target} across all manifests and lockfiles")
            return 0
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"release_version: {error}", file=sys.stderr)
        return 1
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
