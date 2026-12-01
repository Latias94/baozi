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
        self.assertEqual(list(hygiene.python_panic_errors(path, {})), [])
        unwind = {"profile": {"release": {"panic": "unwind"}}}
        self.assertEqual(list(hygiene.python_panic_errors(path, unwind)), [])
        abort = {"profile": {"shipping": {"panic": "abort"}}}
        errors = list(hygiene.python_panic_errors(path, abort))
        self.assertEqual(errors, [f"{path}: profile.shipping must unwind for the Python binding"])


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
