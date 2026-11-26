# OBJ Scale Profile

The repeated-triangle fixture has three positions and 256 faces at 1x. The integration test checks
that 1x, 10x, and 100x inputs preserve the shared positions and the exact face and index counts.
Criterion and the standalone probe also run the 1,000x input.

```sh
cargo nextest run --locked -p baozi --no-default-features --features format-obj --test integration -E 'test(obj_scale_preserves_shared_positions)'
python scripts/run_scale_profile.py
```

The probe reports input size and geometric counts. The collector records elapsed time and, on Linux,
peak process RSS from `/usr/bin/time`. Use a quiet host and the same optimized build profile to
compare observations. The scale profiling workflow publishes logs as run artifacts.
