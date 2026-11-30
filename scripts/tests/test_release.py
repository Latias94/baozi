from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import sys
import tarfile
import tomllib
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

    def test_derive_consumer_runs_both_exact_archived_examples(self):
        baseline = "0.1.0"
        sources = {
            "engine_vertex_layout": b'fn main() { println!("layout"); }\n',
            "retro_archive": b'fn main() { println!("archive"); }\n',
        }
        packed = BytesIO()
        with tarfile.open(fileobj=packed, mode="w:gz") as archive:
            for name, source in sources.items():
                member = tarfile.TarInfo(f"baozi-{baseline}/examples/{name}.rs")
                member.size = len(source)
                archive.addfile(member, BytesIO(source))
        content = packed.getvalue()

        def run_consumer(command, *, cwd, check):
            self.assertEqual(command[:-1], ["cargo", "run", "--locked", "--bin"])
            self.assertTrue(check)
            self.assertNotEqual(cwd, check_semver.ROOT)
            name = command[-1]
            self.assertEqual((cwd / f"src/bin/{name}.rs").read_bytes(), sources[name])
            self.assertEqual(list((cwd / "src/bin").glob("*.rs")), [cwd / f"src/bin/{name}.rs"])

        packages = [
            {"name": name, "manifest_path": str(check_semver.ROOT / "crates" / name / "Cargo.toml")}
            for name in ("baozi-eval-derive", "baozi-binary-derive")
        ]
        def resolve_consumer(command, *, cwd):
            self.assertEqual(command, ["cargo", "metadata", "--format-version", "1"])
            manifest = tomllib.loads((cwd / "Cargo.toml").read_text(encoding="utf-8"))
            dependency = manifest["dependencies"]["baozi"]
            self.assertIs(dependency["default-features"], False)
            self.assertEqual(dependency["features"], list(check_semver.DERIVE_EXAMPLES[cwd.name]))
            return json.dumps({"packages": [packages[int(cwd.name == "retro_archive")]]})

        def drifted_lockfile(command, *, cwd):
            with (cwd / "Cargo.lock").open("a", encoding="utf-8") as lock:
                lock.write('\n[[package]]\nname = "unpinned"\nversion = "2.0.0"\n'
                           'source = "registry+https://github.com/rust-lang/crates.io-index"\n')
            return resolve_consumer(command, cwd=cwd)

        with (
            patch.object(check_semver, "urlopen", side_effect=[BytesIO(content) for _ in range(4)]) as fetch,
            patch.object(check_semver.subprocess, "check_output") as cargo_metadata,
            patch.object(check_semver.subprocess, "run", side_effect=run_consumer) as run,
        ):
            digest = sha256(content).hexdigest()
            with self.assertRaisesRegex(SystemExit, "checksum mismatch"):
                check_semver.check_derive_consumer(baseline, "0" * 64)
            cargo_metadata.assert_not_called()

            cargo_metadata.return_value = json.dumps({"packages": [{
                **packages[0], "manifest_path": "registry/baozi-eval-derive/Cargo.toml",
            }]})
            with self.assertRaisesRegex(SystemExit, "did not resolve the candidate baozi-eval-derive"):
                check_semver.check_derive_consumer(baseline, digest)
            run.assert_not_called()

            cargo_metadata.side_effect = drifted_lockfile
            with self.assertRaisesRegex(SystemExit, "workspace Cargo.lock: unpinned 2.0.0"):
                check_semver.check_derive_consumer(baseline, digest)
            run.assert_not_called()

            cargo_metadata.side_effect = resolve_consumer
            check_semver.check_derive_consumer(baseline, digest)
            self.assertEqual([entry.args[0][-1] for entry in run.call_args_list], list(sources))
            self.assertEqual(
                fetch.call_args.args[0].full_url,
                f"https://static.crates.io/crates/baozi/baozi-{baseline}.crate",
            )


if __name__ == "__main__":
    unittest.main()
