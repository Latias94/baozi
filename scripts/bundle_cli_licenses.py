"""Collect full license and notice texts for the locked Baozi binaries."""

from __future__ import annotations

import argparse
from collections.abc import Iterable, Iterator
import hashlib
import json
from pathlib import Path
import re
import subprocess


ROOT = Path(__file__).resolve().parents[1]
DEFAULT_CLI_TARGET = "x86_64-unknown-linux-gnu"
LICENSE_NAME = re.compile(r"(?:LICEN[CS]ES?|COPYING|UNLICENSE)(?:[-_. ].*)?", re.I)
NOTICE_NAME = re.compile(
    r"(?:NOTICES?|COPYRIGHT|ATTRIBUTION|THIRD[-_ ]PARTY[-_ ](?:NOTICES?|LICEN[CS]ES?))"
    r"(?:[-_. ].*)?", re.I,
)
SPDX_LICENSE_TEXT = re.compile(r"[\w][\w.+-]*\.txt", re.I)
REQUIRED_NOTICES = {
    "earcut": ("LICENSE-ISC",),
    "encoding_rs": ("LICENSE-WHATWG",),
    "glam": ("ATTRIBUTION.md",),
    "rusty_dds": ("THIRD-PARTY-NOTICES.md",),
    "unicode-ident": ("LICENSE-UNICODE",),
}
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
OBJC_LICENSE_DIR = ROOT / "scripts" / "licenses" / "objc2"
OBJC_REVISIONS = {
    ("block2", "0.6.2"): "b4167b582b2f75f9a1be75495c41b765344fd03c",
    ("dispatch2", "0.3.1"): "8852b424193ca41602281b3d7540d7c8ed51e49a",
    ("objc2", "0.6.5"): "d7d2fa23ceaa5e6096c923b081040e5d81b3b9df",
    ("objc2-encode", "4.1.0"): "8d214f5477365ffcbcbb7de058c86ed9a518efb7",
}
OBJC_NOTICE_SHA256 = "7f976f7e9cb2d87df7230606feb932c3f21ac0e664045a775b600046ff850c54"
OBJC_MIT_REVISION = "757cd841d0293341dbefd9b99d7548dec244ffde"
OBJC_MIT_SHA256 = "e353f37b12aefbb9f9b29490e837cfee05d9bda70804b3562839a3285c1df1e5"
MUSL_COPYRIGHT_PATH = ROOT / "scripts" / "licenses" / "musl" / "COPYRIGHT"
MUSL_COPYRIGHT_SHA256 = "f9bc4423732350eb0b3f7ed7e91d530298476f8fec0c6c427a1c04ade22655af"
DASHU_LICENSE_DIR = ROOT / "scripts" / "licenses" / "dashu"
DASHU_REVISION = "95575b987e3b9c77c250e2f908ee7b100e0d5155"
DASHU_CRATES = {
    ("dashu-base", "0.5.1"),
    ("dashu-int", "0.5.1"),
    ("dashu-ratio", "0.5.1"),
}
DASHU_MIT_SHA256 = "d37bf20752fdde8a74dfeee8cdbedef6b168fede0a4c7a9bd132db191367ef5c"
BCDEC_RS_LICENSE = """MIT License

Copyright (c) 2023 SMG

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"""


def cargo_output(root: Path, *args: str) -> str:
    return subprocess.check_output(["cargo", *args], cwd=root, encoding="utf-8")


