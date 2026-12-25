# Wild Asset Corpus

The wild corpus runner checks that Baozi handles real assets without panicking. The optional
fidelity manifest also requires selected assets to retain scene data and export valid GLB.

## Run locally

Build the CLI from this checkout with Rust 1.97.1. The harness uses only the standard
library and supports Python 3.9–3.13.

```sh
cargo +1.97.1 build --locked --release -p baozi-cli
python3 scripts/run_wild_corpus.py \
  --baozi target/release/baozi --report-dir "/path/to/corpus-report" -- \
  "/path/to/glTF-Sample-Assets/Models" "/path/to/assimp/test/models" "/path/to/DCC exports"
```

On Windows, use `py -3.13` (or another supported version) and pass
`target/release/baozi.exe`. If you use a custom Cargo target directory, pass its built
executable directly, without a shell wrapper.

Provide one or more directories or individual files. Keep `.bin`, texture, and layer
sidecars in their original locations. Use `--` before input paths that start with a dash.
Paths passed to Baozi are absolute and point to the original files. The runner does
not fetch, stage, or alter inputs. Mixed corpora can include Khronos glTF samples,
Assimp FBX or COLLADA fixtures, BVH motion, URDF and MJCF robots, and local Mixamo or
Blender exports. Licensed or private assets can remain outside the repository.

Directories are scanned in argument order, visiting sorted files before sorted child
directories. The scan matches supported extensions case-insensitively and does not follow
nested symlinks or junctions. It recognizes MJCF in `.xml` files when the root element
can be identified from the first 64 KiB. Duplicate paths and hard links in the same
directory are processed once. Hard links in different directories are checked separately
because their relative sidecars may differ. The defaults are `--max-assets 100`,
`--max-file-bytes 134217728` (128 MiB, primary file only), and `--timeout 30` seconds per
command. A reached selection limit and oversized files
seen before it are reported. Baozi's normal import limits still apply to dependencies.

## What runs and what fails the gate

For each asset, both modes run `baozi inspect --json --features`, with `--strict` added
for Strict import. In each mode that inspects successfully, the runner independently calls
`baozi convert --preset gpu --loss-policy lenient` for GLB and USDZ, using the same import
mode as inspection. The GPU preset calls `Pipeline::for_gpu` before export. Export uses
Lenient loss handling in both runs so representation warnings do not prevent trying
the writers. Both exported files are checked for their format signatures in temporary
storage and discarded after the asset finishes.

An ordinary CLI rejection (`error: import`, `error: postprocess`, or `error: export`
with exit status 1) records its stage and does not fail the gate. A failed inspection
skips its two conversions without skipping the other import mode. Any panic, native
crash, timeout, capture limit hit, or unexpected CLI error fails the run. Rust panic
markers count even if the process exits successfully. An empty selection also fails.
The runner continues to collect results after per-command failures and exits with status
1 after writing both reports if the gate fails.

## Pinned fidelity and GLB validation

Pass `--expect` with a `baozi-corpus-fidelity/v1` JSON manifest. Each asset has a `path`
relative to an input directory, an optional one-based `root` operand index, a `format` ID,
and the names of required passing `steps`. The runner checks the `format`, minimum `counts`,
and required `features` against the inspection for each mode named in `steps`. Use the
`diagnostics` object to require diagnostic codes by step. Missing or ambiguous matches and
unmet assertions fail the gate and appear under fidelity in both reports. `--fidelity-only`
looks up the manifest paths directly and applies the asset limit to those matches.

Every required GLB export is re-imported with `baozi inspect --strict --json` before the
temporary file is deleted, including exports made from a Lenient source import. The
re-import must succeed and contain scene data. Set nonnegative `output_min_*` values
such as `output_min_triangles`, `output_min_meshes`, `output_min_skins`,
`output_min_animations`, or `output_min_materials` to require counts from the exported
file, independently of the source `counts`. Point and motion assets can instead require
vertices, nodes, or animations. The JSON report records the re-import under
`output_inspect` for the corresponding GLB step.

An asset with required inspection and GLB steps can set `validate_glb: true` to require zero
validator errors on those GLB steps. Install Khronos glTF Validator and pass `--gltf-validator`
a module path or a Node module name resolvable from the invocation directory. `BAOZI_GLTF_VALIDATOR` can supply
the same value. `--require-gltf-validator` treats missing configuration as a command-line
error. When configured, the validator runs on every successful GLB export within the same
timeouts and output caps as the CLI. Validator errors and execution failures fail a step.
Warnings are counted in the JSON step summary.

The pinned F64 PLY and BVH motion entries set `glb_preset` to `none` so the authored precision
and Euler rotation curves reach the GLB writer and trigger `gltf.position_precision` and
`gltf.animation_euler`. The default GPU preset narrows positions and bakes Euler curves before
export. The Pixar USDC sample requires Lenient success because its BasisCurves prim is reported
as unsupported.

Run the cohort from the repository root using the fixture roots in this order. Omit
`--fidelity-only` to check every supported asset in those directories.
[Pinned manifest](corpus-fidelity.json)

```sh
validator_dir=/path/to/temporary/validator
npm --prefix "$validator_dir" install --no-save gltf-validator@2.0.0-dev.3.10
export BAOZI_GLTF_VALIDATOR="$validator_dir/node_modules/gltf-validator"
cargo +1.97.1 build --locked -p baozi-cli
cargo +1.97.1 nextest run --locked -p baozi --test gltf_export --all-features
python3 scripts/run_wild_corpus.py --baozi target/debug/baozi \
  --report-dir "$validator_dir/fidelity" --expect docs/testing/corpus-fidelity.json \
  --fidelity-only --gltf-validator "$BAOZI_GLTF_VALIDATOR" --require-gltf-validator -- \
  tools/consumers/assets/fixtures/upstream/Models \
  tools/consumers/assets/fixtures/references/assimp/test/models \
  tools/consumers/assets/fixtures/openusd \
  crates/baozi-cli/tests/fixtures \
  web/demo/app/public/samples
```

## Reports and manual CI

`report.json` (`baozi-wild-corpus/v1`) contains the selection limits, step totals,
relative paths, statuses, and bounded summaries. Successful inspections retain scene
counts, feature occurrence counts, and diagnostic code counts rather than entity lists
or diagnostic messages. Named summaries retain up to 64 labels each in sorted order.
The default per-command capture caps are 2 MiB for stdout and 256 KiB for stderr.
To override them, pass `--max-stdout-bytes` and `--max-stderr-bytes` with positive sizes
in bytes. The runner records the effective caps in `report.json`. It does not retain
raw logs, absolute input paths, temporary paths, or timings. `report.md` summarizes the
same gate and step outcomes. Reports can still identify assets by their relative names.

The [CI workflow](../../.github/workflows/ci.yml) runs the fidelity cohort and GLB writer tests
with the pinned validator. The manually dispatched [Wild Asset Corpus workflow](../../.github/workflows/wild-corpus.yml)
validates the wider fixture set and uploads the two reports. Use the local runner for other
corpora.

```sh
python3 -B -m unittest discover -s scripts/tests -p test_wild_corpus.py
cargo +1.97.1 nextest run --locked -p baozi-cli --test convert_units
```
