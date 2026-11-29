"""Create and verify checksummed native Baozi CLI release archives."""

from __future__ import annotations

import argparse
import gzip
import hashlib
from io import BytesIO
from pathlib import Path
import stat
import subprocess
import tarfile
import tomllib
import zipfile
import zlib

from bundle_cli_licenses import cli_license_notices
from check_semver import version_tuple


ROOT = Path(__file__).resolve().parents[1]
TARGETS = ("x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-pc-windows-msvc")
TEXT_FILES = {
    "README.md": ROOT / "crates/baozi-cli/README.md",
    "LICENSE-APACHE": ROOT / "LICENSE-APACHE",
    "LICENSE-MIT": ROOT / "LICENSE-MIT",
    "THIRD_PARTY_NOTICES.md": ROOT / "THIRD_PARTY_NOTICES.md",
}
LICENSE_BUNDLE = "THIRD_PARTY_LICENSES.txt"


def wrapper_name(version: str, target: str) -> str:
    return f"baozi-{version}-{target}"


def archive_name(version: str, target: str) -> str:
    extension = "zip" if target.endswith("-windows-msvc") else "tar.gz"
    return f"{wrapper_name(version, target)}.{extension}"


def executable_name(target: str) -> str:
    return "baozi.exe" if target.endswith("-windows-msvc") else "baozi"


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def archive(directory: Path, version: str, target: str, binary: Path) -> None:
    reported = subprocess.check_output([str(binary.resolve()), "--version"], text=True).strip()
    if reported != f"baozi {version}":
        raise SystemExit(f"packaged executable reports {reported!r}, expected baozi {version}")
    try:
        notices = cli_license_notices(target).encode("utf-8")
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        raise SystemExit(f"could not bundle CLI licenses for {target}: {error}") from error
    binary_name = executable_name(target)
    files = {
        binary_name: binary.read_bytes(),
        **{name: path.read_bytes() for name, path in TEXT_FILES.items()},
        LICENSE_BUNDLE: notices,
    }
    wrapper = wrapper_name(version, target)
    name = archive_name(version, target)
    directory.mkdir(parents=True, exist_ok=True)
    output = directory / name
    if name.endswith(".zip"):
        with zipfile.ZipFile(output, "x") as packed:
            entry = zipfile.ZipInfo(wrapper + "/")
            entry.create_system = 3
            entry.external_attr = ((stat.S_IFDIR | 0o755) << 16) | 0x10
            packed.writestr(entry, b"")
            for member, data in files.items():
                entry = zipfile.ZipInfo(f"{wrapper}/{member}")
                entry.create_system = 3
                permissions = 0o755 if member == binary_name else 0o644
                entry.external_attr = (stat.S_IFREG | permissions) << 16
                packed.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    else:
        with (
            output.open("xb") as stream,
            gzip.GzipFile(filename="", mode="wb", fileobj=stream, mtime=0) as compressed,
            tarfile.open(fileobj=compressed, mode="w", format=tarfile.USTAR_FORMAT) as packed,
        ):
            entry = tarfile.TarInfo(wrapper)
            entry.type = tarfile.DIRTYPE
            entry.mode = 0o755
            packed.addfile(entry)
            for member, data in files.items():
                entry = tarfile.TarInfo(f"{wrapper}/{member}")
                entry.mode = 0o755 if member == binary_name else 0o644
                entry.size = len(data)
                packed.addfile(entry, BytesIO(data))
    (directory / f"{name}.sha256").write_text(
        f"{digest(output)}  {name}\n", encoding="ascii", newline="\n",
    )


def check_members(path: Path, version: str, target: str) -> None:
    wrapper = wrapper_name(version, target)
    expected = {wrapper + "/"} | {
        f"{wrapper}/{name}" for name in (*TEXT_FILES, LICENSE_BUNDLE, executable_name(target))
    }
    names = []
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as packed:
            for member in packed.infolist():
                name = member.orig_filename
                kind = stat.S_IFMT(member.external_attr >> 16) if member.create_system == 3 else 0
                if member.is_dir():
                    valid = member.file_size == 0 and kind in (0, stat.S_IFDIR)
                else:
                    valid = member.file_size > 0 and kind in (0, stat.S_IFREG)
                if not valid:
                    raise ValueError(f"invalid file or directory: {name!r}")
                names.append(name)
            damaged = packed.testzip()
            if damaged:
                raise ValueError(f"cannot read {damaged!r}")
    else:
        binary_member = f"{wrapper}/{executable_name(target)}"
        with gzip.open(path, "rb") as stream, tarfile.open(fileobj=stream, mode="r|") as packed:
            for member in packed:
                if member.isdir():
                    names.append(member.name + "/")
                elif member.isfile() and member.size > 0:
                    if member.name == binary_member and (member.mode & 0o111) == 0:
                        raise ValueError(f"packaged executable is not marked executable: {member.name!r}")
                    names.append(member.name)
                else:
                    raise ValueError(f"invalid file or directory: {member.name!r}")
            while stream.read(64 * 1024):
                pass
    if sorted(names) != sorted(expected):
        raise ValueError(f"expected members {sorted(expected)!r}, found {sorted(names)!r}")


def verify(directory: Path, version: str) -> None:
    lines = []
    sidecars = []
    for target in TARGETS:
        name = archive_name(version, target)
        path = directory / name
        sidecar = directory / f"{name}.sha256"
        expected = f"{digest(path)}  {name}\n"
        if sidecar.read_bytes() != expected.encode("ascii"):
            raise SystemExit(f"checksum mismatch for {name}")
        try:
            check_members(path, version, target)
        except (OSError, EOFError, tarfile.TarError, zipfile.BadZipFile, RuntimeError,
                ValueError, zlib.error) as error:
            raise SystemExit(f"invalid native CLI archive {name}: {error}") from error
        lines.append(expected)
        sidecars.append(sidecar)
    (directory / "SHA256SUMS").write_text("".join(lines), encoding="ascii", newline="\n")
    for sidecar in sidecars:
        sidecar.unlink()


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
