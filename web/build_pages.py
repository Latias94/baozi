"""Assemble the static GitHub Pages bundle for Baozi (`/` landing + `/demo/` WASM workbench)."""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import subprocess


WEB_DIR = Path(__file__).resolve().parent
SITE_DIR = WEB_DIR / "site"
WASM_DIR = WEB_DIR / "demo" / "wasm"
APP_DIR = WEB_DIR / "demo" / "app"
DIST_DIR = WEB_DIR / "dist"


def run(cmd: list[str], cwd: Path, env: dict[str, str] | None = None) -> None:
    print(f"+ ({cwd.relative_to(WEB_DIR.parent)}) {' '.join(cmd)}", flush=True)
    subprocess.run(cmd, cwd=cwd, env=env, check=True)


def build_wasm(locked: bool) -> None:
    cmd = ["wasm-pack", "build", "--target", "web", "--release", "--out-dir", "pkg"]
    if locked:
        cmd.extend(["--", "--locked"])
    run(cmd, WASM_DIR)


def build_app(install_ci: bool) -> None:
    npm = "npm.cmd" if os.name == "nt" else "npm"
    if install_ci:
        run([npm, "ci"], APP_DIR)
    elif not (APP_DIR / "node_modules").is_dir():
        run([npm, "install"], APP_DIR)
    run([npm, "run", "build"], APP_DIR)


def assemble() -> None:
    if DIST_DIR.exists():
        shutil.rmtree(DIST_DIR)
    DIST_DIR.mkdir(parents=True)

    for entry in SITE_DIR.iterdir():
        target = DIST_DIR / entry.name
        if entry.is_dir():
            shutil.copytree(entry, target)
        else:
            shutil.copy2(entry, target)

    shutil.copytree(APP_DIR / "dist", DIST_DIR / "demo")
    (DIST_DIR / ".nojekyll").write_text("", encoding="utf-8")
    print(f"Assembled GitHub Pages artifact at {DIST_DIR}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skip-wasm", action="store_true", help="Reuse existing web/demo/wasm/pkg")
    parser.add_argument("--locked", action="store_true", help="Pass --locked to wasm-pack cargo build")
    parser.add_argument("--ci", action="store_true", help="Use npm ci before building the SPA")
    args = parser.parse_args()

    if not args.skip_wasm:
        build_wasm(locked=args.locked)
    build_app(install_ci=args.ci)
    assemble()


if __name__ == "__main__":
    main()
