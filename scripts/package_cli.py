"""Create and verify checksummed native Baozi CLI release archives."""

from __future__ import annotations

import argparse
import hashlib
from pathlib import Path
import subprocess
import tarfile
import tomllib
import zipfile

from check_semver import version_tuple


ROOT = Path(__file__).resolve().parents[1]
TARGETS = ("x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-pc-windows-msvc")


def archive_name(version: str, target: str) -> str:
    extension = "zip" if target.endswith("-windows-msvc") else "tar.gz"
    return f"baozi-{version}-{target}.{extension}"


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def archive(directory: Path, version: str, target: str, binary: Path) -> None:
    reported = subprocess.check_output([str(binary.resolve()), "--version"], text=True).strip()
    if reported != f"baozi {version}":
        raise SystemExit(f"packaged executable reports {reported!r}, expected baozi {version}")
    binary_name = "baozi.exe" if target.endswith("-windows-msvc") else "baozi"
    paths = {
        binary_name: binary,
        "README.md": ROOT / "crates/baozi-cli/README.md",
        "LICENSE-APACHE": ROOT / "LICENSE-APACHE",
        "LICENSE-MIT": ROOT / "LICENSE-MIT",
        "THIRD_PARTY_NOTICES.md": ROOT / "THIRD_PARTY_NOTICES.md",
    }
    name = archive_name(version, target)
    directory.mkdir(parents=True, exist_ok=True)
    output = directory / name
    if name.endswith(".zip"):
        with zipfile.ZipFile(output, "x", compression=zipfile.ZIP_DEFLATED) as compressed:
            for member, source in paths.items():
                compressed.write(source, arcname=member)
    else:
        with tarfile.open(output, "x:gz") as compressed:
            for member, source in paths.items():
                compressed.add(source, arcname=member, recursive=False)
    (directory / f"{name}.sha256").write_text(f"{digest(output)}  {name}\n", encoding="ascii")


def verify(directory: Path, version: str) -> None:
    lines = []
    for target in TARGETS:
        name = archive_name(version, target)
        expected = f"{digest(directory / name)}  {name}\n"
        if (directory / f"{name}.sha256").read_text(encoding="ascii") != expected:
            raise SystemExit(f"checksum mismatch for {name}")
        lines.append(expected)
    (directory / "SHA256SUMS").write_text("".join(lines), encoding="ascii")
    for target in TARGETS:
        (directory / f"{archive_name(version, target)}.sha256").unlink()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", default="", help="release tag to verify against Cargo.toml")
    commands = parser.add_subparsers(dest="action", required=True)
    package = commands.add_parser("archive")
    package.add_argument("directory", type=Path)
    package.add_argument("target", choices=TARGETS)
    package.add_argument("binary", type=Path)
    verify_command = commands.add_parser("verify")
    verify_command.add_argument("directory", type=Path)
    args = parser.parse_args()
    with (ROOT / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["workspace"]["package"]["version"]
    version_tuple(version)
    if args.tag and args.tag != f"v{version}":
        raise SystemExit(f"release tag {args.tag!r} does not match the workspace version {version}")
    if args.action == "archive":
        archive(args.directory, version, args.target, args.binary)
    else:
        verify(args.directory, version)


if __name__ == "__main__":
    main()
