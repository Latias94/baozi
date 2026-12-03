from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_hygiene as hygiene


class RustSourceTests(unittest.TestCase):
    def errors(self, source, *, root=False, docs=False):
        return list(hygiene.rust_source_errors("crates/example/src/lib.rs", source, root, docs))

    def test_forbid_must_be_an_unconditional_crate_root_attribute(self):
        for source in (
            "/* outer /* nested */\n#![forbid(unsafe_code)]\n*/",
            "// #![forbid(unsafe_code)]",
            'const EXAMPLE: &str = r##"\n#![forbid(unsafe_code)]\n"##;',
            "mod inner {\n#![forbid(unsafe_code)]\n}",
            "#![cfg_attr(test, forbid(unsafe_code))]",
        ):
            with self.subTest(source=source):
                self.assertTrue(any("missing #![forbid(unsafe_code)]" in error
                                    for error in self.errors(source, root=True)))
        self.assertEqual(self.errors("#![forbid(/* lint */ unsafe_code,)]", root=True), [])

    def test_hidden_docs_are_rejected_inside_all_attribute_forms(self):
        for source in (
            "#[doc(hidden)] pub fn example() {}",
            "#![doc(hidden)]",
            '#[cfg_attr(feature = "sample", doc(hidden))]',
            '#[doc(alias("example"), hidden)]',
            "#[inline] #[doc(hidden,)]",
            "#!/usr/bin/env /*\n#[doc(hidden)]\npub fn secret() {}",
            '#!/usr/bin/env "\n#[doc(hidden)]\npub fn secret() {}\nconst X: &str = "ok";',
        ):
            with self.subTest(source=source):
                self.assertTrue(any("hidden public APIs" in error for error in self.errors(source)))
        self.assertEqual(self.errors(
            '// #![doc(hidden)]\n#[doc = "#[doc(hidden)]"]\nconst BRACE: char = \']\';'
        ), [])

    def test_publishable_library_requires_deny_missing_docs(self):
        source = "#![forbid(unsafe_code)]\n// #![deny(missing_docs)]"
        self.assertEqual(self.errors(source, root=True), [])
        self.assertTrue(any("missing #![deny(missing_docs)]" in error
                            for error in self.errors(source, root=True, docs=True)))
        self.assertEqual(self.errors(
            source + "\n#![deny(missing_docs, unused)]", root=True, docs=True
        ), [])
        self.assertEqual(self.errors(
            "#!/usr/bin/env /*\n#![forbid(unsafe_code)]\n#![forbid(missing_docs)]",
            root=True, docs=True,
        ), [])
        self.assertTrue(any(
            "missing #![deny(missing_docs)]" in error
            for error in self.errors(
                "#![forbid(unsafe_code)]\n#![deny(missing_docs)]\n#![allow(missing_docs)]",
                root=True, docs=True,
            )
        ))

    def test_only_trailing_test_modules_are_excluded_from_the_line_budget(self):
        code = "fn production() {}\n" * hygiene.MAX_MODULE_LINES
        tests = '#[cfg(test)]\nmod tests {\n' + 'const EXAMPLE: &str = "}";\n' * 4 + "}\n"
        self.assertEqual(self.errors(code + tests), [])
        for source in (code + "fn extra() {}\n" + tests, tests + code):
            with self.subTest(length=len(source)):
                self.assertTrue(any("production lines" in error for error in self.errors(source)))

    def test_private_consumers_and_draco_respect_their_ceilings(self):
        for path, limit in (
            ("tools/consumers/example/src/lib.rs", 750),
            ("crates/baozi-draco/src/lib.rs", 550),
        ):
            with self.subTest(path=path):
                self.assertEqual(list(hygiene.rust_source_errors(path, "\n" * limit, False, False)), [])
                self.assertTrue(list(hygiene.rust_source_errors(path, "\n" * (limit + 1), False, False)))

    def test_python_binding_allows_macro_generated_glue_and_bans_source_unsafe(self):
        path = f"{hygiene.PYTHON_BINDING}/src/lib.rs"
        safe = '// unsafe is forbidden\n#[doc = "unsafe is forbidden"]\n#[pymodule]\nfn module() {}'
        self.assertEqual(list(hygiene.rust_source_errors(path, safe, True, False)), [])
        for body in ("unsafe { f() }", "unsafe extern \"C\" {}", "#[unsafe(no_mangle)] fn f() {}"):
            with self.subTest(body=body):
                self.assertTrue(any("hand-written unsafe" in error for error in
                                    hygiene.rust_source_errors(path, body, False, False)))

    def test_wasm_binding_requires_forbid_and_both_bindings_check_source_size(self):
        wasm_root = f"{hygiene.WASM_BINDING}/src/lib.rs"
        self.assertTrue(any("missing #![forbid(unsafe_code)]" in error for error in
                            hygiene.rust_source_errors(wasm_root, "fn f() {}", True, False)))
        for binding in (hygiene.PYTHON_BINDING, hygiene.WASM_BINDING):
            with self.subTest(binding=binding):
                errors = hygiene.rust_source_errors(f"{binding}/src/mesh.rs", "\n" * 751, False, False)
                self.assertTrue(any("750-line ceiling" in error for error in errors))