def selected_dependencies(
    root: Path, target: str, *, package_name: str = "baozi-cli", cargo_flags: tuple[str, ...] = (),
) -> list[dict]:
    tree = cargo_output(
        root, "tree", "--locked", "--package", package_name, "--target", target,
        "--edges", "normal", "--prefix", "none", "--color", "never", *cargo_flags,
    )
    selected = []
    for line in tree.splitlines():
        match = re.fullmatch(r"([\w-]+) v(\S+)(?: .*)?", line)
        if not match:
            raise ValueError(f"unrecognized Cargo tree entry: {line!r}")
        selected.append(match.groups())
    if not selected or selected[0][0] != package_name:
        raise ValueError(f"Cargo tree did not report {package_name} as its root")

    platform = ("--filter-platform", target) if target != "all" else ()
    metadata = json.loads(cargo_output(
        root, "metadata", "--locked", "--format-version", "1", *platform, *cargo_flags,
    ))
    packages = {}
    for package in metadata["packages"]:
        key = (package["name"], package["version"])
        packages.setdefault(key, []).append(package)
    dependencies = []
    for name, version in sorted(set(selected[1:])):
        matches = packages.get((name, version), [])
        if len(matches) != 1:
            raise ValueError(f"expected one Cargo source for {name} {version}, found {len(matches)}")
        dependencies.append(matches[0])
    return dependencies


def read_notice(root: Path, relative: str) -> str:
    path = (root / relative).resolve()
    if not path.is_relative_to(root):
        raise ValueError(f"notice is outside the package source: {relative}")
    if not path.is_file():
        raise ValueError(f"missing notice: {relative}")
    text = path.read_text(encoding="utf-8")
    if not text.strip():
        raise ValueError(f"empty notice: {relative}")
    return text


def mikktspace_notice(root: Path, relative: str) -> str:
    notice = []
    for line in read_notice(root, relative).splitlines():
        if not line.startswith("//!"):
            break
        notice.append(line.removeprefix("//!").removeprefix(" "))
    text = "\n".join(notice)
    if "Copyright (C) 2011 by Morten S. Mikkelsen" not in text or (
        "3. This notice may not be removed or altered from any source distribution." not in text
    ):
        raise ValueError(f"missing MikkTSpace Zlib notice in {relative}")
    return text


def vendored_objc_text(filename: str, expected_sha256: str) -> str:
    path = OBJC_LICENSE_DIR / filename
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != expected_sha256:
        raise ValueError(f"checksum mismatch for vendored notice {path}")
    return data.decode("utf-8")


def unpackaged_notices(name: str, version: str) -> list[str]:
    mit_fallback = "\nCargo package omits the license files. The MIT terms are reproduced below.\n"
    if (name, version) == ("bcdec_rs", "0.2.1"):
        url = (
            "https://raw.githubusercontent.com/ScanMountGoat/image_dds/"
            "5e1ef829f8c44980e21bdcda2e1ffb574b81b57b/LICENSE"
        )
        return [mit_fallback, notice_section(f"LICENSE ({url})", BCDEC_RS_LICENSE)]

    if (name, version) == ("draco-core", "2.5.1"):
        url = (
            "https://raw.githubusercontent.com/Filyus/draco-rust/"
            "1de4055532db61eacf02c4af771f51a49ed0cc7b/LICENSE"
        )
        return [
            "\nCargo package omits LICENSE. The Apache-2.0 terms for the Rust crate follow.\n",
            notice_section(f"LICENSE ({url})", read_notice(ROOT, "LICENSE-APACHE")),
        ]

    if (name, version) in DASHU_CRATES:
        mit_path = DASHU_LICENSE_DIR / "LICENSE-MIT"
        mit_data = mit_path.read_bytes()
        if hashlib.sha256(mit_data).hexdigest() != DASHU_MIT_SHA256:
            raise ValueError(f"checksum mismatch for vendored notice {mit_path}")
        mit_url = f"https://raw.githubusercontent.com/cmpute/dashu/{DASHU_REVISION}/LICENSE-MIT"
        apache_url = f"https://raw.githubusercontent.com/cmpute/dashu/{DASHU_REVISION}/LICENSE-APACHE"
        return [
            "\nCargo package omits the workspace license files. The MIT and Apache-2.0 terms follow.\n",
            notice_section(f"LICENSE-MIT ({mit_url})", mit_data.decode("utf-8")),
            notice_section(f"LICENSE-APACHE ({apache_url})", read_notice(ROOT, "LICENSE-APACHE")),
        ]

    revision = OBJC_REVISIONS.get((name, version))
    if not revision:
        raise ValueError("no license text found in the packaged Cargo source")
    sections = [mit_fallback]
    for ref, filename, checksum in (
        (revision, "LICENSE.md", OBJC_NOTICE_SHA256),
        (OBJC_MIT_REVISION, "LICENSE.txt", OBJC_MIT_SHA256),
    ):
        url = f"https://raw.githubusercontent.com/madsmtm/objc2/{ref}/{filename}"
        text = vendored_objc_text(filename, checksum)
        sections.append(notice_section(f"{filename} ({url})", text))
    return sections


