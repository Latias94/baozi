"""Collect full license and notice texts for the locked native Baozi CLI build."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess


ROOT = Path(__file__).resolve().parents[1]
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
ZUNE_REVISIONS = {
    ("zune-core", "0.4.12"): "f8fbb123d5ed04441e8324a555bfcda0cb1bd28f",
    ("zune-jpeg", "0.4.21"): "fa2c767a01d7d9373911d0bf63e0588553d67e0e",
}
ZUNE_NOTICE = """Copyright (c) zune-image developers

Licensed under the Apache License, Version 2.0
<LICENSE-APACHE or
http://www.apache.org/licenses/LICENSE-2.0> or the MIT
license <LICENSE-MIT or http://opensource.org/licenses/MIT>,
at your option. All files in the project carrying such
notice may not be copied, modified, or distributed except
according to those terms
"""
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


def selected_dependencies(root: Path, target: str) -> list[dict]:
    tree = cargo_output(
        root, "tree", "--locked", "--package", "baozi-cli", "--target", target,
        "--edges", "normal", "--prefix", "none", "--color", "never",
    )
    selected = []
    for line in tree.splitlines():
        match = re.fullmatch(r"([\w-]+) v(\S+)(?: .*)?", line)
        if not match:
            raise ValueError(f"unrecognized Cargo tree entry: {line!r}")
        selected.append(match.groups())
    if not selected or selected[0][0] != "baozi-cli":
        raise ValueError("Cargo tree did not report baozi-cli as its root")

    metadata = json.loads(cargo_output(
        root, "metadata", "--locked", "--format-version", "1", "--filter-platform", target,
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

    revision = ZUNE_REVISIONS.get((name, version))
    if revision:
        url = f"https://raw.githubusercontent.com/etemesi254/zune-image/{revision}/LICENSE.md"
        return [
            "\nCargo package omits the license files. The Apache-2.0 terms are reproduced below.\n",
            notice_section(f"LICENSE.md ({url})", ZUNE_NOTICE),
            notice_section("LICENSE-APACHE", read_notice(ROOT, "LICENSE-APACHE")),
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


def cli_license_notices(target: str, root: Path = ROOT) -> str:
    sections = [f"Baozi CLI dependency licenses and notices\nTarget: {target}\n"]
    for package in selected_dependencies(root, target):
        try:
            sections.append(package_notices(package))
        except (OSError, ValueError) as error:
            raise ValueError(f"{package['name']} {package['version']}: {error}") from error
    return "\n".join(sections)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", help="Cargo target triple used to build baozi-cli")
    parser.add_argument("output", type=Path, help="path for the generated license bundle")
    args = parser.parse_args()
    try:
        args.output.write_text(cli_license_notices(args.target), encoding="utf-8", newline="\n")
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        raise SystemExit(f"could not bundle CLI licenses: {error}") from error


if __name__ == "__main__":
    main()
