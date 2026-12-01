# Import and Conditioning Scale Profile

Run the full scale profile from the workspace root with Rust 1.95.0, cargo-nextest, and Python
3.11 or newer. Use `/opt/homebrew/bin/python3.13` for the Homebrew reproduction. No Python
packages or USD/Pixar bindings are needed.

```sh
python3 scripts/run_scale_profile.py --threads 4
```

The existing repeated-triangle OBJ test checks that the 1×, 10×, and 100× inputs preserve
three shared positions and exact face and index counts. Criterion and the standalone OBJ
probe also run the 1,000× input. This remains a separate test of shared positions, not
the OBJ result in the multi-format table.

The tiled-grid probe runs GLB, ASCII FBX, COLLADA, USDA, OBJ, binary PLY, and binary STL at
100,000, 500,000, and 1,000,000 triangles. Each case runs three fresh processes per mode:
import only, serial conditioning and export, and conditioning and export with an explicit
Rayon pool. Serial and parallel use the same default Baozi features plus `export`, with
`parallel` enabled only on the parallel build. A command error, incorrect geometry count,
or a byte difference between paired meshopt GLBs fails the run. Timings, RSS, and optional
comparator results do not gate it.

The collector records phase timings, median conditioning speedup, input and output SHA-256
digests, and high-water process RSS measured with `/usr/bin/time`. Linux `%M` is converted
from KiB to bytes. macOS reports bytes. Import-only and full-pipeline peaks are from different
processes and must not be subtracted to estimate a pass's allocations. If RSS is unavailable
it is recorded as null, not zero. Generated assets are temporary. The
[scheduled workflow](../../.github/workflows/scale.yml) publishes `report.json`, command
logs, and Criterion results even if the run fails.

## Soft alerts

Supply `--baseline path/to/report.json` to compare with an earlier successful run. The
workflow retrieves up to three recent successful artifacts on the same branch and uses the
first compatible report. With no usable baseline (including the first run), it still
publishes measurements and records why no comparison was made.

Schema, OS, architecture, CPU model and logical CPU count, runner image family, Rust compiler,
RSS method, repeat count, and Rayon pool size must match. Metrics are joined by format,
triangle count, input digest, and execution mode. A median increase above the applicable
threshold is recorded in `baseline.alerts` and emitted as a GitHub Actions warning.
The thresholds have absolute floors so noise on short or low-RSS probes does not dominate.

| Metric | Alert if the increase exceeds |
| --- | --- |
| Import-only import time, serial or parallel conditioning/export time | The larger of 25% and 5 ms |
| Import-only, serial or parallel peak RSS | The larger of 20% and 4 MiB |

Use the same compiler settings on a quiet host when confirming an alert. The report in
[benchmarks.md](benchmarks.md) is a macOS observation, not a baseline for Linux CI.
Keep a known-good report from the same host if you need to detect gradual drift that
week-to-week comparisons may miss.
