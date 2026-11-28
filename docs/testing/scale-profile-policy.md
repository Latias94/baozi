# Import and Conditioning Scale Profile

The repeated-triangle fixture has three positions and 256 faces at 1x. The integration test checks
that 1x, 10x, and 100x inputs preserve the shared positions and the exact face and index counts.
Criterion and the standalone probe also run the 1,000x input.

```sh
cargo nextest run --locked -p baozi --no-default-features --features format-obj --test integration -E 'test(obj_scale_preserves_shared_positions)'
python3 scripts/run_scale_profile.py --threads 4
```

The second probe builds a tiled OBJ at 100,000 and 1,000,000 triangles, imports it, applies
`Pipeline::max_quality()`, and writes a meshopt-compressed GLB. Each size runs three times with
`parallel` disabled and three times with an explicit host pool. The check requires identical
GLB bytes in each serial and parallel pair.

The collector records per-phase time, median conditioning speedup, and peak process RSS from
`/usr/bin/time` on Linux and macOS. Measurements are advisory because hosted runner capacity
varies. Use a quiet host and the same build profile to compare observations. The scheduled
workflow publishes `report.json` and command logs as run artifacts. [Scale workflow](../../.github/workflows/scale.yml)
