from contextlib import redirect_stderr, redirect_stdout
from io import BytesIO, StringIO
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import textwrap
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import verify_musl_archive as verifier
from bundle_cli_licenses import musl_runtime_notice
from package_cli import COMPLETIONS, MAN_PAGES, SUPPORT_DIRS, TEXT_FILES


ELF = """ELF Header:
  Class:                             ELF64
  Type:                              DYN (Position-Independent Executable file)
  Machine:                           Advanced Micro Devices X86-64
  Entry point address:               0x4010

Program Headers:
  Type           Offset   VirtAddr           PhysAddr           FileSiz  MemSiz   Flg Align
  LOAD           0x000000 0x0000000000000000 0x0000000000000000 0x003820 0x003820 R   0x1000
  LOAD           0x004000 0x0000000000004000 0x0000000000004000 0x001000 0x001100 R E 0x1000

Dynamic section at offset 0x2e08 contains 2 entries:
  Tag        Type                         Name/Value
 0x000000006ffffffb (FLAGS_1)            Flags: PIE
 0x0000000000000000 (NULL)               0x0
"""
STATIC_EXEC = ELF.split("Dynamic section at offset", 1)[0].replace(
    "DYN (Position-Independent Executable file)", "EXEC (Executable file)",
) + "There is no dynamic section in this file.\n"
NOTICE = musl_runtime_notice().encode("utf-8")


class ReadelfTests(unittest.TestCase):
    def test_accepts_both_static_pie_and_exec(self):
        verifier.verify_readelf(ELF)
        verifier.verify_readelf(STATIC_EXEC)

    def test_rejects_shared_library_and_entry_outside_executable_load(self):
        shared = ELF.replace("Position-Independent Executable file", "Shared object file").replace(
            "0x4010", "0x0",
        ).replace("Flags: PIE", "Flags: NOW")
        for report in (shared, ELF.replace("0x4010", "0x1000"), ELF.replace("0x4010", "0x5000")):
            with self.subTest(report=report), self.assertRaisesRegex(ValueError, "static PIE entry point"):
                verifier.verify_readelf(report)

    def test_rejects_interpreter_and_needed_independently(self):
        interp = ELF.replace("  LOAD", "  INTERP         0x000318\n  LOAD")
        needed = ELF.replace("(NULL)               0x0", "(NEEDED)             Shared library: [libc.so.6]")
        for report, error in ((interp, "INTERP"), (needed, "NEEDED")):
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                verifier.verify_readelf(report)

    def test_rejects_wrong_elf_class_machine_type_and_incomplete_report(self):
        for original, wrong, error in (
            ("ELF64", "ELF32", "Class"),
            ("Advanced Micro Devices X86-64", "AArch64", "Machine"),
            ("DYN (Position-Independent Executable file)", "REL (Relocatable file)", "Type"),
            ("Program Headers:", "", "program headers"),
            ("Dynamic section at offset", "", "dynamic section report"),
        ):
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                verifier.verify_readelf(ELF.replace(original, wrong))


