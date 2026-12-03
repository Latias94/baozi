"""Check Cargo workspace policy and the checked-in asset manifests."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib

import check_registry_state


ROOT = Path(__file__).resolve().parents[1]
BEVY_INTEGRATION = "integrations/baozi-bevy"
WEB_DEMO = "web/demo/wasm"
WASM_BINDING = "bindings/baozi-wasm"
PYTHON_BINDING = "bindings/baozi-python"
BINDING_BUILD_DIRS = {
    WASM_BINDING: ("dist", "node_modules", "pkg", "target"),
    PYTHON_BINDING: (".mypy_cache", ".pytest_cache", ".venv", "dist", "target"),
}
CHECKSUMS = {
    "crates/baozi-cli/tests/fixtures": (".",),
    "crates/baozi-format-usd": ("src/usdc/fixtures", "tests/fixtures"),
    "fuzz/corpus": (".",),
    "tools/consumers/assets/fixtures": (".",),
    "tools/consumers/collada-conformance/tests/reference": (".",),
    "tools/consumers/fbx-conformance/tests/reference": (".",),
}
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
RUST_TRIVIA = re.compile(
    r'//[^\n]*|/\*|(?<!\w)[bc]?r(?P<hashes>#{0,255})"[\s\S]*?"(?P=hashes)'
    r'|"(?:[^"\\]|\\[\s\S])*"'
    r"|'(?:[^'\\\n]|\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|[^\n]))'"
)
BLOCK_COMMENT = re.compile(r"/\*|\*/")
ATTRIBUTE = re.compile(r"#\s*(?P<inner>!?)\s*\[")
SPACE = re.compile(r"\s*")
LINT = re.compile(r"\s*(forbid|deny|allow)\s*\(([^()]*)\)\s*")
DOC = re.compile(r"\bdoc\s*\(")
TEST_CFG = re.compile(r"(?m)^[ \t]*#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
MODULE = re.compile(r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+(?:r#)?\w+\s*([;{])")
LIBRARY_KINDS = {"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"}
LICENSE_FILE = re.compile(r"(?i)(?:^|[._-])(?:licen[cs]e|copying|unlicense|notice)(?:$|[._-])")
BINDING_NOTICE_FILE = re.compile(
    r"(?i)(?:^|[._ -])(?:licen[cs]es?|copying|unlicense|notices?|copyright|attribution)(?:$|[._ -])"
)
BINDING_NOTICE_NAME = "THIRD_PARTY_NOTICES.md"
# The encoding_rs LICENSE-WHATWG text, excluding surrounding whitespace.
WHATWG_NOTICE_SHA256 = "b1d6d97b0476a82862312e776bd4f2b902fb6c53e46f28166ccd2f63b17d4f8a"
MAX_MODULE_LINES = 750


def manifest(path: Path) -> dict:
    with path.open("rb") as stream:
        return tomllib.load(stream)


def pin_errors(path: str, tables: dict):
    for table in DEPENDENCY_TABLES:
        for name, spec in tables.get(table, {}).items():
            version = spec if isinstance(spec, str) else spec.get("version", "")
            if any(arm.strip().startswith("=") for arm in version.split(",")):
                yield f"{path}: {table}.{name} uses an exact version ({version})"


def rust_code(text: str) -> str:
    """Blank Rust shebang, comments, and literals while preserving offsets and newlines."""
    parts = []
    position = 0
    if text.startswith("\ufeff"):
        parts.append(" ")
        position = 1
    if text.startswith("#!", position) and not ATTRIBUTE.match(text, position):
        line_end = text.find("\n", position)
        if line_end == -1:
            line_end = len(text)
        parts.append(" " * (line_end - position))
        position = line_end
    while match := RUST_TRIVIA.search(text, position):
        start, end = match.span()
        if match[0] == "/*":
            depth = 1
            for delimiter in BLOCK_COMMENT.finditer(text, end):
                depth += 1 if delimiter[0] == "/*" else -1
                if depth == 0:
                    end = delimiter.end()
                    break
            else:
                end = len(text)
        parts.append(text[position:start])
        parts.append(re.sub(r"[^\n]", " ", text[start:end]))
        position = end
    parts.append(text[position:])
    return "".join(parts)


def group_end(code: str, start: int, opening: str, closing: str) -> int:
    depth = 0
    for index in range(start, len(code)):
        if code[index] == opening:
            depth += 1
        elif code[index] == closing:
            depth -= 1
            if depth == 0:
                return index + 1
    return len(code)


def crate_lints(code: str) -> set[tuple[str, str]]:
    lints = set()
    position = 0
    for attr in ATTRIBUTE.finditer(code):
        if attr.start() < position:
            continue
        if not attr["inner"] or code[position:attr.start()].strip():
            break
        position = group_end(code, attr.end() - 1, "[", "]")
        if match := LINT.fullmatch(code[attr.end():position - 1]):
            lints.update((match[1], lint.strip()) for lint in match[2].split(","))
    return lints


def has_hidden_docs(code: str) -> bool:
    for attr in ATTRIBUTE.finditer(code):
        end = group_end(code, attr.end() - 1, "[", "]")
        body = code[attr.end():end - 1]
        for doc in DOC.finditer(body):
            doc_end = group_end(body, doc.end() - 1, "(", ")")
            if re.search(r"\bhidden\b", body[doc.end():doc_end - 1]):
                return True
    return False


def production_lines(code: str) -> int:
    end = len(code)
    for attr in reversed(list(TEST_CFG.finditer(code))):
        start = attr.end()
        while decoration := ATTRIBUTE.match(code, SPACE.match(code, start).end()):
            start = group_end(code, decoration.end() - 1, "[", "]")
        if module := MODULE.match(code, start):
            stop = module.end()
            if module[1] == "{":
                stop = group_end(code, stop - 1, "{", "}")
            if stop <= end and not code[stop:end].strip():
                end = attr.start()
    return len(code[:end].splitlines())


def rust_source_errors(path: str, text: str, crate_root: bool, require_docs: bool):
    code = rust_code(text)
    python_source = path.startswith(f"{PYTHON_BINDING}/")
    if crate_root:
        lints = crate_lints(code)
        if not python_source and ("forbid", "unsafe_code") not in lints:
            yield f"{path}: missing #![forbid(unsafe_code)]"
        if require_docs and (
            (("deny", "missing_docs") not in lints and ("forbid", "missing_docs") not in lints)
            or ("allow", "missing_docs") in lints
        ):
            yield f"{path}: missing #![deny(missing_docs)]"
    if python_source and re.search(r"\bunsafe\b", code):
        yield f"{path}: hand-written unsafe is forbidden in the Python binding"
    if path.startswith("crates/baozi/examples/") and re.search(r"\bbaozi_[a-z0-9_]+\s*::", code):
        yield f"{path}: facade examples must import via `baozi::` rather than internal `baozi_*` crates"
    if has_hidden_docs(code):
        yield f"{path}: hidden public APIs are not allowed"
    length = production_lines(code)
    limit = 550 if path.startswith("crates/baozi-draco/") else MAX_MODULE_LINES
    if length > limit:
        yield f"{path}: {length} production lines exceeds the {limit}-line ceiling"


def cargo_packages(root: Path):
    for file in ("Cargo.toml", "fuzz/Cargo.toml", f"{BEVY_INTEGRATION}/Cargo.toml",
                 f"{WEB_DEMO}/Cargo.toml", f"{WASM_BINDING}/Cargo.toml",
                 f"{PYTHON_BINDING}/Cargo.toml"):
        data = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1",
             "--manifest-path", file],
            cwd=root,
        ))
        yield from data["packages"]


def python_panic_errors(path: str, package: dict):
    profiles = package.get("profile", {})
    if not isinstance(profiles, dict):
        return
    for name, profile in profiles.items():
        if isinstance(profile, dict) and profile.get("panic", "unwind") != "unwind":
            yield f"{path}: profile.{name} must unwind for the Python binding"


def binding_version_errors(directory: Path, member: str, package: dict, version: str):
    mismatch = f"version must match workspace version ({version})"
    if package["package"].get("version") != version:
        yield f"{member}/Cargo.toml: {mismatch}"
    filename = "package.json" if member == WASM_BINDING else "pyproject.toml"
    path = directory / filename
    try:
        if member == WASM_BINDING:
            fields = json.loads(path.read_text(encoding="utf-8"))
        else:
            fields = manifest(path).get("project", {})
    except (OSError, ValueError) as error:
        yield f"{member}/{filename}: {error}"
        return
    if not isinstance(fields, dict) or fields.get("version") != version:
        yield f"{member}/{filename}: {mismatch}"


def package_files(directory: Path, build_dirs: tuple[str, ...]):
    for folder, subdirectories, files in os.walk(directory):
        folder = Path(folder)
        if folder == directory:
            subdirectories[:] = [name for name in subdirectories if name not in build_dirs]
        for name in files:
            path = folder / name
            if path.is_file():
                yield path


def binding_notice_errors(path: Path, root: Path):
    name = path.relative_to(root).as_posix()
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        yield f"{name}: missing third-party notices"
        return
    except (OSError, UnicodeError) as error:
        yield f"{name}: {error}"
        return
    if not text.strip():
        yield f"{name}: third-party notices must be non-empty"
        return
    crate = re.search(r"(?ms)^## encoding_rs \S+\n(.*?)(?=^## |\Z)", text)
    notice = crate and re.search(
        r"(?ms)^--- LICENSE-WHATWG ---\n(.*?)(?=^--- |^~~~$|\Z)", crate[1],
    )
    if not notice or hashlib.sha256(notice[1].strip().encode("utf-8")).hexdigest() != WHATWG_NOTICE_SHA256:
        yield f"{name}: must include the full encoding_rs LICENSE-WHATWG notice"


def license_errors(directory: Path, root: Path, *, build_dirs: tuple[str, ...] = ()):
    member = directory.relative_to(root).as_posix() if directory.is_relative_to(root) else None
    if member in BINDING_BUILD_DIRS:
        yield from binding_notice_errors(directory / BINDING_NOTICE_NAME, root)
        allowed = {"LICENSE-APACHE", "LICENSE-MIT", BINDING_NOTICE_NAME}
        for path in sorted(package_files(directory, build_dirs)):
            relative = path.relative_to(directory)
            if path.suffix.lower() == ".rs" or relative.as_posix() in allowed:
                continue
            if any(BINDING_NOTICE_FILE.search(part) for part in relative.parts):
                yield f"{path.relative_to(root).as_posix()}: unexpected binding license or notice file"
        return

    apache, mit = [
        " ".join((root / name).read_text(encoding="utf-8").split())
        for name in ("LICENSE-APACHE", "LICENSE-MIT")
    ]
    grant = "Permission is hereby granted"
    mit_grant = mit[mit.index(grant):]
    for path in sorted(package_files(directory, build_dirs)):
        if path.suffix.lower() == ".rs":
            continue
        in_licenses = any(part.lower() in ("licenses", "licences")
                          for part in path.relative_to(directory).parts[:-1])
        if not (LICENSE_FILE.search(path.name) or in_licenses):
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeError:
            text = ""
        prefix, grant_start, body = text.partition(grant)
        is_mit = " ".join((grant_start + body).split()) == mit_grant and all(
            line == "MIT License" or line.lower().startswith("copyright ")
            for line in map(str.strip, prefix.splitlines()) if line
        )
        if not is_mit and " ".join(text.split()) != apache:
            base = root if path.is_relative_to(root) else directory.parent
            yield f"{path.relative_to(base).as_posix()}: only MIT or Apache-2.0 license files are allowed"


def check_packages() -> list[str]:
    workspace = manifest(ROOT / "Cargo.toml")["workspace"]
    errors = list(pin_errors("Cargo.toml", workspace))
    licenses = {name: (ROOT / name).read_bytes() for name in ("LICENSE-APACHE", "LICENSE-MIT")}
    for metadata in cargo_packages(ROOT):
        file = Path(metadata["manifest_path"])
        directory = file.parent
        member = directory.relative_to(ROOT).as_posix()
        package = manifest(file)
        name = file.relative_to(ROOT).as_posix()
        publish = metadata["publish"]
        publishable = publish is None or "crates-io" in publish
        binding = member in BINDING_BUILD_DIRS
        build_dirs = BINDING_BUILD_DIRS.get(member, ())
        errors.extend(pin_errors(name, package))
        for target in package.get("target", {}).values():
            errors.extend(pin_errors(name, target))
        if member == PYTHON_BINDING:
            errors.extend(python_panic_errors(name, package))
        if binding:
            errors.extend(binding_version_errors(
                directory, member, package, workspace["package"]["version"],
            ))
        if publishable:
            fields = package["package"]
            if directory.is_relative_to(ROOT / "crates") and fields.get("version") != {"workspace": True}:
                errors.append(f"{name}: publishable package must inherit the workspace version")
            if fields.get("metadata", {}).get("docs", {}).get("rs", {}).get("all-features") is not True:
                errors.append(f"{name}: docs.rs must build with all features")
        if publishable or binding:
            if not (directory / "README.md").is_file():
                errors.append(f"{member}: missing README.md")
            for license_name, expected in licenses.items():
                license_path = directory / license_name
                if not license_path.is_file():
                    errors.append(f"{member}: missing {license_name}")
                elif license_path.read_bytes() != expected:
                    errors.append(f"{member}/{license_name}: must match the workspace license")
            if binding or directory.is_relative_to(ROOT / "crates") or member == BEVY_INTEGRATION:
                license_build_dirs = ("target",) if member == BEVY_INTEGRATION else build_dirs
                errors.extend(license_errors(directory, ROOT, build_dirs=license_build_dirs))
        roots = {}
        for target in metadata["targets"]:
            library = not LIBRARY_KINDS.isdisjoint(target["kind"])
            if library or "bin" in target["kind"]:
                roots[Path(target["src_path"])] = library and (
                    publishable or member in (BEVY_INTEGRATION, WASM_BINDING)
                )
        if member == PYTHON_BINDING:
            sources = {
                source for source in package_files(directory, build_dirs)
                if source.suffix.lower() == ".rs"
            }
        else:
            sources = {
                source for folder in ("src", "examples", "benches", "fuzz_targets")
                for source in (directory / folder).rglob("*.rs")
            }
        for source in sorted(sources | roots.keys()):
            errors.extend(rust_source_errors(
                source.relative_to(ROOT).as_posix(),
                source.read_text(encoding="utf-8"),
                source in roots,
                roots.get(source, False),
            ))
    return errors


def check_checksums(directory: str, subtrees: tuple[str, ...]) -> list[str]:
    root = ROOT / directory
    # Include pending fixtures so manifests can be verified before staging.
    paths = subprocess.check_output(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z", "--",
         *(str(root / subtree) for subtree in subtrees)],
        cwd=ROOT,
    )
    expected = {
        (ROOT / path).relative_to(root).as_posix()
        for path in paths.decode("utf-8").split("\0")
        if path and Path(path).name != "SHA256SUMS"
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


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--placeholder-archive", type=Path, help="verify a locally downloaded placeholder")
    args = parser.parse_args(argv)
    errors = check_packages()
    for directory, subtrees in CHECKSUMS.items():
        errors.extend(check_checksums(directory, subtrees))
    try:
        check_registry_state.check(release=False, placeholder_archive=args.placeholder_archive)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        errors.append(f"registry state (draft): {error}")
    for error in errors:
        print(error)
    if not errors:
        print("Workspace hygiene checks passed")
    return bool(errors)


if __name__ == "__main__":
    raise SystemExit(main())
