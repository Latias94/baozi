"""Check Cargo workspace policy and the checked-in asset manifests."""

from __future__ import annotations

import hashlib
from pathlib import Path
import re
import subprocess
import tomllib


ROOT = Path(__file__).resolve().parents[1]
CHECKSUMS = {
    "crates/baozi-format-usd": ("src/usdc/fixtures", "tests/fixtures"),
    "fuzz/corpus": (".",),
    "tools/consumers/assets/fixtures": (".",),
}
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
FORBID_UNSAFE = re.compile(r"^#!\[\s*forbid\s*\(\s*unsafe_code\s*\)\s*\]", re.M)
HIDDEN_DOCS = re.compile(r"^\s*#\[\s*doc\s*\(\s*hidden\s*\)\s*\]", re.M)
MAX_MODULE_LINES = 750
LARGE_MODULES = {
    "crates/baozi-core/src/math.rs": "primitive math types share a small set of numeric kernels",
    "crates/baozi-core/src/texture.rs": "authoring types and their sampling contracts stay together",
    "crates/baozi-export/src/formats/threemf/appearance.rs": "one indexed property-table writer",
    "crates/baozi-format-gltf/src/accessor.rs": "one stride, sparse, and normalized accessor reader",
    "crates/baozi-format-gltf/src/materials.rs": "typed material projection and its extension tables",
    "crates/baozi-import/src/archive.rs": "one bounded ZIP index and member admission boundary",
    "crates/baozi-postprocess/src/passes/space.rs": "one coordinate conversion across the scene IR",
    "crates/baozi/src/formats/obj/mtl.rs": "one material and map-option grammar",
    "crates/baozi/src/formats/obj/obj.rs": "one OBJ record and draw-batching state machine",
    "crates/baozi/src/formats/ply.rs": "one typed header/body projection across three encodings",
    "tools/consumers/assets/src/comparison.rs": "private cross-importer comparison protocol",
    "tools/consumers/render-wgpu/src/renderer.rs": "private render pass and indexed readback driver",
}


def manifest(path: Path) -> dict:
    with path.open("rb") as stream:
        return tomllib.load(stream)


def pin_errors(path: str, tables: dict):
    for table in DEPENDENCY_TABLES:
        for name, spec in tables.get(table, {}).items():
            version = spec if isinstance(spec, str) else spec.get("version", "")
            if any(arm.strip().startswith("=") for arm in version.split(",")):
                yield f"{path}: {table}.{name} uses an exact version ({version})"


def check_packages() -> list[str]:
    workspace = manifest(ROOT / "Cargo.toml")["workspace"]
    errors = list(pin_errors("Cargo.toml", workspace))
    for member in (*workspace["members"], "fuzz"):
        directory = ROOT / member
        file = directory / "Cargo.toml"
        package = manifest(file)
        name = file.relative_to(ROOT).as_posix()
        errors.extend(pin_errors(name, package))
        for target in package.get("target", {}).values():
            errors.extend(pin_errors(name, target))
        if package["package"].get("publish") not in (False, []):
            if package["package"].get("version") != {"workspace": True}:
                errors.append(f"{name}: publishable package must inherit the workspace version")
            for required in ("LICENSE-APACHE", "LICENSE-MIT", "README.md"):
                if not (directory / required).is_file():
                    errors.append(f"{member}: missing {required}")
        for entry in ("lib.rs", "main.rs"):
            source = directory / "src" / entry
            if source.is_file() and not FORBID_UNSAFE.search(source.read_text(encoding="utf-8")):
                errors.append(f"{member}/src/{entry}: missing #![forbid(unsafe_code)]")
        for source in sorted((directory / "src").rglob("*.rs")):
            text = source.read_text(encoding="utf-8")
            path = source.relative_to(ROOT).as_posix()
            if HIDDEN_DOCS.search(text):
                errors.append(f"{path}: hidden public APIs are not allowed")
            length = len(text.splitlines())
            if length > MAX_MODULE_LINES and path not in LARGE_MODULES:
                errors.append(f"{path}: {length} lines, split the module or document its boundary")
    return errors


def check_checksums(directory: str, subtrees: tuple[str, ...]) -> list[str]:
    root = ROOT / directory
    tracked = subprocess.check_output(
        ["git", "ls-files", "-z", "--", *(str(root / subtree) for subtree in subtrees)],
        cwd=ROOT,
    )
    expected = {
        (ROOT / path).relative_to(root).as_posix()
        for path in tracked.decode("utf-8").split("\0")
        if path and Path(path).name != "SHA256SUMS"
        and path != "crates/baozi-format-usd/src/usdc/fixtures/.gitattributes"
    }
    hashes = {}
    errors = []
    for line in (root / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        match = re.fullmatch(r"([a-f0-9]{64})  (.+)", line)
        if match is None:
            errors.append(f"{directory}/SHA256SUMS: invalid entry {line!r}")
            continue
        digest, name = match.groups()
        if name in hashes:
            errors.append(f"{directory}/SHA256SUMS: duplicate entry {name}")
        hashes[name] = digest
    errors.extend(f"{directory}/SHA256SUMS: missing {name}" for name in sorted(expected - hashes.keys()))
    errors.extend(f"{directory}/SHA256SUMS: untracked {name}" for name in sorted(hashes.keys() - expected))
    for name in sorted(expected & hashes.keys()):
        try:
            with (root / name).open("rb") as stream:
                digest = hashlib.file_digest(stream, "sha256").hexdigest()
        except OSError as error:
            errors.append(f"{directory}/{name}: {error}")
            continue
        if digest != hashes[name]:
            errors.append(f"{directory}/{name}: SHA-256 mismatch")
    return errors


def main() -> int:
    errors = check_packages()
    for directory, subtrees in CHECKSUMS.items():
        errors.extend(check_checksums(directory, subtrees))
    for error in errors:
        print(error)
    if not errors:
        print("Workspace hygiene checks passed")
    return bool(errors)


if __name__ == "__main__":
    raise SystemExit(main())