class ArchiveTests(unittest.TestCase):
    version = "1.2.3"
    wrapper = "baozi-1.2.3-x86_64-unknown-linux-musl"

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.work = Path(temporary.name)
        self.archive = self.work / "release.tar.gz"
        self.extracted = self.work / "baozi"

    def make_archive(self, *, notice=NOTICE, mode=0o755, extra=(), omit=()):
        with tarfile.open(self.archive, "w:gz") as archive:
            for name in (self.wrapper, *(f"{self.wrapper}/{directory}" for directory in SUPPORT_DIRS)):
                directory = tarfile.TarInfo(name)
                directory.type = tarfile.DIRTYPE
                directory.mode = 0o755
                archive.addfile(directory)
            support = (*TEXT_FILES, *COMPLETIONS.values(), *(f"man/{page}" for page in MAN_PAGES))
            for name, data, permissions in (
                ("baozi", b"binary", mode),
                ("THIRD_PARTY_LICENSES.txt", notice, 0o644),
                *((name, b"release support file\n", 0o644) for name in support),
            ):
                if data is None or name in omit:
                    continue
                member = tarfile.TarInfo(f"{self.wrapper}/{name}")
                member.size = len(data)
                member.mode = permissions
                archive.addfile(member, BytesIO(data))
            for member in extra:
                archive.addfile(member)

    def test_extracts_executable_only(self):
        self.make_archive()
        with tarfile.open(self.archive, "r:gz") as archive:
            self.assertTrue(archive.getmember(f"{self.wrapper}/baozi").mode & 0o111)
        verifier.extract_binary(self.archive, self.extracted, self.version)
        self.assertEqual(self.extracted.read_bytes(), b"binary")
        if os.name == "posix":
            self.assertTrue(self.extracted.stat().st_mode & 0o111)
        self.assertEqual(set(self.work.iterdir()), {self.archive, self.extracted})

    def test_rejects_missing_license_and_truncated_pinned_copyright(self):
        stub = b"musl libc (statically linked runtime)\nCopyright 2005-2020 Rich Felker, et al.\n"
        for notice in (None, stub, NOTICE[:-100]):
            with self.subTest(notice=notice), self.assertRaisesRegex(ValueError, "THIRD_PARTY_LICENSES.txt"):
                self.make_archive(notice=notice)
                verifier.extract_binary(self.archive, self.extracted, self.version)
            self.assertFalse(self.extracted.exists())

    def test_rejects_incomplete_release_archive(self):
        for name in ("man/baozi.1", "completions/baozi.bash", "THIRD_PARTY_NOTICES.md"):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "expected members"):
                self.make_archive(omit=[name])
                verifier.extract_binary(self.archive, self.extracted, self.version)
            self.assertFalse(self.extracted.exists())

    def test_rejects_wrong_wrapper_or_non_executable(self):
        self.make_archive(mode=0o644)
        with self.assertRaisesRegex(ValueError, "not marked executable"):
            verifier.extract_binary(self.archive, self.extracted, self.version)
        self.make_archive(mode=0o700)
        with self.assertRaisesRegex(ValueError, "invalid file or directory"):
            verifier.extract_binary(self.archive, self.extracted, self.version)
        self.make_archive()
        with self.assertRaisesRegex(ValueError, "invalid file or directory"):
            verifier.extract_binary(self.archive, self.extracted, "9.0.0")

    def test_rejects_duplicate_traversal_and_links_before_copying(self):
        link = tarfile.TarInfo(f"{self.wrapper}/link")
        link.type = tarfile.SYMTYPE
        link.linkname = "baozi"
        for member, error in (
            (tarfile.TarInfo(f"{self.wrapper}/baozi"), "not marked executable"),
            (tarfile.TarInfo(f"{self.wrapper}/../escape"), "invalid file or directory"),
            (link, "invalid file or directory"),
        ):
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                self.make_archive(extra=[member])
                verifier.extract_binary(self.archive, self.extracted, self.version)
            self.assertFalse(self.extracted.exists())

    def test_cli_skip_docker_still_checks_elf_with_workspace_version(self):
        self.make_archive()
        (self.work / "Cargo.toml").write_text(
            '[package]\nversion = "9.0.0"\n\n[workspace.package]\nversion = "1.2.3" # workspace\n',
            encoding="utf-8",
        )
        with patch.object(verifier, "ROOT", self.work), patch.object(verifier, "readelf", return_value=ELF) as readelf:
            with patch.object(verifier, "verify_docker") as docker, redirect_stdout(StringIO()) as stdout:
                verifier.main(["--archive", str(self.archive), "--skip-docker"])
        self.assertEqual(readelf.call_args.args[0].name, "baozi")
        self.assertFalse(readelf.call_args.args[0].exists())
        docker.assert_not_called()
        self.assertIn("archive and static ELF", stdout.getvalue())

    def test_cli_defaults_to_docker_and_accepts_explicit_version(self):
        self.make_archive()

        def check_paths(context, work, version):
            self.assertEqual((context / "baozi").read_bytes(), b"binary")
            self.assertTrue(work.is_dir())
            self.assertNotEqual(context, work)
            self.assertEqual(version, self.version)

        with patch.object(verifier, "readelf", return_value=ELF), redirect_stdout(StringIO()) as stdout:
            with patch.object(verifier, "verify_docker", side_effect=check_paths) as docker:
                verifier.main(["--archive", str(self.archive), "--expected-version", self.version])
        docker.assert_called_once()
        self.assertIn("scratch CLI and MCP", stdout.getvalue())

    def test_cli_reports_a_failed_archive_check(self):
        self.make_archive(notice=b"Rich Felker")
        with redirect_stderr(StringIO()) as stderr, self.assertRaises(SystemExit) as exit_code:
            verifier.main(["--archive", str(self.archive), "--expected-version", self.version])
        self.assertEqual(exit_code.exception.code, 1)
        self.assertIn("musl archive verification failed", stderr.getvalue())
        self.assertIn("musl libc COPYRIGHT notice", stderr.getvalue())