def package_notices(package: dict) -> str:
    name, version = package["name"], package["version"]
    root = Path(package["manifest_path"]).resolve().parent
    declared = package["license_file"]
    expression = package["license"]
    if not expression and not declared:
        raise ValueError("Cargo declares neither an SPDX expression nor a license-file")
    spdx = re.sub(r"\s*/\s*", " OR ", expression) if expression else "not declared"
    sections = [f"{name} {version}\nSPDX: {spdx}\n"]

    files = {
        path.name for path in root.iterdir() if path.is_file()
        and (LICENSE_NAME.fullmatch(path.name) or NOTICE_NAME.fullmatch(path.name))
    }
    license_directory = root / "LICENSES"
    spdx_texts = {
        path.relative_to(root).as_posix()
        for path in license_directory.iterdir()
        if path.is_file() and SPDX_LICENSE_TEXT.fullmatch(path.name) and path.stem.upper() != "README"
    } if license_directory.is_dir() else set()
    required = REQUIRED_NOTICES.get(name, ())
    has_license = bool(spdx_texts) or any(
        LICENSE_NAME.fullmatch(filename) for filename in files.difference(required)
    )
    files.update(spdx_texts)
    files.update(required)
    if declared:
        relative = Path(declared).as_posix()
        sections.append(f"Cargo license-file: {relative}\n")
        files.add(relative)
        has_license = True
    if (name, version, package["source"]) == ("r-efi", "6.0.0", CRATES_IO):
        # This package puts the full MIT terms and attribution in AUTHORS.
        files.add("AUTHORS")
        has_license = True
    for relative in sorted(files):
        sections.append(notice_section(relative, read_notice(root, relative)))

    if name == "bevy_mikktspace":
        relative = "src/mikktspace.rs"
        sections.append(notice_section(relative, mikktspace_notice(root, relative)))
    if not has_license:
        if package["source"] != CRATES_IO:
            raise ValueError("no license text found in the packaged Cargo source")
        sections.extend(unpackaged_notices(name, version))
    return "".join(sections)


def notice_section(name: str, text: str) -> str:
    return f"\n--- {name} ---\n{text}" + ("" if text.endswith("\n") else "\n")


def dependency_notices(packages: Iterable[dict]) -> Iterator[str]:
    for package in packages:
        try:
            yield package_notices(package)
        except (OSError, ValueError) as error:
            raise ValueError(f"{package['name']} {package['version']}: {error}") from error


def musl_runtime_notice() -> str:
    text = read_notice(MUSL_COPYRIGHT_PATH.parent, MUSL_COPYRIGHT_PATH.name)
    actual = hashlib.sha256(text.encode("utf-8")).hexdigest()
    if actual != MUSL_COPYRIGHT_SHA256:
        raise ValueError(f"unexpected musl COPYRIGHT SHA-256: {actual}")
    return f"musl libc (statically linked runtime)\nSPDX: MIT\n{notice_section('COPYRIGHT', text)}"


def check_musl_runtime_notice(notices: str) -> None:
    if musl_runtime_notice() not in notices:
        raise ValueError("THIRD_PARTY_LICENSES.txt is missing the full pinned musl COPYRIGHT notice")


