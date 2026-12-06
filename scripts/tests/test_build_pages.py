import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import call, patch

from scripts import bundle_cli_licenses
from web import build_pages


class PagesBuildTest(unittest.TestCase):
    def test_build_commands_use_offline_caches_when_requested(self):
        npm = "npm.cmd" if os.name == "nt" else "npm"
        for flags, installed, install_args in (
            (["--offline", "--locked", "--ci"], True, ["ci", "--offline"]),
            (["--offline"], False, ["ci", "--offline"]),
            (["--offline"], True, ["ci", "--offline"]),
            (["--locked"], False, ["install"]),
            (["--ci"], True, ["ci"]),
        ):
            with self.subTest(flags=flags, installed=installed), tempfile.TemporaryDirectory() as temporary:
                web = Path(temporary) / "web"
                app = web / "demo/app"
                if installed:
                    (app / "node_modules").mkdir(parents=True)
                    lock = app / "package-lock.json"
                    lock.write_text('{"lockfileVersion":3,"version":"1.0.0"}', encoding="utf-8")
                    installed_lock = app / "node_modules/.package-lock.json"
                    installed_lock.write_bytes(lock.read_bytes())
                    lock.write_text('{"lockfileVersion":3,"version":"2.0.0"}', encoding="utf-8")
                wasm_offline = []

                def record_environment(cmd, *, cwd, env, check):
                    if cmd[0] == "wasm-pack":
                        child_env = os.environ if env is None else env
                        wasm_offline.append(child_env.get("CARGO_NET_OFFLINE"))

                with (
                    patch.object(sys, "argv", ["build_pages.py", *flags]),
                    patch.dict(os.environ, {"CARGO_NET_OFFLINE": "false"}),
                    patch.object(build_pages, "WEB_DIR", web),
                    patch.object(build_pages, "APP_DIR", app),
                    patch.object(build_pages, "WASM_DIR", web / "demo/wasm"),
                    patch.object(build_pages, "assemble"),
                    patch.object(build_pages.subprocess, "run", side_effect=record_environment) as run,
                ):
                    build_pages.main()
                    self.assertEqual(os.environ["CARGO_NET_OFFLINE"], "false")

                offline = "--offline" in flags
                wasm = ["wasm-pack", "build", "--target", "web", "--release", "--out-dir", "pkg"]
                if offline:
                    wasm.extend(["--mode", "no-install"])
                if "--locked" in flags:
                    wasm.extend(["--", "--locked"])
                commands = [wasm]
                if install_args:
                    commands.append([npm, *install_args])
                commands.append([npm, "run", "build"])
                self.assertEqual([invocation.args[0] for invocation in run.call_args_list], commands)
                self.assertEqual(wasm_offline, ["true" if offline else "false"])


class PagesLicensesTest(unittest.TestCase):
    def test_offline_assembly_ships_the_full_mapbox_isc_notice(self):
        repository = Path(build_pages.__file__).resolve().parents[1]
        binding_notices = (repository / "bindings/baozi-wasm/THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8")
        earcut = binding_notices.split("\n## earcut ", 1)[1].split("\n## ", 1)[0]
        isc = earcut.split("--- LICENSE-ISC ---\n", 1)[1].split("\n--- ", 1)[0]
        self.assertIn("Copyright (c) 2016, Mapbox", isc)
        self.assertIn("OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF", isc)

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            app = root / "app"
            (app / "dist").mkdir(parents=True)
            (app / "dist/index.html").write_bytes((build_pages.APP_DIR / "index.html").read_bytes())
            three = app / "node_modules/three"
            three.mkdir(parents=True)
            (three / "LICENSE").write_text("Three.js MIT license fixture\n", encoding="utf-8")
            package = root / "earcut"
            package.mkdir()
            (package / "LICENSE-ISC").write_text(isc, encoding="utf-8")
            (package / "LICENSE-MIT").write_text("MIT license fixture\n", encoding="utf-8")
            dependency = {
                "name": "earcut", "version": "0.4.12",
                "manifest_path": str(package / "Cargo.toml"),
                "license": "MIT AND ISC", "license_file": None, "source": bundle_cli_licenses.CRATES_IO,
            }
            cargo_calls = []

            def cargo_output(cmd, *, cwd, encoding):
                cargo_calls.append((cmd[:2], cwd, os.environ.get("CARGO_NET_OFFLINE")))
                self.assertIn("wasm32-unknown-unknown", cmd)
                if cmd[1] == "tree":
                    self.assertIn("baozi-web-demo", cmd)
                    return "baozi-web-demo v0.2.0\nearcut v0.4.12\n"
                return json.dumps({"packages": [dependency]})

            dist = root / "dist"
            npm = "npm.cmd" if os.name == "nt" else "npm"
            with (
                patch.object(sys, "argv", ["build_pages.py", "--offline", "--locked", "--skip-wasm"]),
                patch.dict(os.environ, {"CARGO_NET_OFFLINE": "false"}),
                patch.object(build_pages, "DIST_DIR", dist),
                patch.object(build_pages, "APP_DIR", app),
                patch.object(build_pages, "run") as run,
                patch.object(build_pages, "stage_showcase_samples") as stage,
                patch.object(bundle_cli_licenses.subprocess, "check_output", side_effect=cargo_output),
            ):
                build_pages.main()
                self.assertEqual(os.environ["CARGO_NET_OFFLINE"], "false")

            notices = (dist / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8")
            self.assertIn("## earcut 0.4.12", notices)
            self.assertIn(isc, notices)
            self.assertIn("Three.js MIT license fixture", notices)
            for relative, prefix in [("index.html", "."), ("demo/index.html", "..")]:
                self.assertIn(
                    f'href="{prefix}/THIRD_PARTY_NOTICES.md"',
                    (dist / relative).read_text(encoding="utf-8"),
                )
            self.assertEqual(run.call_args_list, [call([npm, "ci", "--offline"], app), call([npm, "run", "build"], app)])
            stage.assert_not_called()
            self.assertEqual(cargo_calls, [
                (["cargo", "tree"], build_pages.WASM_DIR, "true"),
                (["cargo", "metadata"], build_pages.WASM_DIR, "true"),
            ])