class DependencyTests(unittest.TestCase):
    def test_exact_pins_are_rejected_in_composite_requirements(self):
        errors = list(hygiene.pin_errors("Cargo.toml", {
            "dependencies": {"allowed": "1.2", "exact": "=1.2.3"},
            "dev-dependencies": {"narrow": {"version": ">=1, =2.0.0"}},
        }))
        self.assertEqual(len(errors), 2)
        self.assertIn("dependencies.exact", errors[0])
        self.assertIn("dev-dependencies.narrow", errors[1])

    def test_python_binding_profiles_must_unwind(self):
        path = f"{hygiene.PYTHON_BINDING}/Cargo.toml"
        for package in (
            {},
            {"profile": False},
            {"profile": {"dev": {}, "release": {"panic": "unwind"}, "unexpected": True}},
        ):
            with self.subTest(package=package):
                self.assertEqual(list(hygiene.python_panic_errors(path, package)), [])
        for panic in ("abort", "invalid", "", False, 1):
            with self.subTest(panic=panic):
                package = {"profile": {"shipping": {"panic": panic}}}
                errors = list(hygiene.python_panic_errors(path, package))
                self.assertEqual(errors, [f"{path}: profile.shipping must unwind for the Python binding"])


class BindingPackageTests(unittest.TestCase):
    bindings = (hygiene.WASM_BINDING, hygiene.PYTHON_BINDING)
    version = "1.2.3"
    notice_name = "THIRD_PARTY_NOTICES.md"

    @classmethod
    def setUpClass(cls):
        text = (hygiene.ROOT / hygiene.WASM_BINDING / cls.notice_name).read_text(encoding="utf-8")
        cls.notice = "## encoding_rs " + text.split("\n## encoding_rs ", 1)[1].split("\n## ", 1)[0]

    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (self.root / "Cargo.toml").write_text(
            f'[workspace.package]\nversion = "{self.version}"\n', encoding="utf-8",
        )
        licenses = {
            name: (hygiene.ROOT / name).read_bytes() for name in ("LICENSE-APACHE", "LICENSE-MIT")
        }
        for name, content in licenses.items():
            (self.root / name).write_bytes(content)
        self.write_binding_versions(self.version)
        for binding in self.bindings:
            directory = self.root / binding
            (directory / "README.md").touch()
            (directory / self.notice_name).write_text(self.notice, encoding="utf-8")
            for name, content in licenses.items():
                (directory / name).write_bytes(content)
        packages = [
            {"manifest_path": str(self.root / binding / "Cargo.toml"), "publish": [], "targets": []}
            for binding in self.bindings
        ]
        self.enterContext(patch.object(hygiene, "ROOT", self.root))
        self.enterContext(patch.object(hygiene, "cargo_packages", return_value=packages))

    def write_binding_versions(self, version):
        for binding in self.bindings:
            directory = self.root / binding
            directory.mkdir(parents=True, exist_ok=True)
            (directory / "Cargo.toml").write_text(
                f'[workspace]\n[package]\nname = "{directory.name}"\nversion = "{version}"\npublish = false\n',
                encoding="utf-8",
            )
        (self.root / hygiene.WASM_BINDING / "package.json").write_text(
            f'{{"version": "{version}"}}\n', encoding="utf-8",
        )
        (self.root / hygiene.PYTHON_BINDING / "pyproject.toml").write_text(
            f'[project]\nversion = "{version}"\n', encoding="utf-8",
        )

    def test_python_checks_rust_files_outside_cargo_source_directories(self):
        paths = [f"{hygiene.PYTHON_BINDING}/{file}" for file in ("build.rs", "tests/ffi/unchecked.rs")]
        for relative in paths:
            source = self.root / relative
            source.parent.mkdir(parents=True, exist_ok=True)
            source.write_text("unsafe fn unchecked() {}\n", encoding="utf-8")
        self.assertCountEqual(hygiene.check_packages(), [
            f"{path}: hand-written unsafe is forbidden in the Python binding" for path in paths
        ])

    def test_bindings_require_readme_and_matching_workspace_licenses(self):
        errors = []
        for binding in self.bindings:
            directory = self.root / binding
            (directory / "README.md").unlink()
            (directory / "LICENSE-MIT").unlink()
            apache = directory / "LICENSE-APACHE"
            apache.write_bytes(apache.read_bytes() + b"\n")
            errors.extend([
                f"{binding}: missing README.md",
                f"{binding}: missing LICENSE-MIT",
                f"{binding}/LICENSE-APACHE: must match the workspace license",
            ])
        self.assertCountEqual(hygiene.check_packages(), errors)

    def test_bindings_require_the_full_encoding_rs_notice(self):
        for binding in self.bindings:
            path = self.root / binding / self.notice_name
            for case in ("missing", "empty", "incomplete", "wrong section"):
                with self.subTest(binding=binding, case=case):
                    if case == "missing":
                        path.unlink()
                    else:
                        text = {
                            "empty": " \n",
                            "incomplete": self.notice.replace("EVEN IF ADVISED", "IF ADVISED"),
                            "wrong section": self.notice.replace("## encoding_rs", "## other_crate"),
                        }[case]
                        path.write_text(text, encoding="utf-8")
                    errors = hygiene.check_packages()
                    self.assertEqual(len(errors), 1, errors)
                    [error] = errors
                    self.assertIn(f"{binding}/{self.notice_name}", error)
                    if case in ("incomplete", "wrong section"):
                        self.assertIn("encoding_rs LICENSE-WHATWG", error)
            path.write_text(self.notice, encoding="utf-8")
        self.assertEqual(hygiene.check_packages(), [])

    def test_bindings_reject_unexpected_license_and_notice_paths(self):
        errors = []
        for binding in self.bindings:
            for relative, text in (
                ("tests/licenses/TERMS.txt", "Third-party license\n"),
                (f"tests/{self.notice_name}", self.notice),
                ("tests/LICENSE-MIT", (self.root / "LICENSE-MIT").read_text(encoding="utf-8")),
            ):
                fixture = self.root / binding / relative
                fixture.parent.mkdir(parents=True, exist_ok=True)
                fixture.write_text(text, encoding="utf-8")
                errors.append(f"{binding}/{relative}: unexpected binding license or notice file")
        self.assertCountEqual(hygiene.check_packages(), errors)

    def test_binding_versions_must_match_workspace_even_when_they_match_each_other(self):
        self.write_binding_versions("1.2.4")
        files = [
            f"{hygiene.WASM_BINDING}/Cargo.toml",
            f"{hygiene.WASM_BINDING}/package.json",
            f"{hygiene.PYTHON_BINDING}/Cargo.toml",
            f"{hygiene.PYTHON_BINDING}/pyproject.toml",
        ]
        self.assertCountEqual(hygiene.check_packages(), [
            f"{file}: version must match workspace version ({self.version})" for file in files
        ])

    def test_generated_binding_files_are_excluded_from_source_policy(self):
        for binding, path, content in (
            (hygiene.WASM_BINDING, "node_modules/example/LICENSE", "Third-party license\n"),
            (hygiene.PYTHON_BINDING, ".venv/example/LICENSE", "Third-party license\n"),
            (hygiene.PYTHON_BINDING, "target/generated.rs", "unsafe fn generated() {}\n"),
        ):
            artifact = self.root / binding / path
            artifact.parent.mkdir(parents=True)
            artifact.write_text(content, encoding="utf-8")
        self.assertEqual(hygiene.check_packages(), [])


