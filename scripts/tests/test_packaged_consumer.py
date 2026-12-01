import json
from pathlib import Path
from subprocess import CompletedProcess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import call, patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_packaged_consumer as packaged


class PackagedConsumerTests(unittest.TestCase):
    def setUp(self):
        self.directory = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.archive = self.directory / "archives" / "baozi-0.1.0"
        (self.archive / "nested").mkdir(parents=True)
        self.local = {"baozi": self.archive}
        self.package = {
            "name": "baozi",
            "source": None,
            "manifest_path": str(self.archive / "nested" / ".." / "Cargo.toml"),
        }

    def test_usd_archive_rejects_vendor_member_paths_before_extraction(self):
        name = "baozi-format-usd"
        base = f"{name}-0.1.0"
        workspace = self.directory / "workspace"
        (workspace / name).mkdir(parents=True)
        (workspace / "Cargo.toml").write_text(
            f'[workspace]\nmembers = ["{name}"]\n[workspace.package]\nversion = "0.1.0"\n',
            encoding="utf-8",
        )
        (workspace / name / "Cargo.toml").write_text(f'[package]\nname = "{name}"\n', encoding="utf-8")
        destination = self.directory / "smoke"
        for path in ("notices/Embedded-PiXaR.txt", "vendor/OpEnUsD/data.bin"):
            with self.subTest(path=path):
                member = f"{base}/{path}"
                with tarfile.open(self.directory / f"{base}.crate", "w:gz") as archive:
                    archive.addfile(tarfile.TarInfo(f"{base}/Cargo.toml"))
                    archive.addfile(tarfile.TarInfo(member))
                with patch.object(packaged, "ROOT", workspace), self.assertRaises(SystemExit) as error:
                    packaged.check(self.directory, destination, ["cargo", "+1.95.0"])
                self.assertIn(member, str(error.exception))
                self.assertFalse((destination / "archives" / base).exists())

    def test_resolution_canonicalizes_paths_and_requires_archives(self):
        metadata = {"packages": [self.package]}
        packaged.check_resolution(metadata, self.local, {"baozi"})
        with self.assertRaisesRegex(SystemExit, "Missing packaged dependencies: baozi-cli"):
            packaged.check_resolution(metadata, self.local, {"baozi", "baozi-cli"})

    def test_resolution_rejects_fallback_even_when_the_archive_is_also_present(self):
        for name, source, folder in (
            ("baozi", "registry+https://github.com/rust-lang/crates.io-index", "registry"),
            ("baozi-core", None, "source-workspace"),
        ):
            with self.subTest(folder=folder):
                fallback = {
                    "name": name,
                    "source": source,
                    "manifest_path": str(self.directory / folder / "Cargo.toml"),
                }
                with self.assertRaisesRegex(SystemExit, "resolved outside the packaged closure"):
                    packaged.check_resolution(
                        {"packages": [fallback, self.package]}, self.local, {"baozi"},
                    )

    def test_resolution_rejects_a_registry_version_not_in_the_packaged_lock(self):
        lock = self.directory / "Cargo.lock"
        seed = (
            'version = 4\n[[package]]\nname = "itoa"\nversion = "1.0.18"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
        )
        lock.write_text(seed, encoding="utf-8")

        def fetch(command, **kwargs):
            lock.write_text(seed.replace("1.0.18", "1.0.19"), encoding="utf-8")
            return CompletedProcess(command, 0)

        with (
            patch.object(packaged.subprocess, "run", side_effect=fetch),
            patch.object(packaged.subprocess, "check_output") as metadata,
            self.assertRaisesRegex(SystemExit, "not pinned by the packaged Cargo.lock: itoa 1.0.19"),
        ):
            packaged.resolve(["cargo", "+1.95.0"], self.directory, self.local, {"baozi"})
        metadata.assert_not_called()

    def test_cached_resolution_avoids_unnecessary_index_updates(self):
        (self.directory / "Cargo.lock").write_text("version = 4\n", encoding="utf-8")
        fetch = ["cargo", "+1.95.0", "fetch"]
        for cached in (True, False):
            with (
                self.subTest(cached=cached),
                patch.object(packaged.subprocess, "run") as run,
                patch.object(packaged.subprocess, "check_output",
                             return_value=json.dumps({"packages": [self.package]})),
            ):
                run.return_value = CompletedProcess([*fetch, "--offline"], 0 if cached else 101)
                packaged.resolve(["cargo", "+1.95.0"], self.directory, self.local, {"baozi"})
                expected = [call([*fetch, "--offline"], cwd=self.directory, capture_output=True)]
                if not cached:
                    expected.append(call(fetch, cwd=self.directory, check=True))
                self.assertEqual(run.call_args_list, expected)


if __name__ == "__main__":
    unittest.main()
