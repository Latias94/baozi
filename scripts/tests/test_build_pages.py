from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts import bundle_cli_licenses
from web import build_pages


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
            dist = root / "dist"
            with (
                patch.object(build_pages, "DIST_DIR", dist),
                patch.object(build_pages, "APP_DIR", app),
                patch.object(bundle_cli_licenses, "selected_dependencies", return_value=[dependency]) as select,
            ):
                build_pages.assemble(include_showcase=False, locked=True)

            notices = (dist / "THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8")
            self.assertIn("## earcut 0.4.12", notices)
            self.assertIn(isc, notices)
            self.assertIn("Three.js MIT license fixture", notices)
            for relative, prefix in [("index.html", "."), ("demo/index.html", "..")]:
                self.assertIn(
                    f'href="{prefix}/THIRD_PARTY_NOTICES.md"',
                    (dist / relative).read_text(encoding="utf-8"),
                )
            select.assert_called_once_with(
                build_pages.WASM_DIR, "wasm32-unknown-unknown", package_name="baozi-web-demo",
            )
