"""Deterministic path-aware CI owner router for Baozi."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
ALL_OWNERS = ("lints", "core", "workflow", "python", "wasm", "bevy", "web")
ZERO_SHA = "0" * 40

SHARED_INFRA_EXACT = frozenset({
    "Cargo.toml",
    "Cargo.lock",
    "deny.toml",
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "THIRD_PARTY_NOTICES.md",
    ".config/nextest.toml",
})
SHARED_INFRA_PREFIXES = (
    ".github/actions/",
    "tools/ci/",
)
WORKFLOW_ONLY_DOCS_EXACT = frozenset({
    "README.md",
    "CHANGELOG.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "SKILL.md",
    "llms.txt",
})


@dataclass(frozen=True)
class CiPlan:
    lints: bool
    core: bool
    workflow: bool
    python: bool
    wasm: bool
    bevy: bool
    web: bool
    reason: str
    changed_count: int

    def as_outputs(self) -> dict[str, str]:
        return {
            "lints": str(self.lints).lower(),
            "core": str(self.core).lower(),
            "workflow": str(self.workflow).lower(),
            "python": str(self.python).lower(),
            "wasm": str(self.wasm).lower(),
            "bevy": str(self.bevy).lower(),
            "web": str(self.web).lower(),
            "reason": self.reason,
        }


def _is_pure_markdown_or_template(path: str) -> bool:
    if path.startswith((".github/ISSUE_TEMPLATE/", "docs/")):
        return path != "docs/release/registry-state.toml"
    if path == ".github/PULL_REQUEST_TEMPLATE.md":
        return True
    if path in WORKFLOW_ONLY_DOCS_EXACT:
        return True
    return path.endswith(".md") and not path.startswith(("crates/", "bindings/", "integrations/", "web/"))


def plan_for_paths(
    paths: list[str],
    *,
    event: str,
    select_all: bool = False,
) -> CiPlan:
    if select_all or event in ("merge_group", "schedule"):
        return CiPlan(
            lints=True,
            core=True,
            workflow=True,
            python=True,
            wasm=True,
            bevy=True,
            web=True,
            reason=f"full owner matrix ({event})",
            changed_count=len(paths),
        )

    if not paths:
        # Empty diff (e.g. manual dispatch or fallback) runs full safety net.
        return CiPlan(
            lints=True,
            core=True,
            workflow=True,
            python=True,
            wasm=True,
            bevy=True,
            web=True,
            reason="fallback safety net (no changed paths resolved)",
            changed_count=0,
        )

    lints = False
    core = False
    workflow = False
    python = False
    wasm = False
    bevy = False
    web = False

    for raw in paths:
        path = raw.strip()
        while path.startswith("./"):
            path = path[2:]
        if not path:
            continue

        if path.startswith(".github/workflows/"):
            workflow = True
            if path in (".github/workflows/ci.yml", ".github/workflows/validation-jobs.yml"):
                lints = True
                core = True
            continue

        if path in SHARED_INFRA_EXACT or path.startswith(SHARED_INFRA_PREFIXES):
            lints = core = workflow = python = wasm = bevy = web = True
            continue

        if path == "docs/release/registry-state.toml":
            lints = True
            continue

        if _is_pure_markdown_or_template(path):
            continue

        # Any remaining non-doc code or script change runs lints.
        lints = True

        if path.startswith("crates/"):
            core = python = wasm = bevy = web = True
        elif path.startswith("bindings/baozi-python/"):
            python = True
        elif path.startswith("bindings/baozi-wasm/"):
            wasm = True
        elif path.startswith("integrations/baozi-bevy/"):
            bevy = True
        elif path.startswith("web/"):
            web = True
            if path.startswith("web/demo/app/public/samples/textured-robot/"):
                python = wasm = True
        elif path.startswith("fuzz/corpus/"):
            core = python = wasm = web = True
        elif path.startswith(("tools/", "benches/", "fuzz/")):
            core = True
        elif path.startswith("scripts/"):
            core = True
            if path.startswith(("scripts/licenses/", "scripts/bundle_cli_licenses.py")):
                web = True
        else:
            # Unknown top-level code/config file: conservative core check.
            core = True

    selected = [
        name
        for name, enabled in (
            ("lints", lints),
            ("core", core),
            ("workflow", workflow),
            ("python", python),
            ("wasm", wasm),
            ("bevy", bevy),
            ("web", web),
        )
        if enabled
    ]
    reason = f"diff-scoped ({', '.join(selected) if selected else 'docs-only'})"
    return CiPlan(
        lints=lints,
        core=core,
        workflow=workflow,
        python=python,
        wasm=wasm,
        bevy=bevy,
        web=web,
        reason=reason,
        changed_count=len(paths),
    )


def git_changed_paths(
    base: str, head: str, *, event: str = "push", root: Path = ROOT
) -> list[str] | None:
    if not base or not head or base == ZERO_SHA:
        return None
    sep = "..." if event == "pull_request" else ".."
    result = subprocess.run(
        ["git", "diff", "--name-only", f"{base}{sep}{head}"],
        cwd=root,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        return None
    return [line.strip() for line in result.stdout.splitlines() if line.strip()]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--event", required=True)
    parser.add_argument("--base", default="")
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--all-owners", action="store_true")
    parser.add_argument("--github-output", type=Path, default=None)
    parser.add_argument("--summary", type=Path, default=None)
    args = parser.parse_args(argv)

    paths = None
    if not args.all_owners and args.event in ("pull_request", "push"):
        paths = git_changed_paths(args.base, args.head, event=args.event)
    plan = plan_for_paths(
        paths or [],
        event=args.event,
        select_all=args.all_owners or (paths is None and args.event in ("pull_request", "push")),
    )
    outputs = plan.as_outputs()

    if args.github_output is not None:
        with args.github_output.open("a", encoding="utf-8", newline="\n") as stream:
            for key, value in outputs.items():
                stream.write(f"{key}={value}\n")

    summary_lines = [
        "### CI Owner Plan",
        "",
        f"- **Event:** `{args.event}`",
        f"- **Reason:** {plan.reason}",
        f"- **Changed files:** `{plan.changed_count}`",
        "",
        "| Owner | Selected |",
        "| --- | --- |",
        *(f"| `{owner}` | {'yes' if outputs[owner] == 'true' else 'skip'} |" for owner in ALL_OWNERS),
        "",
    ]
    summary_text = "\n".join(summary_lines)
    if args.summary is not None:
        with args.summary.open("a", encoding="utf-8", newline="\n") as stream:
            stream.write(summary_text)
    print(summary_text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
