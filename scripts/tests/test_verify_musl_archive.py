from contextlib import redirect_stderr, redirect_stdout
import hashlib
from io import BytesIO, StringIO
import json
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


ELF = """ELF Header:
  Class:                             ELF64
  Type:                              DYN (Position-Independent Executable file)
  Machine:                           Advanced Micro Devices X86-64

Program Headers:
  Type           Offset   VirtAddr           PhysAddr           FileSiz  MemSiz   Flg Align
  LOAD           0x000000 0x0000000000000000 0x0000000000000000 0x003820 0x003820 R   0x1000

Dynamic section at offset 0x2e08 contains 2 entries:
  Tag        Type                         Name/Value
 0x000000006ffffffb (FLAGS_1)            Flags: PIE
 0x0000000000000000 (NULL)               0x0
"""
STATIC_EXEC = ELF.split("Dynamic section at offset", 1)[0].replace(
    "DYN (Position-Independent Executable file)", "EXEC (Executable file)",
) + "There is no dynamic section in this file.\n"
NOTICE = b"musl libc (statically linked runtime)\nCopyright 2005-2020 Rich Felker, et al.\n"


class ReadelfTests(unittest.TestCase):
    def test_accepts_both_static_pie_and_exec(self):
        verifier.verify_readelf(ELF)
        verifier.verify_readelf(STATIC_EXEC)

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

    def make_archive(self, *, notice=NOTICE, mode=0o755, extra=()):
        with tarfile.open(self.archive, "w:gz") as archive:
            wrapper = tarfile.TarInfo(self.wrapper)
            wrapper.type = tarfile.DIRTYPE
            archive.addfile(wrapper)
            for name, data, permissions in (
                ("baozi", b"binary", mode),
                ("THIRD_PARTY_LICENSES.txt", notice, 0o644),
            ):
                if data is None:
                    continue
                member = tarfile.TarInfo(f"{self.wrapper}/{name}")
                member.size = len(data)
                member.mode = permissions
                archive.addfile(member, BytesIO(data))
            for member in extra:
                archive.addfile(member)

    def test_extracts_executable_only(self):
        self.make_archive()
        verifier.extract_binary(self.archive, self.extracted, self.version)
        self.assertEqual(self.extracted.read_bytes(), b"binary")
        self.assertTrue(self.extracted.stat().st_mode & 0o111)
        self.assertEqual(set(self.work.iterdir()), {self.archive, self.extracted})

    def test_rejects_missing_license_and_each_missing_marker(self):
        for notice in (None, b"musl libc", b"Rich Felker"):
            with self.subTest(notice=notice), self.assertRaisesRegex(ValueError, "THIRD_PARTY_LICENSES.txt"):
                self.make_archive(notice=notice)
                verifier.extract_binary(self.archive, self.extracted, self.version)

    def test_rejects_wrong_wrapper_or_non_executable(self):
        self.make_archive(mode=0o644)
        with self.assertRaisesRegex(ValueError, "executable baozi"):
            verifier.extract_binary(self.archive, self.extracted, self.version)
        with self.assertRaisesRegex(ValueError, "unexpected archive path"):
            verifier.extract_binary(self.archive, self.extracted, "9.0.0")

    def test_rejects_duplicate_traversal_and_links_before_copying(self):
        link = tarfile.TarInfo(f"{self.wrapper}/link")
        link.type = tarfile.SYMTYPE
        link.linkname = "baozi"
        for member, error in (
            (tarfile.TarInfo(f"{self.wrapper}/baozi"), "duplicate archive member"),
            (tarfile.TarInfo(f"{self.wrapper}/../escape"), "unexpected archive path"),
            (link, "unexpected archive member type"),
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
        self.assertIn("THIRD_PARTY_LICENSES.txt", stderr.getvalue())


class CliChecksTests(unittest.TestCase):
    commands = (
        ("--version",),
        ("formats", "--json"),
        ("check", "/work/part.bzi", "--json"),
        ("fmt", "--check", "/work/part.bzi"),
        ("apply", "/work/part.bzi", "--init", "--session", "/work/sess", "--json"),
        ("session", "inspect", "--session", "/work/sess", "--json"),
        ("session", "edit", "--session", "/work/sess", "--set", "param.width=140mm", "--json"),
        ("session", "inspect", "--session", "/work/sess", "--json"),
        ("session", "build", "--session", "/work/sess", "--out", "/work/out.glb", "--json"),
    )
    responses = (
        b"baozi 1.2.3\n", b'{}', b'{"passed":true}', b"", b'{"committed":true}',
        b'{"data":{"revision":{"recipe_digest":"before"}}}',
        b'{"committed":true,"head":{"commit_seq":2}}',
        b'{"data":{"revision":{"recipe_digest":"after"}}}', b'{}',
    )

    def exercise(self, *, override=None, glb=b"glTF" + bytes(125)):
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
                return override[1] if override is not None and index == override[0] else response

            verifier.run_cli_checks(run, work, "1.2.3")
            self.assertIsNone(next(pending, None))

    def test_runs_the_session_lifecycle_and_reads_the_host_glb(self):
        self.exercise()

    def test_rejects_bad_status_head_and_inspection_receipts(self):
        for index, response, error in (
            (0, b"baozi 9.0.0\n", "expected baozi 1.2.3"),
            (1, b"noise", "formats: invalid JSON"),
            (2, b'{"passed":1}', "passed == true"),
            (4, b'{"committed":false}', "apply: expected committed"),
            (5, b'{"data":{"revision":{}}}', "missing data.revision.recipe_digest"),
            (6, b'{"committed":false,"head":{"commit_seq":2}}', "session edit: expected committed"),
            (6, b'{"committed":true,"head":{"commit_seq":2.0}}', "head.commit_seq == 2"),
            (7, self.responses[5], "recipe_digest did not change"),
        ):
            with self.subTest(index=index, response=response), self.assertRaisesRegex(ValueError, error):
                self.exercise(override=(index, response))

    def test_rejects_missing_short_or_wrong_magic_glb(self):
        for glb, error in ((None, "larger than 128"), (b"glTF" + bytes(124), "larger than 128"),
                           (b"nope" + bytes(125), "glTF magic")):
            with self.subTest(error=error), self.assertRaisesRegex(ValueError, error):
                self.exercise(glb=glb)


def tools_frame(names=("edit", "history", "query", "build")):
    result = {"tools": [{"name": name} for name in names]}
    body = json.dumps({"jsonrpc": "2.0", "id": "tools", "result": result}).encode()
    return body.ljust(4415, b" ") + b"\n"


def history_frame(sequence=2, is_error=False):
    text = json.dumps({"head": {"commit_seq": sequence}})
    result = {"isError": is_error, "content": [{"type": "text", "text": text}]}
    return json.dumps({"jsonrpc": "2.0", "id": "status", "result": result}).encode() + b"\n"


class McpTests(unittest.TestCase):
    def test_framing_length_digest_and_order(self):
        self.assertEqual(
            verifier.TOOLS_FRAME_SHA256, "00ca7c1c28e9b0b0e1cb9c5397c6fcf6641767bbe13d51af712fb708170e265b",
        )
        frame = tools_frame()
        with self.assertRaisesRegex(ValueError, "LF-terminated"):
            verifier.verify_tools_frame(frame[:-1])
        with self.assertRaisesRegex(ValueError, "expected 4416 bytes"):
            verifier.verify_tools_frame(frame[:-2] + b"\n")
        with self.assertRaisesRegex(ValueError, "unexpected SHA-256"):
            verifier.verify_tools_frame(frame)

        with patch.object(verifier, "TOOLS_FRAME_SHA256", hashlib.sha256(frame).hexdigest()):
            verifier.verify_tools_frame(frame)
            with self.assertRaisesRegex(ValueError, "unexpected SHA-256"):
                verifier.verify_tools_frame(frame[:-2] + b"\t\n")
        wrong_order = tools_frame(("history", "edit", "query", "build"))
        with patch.object(verifier, "TOOLS_FRAME_SHA256", hashlib.sha256(wrong_order).hexdigest()):
            with self.assertRaisesRegex(ValueError, "unexpected tool order"):
                verifier.verify_tools_frame(wrong_order)

    def test_history_requires_rpc_envelope_and_head_two(self):
        verifier.verify_history_frame(history_frame())
        for frame, error in (
            (history_frame(sequence=1), "head.commit_seq == 2"),
            (history_frame(is_error=True), "isError == false"),
            (history_frame().replace(b'"status"', b'"unexpected-id"'), "unexpected response id"),
            (history_frame().replace(b'"2.0"', b'"1.0"'), "expected jsonrpc 2.0"),
            (history_frame().replace(b'"text": "{', b'"text": "oops{'), "invalid JSON"),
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
            send(b'{{"jsonrpc":"2.0","id":"init","result":{{"protocolVersion":"2025-03-26"}}}}\\n')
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
        with patch.object(verifier, "TOOLS_FRAME_SHA256", hashlib.sha256(frame).hexdigest()):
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
            with patch.object(verifier.subprocess, "run", return_value=success) as run:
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

    def test_uses_linux_uid_gid_and_cleans_up_failed_interactive_container(self):
        work = Path("/host/work")
        with patch.object(verifier.sys, "platform", "linux"), patch.object(verifier, "docker_cleanup") as cleanup:
            with patch.object(verifier.os, "getuid", return_value=1234, create=True):
                with patch.object(verifier.os, "getgid", return_value=5678, create=True):
                    with self.assertRaisesRegex(ValueError, "MCP failure"):
                        with verifier.docker_container("image", work, interactive=True) as command:
                            self.assertEqual(command[:4], ["docker", "run", "--rm", "--name"])
                            self.assertEqual(command[5:], [
                                "--platform", "linux/amd64", "-i", "--user", "1234:5678", "-v", f"{work}:/work", "image",
                            ])
                            raise ValueError("MCP failure")
        cleanup.assert_called_once_with("container", "rm", "-f", command[4], missing="No such container")


if __name__ == "__main__":
    unittest.main()
