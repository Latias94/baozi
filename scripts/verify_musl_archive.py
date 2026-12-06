"""Qualify the static Linux Baozi CLI archive and run it in a scratch image."""

from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import uuid
import zlib


ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-unknown-linux-musl"
LICENSE_BUNDLE = "THIRD_PARTY_LICENSES.txt"
FIXTURE = b"""bzi 1
param width: length = 120mm
block = box(width, 30mm, 10mm)
root { source: block }
"""
PROTOCOL_VERSION = "2025-03-26"
TOOLS_FRAME_BYTES = 4416
# crates/baozi-cli/tests/support/mcp_stdio.rs pins the frame for id "tools".
TOOLS_FRAME_SHA256 = "00ca7c1c28e9b0b0e1cb9c5397c6fcf6641767bbe13d51af712fb708170e265b"
MCP_TIMEOUT = 20
MAX_MCP_FRAME_BYTES = 1024 * 1024


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def workspace_version(manifest: Path) -> str:
    # Read the single version field from this manifest on Python 3.9 and 3.10 too.
    in_package = False
    for line in manifest.read_text(encoding="utf-8").splitlines():
        table = re.fullmatch(r"\s*\[([^\[\]]+)\]\s*(?:#.*)?", line)
        if table:
            in_package = table[1] == "workspace.package"
        if in_package:
            version = re.fullmatch(r'''\s*version\s*=\s*(["'])([^"']+)\1\s*(?:#.*)?''', line)
            if version:
                return version[2]
    raise ValueError(f"missing [workspace.package] version in {manifest}")


def extract_binary(archive: Path, destination: Path, version: str) -> None:
    wrapper = f"baozi-{version}-{TARGET}"
    members = {}
    with tarfile.open(archive, "r:gz") as packed:
        for member in packed:
            parts = member.name.split("/")
            valid_path = parts[0] == wrapper and not any(
                part in ("", ".", "..") or "\\" in part for part in parts
            )
            require(valid_path, f"unexpected archive path: {member.name!r}")
            require(member.name not in members, f"duplicate archive member: {member.name!r}")
            require(member.isdir() or member.isfile(), f"unexpected archive member type: {member.name!r}")
            members[member.name] = member

        directories = {member.name for member in members.values() if member.isdir()}
        require(wrapper in directories, f"missing archive directory {wrapper!r}")
        for name in members:
            parent, separator, _ = name.rpartition("/")
            require(not separator or parent in directories, f"missing archive directory {parent!r}")

        binary = members.get(f"{wrapper}/baozi")
        require(
            binary is not None and binary.isfile() and binary.size > 0 and bool(binary.mode & 0o111),
            "archive must contain an executable baozi file",
        )
        licenses = members.get(f"{wrapper}/{LICENSE_BUNDLE}")
        require(licenses is not None and licenses.isfile(), f"archive is missing {LICENSE_BUNDLE}")
        with packed.extractfile(licenses) as stream:
            notice = stream.read().decode("utf-8")
        require(
            "musl libc" in notice and "Rich Felker" in notice,
            f"{LICENSE_BUNDLE} is missing the musl libc or Rich Felker notice",
        )
        # Copy only the payload into a caller-controlled directory and ignore tar metadata.
        with packed.extractfile(binary) as source, destination.open("xb") as output:
            shutil.copyfileobj(source, output)
        destination.chmod(0o755)


def verify_readelf(report: str) -> None:
    for field, expected in (
        ("Class", r"ELF64"),
        ("Machine", r"Advanced Micro Devices X86-64"),
        ("Type", r"(?:EXEC|DYN)(?:[ \t]+\([^\n]*\))?"),
    ):
        require(
            re.search(rf"(?m)^[ \t]*{field}:[ \t]*{expected}[ \t]*$", report) is not None,
            f"readelf: expected ELF64 x86-64 EXEC or DYN, invalid {field}",
        )
    require("Program Headers:" in report, "readelf: missing program headers")
    require(
        "Dynamic section at offset" in report or "There is no dynamic section" in report,
        "readelf: missing dynamic section report",
    )
    require(not re.search(r"(?m)^[ \t]*INTERP(?:[ \t]|$)", report), "readelf: INTERP program header present")
    require(not re.search(r"(?m)^[ \t]*0x[0-9a-fA-F]+[ \t]+\(NEEDED\)", report), "readelf: NEEDED dynamic entry present")


def readelf(binary: Path) -> str:
    result = subprocess.run(
        ["readelf", "-W", "-h", "-l", "-d", str(binary)],
        capture_output=True, text=True, env={**os.environ, "LC_ALL": "C"}, timeout=30,
    )
    if result.returncode != 0 or result.stderr:
        diagnostic = result.stderr.strip() or f"exit code {result.returncode}"
        raise ValueError(f"readelf: {diagnostic}")
    return result.stdout


