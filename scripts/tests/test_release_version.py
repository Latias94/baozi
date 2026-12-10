import json
from pathlib import Path
import sys
import tempfile
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import release_version


def write_fixture_repo(root: Path, version: str = "0.2.1") -> None:
    files = {
        "Cargo.toml": (
            "[workspace.package]\n"
            f'version = "{version}"\n'
            'repository = "https://github.com/Latias94/baozi"\n'
            "\n"
            "[workspace.dependencies]\n"
            f'baozi-core = {{ path = "crates/baozi-core", version = "{version}" }}\n'
            f'baozi = {{ path = "crates/baozi", version = "{version}" }}\n'
        ),
        "integrations/baozi-bevy/Cargo.toml": (
            "[package]\n"
            'name = "baozi-bevy"\n'
            f'version = "{version}"\n'
            "\n"
            "[dependencies]\n"
            f'baozi = {{ path = "../../crates/baozi", version = "{version}" }}\n'
        ),
        "bindings/baozi-python/Cargo.toml": (
            "[package]\n"
            'name = "baozi-python"\n'
            f'version = "{version}"\n'
            "\n"
            "[dependencies]\n"
            f'baozi = {{ path = "../../crates/baozi", version = "{version}" }}\n'
        ),
        "bindings/baozi-wasm/Cargo.toml": (
            "[package]\n"
            'name = "baozi-wasm"\n'
            f'version = "{version}"\n'
            "\n"
            "[dependencies]\n"
            f'baozi = {{ path = "../../crates/baozi", version = "{version}" }}\n'
        ),
        "web/demo/wasm/Cargo.toml": (
            "[package]\n"
            'name = "baozi-web-demo"\n'
            f'version = "{version}"\n'
            "\n"
            "[dependencies]\n"
            f'baozi = {{ path = "../../../crates/baozi", version = "{version}" }}\n'
        ),
        "fuzz/Cargo.toml": (
            "[package]\n"
            'name = "baozi-fuzz"\n'
            'version = "0.0.0"\n'
            "\n"
            "[dependencies]\n"
            f'baozi = {{ path = "../crates/baozi", version = "{version}" }}\n'
            'baozi-semantic-oracle-consumer = { path = "../tools/consumers/semantic-oracle", version = "0.0.0" }\n'
        ),
        "bindings/baozi-python/pyproject.toml": (
            "[project]\n"
            'name = "baozi3d"\n'
            f'version = "{version}"\n'
        ),
        "bindings/baozi-wasm/package.json": json.dumps(
            {"name": "@baozi3d/wasm", "version": version}, indent=2
        )
        + "\n",
        "web/demo/app/package.json": json.dumps(
            {"name": "baozi-web-demo-app", "version": version}, indent=2
        )
        + "\n",
        "bindings/baozi-wasm/package-lock.json": json.dumps(
            {"name": "@baozi3d/wasm", "version": version, "packages": {"": {"version": version}}},
            indent=2,
        )
        + "\n",
        "web/demo/app/package-lock.json": json.dumps(
            {
                "name": "baozi-web-demo-app",
                "version": version,
                "packages": {"": {"version": version}},
            },
            indent=2,
        )
        + "\n",
        "docs/release/registry-state.toml": (
            f'version = "{version}"\n'
            f'tag = "v{version}"\n'
        ),
        "web/site/index.html": (
            f'<html><body><span class="version-pill">v{version}</span></body></html>\n'
        ),
    }
    for rel, content in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8", newline="\n")


class ReleaseVersionTests(unittest.TestCase):
    def test_canonical_version_accepts_stable_and_prerelease_and_rejects_bad(self):
        self.assertEqual(release_version.canonical_version("0.2.1"), "0.2.1")
        self.assertEqual(release_version.canonical_version("1.0.0-rc.1"), "1.0.0-rc.1")
        self.assertEqual(
            release_version.canonical_version("v0.2.2", allow_v_prefix=True), "0.2.2"
        )
        for bad in ("v0.2.2", "0.2", "0.2.1-dev.1", "01.2.3", "0.2.1+build"):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    release_version.canonical_version(bad)

    def test_set_and_check_versions_round_trip_without_touching_unpublished_tools(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        write_fixture_repo(root, "0.2.1")
        self.assertEqual(release_version.check_versions("0.2.1", root=root), [])

        release_version.set_versions("0.2.2", root=root, update_locks=False)
        self.assertEqual(release_version.check_versions("0.2.2", root=root), [])
        fuzz_text = (root / "fuzz/Cargo.toml").read_text(encoding="utf-8")
        self.assertIn('baozi-semantic-oracle-consumer = { path = "../tools/consumers/semantic-oracle", version = "0.0.0" }', fuzz_text)
        self.assertIn('baozi = { path = "../crates/baozi", version = "0.2.2" }', fuzz_text)

    def test_check_detects_single_manifest_drift(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        write_fixture_repo(root, "0.2.1")
        site = root / "web/site/index.html"
        site.write_text('<span class="version-pill">v0.2.0</span>\n', encoding="utf-8")
        errors = release_version.check_versions("0.2.1", root=root)
        self.assertEqual(len(errors), 1)
        self.assertIn("web/site/index.html", errors[0])

    def test_live_workspace_versions_are_synchronized(self):
        expected = release_version.workspace_version()
        self.assertEqual(release_version.check_versions(expected, check_locks=True), [])

    def test_check_locks_detects_stale_cargo_lock_without_network(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        write_fixture_repo(root, "0.2.1")
        for rel, pkg_name in (
            ("Cargo.lock", "baozi"),
            ("integrations/baozi-bevy/Cargo.lock", "baozi-bevy"),
            ("bindings/baozi-python/Cargo.lock", "baozi-python"),
            ("bindings/baozi-wasm/Cargo.lock", "baozi-wasm"),
            ("web/demo/wasm/Cargo.lock", "baozi-web-demo"),
            ("fuzz/Cargo.lock", "baozi"),
        ):
            (root / rel).write_text(
                f'[[package]]\nname = "{pkg_name}"\nversion = "0.2.1"\n',
                encoding="utf-8",
            )
        self.assertEqual(release_version.check_versions("0.2.1", root=root, check_locks=True), [])
        (root / "bindings/baozi-python/Cargo.lock").write_text(
            '[[package]]\nname = "baozi-python"\nversion = "0.2.0"\n',
            encoding="utf-8",
        )
        errors = release_version.check_versions("0.2.1", root=root, check_locks=True)
        self.assertEqual(len(errors), 1)
        self.assertIn("bindings/baozi-python/Cargo.lock", errors[0])


if __name__ == "__main__":
    unittest.main()