class CliChecksTests(unittest.TestCase):
    commands = (
        ("--version",),
        ("describe", "formats", "--json"),
        ("check", "/work/part.bzi", "--json"),
        ("fmt", "--check", "/work/part.bzi"),
        ("session", "apply", "/work/part.bzi", "--init", "--session", "/work/sess", "--json"),
        ("session", "inspect", "--session", "/work/sess", "--json"),
        ("session", "edit", "--session", "/work/sess", "--set", "param.width=140mm", "--json"),
        ("session", "inspect", "--session", "/work/sess", "--json"),
        ("session", "build", "--session", "/work/sess", "--out", "/work/out.glb", "--json"),
        ("inspect", "/work/out.glb", "--json"),
    )
    responses = (
        b"baozi 1.2.3\n", b'{"importers":[{"id":"gltf"}],"exporters":[{"id":"gltf"}]}',
        b'{"passed":true}', b"", b'{"committed":true}',
        b'{"data":{"revision":{"recipe_digest":"before"}}}',
        b'{"committed":true,"head":{"commit_seq":2}}',
        b'{"data":{"revision":{"recipe_digest":"after"}}}', b'{}',
        b'{"format":"gltf","counts":{"meshes":1,"triangles":1}}',
    )
    triangle = (verifier.ROOT / "fuzz/corpus/gltf_import/triangle.glb").read_bytes()

    def exercise(self, *, override=None, glb=triangle):
        with tempfile.TemporaryDirectory() as temporary:
            work = Path(temporary)
            pending = iter(enumerate(zip(self.commands, self.responses)))

            def run(*args):
                index, (command, response) = next(pending)
                self.assertEqual(args, command)
                if args[0] == "check":
                    fixture = (work / "part.bzi").read_bytes()
                    self.assertTrue(fixture.startswith(b"bzi 1\n"))
                    self.assertIn(b"param width: length = 120mm\n", fixture)
                    self.assertIn(b"box(width,", fixture)
                if args[:2] == ("session", "build") and glb is not None:
                    (work / "out.glb").write_bytes(glb)
                if args[0] == "inspect" and (glb is None or (work / "out.glb").read_bytes() != self.triangle):
                    raise ValueError("baozi inspect /work/out.glb exited 1")
                return override[1] if override is not None and index == override[0] else response

            verifier.run_cli_checks(run, work, "1.2.3")
            self.assertIsNone(next(pending, None))

    def test_runs_the_session_lifecycle_and_inspects_exported_glb(self):
        self.exercise()

    def test_rejects_bad_status_head_and_inspection_receipts(self):
        for index, response, error in (
            (0, b"baozi 9.0.0\n", "expected baozi 1.2.3"),
            (1, b"noise", "formats: invalid JSON"),
            (1, b'{}', "formats: expected non-empty importers"),
            (1, b'{"importers":[{"id":"gltf"}],"exporters":[]}', "formats: expected non-empty exporters"),
            (1, b'{"importers":[{"id":"gltf"}],"exporters":[{"id":"stl"}]}', "formats: missing gltf exporter"),
            (2, b'{"passed":1}', "passed == true"),
            (4, b'{"committed":false}', "apply: expected committed"),
            (5, b'{"data":{"revision":{}}}', "missing data.revision.recipe_digest"),
            (6, b'{"committed":false,"head":{"commit_seq":2}}', "session edit: expected committed"),
            (6, b'{"committed":true,"head":{"commit_seq":2.0}}', "head.commit_seq == 2"),
            (7, self.responses[5], "recipe_digest did not change"),
            (9, b'noise', "inspect /work/out.glb: invalid JSON"),
            (9, b'{"format":"gltf","counts":{"meshes":0,"triangles":1}}', "positive counts.meshes"),
            (9, b'{"format":"gltf","counts":{"meshes":1,"triangles":true}}', "positive counts.triangles"),
        ):
            with self.subTest(index=index, response=response), self.assertRaisesRegex(ValueError, error):
                self.exercise(override=(index, response))

    def test_rejects_missing_or_invalid_glb_including_padding_with_valid_magic(self):
        for glb in (None, b"nope" + bytes(125), b"glTF" + bytes(125)):
            with self.subTest(glb=glb), self.assertRaisesRegex(ValueError, "baozi inspect /work/out.glb exited 1"):
                self.exercise(glb=glb)