class PackageLicenseTests(unittest.TestCase):
    def test_cli_docs_rs_builds_all_features(self):
        package = hygiene.manifest(hygiene.ROOT / "crates/baozi-cli/Cargo.toml")["package"]
        self.assertIs(package.get("metadata", {}).get("docs", {}).get("rs", {}).get("all-features"),
                      True)

    def test_cli_manifest_and_license_are_checked_before_packaging(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            member = root / "crates/baozi-cli"
            member.mkdir(parents=True)
            (root / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            manifest = member / "Cargo.toml"
            manifest.write_text(
                '[package]\nname = "baozi-cli"\nversion.workspace = true\n', encoding="utf-8",
            )
            (member / "README.md").touch()
            for name in ("LICENSE-MIT", "LICENSE-APACHE"):
                license_bytes = (hygiene.ROOT / name).read_bytes()
                (root / name).write_bytes(license_bytes)
                (member / name).write_bytes(license_bytes + (b"\n" if name == "LICENSE-MIT" else b""))
            metadata = {"manifest_path": str(manifest), "publish": None, "targets": []}
            with (
                patch.object(hygiene, "ROOT", root),
                patch.object(hygiene, "cargo_packages", return_value=[metadata]),
            ):
                errors = hygiene.check_packages()
        self.assertEqual(len(errors), 2, errors)
        self.assertTrue(any("baozi-cli/Cargo.toml" in error and "docs.rs" in error for error in errors))
        self.assertTrue(any("baozi-cli/LICENSE-MIT" in error and "workspace" in error for error in errors))

    def test_publishable_crate_rejects_nested_non_workspace_license(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("LICENSE-MIT", "LICENSE-APACHE"):
                (root / name).write_bytes((hygiene.ROOT / name).read_bytes())
            fixtures = root / "crates/example/tests/fixtures"
            fixtures.mkdir(parents=True)
            mit = (root / "LICENSE-MIT").read_text(encoding="utf-8")
            (fixtures / "LICENSE-MIT.txt").write_text(
                mit.replace("Mingzhen Zhuang and Baozi contributors", "Fixture authors"),
                encoding="utf-8",
            )
            (fixtures / "OpenUSD-LICENSE.txt").write_text(
                "Tomorrow Open Source Technology License 1.0\n\n" + mit, encoding="utf-8"
            )
            (fixtures / "OpenUSD-NOTICE.txt").write_text("Third-party notice\n", encoding="utf-8")
            src = root / "crates/example/src"
            src.mkdir(parents=True)
            (src / "license.rs").write_text("pub const NAME: &str = \"MIT\";\n", encoding="utf-8")
            errors = list(hygiene.license_errors(fixtures.parent.parent, root))
            self.assertEqual(len(errors), 2)
            self.assertTrue(any("OpenUSD-LICENSE.txt" in error for error in errors))
            self.assertTrue(any("OpenUSD-NOTICE.txt" in error for error in errors))

    def test_facade_examples_reject_internal_baozi_crate_imports(self):
        errors = list(hygiene.rust_source_errors(
            "crates/baozi/examples/demo.rs",
            "use baozi_core::Scene;\nfn main() {}\n",
            False,
            False,
        ))
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("internal `baozi_*` crates", errors[0])
        self.assertEqual(
            list(hygiene.rust_source_errors(
                "crates/baozi/examples/demo.rs",
                "// mentions baozi_core::Scene in a comment\nuse baozi::Scene;\nfn main() {}\n",
                False,
                False,
            )),
            [],
        )

    def test_hygiene_forwards_a_local_placeholder_archive(self):
        archive = Path("local-baozi-0.0.1.crate")
        with (
            patch.object(hygiene, "check_packages", return_value=[]),
            patch.object(hygiene, "CHECKSUMS", {}),
            patch.object(hygiene.check_registry_state, "check") as check,
        ):
            self.assertEqual(hygiene.main(["--placeholder-archive", str(archive)]), 0)
        check.assert_called_once_with(release=False, placeholder_archive=archive)


if __name__ == "__main__":
    unittest.main()
