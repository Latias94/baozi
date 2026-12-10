"""Create and verify checksummed native Baozi CLI release archives."""

from __future__ import annotations

import argparse
import gzip
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
import zlib

from bundle_cli_licenses import cli_license_notices
from check_semver import version_tuple


ROOT = Path(__file__).resolve().parents[1]
TARGETS = (
    "x86_64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
)
TEXT_FILES = {
    "README.md": ROOT / "crates/baozi-cli/README.md",
    "LICENSE-APACHE": ROOT / "LICENSE-APACHE",
    "LICENSE-MIT": ROOT / "LICENSE-MIT",
    "THIRD_PARTY_NOTICES.md": ROOT / "THIRD_PARTY_NOTICES.md",
}
LICENSE_BUNDLE = "THIRD_PARTY_LICENSES.txt"
COMPLETIONS = {
    "bash": "completions/baozi.bash",
    "zsh": "completions/_baozi",
    "fish": "completions/baozi.fish",
    "powershell": "completions/_baozi.ps1",
}
MAN_PAGES = {
    "baozi.1",
    "baozi-build.1",
    "baozi-check.1",
    "baozi-convert.1",
    "baozi-describe.1",
    "baozi-diff.1",
    "baozi-fmt.1",
    "baozi-inspect.1",
    "baozi-lint.1",
    "baozi-mcp.1",
    "baozi-render.1",
    "baozi-session.1",
    "baozi-session-apply.1",
    "baozi-session-build.1",
    "baozi-session-checkout.1",
    "baozi-session-checkpoint.1",
    "baozi-session-diff.1",
    "baozi-session-edit.1",
    "baozi-session-gc.1",
    "baozi-session-init.1",
    "baozi-session-inspect.1",
    "baozi-session-lint.1",
    "baozi-session-log.1",
    "baozi-session-materialize.1",
    "baozi-session-recover.1",
    "baozi-session-rollback.1",
    "baozi-session-status.1",
    "baozi-session-undo.1",
}
SUPPORT_DIRS = ("completions", "man")
ZIP_EPOCH = (1980, 1, 1, 0, 0, 0)
BINSTALL_FORMATS = {
    "tgz": ".tar.gz",
    "zip": ".zip",
}
BINSTALL_TEMPLATE_RE = re.compile(r"\{\s*([a-z-]+)\s*\}")
SMOKE_FIXTURE = (
    "bzi 1\n"
    "option up_axis = +Y\n"
    "param width: length = 120mm\n"
    "block = box(width, 30mm, 10mm)\n"
    "root { source: block }\n"
)
MCP_PROTOCOL_VERSION = "2025-03-26"
MAX_MCP_TOOLS_BYTES = 6144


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


def generate_support_files(binary: Path) -> dict[str, bytes]:
    files = {
        name: subprocess.check_output([str(binary), "completions", shell])
        for shell, name in COMPLETIONS.items()
    }
    with tempfile.TemporaryDirectory(prefix="baozi-man-") as temporary:
        directory = Path(temporary)
        subprocess.run([str(binary), "man", "--out-dir", str(directory)], check=True)
        pages = sorted(directory.glob("*.1"))
        if {page.name for page in pages} != MAN_PAGES:
            raise ValueError(f"unexpected manual pages: {[page.name for page in pages]}")
        files.update((f"man/{page.name}", page.read_bytes()) for page in pages)
    for name, data in files.items():
        if not data.strip():
            raise ValueError(f"empty generated file: {name}")
    return files


