from contextlib import redirect_stderr
import gzip
import hashlib
from io import BytesIO, StringIO
from pathlib import Path
import os
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import call, patch
import zipfile


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import bundle_cli_licenses
import package_cli


class LicenseCommandTests(unittest.TestCase):
    target = "aarch64-apple-darwin"

    def test_check_validates_without_writing_a_bundle(self):
        with (
            patch.object(bundle_cli_licenses, "cli_license_notices", return_value="notices") as collect,
            patch("builtins.print") as print_status,
            patch.object(Path, "write_text") as write_bundle,
        ):
            bundle_cli_licenses.main(["--target", self.target, "--check"])
        collect.assert_called_once_with(self.target)
        print_status.assert_called_once_with(f"Verified Baozi CLI dependency licenses for {self.target}")
        write_bundle.assert_not_called()

    def test_positional_command_still_writes_the_bundle(self):
        with (
            patch.object(bundle_cli_licenses, "cli_license_notices", return_value="notices") as collect,
            patch.object(Path, "write_text") as write_bundle,
        ):
            bundle_cli_licenses.main([self.target, "THIRD_PARTY_LICENSES.txt"])
        collect.assert_called_once_with(self.target)
        write_bundle.assert_called_once_with("notices", encoding="utf-8", newline="\n")

    def test_invalid_cli_combinations_are_rejected_before_collecting_notices(self):
        check = ["--target", self.target, "--check"]
        write = [self.target, "THIRD_PARTY_LICENSES.txt"]
        for args, message in (
            ([], "provide the target triple and output path"),
            (write[:1], "provide the target triple and output path"),
            (check[:2], "provide the target triple and output path"),
            (write + check[:2], "provide the target triple and output path"),
            (["--check"], "use --target TARGET --check"),
            (write + ["--check"], "use --target TARGET --check"),
            (check + write, "use --target TARGET --check"),
        ):
            with (
                self.subTest(args=args),
                patch.object(bundle_cli_licenses, "cli_license_notices") as collect,
                patch.object(Path, "write_text") as write_bundle,
                redirect_stderr(StringIO()) as stderr,
            ):
                with self.assertRaises(SystemExit) as error:
                    bundle_cli_licenses.main(args)
                self.assertEqual(error.exception.code, 2)
                self.assertIn(message, stderr.getvalue())
                collect.assert_not_called()
                write_bundle.assert_not_called()


