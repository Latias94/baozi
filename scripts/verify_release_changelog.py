"""Validate CHANGELOG.md release sections and extract GitHub Release notes."""

from __future__ import annotations

import argparse
import datetime
from pathlib import Path
import re
import sys

from release_version import canonical_version


ROOT = Path(__file__).resolve().parents[1]
DEFAULT_CHANGELOG = ROOT / "CHANGELOG.md"
HEADING_RE = re.compile(r"^## \[([^\]]+)\](?: - (\d{4}-\d{2}-\d{2}))?\s*$", re.MULTILINE)
LINK_RE = re.compile(r"^\[([^\]]+)\]:\s*(\S+)\s*$", re.MULTILINE)


def parse_release_section(
    text: str, version: str, *, require_date: bool = False
) -> tuple[str | None, str]:
    version = canonical_version(version)
    lines = text.splitlines()
    start_idx = None
    found_date: str | None = None
    links: dict[str, str] = {}

    for idx, line in enumerate(lines):
        link_match = LINK_RE.match(line)
        if link_match:
            links[link_match.group(1)] = link_match.group(2)
            continue
        heading = HEADING_RE.match(line)
        if heading and heading.group(1) == version:
            if start_idx is not None:
                raise ValueError(f"duplicate CHANGELOG heading for [{version}]")
            start_idx = idx
            found_date = heading.group(2)

    if start_idx is None:
        raise ValueError(f"CHANGELOG.md is missing a heading for [{version}]")

    if found_date is not None:
        try:
            datetime.date.fromisoformat(found_date)
        except ValueError as error:
            raise ValueError(f"invalid ISO date {found_date!r} on [{version}]") from error
    elif require_date:
        raise ValueError(f"CHANGELOG heading [{version}] must include a YYYY-MM-DD release date")

    body_lines: list[str] = []
    for line in lines[start_idx + 1 :]:
        if HEADING_RE.match(line) or LINK_RE.match(line):
            break
        body_lines.append(line)

    body = "\n".join(body_lines).strip()
    if not body:
        raise ValueError(f"CHANGELOG section [{version}] has an empty body")

    if version not in links:
        raise ValueError(f"CHANGELOG.md is missing comparison link [{version}]: ...")

    return found_date, body


def render_release_notes(
    text: str,
    version: str,
    *,
    repo: str = "Latias94/baozi",
    sha256sums: Path | None = None,
    include_channels: bool = False,
) -> str:
    _, body = parse_release_section(text, version, require_date=True)
    parts = [body]

    if include_channels:
        parts.append(
            "\n".join(
                [
                    "### Verified Distribution Channels",
                    "",
                    f"- **crates.io:** 24 lockstep workspace crates + `baozi-bevy` at `{version}` (`cargo binstall baozi-cli` / `cargo install baozi-cli`)",
                    f"- **PyPI:** `pip install baozi3d=={version}`",
                    f"- **npm:** `npm install @baozi3d/wasm@{version}`",
                    f"- **GitHub Pages:** https://frankorz.com/baozi/",
                ]
            )
        )

    if sha256sums is not None:
        checksum_text = sha256sums.read_text(encoding="utf-8").strip()
        if not checksum_text:
            raise ValueError(f"{sha256sums} is empty")
        parts.append(f"### Native CLI `SHA256SUMS`\n\n```text\n{checksum_text}\n```")

    links = dict(LINK_RE.findall(text))
    compare_url = links.get(version) or f"https://github.com/{repo}/releases/tag/v{version}"
    parts.append(f"**Full Changelog**: {compare_url}")
    return "\n\n".join(parts) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--changelog", type=Path, default=DEFAULT_CHANGELOG)
    sub = parser.add_subparsers(dest="command", required=True)

    p_check = sub.add_parser("check", help="Validate release section in CHANGELOG.md")
    p_check.add_argument("--version", required=True)
    p_check.add_argument("--require-date", action="store_true")

    p_extract = sub.add_parser("extract", help="Extract GitHub Release notes from CHANGELOG.md")
    p_extract.add_argument("--version", required=True)
    p_extract.add_argument("--output", type=Path, required=True)
    p_extract.add_argument("--sha256sums", type=Path, default=None)
    p_extract.add_argument("--include-channels", action="store_true")

    args = parser.parse_args(argv)
    try:
        text = args.changelog.read_text(encoding="utf-8")
        if args.command == "check":
            date, _ = parse_release_section(
                text, args.version, require_date=args.require_date
            )
            print(f"Verified CHANGELOG.md section [{args.version}] (date={date or 'undated'})")
            return 0
        if args.command == "extract":
            notes = render_release_notes(
                text,
                args.version,
                sha256sums=args.sha256sums,
                include_channels=args.include_channels,
            )
            args.output.parent.mkdir(parents=True, exist_ok=True)
            args.output.write_text(notes, encoding="utf-8", newline="\n")
            print(f"Wrote release notes for v{args.version} to {args.output}")
            return 0
    except (OSError, ValueError) as error:
        print(f"verify_release_changelog: {error}", file=sys.stderr)
        return 1
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