def archive(directory: Path, version: str, target: str, binary: Path) -> None:
    binary = binary.resolve()
    reported = subprocess.check_output([str(binary), "--version"], text=True).strip()
    if reported != f"baozi {version}":
        raise SystemExit(f"packaged executable reports {reported!r}, expected baozi {version}")
    try:
        notices = cli_license_notices(target).encode("utf-8")
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        raise SystemExit(f"could not bundle CLI licenses for {target}: {error}") from error
    try:
        support_files = generate_support_files(binary)
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        raise SystemExit(f"could not generate CLI support files for {target}: {error}") from error
    binary_name = executable_name(target)
    files = {
        binary_name: binary.read_bytes(),
        **{name: path.read_bytes() for name, path in TEXT_FILES.items()},
        LICENSE_BUNDLE: notices,
        **support_files,
    }
    wrapper = wrapper_name(version, target)
    name = archive_name(version, target)
    directories = (wrapper, *(f"{wrapper}/{name}" for name in SUPPORT_DIRS))
    directory.mkdir(parents=True, exist_ok=True)
    output = directory / name
    if name.endswith(".zip"):
        with zipfile.ZipFile(output, "x") as packed:
            for name in directories:
                entry = zipfile.ZipInfo(name + "/", ZIP_EPOCH)
                entry.create_system = 3
                entry.external_attr = ((stat.S_IFDIR | 0o755) << 16) | 0x10
                packed.writestr(entry, b"")
            for member, data in sorted(files.items()):
                entry = zipfile.ZipInfo(f"{wrapper}/{member}", ZIP_EPOCH)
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
            for directory_name in directories:
                entry = tarfile.TarInfo(directory_name)
                entry.type = tarfile.DIRTYPE
                entry.mode = 0o755
                packed.addfile(entry)
            for member, data in sorted(files.items()):
                entry = tarfile.TarInfo(f"{wrapper}/{member}")
                entry.mode = 0o755 if member == binary_name else 0o644
                entry.size = len(data)
                packed.addfile(entry, BytesIO(data))
    (directory / f"{output.name}.sha256").write_text(
        f"{digest(output)}  {output.name}\n", encoding="ascii", newline="\n",
    )


def check_members(path: Path, version: str, target: str) -> None:
    wrapper = wrapper_name(version, target)
    expected = {wrapper + "/", *(f"{wrapper}/{name}/" for name in SUPPORT_DIRS)}
    expected.update(f"{wrapper}/{name}" for name in (*TEXT_FILES, LICENSE_BUNDLE, *COMPLETIONS.values()))
    expected.update(f"{wrapper}/man/{page}" for page in MAN_PAGES)
    binary_member = f"{wrapper}/{executable_name(target)}"
    expected.add(binary_member)
    names = []
    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as packed:
            for member in packed.infolist():
                name = member.orig_filename
                if member.is_dir():
                    attributes = ((stat.S_IFDIR | 0o755) << 16) | 0x10
                    valid_size = member.file_size == 0
                else:
                    permissions = 0o755 if name == binary_member else 0o644
                    attributes = (stat.S_IFREG | permissions) << 16
                    valid_size = member.file_size > 0
                if (not valid_size or member.create_system != 3 or member.external_attr != attributes
                        or member.date_time != ZIP_EPOCH or member.extra):
                    raise ValueError(f"invalid file or directory: {name!r}")
                names.append(name)
            damaged = packed.testzip()
            if damaged:
                raise ValueError(f"cannot read {damaged!r}")
    else:
        license_member = f"{wrapper}/{LICENSE_BUNDLE}"
        with gzip.open(path, "rb") as stream, tarfile.open(fileobj=stream, mode="r|") as packed:
            for member in packed:
                if member.name == binary_member and (member.mode & 0o111) == 0:
                    raise ValueError(f"packaged executable is not marked executable: {member.name!r}")
                is_dir = member.isdir()
                permissions = 0o755 if is_dir or member.name == binary_member else 0o644
                valid_size = member.size == 0 if is_dir else member.isfile() and member.size > 0
                if (not valid_size or member.mode != permissions or member.mtime != 0
                        or member.uid != 0 or member.gid != 0 or member.uname or member.gname):
                    raise ValueError(f"invalid file or directory: {member.name!r}")
                if target.endswith("-musl") and member.name == license_member:
                    extracted = packed.extractfile(member)
                    notices = extracted.read().decode("utf-8") if extracted is not None else ""
                    if "musl libc" not in notices or "Rich Felker" not in notices:
                        raise ValueError("musl archive license bundle is missing musl libc COPYRIGHT notice")
                names.append(member.name + "/" if is_dir else member.name)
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


def _expand_binstall_template(template: str, variables: dict[str, str]) -> str:
    def replace(match: re.Match[str]) -> str:
        key = match.group(1)
        if key not in variables:
            raise ValueError(f"unsupported cargo-binstall placeholder {{{key}}}")
        return variables[key]

    return BINSTALL_TEMPLATE_RE.sub(replace, template)