class NativeArchiveTests(unittest.TestCase):
    version = "0.1.0"
    licenses = (
        b"Example dependency 1.2.3\nSPDX: MIT\nFull license terms\n\n"
        b"musl libc (statically linked runtime)\nSPDX: MIT\n"
        b"Copyright \xc2\xa9 2005-2020 Rich Felker, et al.\n"
    )
    completions = {
        "bash": "completions/baozi.bash",
        "zsh": "completions/_baozi",
        "fish": "completions/baozi.fish",
        "powershell": "completions/_baozi.ps1",
    }
    pages = (
        "baozi.1", "baozi-build.1", "baozi-check.1", "baozi-convert.1", "baozi-describe.1",
        "baozi-diff.1", "baozi-fmt.1", "baozi-inspect.1", "baozi-lint.1", "baozi-mcp.1",
        "baozi-render.1", "baozi-session.1", "baozi-session-apply.1", "baozi-session-build.1",
        "baozi-session-checkout.1", "baozi-session-checkpoint.1", "baozi-session-diff.1", "baozi-session-edit.1",
        "baozi-session-gc.1", "baozi-session-init.1", "baozi-session-inspect.1", "baozi-session-lint.1",
        "baozi-session-log.1", "baozi-session-materialize.1", "baozi-session-recover.1",
        "baozi-session-rollback.1", "baozi-session-status.1", "baozi-session-undo.1",
    )

    def build_archives(self, folder, binary, targets=package_cli.TARGETS, *, pages=None):
        def shell_output(args, *, text=False):
            self.assertEqual(args[0], str(binary.resolve()))
            if args[1:] == ["--version"]:
                self.assertTrue(text)
                return f"baozi {self.version}\n"
            self.assertFalse(text)
            self.assertEqual(args[1], "completions")
            self.assertIn(args[2], self.completions)
            return self.completion_content(args[2])

        def write_pages(args, *, check):
            self.assertTrue(check)
            self.assertEqual(args[:3], [str(binary.resolve()), "man", "--out-dir"])
            directory = Path(args[3])
            self.assertTrue(directory.is_dir())
            for page in reversed(self.pages if pages is None else pages):
                (directory / page).write_bytes(self.page_content(page))

        with (
            patch.object(package_cli.subprocess, "check_output", side_effect=shell_output) as generate,
            patch.object(package_cli.subprocess, "run", side_effect=write_pages) as man,
            patch.object(
                package_cli, "cli_license_notices", return_value=self.licenses.decode(),
            ),
        ):
            for target in targets:
                package_cli.archive(folder, self.version, target, binary)
        self.assertEqual(generate.call_args_list, [
            item for _ in targets for item in [
                call([str(binary.resolve()), "--version"], text=True),
                *(call([str(binary.resolve()), "completions", shell]) for shell in self.completions),
            ]
        ])
        self.assertEqual(man.call_count, len(targets))

    @staticmethod
    def completion_content(shell):
        return f"# baozi {shell} completions\n".encode("ascii")

    @staticmethod
    def page_content(page):
        title = f".TH {page.removesuffix('.1')} 1\n"
        if page == "baozi.1":
            title += '.SH "BAOZI CHECK"\n.SH "BAOZI FMT"\n'
        return title.encode("ascii")

    def test_archives_contain_wrapped_binary_and_notices_and_reject_changed_bytes(self):
        write_text = Path.write_text

        def windows_write_text(path, data, encoding=None, errors=None, newline=None):
            return write_text(
                path, data, encoding=encoding, errors=errors,
                newline="\r\n" if newline is None else newline,
            )

        with (
            tempfile.TemporaryDirectory() as temporary,
            patch.object(Path, "write_text", windows_write_text),
        ):
            folder = Path(temporary)
            binary = folder / "input"
            binary.write_bytes(b"packaged executable bytes")
            self.build_archives(folder, binary)
            notices = {
                "README.md", "LICENSE-APACHE", "LICENSE-MIT",
                "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_LICENSES.txt",
            }
            support = {
                **{name: self.completion_content(shell) for shell, name in self.completions.items()},
                **{f"man/{page}": self.page_content(page) for page in self.pages},
            }
            checksums = []
            for target in package_cli.TARGETS:
                name = package_cli.archive_name(self.version, target)
                path = folder / name
                wrapper = f"baozi-{self.version}-{target}"
                zip_archive = target.endswith("-windows-msvc")
                binary_name = "baozi.exe" if zip_archive else "baozi"
                directories = [wrapper, f"{wrapper}/completions", f"{wrapper}/man"]
                expected = sorted(f"{wrapper}/{member}" for member in notices | {binary_name, *support})
                if zip_archive:
                    with zipfile.ZipFile(path) as packed:
                        self.assertEqual(packed.namelist(), [name + "/" for name in directories] + expected)
                        self.assertEqual(packed.read(f"{wrapper}/{binary_name}"), binary.read_bytes())
                        self.assertEqual(
                            packed.read(f"{wrapper}/THIRD_PARTY_LICENSES.txt"), self.licenses
                        )
                        for member, data in support.items():
                            self.assertEqual(packed.read(f"{wrapper}/{member}"), data)
                else:
                    with tarfile.open(path) as packed:
                        self.assertEqual(packed.getnames(), directories + expected)
                        self.assertEqual(
                            packed.extractfile(f"{wrapper}/{binary_name}").read(), binary.read_bytes()
                        )
                        self.assertEqual(
                            packed.extractfile(f"{wrapper}/THIRD_PARTY_LICENSES.txt").read(),
                            self.licenses,
                        )
                        for member, data in support.items():
                            self.assertEqual(packed.extractfile(f"{wrapper}/{member}").read(), data)
                line = f"{package_cli.digest(path)}  {name}\n".encode("ascii")
                self.assertEqual((folder / f"{name}.sha256").read_bytes(), line)
                checksums.append(line)
            pristine = path.read_bytes()
            path.write_bytes(pristine + b"changed")
            with self.assertRaisesRegex(SystemExit, "checksum mismatch"):
                package_cli.verify(folder, self.version)
            self.assertFalse((folder / "SHA256SUMS").exists())
            path.write_bytes(pristine)
            package_cli.verify(folder, self.version)
            self.assertEqual((folder / "SHA256SUMS").read_bytes(), b"".join(checksums))
            self.assertEqual(list(folder.glob("*.sha256")), [])

    def test_archives_are_reproducible_with_normalized_headers(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            binary = folder / "input"
            binary.write_bytes(b"baozi")
            targets = package_cli.TARGETS
            os.utime(binary, (1_500_000_001, 1_500_000_001))
            self.build_archives(folder / "first", binary, targets)
            os.utime(binary, (1_600_000_001, 1_600_000_001))
            binary.chmod(0o600)
            self.build_archives(folder / "second", binary, targets)
            for target in targets:
                with self.subTest(target=target):
                    name = package_cli.archive_name(self.version, target)
                    path = folder / "first" / name
                    payload = path.read_bytes()
                    self.assertEqual(payload, (folder / "second" / name).read_bytes())
                    if path.suffix == ".zip":
                        with zipfile.ZipFile(path) as packed:
                            for member in packed.infolist():
                                self.assertEqual(member.date_time, (1980, 1, 1, 0, 0, 0))
                                self.assertEqual(member.create_system, 3)
                                mode = member.external_attr >> 16
                                if member.is_dir():
                                    self.assertEqual(mode, stat.S_IFDIR | 0o755)
                                elif member.filename.endswith("/baozi.exe"):
                                    self.assertEqual(mode, stat.S_IFREG | 0o755)
                                else:
                                    self.assertEqual(mode, stat.S_IFREG | 0o644)
                    else:
                        self.assertEqual(payload[4:8], bytes(4))
                        self.assertFalse(payload[3] & 0x08)
                        with tarfile.open(path) as packed:
                            for member in packed.getmembers():
                                self.assertEqual((member.uid, member.gid, member.mtime), (0, 0, 0))
                                self.assertEqual((member.uname, member.gname), ("", ""))
                                executable = member.isdir() or member.name.endswith("/baozi")
                                self.assertEqual(member.mode, 0o755 if executable else 0o644)

    def test_verification_rejects_checksums_for_unreadable_or_incomplete_archives(self):
        for target, damage in (
            ("x86_64-unknown-linux-musl", "gzip trailer"),
            ("x86_64-pc-windows-msvc", "missing notice"),
        ):
            with self.subTest(damage=damage), tempfile.TemporaryDirectory() as temporary:
                folder = Path(temporary)
                binary = folder / "input"
                binary.write_bytes(b"baozi")
                self.build_archives(folder, binary)
                name = package_cli.archive_name(self.version, target)
                path = folder / name
                if damage == "gzip trailer":
                    path.write_bytes(path.read_bytes()[:-8])
                else:
                    with zipfile.ZipFile(path) as packed:
                        members = [
                            (member, packed.read(member)) for member in packed.infolist()
                            if not member.filename.endswith("THIRD_PARTY_LICENSES.txt")
                        ]
                    with zipfile.ZipFile(path, "w") as packed:
                        for member, content in members:
                            packed.writestr(member, content)
                (folder / f"{name}.sha256").write_bytes(
                    f"{package_cli.digest(path)}  {name}\n".encode("ascii")
                )
                with self.assertRaisesRegex(SystemExit, "invalid.*archive"):
                    package_cli.verify(folder, self.version)
                self.assertFalse((folder / "SHA256SUMS").exists())
                self.assertEqual(len(list(folder.glob("*.sha256"))), len(package_cli.TARGETS))

    def test_verification_rejects_non_executable_unix_binary(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            binary = folder / "input"
            binary.write_bytes(b"baozi")
            self.build_archives(folder, binary)
            target = package_cli.TARGETS[0]
            name = package_cli.archive_name(self.version, target)
            path = folder / name
            with tarfile.open(path, "r:gz") as packed:
                members = [(m, packed.extractfile(m).read() if m.isfile() else None)
                           for m in packed.getmembers()]
            with (
                path.open("wb") as stream,
                gzip.GzipFile(filename="", mode="wb", fileobj=stream, mtime=0) as compressed,
                tarfile.open(fileobj=compressed, mode="w", format=tarfile.USTAR_FORMAT) as packed,
            ):
                for member, data in members:
                    if member.name.endswith("/baozi"):
                        member.mode = 0o644
                    packed.addfile(member, BytesIO(data) if data is not None else None)
            (folder / f"{name}.sha256").write_bytes(
                f"{package_cli.digest(path)}  {name}\n".encode("ascii")
            )
            with self.assertRaisesRegex(SystemExit, "not marked executable"):
                package_cli.verify(folder, self.version)

    def test_missing_manual_prevents_creating_the_archive(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            binary = folder / "input"
            binary.write_bytes(b"baozi")
            target = package_cli.TARGETS[0]
            with self.assertRaisesRegex(SystemExit, "unexpected manual pages"):
                self.build_archives(folder, binary, (target,), pages=self.pages[:-1])
            self.assertEqual(list(folder.iterdir()), [binary])

    def test_verify_rejects_a_rechecksummed_tar_with_a_missing_page_or_wrong_tree_mode(self):
        target = package_cli.TARGETS[0]
        wrapper = package_cli.wrapper_name(self.version, target)
        for member_name, failure in (
            (f"{wrapper}/man/baozi-inspect.1", "expected members"),
            (f"{wrapper}/completions", "invalid file or directory"),
        ):
            with tempfile.TemporaryDirectory() as temporary, self.subTest(member=member_name):
                folder = Path(temporary)
                binary = folder / "input"
                binary.write_bytes(b"baozi")
                self.build_archives(folder, binary)
                path = folder / package_cli.archive_name(self.version, target)
                with tarfile.open(path) as packed:
                    members = [(member, packed.extractfile(member).read() if member.isfile() else None)
                               for member in packed.getmembers()]
                with (
                    path.open("wb") as stream,
                    gzip.GzipFile(filename="", mode="wb", fileobj=stream, mtime=0) as compressed,
                    tarfile.open(fileobj=compressed, mode="w", format=tarfile.USTAR_FORMAT) as packed,
                ):
                    for member, data in members:
                        if member.name == member_name:
                            if member.isfile():
                                continue
                            member.mode = 0o644
                        packed.addfile(member, BytesIO(data) if data is not None else None)
                self.assert_rechecksummed_archive_rejected(path, failure)

    def test_verify_rejects_a_rechecksummed_zip_with_a_missing_or_empty_completion(self):
        target = package_cli.TARGETS[-1]
        wrapper = package_cli.wrapper_name(self.version, target)
        for member_name, failure in (
            (f"{wrapper}/completions/_baozi.ps1", "expected members"),
            (f"{wrapper}/completions/baozi.bash", "invalid file or directory"),
        ):
            with tempfile.TemporaryDirectory() as temporary, self.subTest(member=member_name):
                folder = Path(temporary)
                binary = folder / "input"
                binary.write_bytes(b"baozi")
                self.build_archives(folder, binary)
                path = folder / package_cli.archive_name(self.version, target)
                with zipfile.ZipFile(path) as packed:
                    members = [(member, packed.read(member)) for member in packed.infolist()]
                with zipfile.ZipFile(path, "w") as packed:
                    for member, data in members:
                        if member.filename == member_name:
                            if member_name.endswith(".ps1"):
                                continue
                            data = b""
                        packed.writestr(member, data)
                self.assert_rechecksummed_archive_rejected(path, failure)

    def assert_rechecksummed_archive_rejected(self, path, failure):
        path.with_name(f"{path.name}.sha256").write_bytes(
            f"{package_cli.digest(path)}  {path.name}\n".encode("ascii")
        )
        with self.assertRaisesRegex(SystemExit, failure):
            package_cli.verify(path.parent, self.version)
        self.assertFalse((path.parent / "SHA256SUMS").exists())
        self.assertEqual(len(list(path.parent.glob("*.sha256"))), len(package_cli.TARGETS))


class LicenseNoticeTests(unittest.TestCase):
    def setUp(self):
        temporary = self.enterContext(tempfile.TemporaryDirectory())
        self.folder = Path(temporary)
        self.workspace = self.folder / "workspace"
        self.workspace.mkdir()
        self.make_crate(
            self.workspace, "baozi-cli", "0.1.0", extra="""[workspace]
resolver = "3"
members = ["unrelated"]

[dependencies]
previous = { package = "shared", path = "../shared-v1" }
current = { package = "shared", path = "../shared-v2" }

[target.'cfg(target_os = "windows")'.dependencies]
encoding_rs = { path = "../windows" }

[dev-dependencies]
dev-only = { path = "../dev" }

[build-dependencies]
build-only = { path = "../build" }
""",
        )
        self.make_crate(
            self.workspace / "unrelated", "unrelated", "0.1.0", extra="""[dependencies]
shared = { path = "../../shared-v1", features = ["other"] }
""",
        )
        first = self.make_crate(
            self.folder / "shared-v1", "shared", "1.2.3", 'license = "MIT/Apache-2.0"\n',
            extra="""[dependencies]
workspace-only = { path = "../workspace-only", optional = true }

[features]
other = ["dep:workspace-only"]
""",
        )
        (first / "LICENSE-MIT").write_bytes(b"Full first license\r\nSecond line.\r\n")
        (first / "ATTRIBUTION.md").write_bytes(b"Full attribution, including authors.\n")
        second = self.make_crate(
            self.folder / "shared-v2", "shared", "2.3.4", 'license-file = "legal/TERMS"\n',
        )
        (second / "legal").mkdir()
        (second / "legal/TERMS").write_bytes(b"Full second license\nNo SPDX identifier.\n")
        windows = self.make_crate(
            self.folder / "windows", "encoding_rs", "1.0.0", 'license = "MIT AND BSD-3-Clause"\n',
        )
        (windows / "LICENSE-MIT").write_bytes(b"Full Windows license\n")
        (windows / "LICENSE-WHATWG").write_bytes(b"Full WHATWG notice\nWith copyright.\n")
        for name in ("dev", "build", "workspace-only"):
            crate = name if name == "workspace-only" else f"{name}-only"
            self.make_crate(self.folder / name, crate, "1.0.0")
        subprocess.run(
            ["cargo", "generate-lockfile", "--offline"], cwd=self.workspace,
            check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )

    def make_crate(self, path, name, version, license_metadata="", extra=""):
        (path / "src").mkdir(parents=True)
        (path / "src/lib.rs").touch()
        (path / "Cargo.toml").write_text(
            f'[package]\nname = "{name}"\nversion = "{version}"\nedition = "2024"\n'
            f"{license_metadata}\n{extra}", encoding="utf-8",
        )
        return path

    def test_selected_target_normal_closure_and_full_text(self):
        from bundle_cli_licenses import cli_license_notices

        linux = cli_license_notices("x86_64-unknown-linux-gnu", self.workspace)
        musl = cli_license_notices("x86_64-unknown-linux-musl", self.workspace)
        windows = cli_license_notices("x86_64-pc-windows-msvc", self.workspace)
        self.assertNotIn("musl libc", linux)
        self.assertIn("musl libc (statically linked runtime)", musl)
        self.assertIn("Copyright © 2005-2020 Rich Felker, et al.", musl)
        self.assertNotIn("encoding_rs 1.0.0", linux)
        self.assertIn("encoding_rs 1.0.0\nSPDX: MIT AND BSD-3-Clause", windows)
        self.assertIn("Full WHATWG notice\nWith copyright.\n", windows)
        for notice in (linux, windows):
            self.assertIn("shared 1.2.3\nSPDX: MIT OR Apache-2.0", notice)
            self.assertIn("Full first license\nSecond line.\n", notice)
            self.assertIn("Full attribution, including authors.", notice)
            self.assertIn("shared 2.3.4\nSPDX:", notice)
            self.assertIn("legal/TERMS", notice)
            self.assertIn("Full second license\nNo SPDX identifier.\n", notice)
            for excluded in ("dev-only", "build-only", "workspace-only", "unrelated", "baozi-cli"):
                self.assertNotIn(excluded, notice)
        self.assertEqual(linux, cli_license_notices("x86_64-unknown-linux-gnu", self.workspace))

    def test_missing_primary_declared_and_additional_text_are_errors(self):
        from bundle_cli_licenses import cli_license_notices

        missing_files = {
            "shared-v1/LICENSE-MIT": r"shared 1\.2\.3.*license",
            "shared-v2/legal/TERMS": r"shared 2\.3\.4.*legal/TERMS",
            "windows/LICENSE-MIT": r"encoding_rs 1\.0\.0.*license",
            "windows/LICENSE-WHATWG": r"encoding_rs 1\.0\.0.*LICENSE-WHATWG",
        }
        for relative, message in missing_files.items():
            with self.subTest(relative=relative):
                path = self.folder / relative
                content = path.read_bytes()
                path.unlink()
                try:
                    with self.assertRaisesRegex(ValueError, message):
                        cli_license_notices("x86_64-pc-windows-msvc", self.workspace)
                finally:
                    path.write_bytes(content)

    def test_collects_spdx_texts_from_the_standard_licenses_directory(self):
        package = self.make_crate(
            self.folder / "structured", "structured", "1.0.0", 'license = "MIT OR Apache-2.0"',
        )
        licenses = package / "LICENSES"
        licenses.mkdir()
        (licenses / "MIT.txt").write_text("MIT text\n", encoding="utf-8")
        (licenses / "Apache-2.0.txt").write_text("Apache text\n", encoding="utf-8")
        notice = bundle_cli_licenses.package_notices({
            "name": "structured",
            "version": "1.0.0",
            "source": None,
            "manifest_path": str(package / "Cargo.toml"),
            "license_file": None,
            "license": "MIT OR Apache-2.0",
        })
        self.assertIn("--- LICENSES/MIT.txt ---\nMIT text\n", notice)
        self.assertIn("--- LICENSES/Apache-2.0.txt ---\nApache text\n", notice)


class ObjectiveCNoticeTests(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.package = {
            "name": "objc2",
            "version": "0.6.5",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
            "manifest_path": str(self.folder / "Cargo.toml"),
            "license": "MIT",
            "license_file": None,
        }

    def test_mac_runtime_crates_bundle_both_full_notices_without_network(self):
        upstream = "https://raw.githubusercontent.com/madsmtm/objc2"
        fixtures = Path(__file__).resolve().parents[1] / "licenses" / "objc2"
        revisions = {
            ("block2", "0.6.2"): "b4167b582b2f75f9a1be75495c41b765344fd03c",
            ("dispatch2", "0.3.1"): "8852b424193ca41602281b3d7540d7c8ed51e49a",
            ("objc2", "0.6.5"): "d7d2fa23ceaa5e6096c923b081040e5d81b3b9df",
            ("objc2-encode", "4.1.0"): "8d214f5477365ffcbcbb7de058c86ed9a518efb7",
        }
        with patch(
            "socket.create_connection", side_effect=AssertionError("unexpected network request"),
        ):
            for (name, version), revision in revisions.items():
                with self.subTest(name=name, version=version):
                    package = dict(self.package, name=name, version=version)
                    bundle = bundle_cli_licenses.package_notices(package)
                    for filename, ref in (
                        ("LICENSE.md", revision),
                        ("LICENSE.txt", "757cd841d0293341dbefd9b99d7548dec244ffde"),
                    ):
                        text = (fixtures / filename).read_text(encoding="utf-8")
                        header = f"\n--- {filename} ({upstream}/{ref}/{filename}) ---\n"
                        self.assertIn(header + text, bundle)

    def test_missing_or_modified_vendored_notices_are_errors(self):
        for filename in ("LICENSE.md", "LICENSE.txt"):
            with self.subTest(filename=filename):
                vendored = self.folder / f"fixture-{filename}"
                shutil.copytree(bundle_cli_licenses.OBJC_LICENSE_DIR, vendored)
                path = vendored / filename
                path.unlink()
                with patch.object(bundle_cli_licenses, "OBJC_LICENSE_DIR", vendored):
                    with self.assertRaises(FileNotFoundError) as missing:
                        bundle_cli_licenses.package_notices(self.package)
                    self.assertEqual(missing.exception.filename, str(path))
                    path.write_bytes(b"Modified notice\n")
                    with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                        bundle_cli_licenses.package_notices(self.package)

    def test_unpinned_version_or_source_does_not_use_vendored_notices(self):
        for overrides in ({"version": "0.6.6"}, {"source": None}):
            with self.subTest(overrides=overrides):
                with self.assertRaisesRegex(ValueError, "no license text found"):
                    bundle_cli_licenses.package_notices(dict(self.package, **overrides))


class CodecNoticeTests(unittest.TestCase):
    def test_bcdec_notice_uses_the_pinned_upstream_text(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        package = {
            "name": "bcdec_rs",
            "version": "0.2.1",
            "source": bundle_cli_licenses.CRATES_IO,
            "manifest_path": str(root / "Cargo.toml"),
            "license": "MIT",
            "license_file": None,
        }
        bundle = bundle_cli_licenses.package_notices(package)
        upstream = (
            "https://raw.githubusercontent.com/ScanMountGoat/image_dds/"
            "5e1ef829f8c44980e21bdcda2e1ffb574b81b57b/LICENSE"
        )
        marker = f"\n--- LICENSE ({upstream}) ---\n"
        self.assertIn(marker, bundle)
        text = bundle.partition(marker)[2]
        self.assertEqual(hashlib.sha256(text.encode("utf-8")).hexdigest(),
                         "0194fa871df6d82a26d58f3b6e035bed033afdc413e2a6ac0ae2f15b7becbb20")
        for overrides in ({"version": "0.0.0"}, {"source": None}):
            with self.assertRaisesRegex(ValueError, "no license text found"):
                bundle_cli_licenses.package_notices(dict(package, **overrides))

    def test_zune_notices_use_all_three_packaged_license_files(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        notices = ["LICENSE-APACHE", "LICENSE-MIT", "LICENSE-ZLIB"]
        for filename in notices:
            (root / filename).write_text(f"Packaged {filename} terms\n", encoding="utf-8")
        for name, version in [("zune-core", "0.5.4"), ("zune-jpeg", "0.5.15")]:
            package = {
                "name": name,
                "version": version,
                "source": bundle_cli_licenses.CRATES_IO,
                "manifest_path": str(root / "Cargo.toml"),
                "license": "MIT OR Apache-2.0 OR Zlib",
                "license_file": None,
            }
            with self.subTest(name=name):
                bundle = bundle_cli_licenses.package_notices(package)
                for filename in notices:
                    self.assertIn(f"\n--- {filename} ---\nPackaged {filename} terms\n", bundle)


class BinstallMetadataTests(unittest.TestCase):
    def test_live_binstall_metadata_matches_all_release_targets(self):
        with (package_cli.ROOT / "Cargo.toml").open("rb") as stream:
            import tomllib
            version = tomllib.load(stream)["workspace"]["package"]["version"]
        package_cli.check_binstall_metadata(version)

    def test_binstall_metadata_rejects_mismatched_windows_format(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (root / "Cargo.toml").write_text(
            '[workspace.package]\nrepository = "https://github.com/Latias94/baozi"\n',
            encoding="utf-8",
        )
        cli = root / "crates/baozi-cli"
        cli.mkdir(parents=True)
        (cli / "Cargo.toml").write_text(
            '[package.metadata.binstall]\n'
            'pkg-url = "{ repo }/releases/download/v{ version }/baozi-{ version }-{ target }{ archive-suffix }"\n'
            'bin-dir = "baozi-{ version }-{ target }/{ bin }{ binary-ext }"\n'
            'pkg-fmt = "tgz"\n',
            encoding="utf-8",
        )
        with self.assertRaisesRegex(SystemExit, "x86_64-pc-windows-msvc"):
            package_cli.check_binstall_metadata("0.2.1", root=root)


if __name__ == "__main__":
    unittest.main()
