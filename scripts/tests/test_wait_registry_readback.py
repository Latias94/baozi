from pathlib import Path
import sys
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import wait_registry_readback as readback


class WaitRegistryReadbackTests(unittest.TestCase):
    def test_sparse_index_prefix_rules(self):
        self.assertEqual(readback._sparse_index_prefix("a"), "1")
        self.assertEqual(readback._sparse_index_prefix("ab"), "2")
        self.assertEqual(readback._sparse_index_prefix("abc"), "3/a")
        self.assertEqual(readback._sparse_index_prefix("baozi-cli"), "ba/oz")

    def test_check_crates_requires_both_sparse_index_and_api_and_caches_confirmed(self):
        confirmed: set[str] = set()
        with (
            patch.object(readback, "_crate_in_sparse_index", side_effect=[True, False]) as sparse,
            patch.object(
                readback,
                "_get_json",
                return_value={"version": {"num": "0.2.1", "yanked": False}},
            ) as api,
        ):
            ok, msg = readback.check_crates(
                "0.2.1", crates=("baozi-core", "baozi-cli"), confirmed=confirmed
            )
            self.assertFalse(ok)
            self.assertIn("baozi-cli", msg)
            self.assertEqual(confirmed, {"baozi-core"})
            self.assertEqual(sparse.call_count, 2)
            self.assertEqual(api.call_count, 1)

        with (
            patch.object(readback, "_crate_in_sparse_index", return_value=True) as sparse,
            patch.object(
                readback,
                "_get_json",
                return_value={"version": {"num": "0.2.1", "yanked": False}},
            ) as api,
        ):
            ok, msg = readback.check_crates(
                "0.2.1", crates=("baozi-core", "baozi-cli"), confirmed=confirmed
            )
            self.assertTrue(ok)
            self.assertIn("2/2", msg)
            # baozi-core was already cached, so only baozi-cli was queried!
            self.assertEqual(sparse.call_count, 1)
            self.assertEqual(api.call_count, 1)

    def test_check_pypi_and_npm(self):
        with patch.object(readback, "_get_json", return_value={"urls": [{}, {}, {}]}):
            ok, msg = readback.check_pypi("0.2.1", min_files=5)
            self.assertFalse(ok)
            self.assertIn("3/5", msg)

        with patch.object(readback, "_get_json", return_value={"urls": [{}] * 5}):
            ok, msg = readback.check_pypi("0.2.1", min_files=5)
            self.assertTrue(ok)
            self.assertIn("5 files", msg)

        with patch.object(readback, "_get_json", return_value=None):
            ok, _ = readback.check_npm("0.2.1")
            self.assertFalse(ok)

        with patch.object(readback, "_get_json", return_value={"version": "0.2.1"}):
            ok, _ = readback.check_npm("0.2.1")
            self.assertTrue(ok)


if __name__ == "__main__":
    unittest.main()
