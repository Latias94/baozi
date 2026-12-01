"""Check Cargo workspace policy and the checked-in asset manifests."""

from __future__ import annotations

import argparse
import hashlib
import json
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
    python_source = path.startswith(f"{PYTHON_BINDING}/src/")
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
    for name, profile in package.get("profile", {}).items():
        if profile.get("panic") == "abort":
            yield f"{path}: profile.{name} must unwind for the Python binding"


def license_errors(directory: Path, root: Path):
    apache, mit = [
        " ".join((root / name).read_text(encoding="utf-8").split())
        for name in ("LICENSE-APACHE", "LICENSE-MIT")
    ]
    grant = "Permission is hereby granted"
    mit_grant = mit[mit.index(grant):]
    for path in sorted(directory.rglob("*")):
        if not path.is_file() or path.suffix.lower() == ".rs":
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
        errors.extend(pin_errors(name, package))
        for target in package.get("target", {}).values():
            errors.extend(pin_errors(name, target))
        if member == PYTHON_BINDING:
            errors.extend(python_panic_errors(name, package))
        if publishable:
            fields = package["package"]
            if fields.get("version") != {"workspace": True}:
                errors.append(f"{name}: publishable package must inherit the workspace version")
            if fields.get("metadata", {}).get("docs", {}).get("rs", {}).get("all-features") is not True:
                errors.append(f"{name}: docs.rs must build with all features")
            if not (directory / "README.md").is_file():
                errors.append(f"{member}: missing README.md")
            for license_name, expected in licenses.items():
                license_path = directory / license_name
                if not license_path.is_file():
                    errors.append(f"{member}: missing {license_name}")
                elif license_path.read_bytes() != expected:
                    errors.append(f"{member}/{license_name}: must match the workspace license")
            if directory.is_relative_to(ROOT / "crates"):
                errors.extend(license_errors(directory, ROOT))
        roots = {}
        for target in metadata["targets"]:
            library = not LIBRARY_KINDS.isdisjoint(target["kind"])
            if library or "bin" in target["kind"]:
                roots[Path(target["src_path"])] = library and (
                    publishable or member in (BEVY_INTEGRATION, WASM_BINDING)
                )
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
    tracked = subprocess.check_output(
        ["git", "ls-files", "-z", "--", *(str(root / subtree) for subtree in subtrees)],
        cwd=ROOT,
    )
    expected = {
        (ROOT / path).relative_to(root).as_posix()
        for path in tracked.decode("utf-8").split("\0")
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
