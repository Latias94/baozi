"""Build independent Rust 1.95 consumers from fresh Cargo package archives."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib

from check_hygiene import license_errors


ROOT = Path(__file__).resolve().parents[1]
DEFAULT_TOOLCHAIN = "+1.95.0"
EXAMPLES = ("engine_vertex_layout", "retro_archive", "wasm_memory_io")


def read_toml(path: Path) -> dict:
    with path.open("rb") as stream:
        return tomllib.load(stream)


def locked_dependencies(path: Path, local: dict[str, Path]) -> set[tuple[str, str, str]]:
    return {
        (package["name"], package["version"], package["source"])
        for package in read_toml(path).get("package", [])
        if "source" in package and package["name"] not in local
    }


def check_resolution(metadata: dict, local: dict[str, Path], required: set[str]) -> None:
    resolved = set()
    for package in metadata["packages"]:
        name = package["name"]
        source = package["source"]
        if source is not None and name not in local:
            continue
        parent = Path(package["manifest_path"]).parent.resolve()
        if source is not None or parent != local.get(name):
            raise SystemExit(f"{name}: resolved outside the packaged closure ({parent})")
        resolved.add(name)
    if missing := required - resolved:
        raise SystemExit(f"Missing packaged dependencies: {', '.join(sorted(missing))}")


def resolve(cargo: list[str], directory: Path, local: dict[str, Path], required: set[str]) -> None:
    lock = directory / "Cargo.lock"
    seeded = locked_dependencies(lock, local)
    fetch = [*cargo, "fetch"]
    cached = subprocess.run([*fetch, "--offline"], cwd=directory, capture_output=True)
    if cached.returncode:
        subprocess.run(fetch, cwd=directory, check=True)
    if unpinned := locked_dependencies(lock, local) - seeded:
        packages = ", ".join(f"{name} {version}" for name, version, _source in sorted(unpinned))
        raise SystemExit(f"{directory.name}: dependencies not pinned by the packaged Cargo.lock: {packages}")
    metadata = json.loads(subprocess.check_output(
        [*cargo, "metadata", "--locked", "--offline", "--format-version", "1"], cwd=directory,
    ))
    check_resolution(metadata, local, required)


def check_cli_session(cli_run: list[str], cli: Path, recipe: Path) -> None:
    session = recipe.parent / "packaged-session"

    def report(*args: str) -> dict:
        return json.loads(subprocess.check_output([*cli_run, *args, "--json"], cwd=cli))

    operations = report("describe", "box", "--category", "node_ops").get("node_ops", [])
    if [op.get("name") for op in operations] != ["box"]:
        raise SystemExit(f"Packaged CLI did not describe the box operation: {operations}")
    applied = report("session", "apply", str(recipe), "--init", "--session", str(session))
    status = report("session", "status", "--session", str(session))
    head = applied.get("head", {})
    if not applied.get("committed") or head.get("commit_seq") != 1 or head != status.get("head"):
        raise SystemExit(f"Packaged CLI did not publish the expected session head: {applied}")
    undone = report("session", "undo", "--session", str(session))
    if not undone.get("committed") or undone.get("head", {}).get("commit_seq") != 2 or undone["head"]["recipe_rev"] is not None:
        raise SystemExit(f"Packaged CLI did not undo the initial session revision: {undone}")


def check(package_dir: Path, directory: Path, cargo: list[str]) -> None:
    workspace = read_toml(ROOT / "Cargo.toml")["workspace"]
    version = workspace["package"]["version"]
    archives = {}
    for member in workspace["members"]:
        package = read_toml(ROOT / member / "Cargo.toml")["package"]
        publish = package.get("publish", True)
        if publish is False or isinstance(publish, list) and "crates-io" not in publish:
            continue
        name = package["name"]
        base = f"{name}-{version}"
        archive_path = package_dir / f"{base}.crate"
        if not archive_path.is_file():
            raise SystemExit(f"Missing package archive: {archive_path}")
        with tarfile.open(archive_path, "r:gz") as archive:
            if name == "baozi-format-usd":
                for member in archive.getnames():
                    folded = member.casefold()
                    if "pixar" in folded or "openusd" in folded:
                        raise SystemExit(f"{base}: forbidden archive member {member}")
            archive.extractall(directory / "archives", filter="data")
        extracted = (directory / "archives" / base).resolve()
        for required in ("Cargo.toml", "Cargo.lock", "LICENSE-APACHE", "LICENSE-MIT", "README.md"):
            if not (extracted / required).is_file():
                raise SystemExit(f"{base}: missing archive member {required}")
        packaged = read_toml(extracted / "Cargo.toml")["package"]
        if (packaged["name"], packaged["version"], packaged["rust-version"]) != (name, version, "1.95"):
            raise SystemExit(f"{base}: unexpected packaged name, version or MSRV")
        if packaged.get("metadata", {}).get("docs", {}).get("rs", {}).get("all-features") is not True:
            raise SystemExit(f"{base}: docs.rs must build with all features")
        if forbidden := list(license_errors(extracted, ROOT)):
            raise SystemExit("\n".join(forbidden))
        archives[name] = extracted

    overrides = "\n[patch.crates-io]\n" + "".join(
        f"{name} = {{ path = {json.dumps(path.as_posix(), ensure_ascii=False)} }}\n"
        for name, path in sorted(archives.items()) if name != "baozi-cli"
    )
    facade = archives["baozi"]
    features = sorted(read_toml(facade / "Cargo.toml")["features"].keys() - {"default"})
    consumer = directory / "consumer"
    examples = consumer / "examples"
    examples.mkdir(parents=True)
    for example in EXAMPLES:
        name = f"{example}.rs"
        shutil.copyfile(facade / "examples" / name, examples / name)
    (consumer / "Cargo.toml").write_text(
        '[workspace]\n\n[package]\nname = "baozi-package-smoke"\nversion = "0.0.0"\n'
        'edition = "2024"\nrust-version = "1.95"\npublish = false\n\n'
        f'[dependencies]\nbaozi = {{ version = "={version}", features = {json.dumps(features)} }}\n'
        f"{overrides}",
        encoding="utf-8",
    )
    shutil.copyfile(facade / "Cargo.lock", consumer / "Cargo.lock")
    local = {**archives, "baozi-package-smoke": consumer.resolve()}
    resolve(cargo, consumer, local, set(local) - {"baozi-cli"})

    cli = archives["baozi-cli"]
    with (cli / "Cargo.toml").open("a", encoding="utf-8") as manifest:
        manifest.write("\n[workspace]\n" + overrides)
    resolve(cargo, cli, archives, {"baozi-cli", "baozi", "baozi-session"})

    run = [*cargo, "run", "--locked", "--offline"]
    for example in EXAMPLES:
        subprocess.run([*run, "--example", example], cwd=consumer, check=True)
    for name, magic in (("retro.glb", b"glTF"), ("retro.usdz", b"PK\x03\x04")):
        with (consumer / name).open("rb") as asset:
            if asset.read(len(magic)) != magic:
                raise SystemExit(f"Packaged retro_archive produced an invalid {name} header")

    session_consumer = directory / "session-consumer"
    (session_consumer / "src").mkdir(parents=True)
    (session_consumer / "src" / "main.rs").write_text(
        'fn main() {\n'
        '    use baozi_session::{MemoryStore, Session, SessionControl};\n'
        '    let session = Session::new(MemoryStore::new());\n'
        '    let control = SessionControl::default();\n'
        '    let request = r#"{"tool":"edit","request_id":"smoke","expected_head":"force_latest",\n'
        '        "ops":[{"op":"replace_recipe","recipe":{"schema_version":1}}]}"#;\n'
        '    let receipt = session.execute_json(request, &control).unwrap();\n'
        '    assert!(receipt.committed);\n'
        '    assert_eq!(session.head(&control).unwrap().commit_seq, 1);\n'
        '}\n',
        encoding="utf-8",
    )
    session_name = "baozi-session-package-smoke"
    (session_consumer / "Cargo.toml").write_text(
        f'[workspace]\n\n[package]\nname = "{session_name}"\nversion = "0.0.0"\n'
        'edition = "2024"\nrust-version = "1.95"\npublish = false\n\n'
        f'[dependencies]\nbaozi-session = {{ version = "={version}", default-features = false }}\n'
        f"{overrides}",
        encoding="utf-8",
    )
    shutil.copyfile(archives["baozi-session"] / "Cargo.lock", session_consumer / "Cargo.lock")
    local = {**archives, session_name: session_consumer.resolve()}
    resolve(cargo, session_consumer, local, {session_name, "baozi-session"})
    subprocess.run(run, cwd=session_consumer, check=True)

    cli_run = [*run, "--bin", "baozi", "--"]
    help_text = subprocess.check_output([*cli_run, "--help"], cwd=cli)
    if b"inspect" not in help_text:
        raise SystemExit("Packaged CLI help did not list the inspect command")
    fixture = directory / "inspection fixture.obj"
    fixture.write_text("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n", encoding="ascii")
    for name, path, extra in (
        ("obj", fixture, ["--features", "--quality"]),
        ("gltf", directory / "triangle.glb", ["--strict"]),
        ("usd", directory / "triangle.usdz", ["--strict"]),
    ):
        if path != fixture:
            subprocess.run(
                [*cli_run, "convert", str(fixture), str(path), "--strict"], cwd=cli, check=True,
            )
        report = json.loads(subprocess.check_output(
            [*cli_run, "inspect", str(path), "--json", *extra], cwd=cli,
        ))
        counts = report.get("counts", {})
        if report.get("format") != name or counts.get("vertices") != 3 or counts.get("triangles") != 1:
            raise SystemExit(f"Packaged CLI returned an unexpected {name} inspection: {report}")
        if path == fixture and ("features" not in report or report.get("quality", {}).get("surface_area") != 0.5):
            raise SystemExit(f"Packaged CLI did not report features and triangle quality: {report}")

    recipe = directory / "box.recipe.json"
    recipe.write_text(json.dumps({
        "schema_version": 1,
        "defs": {"body": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{"source": "body", "ground": True}],
    }), encoding="utf-8")
    built = directory / "box.glb"
    subprocess.run([*cli_run, "build", str(recipe), "--out", str(built)], cwd=cli, check=True)
    report = json.loads(subprocess.check_output(
        [*cli_run, "inspect", str(built), "--json"], cwd=cli,
    ))
    if report.get("format") != "gltf" or report.get("counts", {}).get("triangles") != 12:
        raise SystemExit(f"Packaged CLI returned an unexpected recipe build inspection: {report}")
    check_cli_session(cli_run, cli, recipe)
    print("Packaged CLI inspection, GLB/USDZ readback, recipe build, and session workflow passed.")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package_dir", type=Path)
    parser.add_argument("--toolchain", default=DEFAULT_TOOLCHAIN,
                        help="Rustup toolchain for Cargo (default: %(default)s)")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="baozi-packaged-consumer-") as temporary:
        cargo = ["cargo", f"+{args.toolchain.removeprefix('+')}"]
        check(args.package_dir.resolve(), Path(temporary).resolve(), cargo)


if __name__ == "__main__":
    main()
