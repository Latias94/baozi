"""Verify the lockstep registry manifest and the immutable placeholder archive."""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tomllib
from urllib.request import Request, urlopen


ROOT = Path(__file__).resolve().parents[1]
DEFAULT_MANIFEST = ROOT / "docs/release/registry-state.toml"
PLACEHOLDER_ARCHIVE = "https://static.crates.io/crates/baozi/baozi-0.0.1.crate"
PINNED_PLACEHOLDER_SHA256 = "e74b14d1e2410f8a062bb423f7bbc8bc9fdaa9cf4ac64b10efccc562d62bbd28"
PUBLISH_ORDER = (
    "baozi-core", "baozi-eval-derive", "baozi-eval", "baozi-binary-derive", "baozi-import",
    "baozi-postprocess", "baozi-format-mesh", "baozi-format-gltf", "baozi-draco", "baozi-format-3mf",
    "baozi-format-fbx", "baozi-format-collada", "baozi-format-usd", "baozi-format-bvh",
    "baozi-format-robotics", "baozi-export",
    "baozi-export-gltf", "baozi-export-usd", "baozi-export-3mf",
    "baozi-image-codec", "baozi-model", "baozi-session", "baozi", "baozi-cli",
)
TOP_LEVEL_FIELDS = {
    "schema_version",
    "status",
    "registry",
    "version",
    "tag",
    "source_commit",
    "placeholder",
    "packages",
}
PACKAGE_FIELDS = {
    "name",
    "expected_presence",
    "expected_owners",
    "credential_route",
    "max_token_ttl_hours",
    "trusted_publishers",
}
PLACEHOLDER_FIELDS = {
    "name",
    "version",
    "canonical",
    "archive_sha256",
    "observed_yanked",
    "observed_on",
    "yank",
}
YANK_FIELDS = {"credential_route", "crate", "max_token_ttl_hours"}
PUBLISHER_FIELDS = {"repository_owner", "repository", "workflow", "environment"}


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def release_packages(root: Path, version: str) -> dict[str, set[str]]:
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"], cwd=root,
    ))
    publishable = {
        package["name"]: package for package in metadata["packages"]
        if package["publish"] is None or "crates-io" in package["publish"]
    }
    expected = set(PUBLISH_ORDER)
    require(publishable.keys() == expected,
            f"lockstep package set mismatch: missing {sorted(expected - publishable.keys())}, "
            f"extra {sorted(publishable.keys() - expected)}")
    for name, package in publishable.items():
        require(package["version"] == version, f"{name}: does not match the workspace version")
        require(package["rust_version"] == "1.97", f"{name}: does not match the lockstep Rust 1.97 MSRV")
    return {
        name: {dep["name"] for dep in package["dependencies"] if dep["name"] in publishable}
        for name, package in publishable.items()
    }


def check_ttl(entry: dict, location: str) -> None:
    ttl = entry.get("max_token_ttl_hours")
    require(type(ttl) is int and 1 <= ttl <= 24,
            f"{location}: max_token_ttl_hours must be an integer from 1 to 24")


def check_package(entry: dict, release: bool) -> None:
    name = entry["name"]
    require(set(entry) == PACKAGE_FIELDS, f"{name}: unexpected or missing package manifest keys")
    check_ttl(entry, name)
    presence = entry.get("expected_presence")
    require(presence in ("absent", "present", "placeholder")
            and (presence != "placeholder" or name == "baozi")
            and (presence != "absent" or name != "baozi"),
            f"{name}: invalid expected_presence")
    owners = entry.get("expected_owners")
    require(isinstance(owners, list) and (not release or owners),
            f"{name}: expected_owners must be a list and nonempty for release")
    owner_keys = set()
    for owner in owners:
        require(isinstance(owner, dict) and set(owner) == {"kind", "id"}
                and owner["kind"] in ("user", "team")
                and type(owner["id"]) is int and 0 <= owner["id"] < 2**64,
                f"{name}: expected_owners entries must contain a user/team kind and a u64 ID")
        key = (owner["kind"], owner["id"])
        require(key not in owner_keys, f"{name}: duplicate expected_owners entry")
        owner_keys.add(key)

    route = entry.get("credential_route")
    routes = ("publish-new",) if presence == "absent" else ("publish-update", "trusted-publishing")
    require(route == "pending" or route in routes, f"{name}: invalid credential_route")
    require(not release or route != "pending", f"{name}: credential_route is pending")
    publishers = entry.get("trusted_publishers")
    require(isinstance(publishers, list) and (route != "trusted-publishing" or publishers),
            f"{name}: trusted_publishers must be a list and nonempty for Trusted Publishing")
    require(presence != "absent" or not publishers,
            f"{name}: absent packages cannot configure trusted_publishers")
    publisher_keys = set()
    for publisher in publishers:
        require(isinstance(publisher, dict) and set(publisher) == PUBLISHER_FIELDS
                and all(isinstance(value, str) and value.strip() for value in publisher.values()),
                f"{name}: a trusted publisher requires repository_owner, repository, workflow, and environment")
        key = tuple(sorted(publisher.items()))
        require(key not in publisher_keys, f"{name}: duplicate trusted publisher entry")
        publisher_keys.add(key)


