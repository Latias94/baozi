from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import sys
import tarfile
import unittest
from unittest.mock import call, patch
from urllib.error import HTTPError


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_semver


class PatchBaselineTests(unittest.TestCase):
    def test_patch_uses_latest_lower_unyanked_version_on_its_minor_line(self):
        rows = [
            {"vers": version, "yanked": version == "0.12.11"}
            for version in ("0.12.9", "0.11.99", "0.12.10", "0.12.11", "0.12.12", "0.13.0",
                            "0.12.12-rc.1", "0.0.1")
        ]
        self.assertEqual(check_semver.latest_patch_baseline("0.12.12", rows), "0.12.10")
        self.assertIsNone(check_semver.latest_patch_baseline("0.12.0", rows))
        self.assertIsNone(check_semver.latest_patch_baseline("0.14.1", rows))
        with self.assertRaises(ValueError):
            check_semver.version_tuple("0.0.1")

    def test_index_treats_only_not_found_as_missing(self):
        for code in (404, 503):
            error = HTTPError("https://index.crates.io/ba/oz/baozi-cli", code, "test", None, None)
            with (
                self.subTest(code=code),
                error,
                patch.object(check_semver, "urlopen", side_effect=error),
            ):
                if code == 404:
                    self.assertEqual(check_semver.index_rows("baozi-cli"), [])
                else:
                    with self.assertRaises(HTTPError):
                        check_semver.index_rows("baozi-cli")

    def test_cli_requires_a_baseline_before_checking_library_features(self):
        packages = [
            {"name": "baozi", "publish": None, "targets": [{"kind": ["lib"]}], "features": {}},
            {"name": "baozi-cli", "publish": None, "targets": [{"kind": ["bin"]}], "features": {}},
        ]
        facade = {"vers": "0.1.0", "yanked": False, "features": {"old-feature": []}}
        yanked_cli = {"vers": "0.1.0", "yanked": True}
        for cli_rows in ([], [yanked_cli]):
            with (
                self.subTest(cli_rows=cli_rows),
                patch.object(check_semver, "index_rows", side_effect=[[facade], cli_rows]),
                patch.object(check_semver.subprocess, "run") as run,
                self.assertRaisesRegex(SystemExit, "missing baozi-cli 0.1.0"),
            ):
                check_semver.check_packages("0.1.0", packages)
            run.assert_not_called()

    def test_proc_macro_requires_a_published_baseline_without_rustdoc_comparison(self):
        packages = [
            {"name": "baozi-eval", "publish": None, "targets": [{"kind": ["lib"]}],
             "features": {"default": [], "derive": ["dep:baozi-eval-derive"]}},
            {"name": "baozi-eval-derive", "publish": None, "targets": [{"kind": ["proc-macro"]}],
             "features": {}},
        ]
        regular = {"vers": "0.1.0", "yanked": False,
                   "features2": {"derive": ["dep:baozi-eval-derive"]}}
        macro = {"vers": "0.1.0", "yanked": False}
        with (
            patch.object(check_semver, "index_rows", side_effect=[[regular], []]),
            patch.object(check_semver.subprocess, "run") as run,
            self.assertRaisesRegex(SystemExit, "missing baozi-eval-derive 0.1.0"),
        ):
            check_semver.check_packages("0.1.0", packages)
        run.assert_not_called()
        with (
            patch.object(check_semver, "index_rows", side_effect=[[regular], [macro]]),
            patch.object(check_semver.subprocess, "run") as run,
        ):
            check_semver.check_packages("0.1.0", packages)
        self.assertEqual(run.call_args_list, [
            call(["cargo", "semver-checks", "check-release", "--baseline-version", "0.1.0",
                  "--package", "baozi-eval", feature_mode], cwd=check_semver.ROOT, check=True)
            for feature_mode in ("--all-features", "--default-features")
        ])

    def test_patch_rejects_a_removed_feature_or_default(self):
        published = {"vers": "0.1.0", "yanked": False, "features": {"default": ["base"], "base": []},
                     "features2": {"codec": ["dep:codec"]}}
        package = {"name": "baozi", "publish": None, "targets": [{"kind": ["lib"]}]}
        for features, problem in (
            ({"default": ["base"], "base": []}, "removed features: codec"),
            ({"default": [], "base": [], "codec": ["dep:codec"]}, "removed default features: base"),
            ({"default": ["base", "codec"], "base": [], "codec": ["dep:codec"]},
             "added default features: codec"),
        ):
            with (
                self.subTest(problem=problem),
                patch.object(check_semver, "index_rows", return_value=[published]),
                patch.object(check_semver.subprocess, "run") as run,
                self.assertRaisesRegex(SystemExit, problem),
            ):
                check_semver.check_packages("0.1.0", [{**package, "features": features}])
            run.assert_not_called()

    def test_patch_rejects_weakened_composite_features(self):
        legacy = {"default": ["all-formats"], "all-formats": ["format-gltf", "format-3mf"],
                  "format-gltf": []}
        extended = {"format-3mf": ["dep:baozi-format-3mf", "baozi-export?/format-3mf"]}
        published = {"vers": "0.1.0", "yanked": False, "features": legacy, "features2": extended}
        for feature, surviving, removed in (
            ("all-formats", ["format-3mf"], "format-gltf"),
            ("format-3mf", ["dep:baozi-format-3mf"], "baozi-export?/format-3mf"),
        ):
            package = {"name": "baozi", "publish": None, "targets": [{"kind": ["lib"]}],
                       "features": {**legacy, **extended, feature: surviving}}
            with self.subTest(feature=feature):
                with (
                    patch.object(check_semver, "index_rows", return_value=[published]),
                    patch.object(check_semver.subprocess, "run") as run,
                    self.assertRaises(SystemExit) as failure,
                ):
                    check_semver.check_packages("0.1.0", [package])
                self.assertIn(feature, str(failure.exception))
                self.assertIn(removed, str(failure.exception))
                run.assert_not_called()

    def test_derive_consumer_runs_the_exact_archived_example(self):
        baseline = "0.1.0"
        old_source = b"fn main() { println!(\"baseline\"); }\n"
        packed = BytesIO()
        with tarfile.open(fileobj=packed, mode="w:gz") as archive:
            member = tarfile.TarInfo(f"baozi-{baseline}/examples/engine_vertex_layout.rs")
            member.size = len(old_source)
            archive.addfile(member, BytesIO(old_source))
        content = packed.getvalue()

        def run_consumer(command, *, cwd, check):
            self.assertEqual(command, ["cargo", "run", "--locked"])
            self.assertTrue(check)
            self.assertNotEqual(cwd, check_semver.ROOT)
            self.assertEqual((cwd / "src/main.rs").read_bytes(), old_source)

        derive_manifest = check_semver.ROOT / "crates/baozi-eval-derive/Cargo.toml"
        with (
            patch.object(check_semver, "urlopen", side_effect=[BytesIO(content) for _ in range(3)]) as fetch,
            patch.object(check_semver.subprocess, "check_output") as cargo_metadata,
            patch.object(check_semver.subprocess, "run", side_effect=run_consumer) as run,
        ):
            digest = sha256(content).hexdigest()
            with self.assertRaisesRegex(SystemExit, "checksum mismatch"):
                check_semver.check_derive_consumer(baseline, "0" * 64)
            cargo_metadata.assert_not_called()

            cargo_metadata.return_value = json.dumps({"packages": [
                {"name": "baozi-eval-derive", "manifest_path": "registry/baozi-eval-derive/Cargo.toml"},
            ]})
            with self.assertRaisesRegex(SystemExit, "did not resolve the candidate"):
                check_semver.check_derive_consumer(baseline, digest)
            run.assert_not_called()

            cargo_metadata.return_value = json.dumps({"packages": [
                {"name": "baozi-eval-derive", "manifest_path": str(derive_manifest)},
            ]})
            check_semver.check_derive_consumer(baseline, digest)
            self.assertEqual(run.call_count, 1)
            self.assertEqual(
                fetch.call_args.args[0].full_url,
                f"https://static.crates.io/crates/baozi/baozi-{baseline}.crate",
            )


if __name__ == "__main__":
    unittest.main()