def cli_license_notices(target: str, root: Path = ROOT) -> str:
    heading = f"Baozi CLI dependency licenses and notices\nTarget: {target}\n"
    sections = [heading, *dependency_notices(selected_dependencies(root, target))]
    if target.endswith("-musl"):
        sections.append(musl_runtime_notice())
    return "\n".join(sections)


def markdown_crate_notices(packages: Iterable[dict]) -> Iterator[str]:
    dependencies = (package for package in packages if package["source"] is not None)
    for entry in dependency_notices(dependencies):
        title, _, terms = entry.partition("\n")
        yield f"## {title}\n\n~~~text\n{terms}~~~\n"


def workbench_license_notices(wasm_dir: Path, three_dir: Path) -> str:
    dependencies = selected_dependencies(wasm_dir, "wasm32-unknown-unknown", package_name="baozi-web-demo")
    three_license = read_notice(three_dir.resolve(), "LICENSE")
    return "\n".join([
        "# Third-Party Notices\n\n"
        "License and notice texts for the Baozi Workbench's locked WASM dependencies and Three.js.\n",
        *markdown_crate_notices(dependencies),
        f"## Three.js\n\n~~~text\n{three_license.rstrip()}\n~~~\n",
    ])


def binding_license_notices(binding: str, root: Path = ROOT) -> str:
    package = f"baozi-{binding}"
    target = "wasm32-unknown-unknown" if binding == "wasm" else "all"
    cargo_flags = ("--features", "extension-module") if binding == "python" else ()
    dependencies = selected_dependencies(
        root / "bindings" / package, target, package_name=package, cargo_flags=cargo_flags,
    )
    scope = f"`{target}`" if binding == "wasm" else "all Cargo targets with `extension-module` enabled"
    return "\n".join([
        "# Third-Party Notices\n\n"
        f"This file includes the license and notice texts of {package}'s locked third-party\n"
        f"normal dependencies for {scope}.\n\n"
        f"Regenerate with `python3.13 scripts/bundle_cli_licenses.py --binding {binding}`.\n",
        *markdown_crate_notices(dependencies),
    ])


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", nargs="?", help="Cargo target triple used to build baozi-cli")
    parser.add_argument("output", nargs="?", type=Path, help="path for the generated license bundle")
    parser.add_argument("--target", dest="check_target", help=f"target to validate (default: {DEFAULT_CLI_TARGET})")
    parser.add_argument("--binding", choices=("wasm", "python"), help="generate a binding's THIRD_PARTY_NOTICES.md")
    parser.add_argument("--check", action="store_true", help="validate the license texts without writing them")
    args = parser.parse_args(argv)
    if args.binding:
        if args.target or args.output or args.check_target:
            parser.error("--binding selects the Cargo target and output path")
        path = ROOT / "bindings" / f"baozi-{args.binding}" / "THIRD_PARTY_NOTICES.md"
        try:
            notices = binding_license_notices(args.binding)
            if args.check:
                if path.read_text(encoding="utf-8") != notices:
                    raise ValueError(f"{path.name} is out of date")
                print(f"Verified baozi-{args.binding} dependency licenses")
            else:
                path.write_text(notices, encoding="utf-8", newline="\n")
        except (OSError, subprocess.CalledProcessError, ValueError) as error:
            raise SystemExit(f"could not bundle baozi-{args.binding} licenses: {error}") from error
        return
    if args.check:
        if args.target or args.output:
            parser.error("use --target TARGET --check to validate a license bundle")
        target = args.check_target or DEFAULT_CLI_TARGET
    else:
        if not args.target or not args.output or args.check_target:
            parser.error("provide the target triple and output path to write a license bundle")
        target = args.target
    try:
        notices = cli_license_notices(target)
        if args.check:
            print(f"Verified Baozi CLI dependency licenses for {target}")
        else:
            args.output.write_text(notices, encoding="utf-8", newline="\n")
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        raise SystemExit(f"could not bundle CLI licenses: {error}") from error


if __name__ == "__main__":
    main()
