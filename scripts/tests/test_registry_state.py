from copy import deepcopy
from io import BytesIO
from pathlib import Path
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_registry_state as registry


class RegistryStateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with registry.DEFAULT_MANIFEST.open("rb") as stream:
            cls.draft = tomllib.load(stream)
        cls.version = cls.draft["version"]
        cls.packages = registry.release_packages(registry.ROOT, cls.version)

    def setUp(self):
        self.state = deepcopy(self.draft)

    def validate(self, **kwargs):
        return registry.validate_manifest(self.state, self.version, self.packages, **kwargs)

    def test_draft_and_pinned_archive(self):
        digest = self.validate()
        self.assertEqual(digest, self.draft["placeholder"]["archive_sha256"])
        with patch.object(registry, "urlopen", side_effect=AssertionError("draft must stay offline")):
            registry.check(release=False)
        content = b"placeholder archive"
        expected = "0739cb8699664d552e580b3868a40d491f65ac6e24f34b9331c0102dbbc22972"
        with patch.object(registry, "urlopen", return_value=BytesIO(content)) as fetch:
            registry.verify_archive(expected)
        self.assertEqual(fetch.call_args.args[0].headers["User-agent"], "Baozi registry qualification")
        with tempfile.TemporaryDirectory() as directory:
            archive = Path(directory, "baozi-0.0.1.crate")
            archive.write_bytes(content + b" changed")
            with self.assertRaisesRegex(ValueError, "placeholder archive SHA-256"):
                registry.verify_archive(expected, archive)

    def test_unknown_keys_and_absent_trusted_publishers_fail_closed(self):
        self.state["extra"] = 1
        with self.assertRaisesRegex(ValueError, "top-level"):
            self.validate()
        self.state = deepcopy(self.draft)
        self.state["packages"][0]["extra"] = True
        with self.assertRaisesRegex(ValueError, "package manifest keys"):
            self.validate()
        self.state = deepcopy(self.draft)
        self.state["placeholder"]["extra"] = True
        with self.assertRaisesRegex(ValueError, "placeholder"):
            self.validate()
        self.state = deepcopy(self.draft)
        self.state["packages"][0]["expected_presence"] = "absent"
        self.state["packages"][0]["credential_route"] = "publish-new"
        self.state["packages"][0]["trusted_publishers"] = [{
            "repository_owner": "Latias94",
            "repository": "baozi",
            "workflow": "publish.yml",
            "environment": "release",
        }]
        with self.assertRaisesRegex(ValueError, "absent packages cannot configure trusted_publishers"):
            self.validate()

    def test_requires_full_unique_topologically_ordered_set(self):
        packages = self.state["packages"]
        for invalid, problem in (
            (packages[:-1], "package set"),
            ([*packages, packages[0]], "duplicate"),
            ([*packages[:-1], {**packages[-1], "name": "extra"}], "package set"),
            ([packages[2], *packages[:2], *packages[3:]], "publish order"),
            ([*packages[:-2], packages[-1], packages[-2]], "publish order"),
            ([packages[1], packages[0], *packages[2:]], "canonical lockstep train"),
        ):
            with self.subTest(problem=problem):
                self.state["packages"] = invalid
                with self.assertRaisesRegex(ValueError, problem):
                    self.validate()
        self.state["packages"] = packages
        evaluator = next(entry for entry in packages if entry["name"] == "baozi-eval")
        moved = [entry for entry in packages if entry is not evaluator]
        moved.insert(-2, evaluator)
        self.state["packages"] = moved
        with self.assertRaisesRegex(ValueError, "baozi-format-usd depends on baozi-eval"):
            self.validate()

    def test_schema_version_and_token_routes_fail_closed(self):
        for key, invalid, problem in (
            ("schema_version", True, "schema_version"),
            ("version", "0.9.0", "workspace version"),
            ("tag", "v0.9.0", "tag"),
        ):
            with self.subTest(key=key):
                self.state = deepcopy(self.draft)
                self.state[key] = invalid
                with self.assertRaisesRegex(ValueError, problem):
                    self.validate()
        self.state = deepcopy(self.draft)
        self.state["packages"][0]["max_token_ttl_hours"] = 25
        with self.assertRaisesRegex(ValueError, "max_token_ttl_hours"):
            self.validate()
        self.state = deepcopy(self.draft)
        self.state["placeholder"]["yank"]["crate"] = "*"
        with self.assertRaisesRegex(ValueError, "yank"):
            self.validate()

    def test_release_requires_owner_approval_and_exact_checkout(self):
        head = "a" * 40
        with self.assertRaisesRegex(ValueError, "ready"):
            self.validate(release=True, head=head, tag_commit=head)
        self.state.update(status="ready", source_commit=head)
        with self.assertRaisesRegex(ValueError, "expected_owners"):
            self.validate(release=True, head=head, tag_commit=head)
        for entry in self.state["packages"]:
            entry["expected_owners"] = [{"kind": "team", "id": 42}]
        self.state["packages"][-2]["credential_route"] = "pending"
        with self.assertRaisesRegex(ValueError, "pending"):
            self.validate(release=True, head=head, tag_commit=head)
        self.state["packages"][-2]["credential_route"] = "publish-update"
        with self.assertRaisesRegex(ValueError, "source_commit"):
            self.validate(release=True, head="b" * 40, tag_commit=head)
        with self.assertRaisesRegex(ValueError, "tag"):
            self.validate(release=True, head=head, tag_commit="b" * 40)
        self.assertEqual(self.validate(release=True, head=head, tag_commit=head), self.validate())
        facade = self.state["packages"][-2]
        facade.update(expected_presence="absent", credential_route="publish-new")
        with self.assertRaisesRegex(ValueError, "baozi: invalid expected_presence"):
            self.validate(release=True, head=head, tag_commit=head)
        facade.update(expected_presence="present", credential_route="publish-update")
        self.assertEqual(self.validate(release=True, head=head, tag_commit=head), self.validate())
        self.state["packages"][0]["expected_owners"] = [{"kind": "login", "id": 42}]
        with self.assertRaisesRegex(ValueError, "expected_owners"):
            self.validate()


if __name__ == "__main__":
    unittest.main()