def json_object(data: str | bytes, label: str) -> dict:
    try:
        value = json.loads(data)
    except (UnicodeError, json.JSONDecodeError) as error:
        raise ValueError(f"{label}: invalid JSON: {error}") from error
    require(isinstance(value, dict), f"{label}: expected a JSON object")
    return value


def field(value, *keys):
    for key in keys:
        value = value.get(key) if isinstance(value, dict) else None
    return value


def verify_head(receipt: dict, label: str) -> None:
    sequence = field(receipt, "head", "commit_seq")
    require(type(sequence) is int and sequence == 2, f"{label}: expected head.commit_seq == 2, got {sequence!r}")


def run_cli_checks(run, work: Path, version: str) -> None:
    def receipt(*args: str) -> dict:
        return json_object(run(*args, "--json"), " ".join(args))

    reported = run("--version").strip()
    require(reported == f"baozi {version}".encode(), f"expected baozi {version}, got {reported!r}")
    receipt("formats")

    (work / "part.bzi").write_bytes(FIXTURE)
    part = "/work/part.bzi"
    session = ("--session", "/work/sess")
    require(receipt("check", part).get("passed") is True, "check: expected passed == true")
    run("fmt", "--check", part)
    apply = receipt("apply", part, "--init", *session)
    require(apply.get("committed") is True, "apply: expected committed == true")

    def inspect_digest() -> str:
        inspected = receipt("session", "inspect", *session)
        digest = field(inspected, "data", "revision", "recipe_digest")
        require(isinstance(digest, str) and bool(digest), "session inspect: missing data.revision.recipe_digest")
        return digest

    before = inspect_digest()
    edit = receipt("session", "edit", *session, "--set", "param.width=140mm")
    require(edit.get("committed") is True, "session edit: expected committed == true")
    verify_head(edit, "session edit")
    require(inspect_digest() != before, "session inspect: recipe_digest did not change after editing width")

    receipt("session", "build", *session, "--out", "/work/out.glb")
    output = work / "out.glb"
    require(output.is_file() and output.stat().st_size > 128, "session build: expected out.glb larger than 128 bytes")
    with output.open("rb") as stream:
        require(stream.read(4) == b"glTF", "session build: out.glb is missing glTF magic")


def mcp_result(frame: bytes, request_id: str) -> dict:
    require(frame.endswith(b"\n"), f"MCP {request_id}: expected an LF-terminated response frame")
    response = json_object(frame, f"MCP {request_id}")
    require(response.get("jsonrpc") == "2.0", f"MCP {request_id}: expected jsonrpc 2.0")
    require(response.get("id") == request_id, f"MCP {request_id}: unexpected response id {response.get('id')!r}")
    result = response.get("result")
    require("error" not in response and isinstance(result, dict), f"MCP {request_id}: expected a result, got {response!r}")
    return result


def verify_tools_frame(frame: bytes) -> None:
    result = mcp_result(frame, "tools")
    require(len(frame) == TOOLS_FRAME_BYTES, f"MCP tools/list: expected {TOOLS_FRAME_BYTES} bytes, got {len(frame)}")
    checksum = hashlib.sha256(frame).hexdigest()
    require(checksum == TOOLS_FRAME_SHA256, f"MCP tools/list: unexpected SHA-256 {checksum}")
    tools = result.get("tools")
    names = [field(tool, "name") for tool in tools] if isinstance(tools, list) else []
    require(names == ["edit", "history", "query", "build"], f"MCP tools/list: unexpected tool order {names!r}")


def verify_history_frame(frame: bytes) -> None:
    result = mcp_result(frame, "status")
    require(result.get("isError") is False, "MCP history status: expected isError == false")
    content = result.get("content")
    text = field(content[0], "text") if isinstance(content, list) and content else None
    require(isinstance(text, str), "MCP history status: missing content[0].text")
    verify_head(json_object(text, "MCP history status"), "MCP history status")


def exchange_mcp(process: subprocess.Popen) -> None:
    with process.stdin as writer, process.stdout as reader:
        def send(method: str, **fields) -> None:
            request = {"jsonrpc": "2.0", "method": method, **fields}
            writer.write(json.dumps(request).encode() + b"\n")
            writer.flush()

        def receive() -> bytes:
            frame = reader.readline(MAX_MCP_FRAME_BYTES + 1)
            require(len(frame) <= MAX_MCP_FRAME_BYTES, "MCP: response frame exceeds 1 MiB")
            return frame

        send("initialize", id="init", params={
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "musl-verify", "version": "1"},
        })
        initialized = mcp_result(receive(), "init")
        require(initialized.get("protocolVersion") == PROTOCOL_VERSION, "MCP initialize: unexpected protocol version")
        send("notifications/initialized")
        send("tools/list", id="tools", params={})
        verify_tools_frame(receive())
        send("tools/call", id="status", params={"name": "history", "arguments": {"action": "status"}})
        verify_history_frame(receive())

        writer.close()
        require(not reader.read(1), "MCP: unexpected output after history status")
    code = process.wait()
    require(code == 0, f"MCP: expected exit code 0 after stdin closed, got {code}")


