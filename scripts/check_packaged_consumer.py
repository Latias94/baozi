"""Build independent Rust 1.88 consumers from fresh Cargo package archives."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
CARGO = ["cargo", "+1.88.0"]
EXAMPLES = ("engine_vertex_layout", "retro_archive")


def read_manifest(path: Path) -> dict:
    with path.open("rb") as stream:
        return tomllib.load(stream)


def check(package_dir: Path, directory: Path) -> None:
    workspace = read_manifest(ROOT / "Cargo.toml")["workspace"]
    version = workspace["package"]["version"]
    libraries = {}
    for member in workspace["members"]:
        package = read_manifest(ROOT / member / "Cargo.toml")["package"]
        publish = package.get("publish", True)
        if publish is False or isinstance(publish, list) and "crates-io" not in publish:
            continue
        name = package["name"]
        base = f"{name}-{version}"
        with tarfile.open(package_dir / f"{base}.crate", "r:gz") as archive:
            archive.extractall(directory / "archives", filter="data")
        extracted = directory / "archives" / base
        for required in ("Cargo.toml", "Cargo.lock", "LICENSE-APACHE", "LICENSE-MIT", "README.md"):
            if not (extracted / required).is_file():
                raise SystemExit(f"{base}: missing archive member {required}")
        if name != "baozi-cli":
            libraries[name] = extracted

    facade = libraries["baozi"]
    features = sorted(read_manifest(facade / "Cargo.toml")["features"].keys() - {"default"})
    consumer = directory / "consumer"
    examples = consumer / "examples"
    examples.mkdir(parents=True)
    for example in EXAMPLES:
        name = f"{example}.rs"
        shutil.copyfile(facade / "examples" / name, examples / name)
    overrides = "\n".join(
        f"{name} = {{ path = {json.dumps(path.as_posix(), ensure_ascii=False)} }}"
        for name, path in sorted(libraries.items())
    )
    (consumer / "Cargo.toml").write_text(
        '[package]\nname = "baozi-package-smoke"\nversion = "0.0.0"\n'
        'edition = "2024"\nrust-version = "1.88"\npublish = false\n\n'
        f'[dependencies]\nbaozi = {{ version = "{version}", features = {json.dumps(features)} }}\n\n'
        f"[patch.crates-io]\n{overrides}\n",
        encoding="utf-8",
    )
    subprocess.run([*CARGO, "generate-lockfile", "--offline"], cwd=consumer, check=True)
    metadata = json.loads(subprocess.check_output(
        [*CARGO, "metadata", "--locked", "--offline", "--format-version", "1"], cwd=consumer,
    ))
    resolved = {item["name"]: Path(item["manifest_path"]).parent for item in metadata["packages"]
                if item["name"] in libraries}
    if resolved != libraries:
        raise SystemExit("the independent consumer did not resolve every Baozi library from the archives")
    for example in EXAMPLES:
        subprocess.run([*CARGO, "run", "--locked", "--offline", "--example", example],
                       cwd=consumer, check=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package_dir", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="baozi-packaged-consumer-") as temporary:
        check(args.package_dir.resolve(), Path(temporary).resolve())


if __name__ == "__main__":
    main()