def validate_manifest(
    state: dict,
    version: str,
    packages: dict[str, set[str]],
    *,
    release: bool = False,
    head: str = "",
    tag_commit: str = "",
) -> str:
    require(set(state) == TOP_LEVEL_FIELDS, "unexpected or missing top-level registry manifest keys")
    schema = state.get("schema_version")
    require(type(schema) is int and schema == 1, "schema_version must be 1")
    require(state.get("registry") == "crates-io", "registry must be crates-io")
    require(state.get("version") == version, f"manifest must match the workspace version {version}")
    require(state.get("tag") == f"v{version}", f"manifest tag must be v{version}")
    status = state.get("status")
    require(status in ("draft", "ready"), "status must be draft or ready")
    source_commit = state.get("source_commit")
    require(isinstance(source_commit, str), "source_commit must be a string")
    if release:
        require(status == "ready", "release requires a reviewed manifest with status = ready")
        require(re.fullmatch(r"[0-9a-f]{40}", head) is not None and source_commit == head,
                "source_commit must match the full HEAD SHA")
        require(tag_commit == head, f"tag v{version} must identify the same release commit as HEAD")

    entries = state.get("packages")
    require(isinstance(entries, list) and all(
        isinstance(entry, dict) and isinstance(entry.get("name"), str) for entry in entries
    ), "packages must be an ordered array of named package tables")
    names = [entry["name"] for entry in entries]
    declared = set(names)
    require(len(declared) == len(names), "duplicate package in registry manifest")
    if declared != packages.keys():
        raise ValueError(
            f"package set mismatch: missing {sorted(packages.keys() - declared)}, "
            f"extra {sorted(declared - packages.keys())}"
        )
    require(names[-2:] == ["baozi", "baozi-cli"], "publish order must end with baozi then baozi-cli")
    published = set()
    for entry in entries:
        name = entry["name"]
        before = packages[name] - published
        require(not before, f"invalid publish order: {name} depends on {', '.join(sorted(before))}")
        check_package(entry, release)
        published.add(name)
    require(tuple(names) == PUBLISH_ORDER, "publish order differs from the canonical lockstep train")

    placeholder = state.get("placeholder")
    require(isinstance(placeholder, dict)
            and set(placeholder) == PLACEHOLDER_FIELDS
            and placeholder.get("name") == "baozi"
            and placeholder.get("version") == "0.0.1"
            and placeholder.get("canonical") is False
            and type(placeholder.get("observed_yanked")) is bool
            and type(placeholder.get("observed_on")) is datetime.date,
            "placeholder must identify the noncanonical baozi 0.0.1 with valid fields")
    digest = placeholder.get("archive_sha256")
    require(isinstance(digest, str) and re.fullmatch(r"[0-9a-f]{64}", digest) is not None
            and digest == PINNED_PLACEHOLDER_SHA256,
            "placeholder archive_sha256 must match the pinned baozi 0.0.1 SHA-256 digest")
    yank = placeholder.get("yank")
    require(isinstance(yank, dict) and set(yank) == YANK_FIELDS
            and yank.get("credential_route") == "yank"
            and yank.get("crate") == "baozi", "placeholder.yank must use the exact-crate baozi yank route")
    check_ttl(yank, "placeholder.yank")
    return digest


def verify_archive(expected: str, path: Path | None = None) -> None:
    if path is not None:
        source = path.open("rb")
    else:
        request = Request(PLACEHOLDER_ARCHIVE, headers={"User-Agent": "Baozi registry qualification"})
        source = urlopen(request, timeout=20)
    with source as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    require(actual == expected, f"baozi 0.0.1 placeholder archive SHA-256 mismatch: {actual}")


def check(
    path: Path = DEFAULT_MANIFEST,
    *,
    release: bool = False,
    verify_remote: bool = False,
    placeholder_archive: Path | None = None,
) -> None:
    with path.open("rb") as stream:
        state = tomllib.load(stream)
    with (ROOT / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["workspace"]["package"]["version"]
    head = tag_commit = ""
    if release:
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
        tag_commit = subprocess.run(
            ["git", "rev-parse", "--verify", "--quiet", f"refs/tags/v{version}^{{commit}}"],
            cwd=ROOT, capture_output=True, text=True,
        ).stdout.strip()
    digest = validate_manifest(
        state, version, release_packages(ROOT, version), release=release, head=head, tag_commit=tag_commit,
    )
    if release or verify_remote or placeholder_archive is not None:
        verify_archive(digest, placeholder_archive)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--draft", action="store_true", help="validate the unapproved workspace draft offline")
    mode.add_argument("--release", action="store_true", help="require the approved manifest and frozen tag")
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument("--placeholder-archive", type=Path, help="verify a locally downloaded placeholder")
    parser.add_argument("--verify-remote", action="store_true",
                        help="download and verify the immutable baozi 0.0.1 placeholder even in draft mode")
    args = parser.parse_args()
    try:
        check(
            args.manifest,
            release=args.release,
            verify_remote=args.verify_remote,
            placeholder_archive=args.placeholder_archive,
        )
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"registry state: {error}") from error
    print(f"Verified registry state ({'release' if args.release else 'draft'})")


if __name__ == "__main__":
    main()
