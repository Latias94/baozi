from pathlib import Path
import sys
import tempfile
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import verify_release_changelog as changelog


SAMPLE = """# Changelog

## [Unreleased]

- Pending work.

## [0.2.1] - 2026-12-10

Patch summary line.

### Fixed

- Fixed a bug.

## [0.2.0] - 2026-12-09

Initial 0.2 release.

[Unreleased]: https://github.com/Latias94/baozi/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/Latias94/baozi/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/Latias94/baozi/compare/v0.1.0...v0.2.0
"""


class VerifyReleaseChangelogTests(unittest.TestCase):
    def test_parse_and_render_with_channels_and_checksums(self):
        date, body = changelog.parse_release_section(SAMPLE, "0.2.1", require_date=True)
        self.assertEqual(date, "2026-12-10")
        self.assertIn("Fixed a bug.", body)
        self.assertNotIn("Initial 0.2 release.", body)

        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        sums = root / "SHA256SUMS"
        sums.write_text("deadbeef  baozi-0.2.1-x86_64-unknown-linux-gnu.tar.gz\n", encoding="utf-8")

        notes = changelog.render_release_notes(
            SAMPLE, "0.2.1", sha256sums=sums, include_channels=True
        )
        self.assertIn("Verified Distribution Channels", notes)
        self.assertIn("pip install baozi3d==0.2.1", notes)
        self.assertIn("npm install @baozi3d/wasm@0.2.1", notes)
        self.assertIn("deadbeef  baozi-0.2.1-x86_64-unknown-linux-gnu.tar.gz", notes)
        self.assertIn(
            "**Full Changelog**: https://github.com/Latias94/baozi/compare/v0.2.0...v0.2.1", notes
        )

    def test_missing_date_or_link_or_section_raises(self):
        undated = SAMPLE.replace("## [0.2.1] - 2026-12-10", "## [0.2.1]")
        self.assertEqual(changelog.parse_release_section(undated, "0.2.1")[0], None)
        with self.assertRaisesRegex(ValueError, "YYYY-MM-DD"):
            changelog.parse_release_section(undated, "0.2.1", require_date=True)

        no_link = SAMPLE.replace(
            "[0.2.1]: https://github.com/Latias94/baozi/compare/v0.2.0...v0.2.1\n", ""
        )
        with self.assertRaisesRegex(ValueError, "comparison link"):
            changelog.parse_release_section(no_link, "0.2.1", require_date=True)

        with self.assertRaisesRegex(ValueError, "missing a heading"):
            changelog.parse_release_section(SAMPLE, "0.9.9", require_date=True)

    def test_duplicate_heading_and_empty_body_rejected(self):
        dup = SAMPLE + "\n## [0.2.1] - 2026-12-10\n\nDuplicate.\n"
        with self.assertRaisesRegex(ValueError, "duplicate"):
            changelog.parse_release_section(dup, "0.2.1")

        empty = "## [0.2.1] - 2026-12-10\n\n## [0.2.0] - 2026-12-09\n\nBody.\n[0.2.1]: https://example.com\n"
        with self.assertRaisesRegex(ValueError, "empty body"):
            changelog.parse_release_section(empty, "0.2.1")


if __name__ == "__main__":
    unittest.main()