def check_binstall_metadata(version: str, *, root: Path = ROOT) -> None:
    workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    repo = workspace["workspace"]["package"]["repository"].rstrip("/")
    cli_manifest = tomllib.loads((root / "crates/baozi-cli/Cargo.toml").read_text(encoding="utf-8"))
    binstall = cli_manifest.get("package", {}).get("metadata", {}).get("binstall")
    if not isinstance(binstall, dict):
        raise SystemExit("crates/baozi-cli/Cargo.toml is missing [package.metadata.binstall]")
    overrides = binstall.get("overrides", {})
    for target in TARGETS:
        override = overrides.get(target, {}) if isinstance(overrides, dict) else {}
        pkg_fmt = override.get("pkg-fmt", binstall.get("pkg-fmt"))
        pkg_url_tpl = override.get("pkg-url", binstall.get("pkg-url"))
        bin_dir_tpl = override.get("bin-dir", binstall.get("bin-dir"))
        if pkg_fmt not in BINSTALL_FORMATS:
            raise SystemExit(f"binstall metadata for {target}: unsupported pkg-fmt {pkg_fmt!r}")
        if not isinstance(pkg_url_tpl, str) or not isinstance(bin_dir_tpl, str):
            raise SystemExit(f"binstall metadata for {target}: missing pkg-url or bin-dir")
        variables = {
            "repo": repo,
            "version": version,
            "target": target,
            "archive-suffix": BINSTALL_FORMATS[pkg_fmt],
            "bin": "baozi",
            "binary-ext": ".exe" if target.endswith("-windows-msvc") else "",
        }
        expanded_url = _expand_binstall_template(pkg_url_tpl, variables)
        expected_url = f"{repo}/releases/download/v{version}/{archive_name(version, target)}"
        if expanded_url != expected_url:
            raise SystemExit(
                f"binstall pkg-url mismatch for {target}: {expanded_url!r} != {expected_url!r}"
            )
        expanded_bin = _expand_binstall_template(bin_dir_tpl, variables)
        expected_bin = f"{wrapper_name(version, target)}/{executable_name(target)}"
        if expanded_bin != expected_bin:
            raise SystemExit(
                f"binstall bin-dir mismatch for {target}: {expanded_bin!r} != {expected_bin!r}"
            )