def tools_frame(names=("edit", "history", "query", "build")):
    actions = {
        "edit": None,
        "history": ["status", "log", "checkpoint_create", "checkpoint_list", "checkpoint_delete", "undo", "redo", "rollback"],
        "query": ["describe", "summary", "status", "inspect", "lint", "validate", "diff", "read_artifact", "render"],
        "build": ["build", "materialize"],
    }
    tools = []
    for name in names:
        properties = {} if actions[name] is None else {"action": {"enum": actions[name]}}
        tools.append({"name": name, "inputSchema": {"type": "object", "properties": properties}})
    return json.dumps({"jsonrpc": "2.0", "id": "tools", "result": {"tools": tools}}).encode() + b"\n"


def history_frame(sequence=2, is_error=False):
    text = json.dumps({"head": {"commit_seq": sequence}})
    result = {"isError": is_error, "content": [{"type": "text", "text": text}]}
    return json.dumps({"jsonrpc": "2.0", "id": "status", "result": result}).encode() + b"\n"


def initialize_frame(**overrides):
    result = {"protocolVersion": verifier.PROTOCOL_VERSION, "capabilities": {"tools": {}},
              "serverInfo": {"name": "baozi", "version": "1.2.3"}, **overrides}
    return json.dumps({"jsonrpc": "2.0", "id": "init", "result": result}).encode() + b"\n"


class McpTests(unittest.TestCase):
    def test_initialize_requires_protocol_tools_and_server_identity(self):
        verifier.verify_initialize_frame(initialize_frame())
        for override, error in (
            ({"protocolVersion": ""}, "unexpected protocol version"),
            ({"capabilities": {}}, "missing capabilities.tools"),
            ({"capabilities": {"tools": True}}, "missing capabilities.tools"),
            ({"serverInfo": None}, "missing serverInfo.name"),
            ({"serverInfo": {"name": " ", "version": "1"}}, "missing serverInfo.name"),
            ({"serverInfo": {"name": "baozi"}}, "missing serverInfo.version"),
        ):
            with self.subTest(override=override), self.assertRaisesRegex(ValueError, error):
                verifier.verify_initialize_frame(initialize_frame(**override))

    def test_framing_budget_and_tool_structure(self):
        frame = tools_frame()
        verifier.verify_tools_frame(frame)
        verifier.verify_tools_frame(frame[:-1].ljust(6143, b" ") + b"\n")
        with self.assertRaisesRegex(ValueError, "LF-terminated"):
            verifier.verify_tools_frame(frame[:-1])
        with self.assertRaisesRegex(ValueError, "exceeds 6144 bytes"):
            verifier.verify_tools_frame(frame[:-1].ljust(6144, b" ") + b"\n")
        with self.assertRaisesRegex(ValueError, "unexpected tool order"):
            verifier.verify_tools_frame(tools_frame(("history", "edit", "query", "build")))
        with self.assertRaisesRegex(ValueError, "unexpected query actions"):
            verifier.verify_tools_frame(frame.replace(b', "render"', b''))
        with self.assertRaisesRegex(ValueError, "unexpected build actions"):
            verifier.verify_tools_frame(frame.replace(b'"materialize"', b'"extra"'))

    def test_history_requires_rpc_envelope_and_head_two(self):
        verifier.verify_history_frame(history_frame())
        for frame, error in (
            (history_frame(sequence=1), "head.commit_seq == 2"),
            (history_frame(is_error=True), "isError == false"),
            (history_frame().replace(b'"status"', b'"unexpected-id"'), "unexpected response id"),
            (history_frame().replace(b'"2.0"', b'"1.0"'), "expected jsonrpc 2.0"),
            (history_frame().replace(b'"text": "{', b'"text": "oops{'), "invalid JSON"),
            (history_frame().replace(b'"type": "text", ', b''), "expected one text content item"),
            (history_frame().replace(b'"type": "text"', b'"type": "image"'), "expected one text content item"),
        ):
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                verifier.verify_history_frame(frame)

    def test_exchange_waits_for_replies_then_closes_stdin_and_checks_exit(self):
        frame = tools_frame()
        server = textwrap.dedent(f"""\
            import json, sys

            def receive(method, request_id=None):
                raw = sys.stdin.buffer.readline()
                assert raw.endswith(b'\\n'), raw
                request = json.loads(raw)
                assert request['jsonrpc'] == '2.0', request
                assert request['method'] == method and request.get('id') == request_id, request
                return request

            def send(raw):
                sys.stdout.buffer.write(raw)
                sys.stdout.buffer.flush()

            assert receive('initialize', 'init')['params'] == {{
                'protocolVersion': '2025-03-26', 'capabilities': {{}},
                'clientInfo': {{'name': 'musl-verify', 'version': '1'}},
            }}
            send({initialize_frame()!r})
            receive('notifications/initialized')
            assert receive('tools/list', 'tools')['params'] == {{}}
            send({frame!r})
            assert receive('tools/call', 'status')['params'] == {{
                'name': 'history', 'arguments': {{'action': 'status'}},
            }}
            send({history_frame()!r})
            assert sys.stdin.read() == ''
            sys.exit(int(sys.argv[1]))
            """)
        command = [sys.executable, "-B", "-c", server]
        verifier.run_mcp([*command, "0"], timeout=5)
        with self.assertRaisesRegex(ValueError, "exit code 0 after stdin closed, got 3"):
            verifier.run_mcp([*command, "3"], timeout=5)

    def test_exchange_times_out_and_reaps_a_stalled_child(self):
        command = [sys.executable, "-B", "-c", "import time; time.sleep(60)"]
        children = []
        popen = subprocess.Popen

        def start(*args, **kwargs):
            child = popen(*args, **kwargs)
            children.append(child)
            return child

        with patch.object(verifier.subprocess, "Popen", side_effect=start):
            with self.assertRaisesRegex(ValueError, "did not complete the stdio exchange"):
                verifier.run_mcp(command, timeout=0.1)
        self.assertEqual(len(children), 1)
        self.assertIsNotNone(children[0].poll())


