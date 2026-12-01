# Wild Asset Corpus

The wild corpus runner checks that Baozi handles real assets without panicking. It is a
robustness check, not a requirement that every asset import or export successfully.

## Run locally

Build the CLI from this checkout with Rust 1.95.0. The harness uses only the standard
library and supports Python 3.9–3.13.

```sh
cargo +1.95.0 build --locked --release -p baozi-cli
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
Assimp FBX or COLLADA fixtures, and local Mixamo or Blender exports. Licensed or
private assets can remain outside the repository.

Directories are scanned in argument order, visiting sorted files before sorted child
directories. The scan matches supported extensions case-insensitively and does not follow
nested symlinks or junctions. Duplicate resolved file paths are processed once. The
defaults are `--max-assets 100`, `--max-file-bytes 134217728` (128 MiB, primary file only),
and `--timeout 30` seconds per command. A reached selection limit and oversized files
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

The manually dispatched [Wild Asset Corpus workflow](../../.github/workflows/wild-corpus.yml)
scans only fixture directories pinned in the checkout and uploads only these two reports.
Use the local runner for all other corpora.

```sh
python3 -B -m unittest discover -s scripts/tests -p test_wild_corpus.py
cargo +1.95.0 nextest run --locked -p baozi-cli --test convert_units
```