def run_mcp(command: list[str], timeout: float = MCP_TIMEOUT) -> None:
    deadline = time.monotonic() + timeout
    process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    result = queue.Queue(maxsize=1)

    def exchange() -> None:
        try:
            exchange_mcp(process)
        except Exception as error:
            result.put(error)
        else:
            result.put(None)

    # Writing requests, reading replies, and waiting after EOF share one deadline.
    threading.Thread(target=exchange, daemon=True).start()
    try:
        failure = result.get(timeout=max(0, deadline - time.monotonic()))
        if failure is not None:
            raise failure
    except queue.Empty as error:
        raise ValueError(f"MCP: did not complete the stdio exchange within {timeout:g} seconds") from error
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=5)


def docker_cleanup(*args: str, missing: str) -> None:
    try:
        result = subprocess.run(["docker", *args], capture_output=True, text=True, timeout=10)
        if result.returncode and missing not in result.stderr:
            print(f"Docker cleanup failed: {result.stderr.strip()}", file=sys.stderr)
    except (OSError, subprocess.TimeoutExpired) as error:
        print(f"Docker cleanup failed: {error}", file=sys.stderr)


@contextmanager
def docker_container(image: str, work: Path, *, interactive: bool = False):
    name = f"baozi-musl-{uuid.uuid4().hex}"
    command = ["docker", "run", "--rm", "--name", name, "--platform", "linux/amd64"]
    if interactive:
        command.append("-i")
    if sys.platform.startswith("linux") and os.getuid() != 0:
        command.extend(["--user", f"{os.getuid()}:{os.getgid()}"])
    command.extend(["-v", f"{work}:/work", image])
    try:
        yield command
    except BaseException:
        docker_cleanup("container", "rm", "-f", name, missing="No such container")
        raise


def verify_docker(context: Path, work: Path, version: str) -> None:
    (context / "Dockerfile").write_bytes(b'FROM scratch\nCOPY baozi /baozi\nENTRYPOINT ["/baozi"]\n')
    image = f"baozi-musl-verify:{uuid.uuid4().hex}"
    try:
        subprocess.run(
            ["docker", "build", "--platform", "linux/amd64", "--quiet", "--tag", image, str(context)],
            check=True, stdout=subprocess.DEVNULL, timeout=120,
        )

        def run(*args: str) -> bytes:
            with docker_container(image, work) as command:
                result = subprocess.run([*command, *args], stdout=subprocess.PIPE, timeout=30)
                if result.returncode:
                    output = result.stdout.decode("utf-8", errors="replace").strip()
                    raise ValueError(f"baozi {' '.join(args)} exited {result.returncode}: {output}")
                return result.stdout

        run_cli_checks(run, work, version)
        with docker_container(image, work, interactive=True) as command:
            run_mcp([*command, "mcp", "--session", "/work/sess"])
    finally:
        docker_cleanup("image", "rm", image, missing="No such image")


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, required=True, help="path to the native musl .tar.gz")
    parser.add_argument("--expected-version", help="CLI version (defaults to [workspace.package] in Cargo.toml)")
    parser.add_argument("--skip-docker", action="store_true", help="run only archive and readelf checks")
    args = parser.parse_args(argv)

    try:
        version = args.expected_version or workspace_version(ROOT / "Cargo.toml")
        with tempfile.TemporaryDirectory(prefix="baozi-musl-") as temporary:
            context = Path(temporary).resolve() / "image"
            context.mkdir()
            binary = context / "baozi"
            extract_binary(args.archive, binary, version)
            verify_readelf(readelf(binary))
            if not args.skip_docker:
                work = context.parent / "work"
                work.mkdir()
                verify_docker(context, work, version)
    except (EOFError, OSError, ValueError, subprocess.SubprocessError, tarfile.TarError, zlib.error) as error:
        parser.exit(1, f"musl archive verification failed: {error}\n")

    checks = "archive and static ELF" if args.skip_docker else "archive, static ELF, scratch CLI and MCP"
    print(f"Verified {args.archive.name} ({checks})")


if __name__ == "__main__":
    main()
