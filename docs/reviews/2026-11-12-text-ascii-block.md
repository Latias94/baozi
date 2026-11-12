# Batch ordinary ASCII checks inside admitted source blocks

After the [delimiter optimization](2026-11-12-obj-reference-delimiter.md), text processing remains
20.75%/21.42% of sampled grid import CPU. Inspection maps the preflight samples to the scalar
ASCII/control loop. Reduce printable-ASCII checks over native 16-byte arrays inside already
admitted chunks. Any exceptional block returns to the original exact predicate for tab/control,
newline and Unicode behavior. All source/work/storage/error/cancellation boundaries remain.
No dependency, unsafe code, public mode or compatibility adapter is added.

The generated ARM64 release contains `ldr q0`, `add.16b`, `cmhi.16b`, and `umaxv.16b` in the actual
conformance function. This establishes vector code generation, not a speedup. All 851 related
Import/OBJ/PLY/STL nextest cases, strict all-target/all-feature package Clippy and workspace fmt pass.
The complete prior workspace qualification belongs to the physical-account report; no unrelated
full correctness rerun is claimed for this one-function local change.

## Measured change against the accepted delimiter source

Two normal 55-path memory comparisons use 20 fresh retained children and three excluded warmups
per engine/path. Compare delimiter source `ed58e51` then candidate, reversing build order in round
two. The absolute isolated build path, corpus, original geometry/precision checks and Rust 1.95.0
O3/ThinLTO/one-codegen-unit/System/unwind settings are fixed. No Cargo/tests/samplers overlap.
The builder verifies the candidate and restores all 1,666 baseline source inputs. The
[110-row memory export](2026-11-12-text-ascii-block-memory-lanes.csv) preserves medians/IQRs and
deltas. Microseconds:

| Path | Before R1 / R2 | After R1 / R2 | Delta R1 / R2 | Assimp R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| grid128 import |13437.521 /13311.458|12895.583 /12794.687|-541.938 /-516.771|7605.001 /7456.270|1.696 /1.716|
| grid128 pipeline |14260.312 /14430.604|13574.209 /13852.688|-686.104 /-577.917|8419.917 /8362.104|1.612 /1.657|
| OBJ16384 import |2865.334 /2856.625|2850.000 /2835.646|-15.334 /-20.980|2583.438 /2571.959|1.103 /1.103|

Grid128 import improves beyond both compared IQRs in both rounds. Pipeline's second-round delta
is smaller than both IQRs, so do not claim a repeated pipeline improvement. There is one confirmed
repeated gain and zero repeated regressions. Retain this small native block scan.

## Current complete comparison

Two new complete 14-case/110-path rounds pass all original geometry/precision checks. The
[220-row full export](2026-11-12-text-ascii-block-full-lanes.csv) includes both file/memory IO modes.
69/68 paths exceed the 1.2x timing target, 67 in both rounds. These are current comparison counts,
not a claim of regression against earlier full runs taken at different times. Selected memory
medians are microseconds:

| Path | Baozi R1 / R2 | Assimp R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| obj-grid-128 import |12549.125 /12871.562|7428.562 /7673.355|1.689 /1.677|
| obj-grid-128 extract |828.167 /839.062|531.958 /518.271|1.557 /1.619|
| obj-repeated-16384 import |2852.729 /2831.521|2551.709 /2528.042|1.118 /1.120|
| gltf-shared-32 import |552.500 /503.416|164.875 /156.395|3.351 /3.219|
| stl-repeated-1 import |124.937 /109.376|15.542 /15.666|8.039 /6.981|
| obj-repeated-1 prepare |62.730 /60.312|5.979 /5.500|10.492 /10.965|

Five independent same-method Darwin whole-child RSS cases use three observations per engine,
without timed-ratio eligibility. Bytes:

| Case | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
|obj-repeated-16384|16269312|26853376|0.606|
|obj-grid-128|25313280|38043648|0.665|
|gltf-shared-32|5668864|3031040|1.870|
|ply-f64-neighbors|4161536|4456448|0.934|
|stl-repeated-1024|4407296|2818048|1.564|

All five pass the separate 3x memory limit. The overall goal remains open: grid import still has a
large absolute gap, shared GLB and tiny cold imports remain expensive. Continue direct current-source
CPU attribution and price parser element-state checks rather than assuming threads or language
performance explains the gap. The unified record cursor remains a hypothesis whose native-copy
cost must be measured; no unimplemented rewrite is credited with this gain.

Candidate executable SHA-256:
`2dfa995d0ea49b888adb11b4960473d29944992a0ab2344d06ded26900d906d6`.
Local receipts use `text-ascii-block-*` under `target/review/format-depth-execution/`.
