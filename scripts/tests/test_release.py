from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_semver
from package_cli import TARGETS, archive, archive_name, verify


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
            redirect_stdout(StringIO()),
        ):
            check_semver.check_packages("0.1.0", packages)
        run.assert_called_once_with(
            ["cargo", "semver-checks", "check-release", "--baseline-version", "0.1.0",
             "--package", "baozi-eval", "--all-features"],
            cwd=check_semver.ROOT, check=True,
        )

    def test_patch_rejects_a_removed_feature_or_default(self):
        published = {"vers": "0.1.0", "yanked": False, "features": {"default": ["base"], "base": []},
                     "features2": {"codec": ["dep:codec"]}}
        package = {"name": "baozi", "publish": None, "targets": [{"kind": ["lib"]}]}
        for features, problem in (
            ({"default": ["base"], "base": []}, "removed features: codec"),
            ({"default": [], "base": [], "codec": ["dep:codec"]}, "removed default features: base"),
        ):
            with (
                self.subTest(problem=problem),
                patch.object(check_semver, "index_rows", return_value=[published]),
                patch.object(check_semver.subprocess, "run") as run,
                self.assertRaisesRegex(SystemExit, problem),
            ):
                check_semver.check_packages("0.1.0", [{**package, "features": features}])
            run.assert_not_called()


class NativeArchiveTests(unittest.TestCase):
    def test_archives_contain_binary_and_notices_and_reject_changed_bytes(self):
        version = "0.1.0"
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            binary = folder / "input"
            binary.write_bytes(b"packaged executable bytes")
            with patch("package_cli.subprocess.check_output", return_value=f"baozi {version}\n"):
                for target in TARGETS:
                    archive(folder, version, target, binary)
                    path = folder / archive_name(version, target)
                    notices = {"README.md", "LICENSE-APACHE", "LICENSE-MIT", "THIRD_PARTY_NOTICES.md"}
                    if path.suffix == ".zip":
                        with zipfile.ZipFile(path) as packed:
                            self.assertEqual(set(packed.namelist()), notices | {"baozi.exe"})
                            self.assertEqual(packed.read("baozi.exe"), binary.read_bytes())
                    else:
                        with tarfile.open(path) as packed:
                            self.assertEqual(set(packed.getnames()), notices | {"baozi"})
                            self.assertEqual(packed.extractfile("baozi").read(), binary.read_bytes())
            pristine = path.read_bytes()
            path.write_bytes(pristine + b"changed")
            with self.assertRaisesRegex(SystemExit, "checksum mismatch"):
                verify(folder, version)
            self.assertFalse((folder / "SHA256SUMS").exists())
            path.write_bytes(pristine)
            verify(folder, version)
            entries = (folder / "SHA256SUMS").read_text(encoding="ascii").splitlines()
            self.assertEqual([line.split()[1] for line in entries],
                             [archive_name(version, target) for target in TARGETS])
            self.assertEqual(list(folder.glob("*.sha256")), [])


if __name__ == "__main__":
    unittest.main()