class DockerTests(unittest.TestCase):
    def test_build_context_contains_only_binary_and_scratch_dockerfile(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            context, work = root / "image", root / "work"
            context.mkdir()
            work.mkdir()
            (context / "baozi").write_bytes(b"binary")
            (work / "part.bzi").write_bytes(b"fixture")

            success = subprocess.CompletedProcess([], 0, stderr="")
            with patch.object(verifier, "docker_user_args", return_value=[]), patch.object(
                verifier.subprocess, "run", return_value=success,
            ) as run:
                with patch.object(verifier, "run_cli_checks"), patch.object(verifier, "run_mcp") as mcp:
                    verifier.verify_docker(context, work, "1.2.3")

            self.assertEqual({entry.name for entry in context.iterdir()}, {"baozi", "Dockerfile"})
            self.assertEqual(
                (context / "Dockerfile").read_bytes(),
                b'FROM scratch\nCOPY baozi /baozi\nENTRYPOINT ["/baozi"]\n',
            )
            build, clean = (entry.args[0] for entry in run.call_args_list)
            self.assertEqual(build[:6], ["docker", "build", "--platform", "linux/amd64", "--quiet", "--tag"])
            self.assertEqual(build[7:], [str(context)])
            self.assertEqual(clean, ["docker", "image", "rm", build[6]])
            command = mcp.call_args.args[0]
            self.assertIn("-i", command)
            self.assertEqual(command[-5:], [f"{work}:/work", build[6], "mcp", "--session", "/work/sess"])

    def test_linux_uid_gid_mapping_for_rootful_and_rootless_docker(self):
        work = Path("/host/work")
        for security, expected in (("[name=seccomp]", ["--user", "1234:5678"]), ("[name=seccomp name=rootless]", [])):
            info = subprocess.CompletedProcess([], 0, stdout=security)
            with self.subTest(security=security), patch.object(verifier.sys, "platform", "linux"), patch.object(
                verifier.os, "getuid", return_value=1234, create=True,
            ), patch.object(verifier.os, "getgid", return_value=5678, create=True), patch.object(
                verifier.subprocess, "run", return_value=info,
            ) as run:
                with verifier.docker_container("image", work, verifier.docker_user_args(), interactive=True) as command:
                    self.assertEqual(command[:4], ["docker", "run", "--rm", "--name"])
                    self.assertEqual(command[5:], [
                        "--platform", "linux/amd64", "-i", *expected, "-v", f"{work}:/work", "image",
                    ])
                self.assertEqual(run.call_args.args[0], ["docker", "info", "--format", "{{.SecurityOptions}}"])

    def test_cleans_up_failed_interactive_container(self):
        with patch.object(verifier, "docker_cleanup") as cleanup:
            with self.assertRaisesRegex(ValueError, "MCP failure"):
                with verifier.docker_container("image", Path("/host/work"), [], interactive=True) as command:
                    raise ValueError("MCP failure")
        cleanup.assert_called_once_with("container", "rm", "-f", command[4], missing="No such container")


if __name__ == "__main__":
    unittest.main()