def smoke(directory: Path, version: str, target: str) -> None:
    name = archive_name(version, target)
    path = directory / name
    sidecar = directory / f"{name}.sha256"
    expected_checksum = f"{digest(path)}  {name}\n"
    if sidecar.exists() and sidecar.read_bytes() != expected_checksum.encode("ascii"):
        raise SystemExit(f"checksum mismatch for {name}")
    try:
        check_members(path, version, target)
    except (
        OSError,
        EOFError,
        tarfile.TarError,
        zipfile.BadZipFile,
        RuntimeError,
        ValueError,
        zlib.error,
    ) as error:
        raise SystemExit(f"invalid native CLI archive {name}: {error}") from error

    with tempfile.TemporaryDirectory(prefix="baozi-cli-smoke-") as temporary:
        # Resolve symlinks (e.g. macOS /var -> /private/var) because baozi session
        # rejects symlink components in session paths.
        root = Path(temporary).resolve()
        extract_dir = root / "extract"
        extract_dir.mkdir()
        if path.suffix == ".zip":
            with zipfile.ZipFile(path) as packed:
                packed.extractall(extract_dir)
        else:
            with tarfile.open(path, "r:gz") as packed:
                packed.extractall(extract_dir, filter="data")

        binary = extract_dir / wrapper_name(version, target) / executable_name(target)
        if not binary.is_file():
            raise SystemExit(f"smoke: extracted archive is missing {binary}")
        if os.name == "posix":
            binary.chmod(0o755)

        def run_cli(*cli_args: str) -> str:
            result = subprocess.run(
                [str(binary), *cli_args],
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            if result.returncode != 0:
                raise SystemExit(
                    f"smoke: baozi {' '.join(cli_args)} failed ({result.returncode}): "
                    f"{result.stderr.strip() or result.stdout.strip()}"
                )
            return result.stdout

        reported = run_cli("--version").strip()
        if reported != f"baozi {version}":
            raise SystemExit(f"smoke: expected 'baozi {version}', got {reported!r}")

        primer = json.loads(run_cli("describe", "primer", "--json"))
        if not isinstance(primer.get("primer"), str) or not primer["primer"].strip():
            raise SystemExit("smoke: describe primer --json returned empty primer")

        work = root / "work"
        work.mkdir()
        recipe = work / "part.bzi"
        recipe.write_text(SMOKE_FIXTURE, encoding="utf-8", newline="\n")
        session_dir = work / "sess"
        out_glb = work / "out.glb"

        check_doc = json.loads(run_cli("check", str(recipe), "--json"))
        if check_doc.get("passed") is not True:
            raise SystemExit(f"smoke: check failed: {check_doc!r}")

        apply_doc = json.loads(
            run_cli("session", "apply", str(recipe), "--init", "--session", str(session_dir), "--json")
        )
        if apply_doc.get("committed") is not True:
            raise SystemExit(f"smoke: session apply failed: {apply_doc!r}")

        run_cli("session", "build", "--session", str(session_dir), "--out", str(out_glb), "--json")
        if not out_glb.is_file() or out_glb.read_bytes()[:4] != b"glTF":
            raise SystemExit("smoke: session build did not produce a valid GLB header")

        inspect_doc = json.loads(run_cli("inspect", str(out_glb), "--json"))
        if inspect_doc.get("format") != "gltf" or inspect_doc.get("counts", {}).get("triangles", 0) <= 0:
            raise SystemExit(f"smoke: inspect out.glb unexpected payload: {inspect_doc!r}")

        mcp_requests = "\n".join(
            [
                json.dumps(
                    {
                        "jsonrpc": "2.0",
                        "id": "init",
                        "method": "initialize",
                        "params": {
                            "protocolVersion": MCP_PROTOCOL_VERSION,
                            "capabilities": {},
                            "clientInfo": {"name": "baozi-smoke", "version": "1"},
                        },
                    }
                ),
                json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                json.dumps({"jsonrpc": "2.0", "id": "tools", "method": "tools/list", "params": {}}),
            ]
        ) + "\n"
        mcp = subprocess.run(
            [str(binary), "mcp", "--session", str(session_dir)],
            input=mcp_requests.encode("utf-8"),
            capture_output=True,
            timeout=30,
            check=False,
        )
        if mcp.returncode != 0:
            raise SystemExit(
                f"smoke: baozi mcp failed ({mcp.returncode}): {mcp.stderr.decode('utf-8', 'replace').strip()}"
            )
        frames = [line for line in mcp.stdout.splitlines(keepends=True) if line.strip()]
        if len(frames) != 2:
            raise SystemExit(f"smoke: expected 2 MCP response frames, got {len(frames)}")
        init_res = json.loads(frames[0])
        if init_res.get("result", {}).get("protocolVersion") != MCP_PROTOCOL_VERSION:
            raise SystemExit(f"smoke: unexpected MCP initialize response: {init_res!r}")
        if len(frames[1]) > MAX_MCP_TOOLS_BYTES:
            raise SystemExit(
                f"smoke: MCP tools/list frame exceeds {MAX_MCP_TOOLS_BYTES} bytes ({len(frames[1])})"
            )
        tools_res = json.loads(frames[1])
        names = [tool.get("name") for tool in tools_res.get("result", {}).get("tools", [])]
        if names != ["edit", "history", "query", "build"]:
            raise SystemExit(f"smoke: unexpected MCP tools/list order: {names!r}")


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", default="", help="release tag to verify against Cargo.toml")
    commands = parser.add_subparsers(dest="action", required=True)
    package = commands.add_parser("archive")
    package.add_argument("directory", type=Path)
    package.add_argument("target", choices=TARGETS)
    package.add_argument("binary", type=Path)
    verify_command = commands.add_parser("verify")
    verify_command.add_argument("directory", type=Path)
    smoke_command = commands.add_parser("smoke")
    smoke_command.add_argument("directory", type=Path)
    smoke_command.add_argument("target", choices=TARGETS)
    commands.add_parser("check-binstall")
    args = parser.parse_args(argv)
    with (ROOT / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["workspace"]["package"]["version"]
    version_tuple(version)
    if args.tag and args.tag != f"v{version}":
        raise SystemExit(f"release tag {args.tag!r} does not match the workspace version {version}")
    if args.action == "archive":
        archive(args.directory, version, args.target, args.binary)
    elif args.action == "verify":
        verify(args.directory, version)
    elif args.action == "smoke":
        smoke(args.directory, version, args.target)
    elif args.action == "check-binstall":
        check_binstall_metadata(version)
        print(f"Verified cargo-binstall metadata for all {len(TARGETS)} targets at v{version}")


if __name__ == "__main__":
    main()
