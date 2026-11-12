# Scope duplicate-key scratch and ordering to the current JSON object

The [JSON phase capture](2026-11-12-gltf-json-admission-cost.md) prices global duplicate-key
validation at 30.598/27.908 us on shared GLB32. Replace document-wide key collection/sort with the
current object's active key suffix. Each object frame retains its start; closing that object sorts
and validates only its suffix, then truncates it without changing parent keys. Array closes do not
truncate the parent suffix. The backing vector reuses peak active capacity. Remove per-key object
IDs and the global object-identity sort/grouping. Digest partitioning still requires exact decoded
scalar equality; literal/escaped Unicode keys retain one identity and the later key's raw range.

The existing fallible heapsort gains a native admitted-range operation; whole-vector sorting
reuses it. It neither allocates nor exposes a mutable Vec. Comparisons retain their actual work
charges and bounded cancellation. No unsafe code, hash replacement, compatibility mode or
unbounded quadratic-only duplicate check is introduced. A wide object still requires sorting.

Duplicate failure can precede a later syntax error. Its Tokens/Records evidence describes the real
scanned prefix, including the duplicate object's close, rather than pretending the full document
was scanned. First trusted cause/control precedence and refused publication remain unchanged.
All 1,033 Import/glTF nextest cases pass, with strict all-target/all-feature package Clippy and
workspace fmt. Existing nested/Unicode/limit/source/failure tests remain; new cases distinguish
same-name keys across objects from duplicates separated by nested values, in JSON and GLB.

## Fixed endpoints and object-count scaling

Build the normal candidate and reference at the identical absolute isolated path with Rust 1.95.0
O3/ThinLTO/one-codegen-unit/System/unwind. Each comparison runs two reversed-order rounds,
20 fresh retained children and 3 excluded warmups per engine/path, preserving original complete
geometry/precision checks. No Cargo/tests/sampler overlaps collection. The builder verifies the
candidate and restores all 1,666 isolated baseline source inputs. The
[116-row paired export](2026-11-12-object-key-stack-memory-lanes.csv) contains fixed 55 and scaling
medians, deltas, IQRs and ratios.

The original 55-path memory comparison establishes zero repeated gains and zero repeated losses
beyond both compared IQRs. Do not claim the nominal GLB32 improvement as a stable fixed-case win.
Test the actual algorithmic dimension separately: generate valid GLBs from the original GLB1 JSON/
BIN with an unknown root `vendorObjects` array containing 1, 256, or 4,096 `{"value":1}` objects.
Compact JSON is space-padded to 4-byte alignment, original BIN bytes and declared data stay unchanged,
and the GLB total/chunk lengths are regenerated. Each case keeps the original triangle, fields,
placements, scalar precision and expected geometry, verified by both engines. Artifact sizes are
936/3,996/50,076 bytes. This is an additional workload; it does not replace the fixed final matrix.

Microseconds:

| Input | Before R1/R2 | Candidate R1/R2 | Assimp R1/R2 | Ratio R1/R2 |
| --- | ---: | ---: | ---: | ---: |
|gltf-shared-32|550.395/516.104|510.959/492.666|162.167/150.605|3.151/3.271|
|gltf-key-objects-1|295.541/310.021|317.250/308.041|133.271/135.854|2.380/2.267|
|gltf-key-objects-256|404.021/400.771|352.125/354.750|160.854/160.771|2.189/2.207|
|gltf-key-objects-4096|1592.104/1586.375|1031.104/1042.292|341.479/340.416|3.020/3.062|

The 4,096-object case improves beyond both IQRs in both rounds: 1592.104/1586.375 becomes
1031.104/1042.292 us, about 35% less elapsed time. The one-object and 256-object nominal changes
do not both separate; no repeated regression is found. Retain this structural removal on its
confirmed object-scaling benefit, not a fabricated fixed 55 gain. Assimp still leads this new
4,096-object input by about 3x; that gap remains unsolved.

## Complete current comparison

Two new 14-case/110-path rounds pass every original semantic/precision observation. The
[220-row full export](2026-11-12-object-key-stack-full-lanes.csv) preserves file and memory paths.
68/69 paths exceed 1.2x, 68 repeated. This is an absolute current checkpoint; counts from separate
campaigns are not a paired regression claim. Selected memory medians, microseconds:

| Input / endpoint | Baozi R1/R2 | Assimp R1/R2 | Ratio R1/R2 |
| --- | ---: | ---: | ---: |
|obj-grid-128 /import|12665.021/12797.041|7591.625/7545.708|1.668/1.696|
|gltf-shared-32 /import|511.000/523.083|159.854/151.187|3.197/3.460|
|stl-repeated-1 /import|104.584/120.021|15.334/18.542|6.821/6.473|
|obj-repeated-1 /prepare|61.188/61.041|5.437/5.396|11.254/11.313|

Five independent same-method Darwin whole-child RSS cases each use three observations per engine:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
|obj-repeated-16384|16252928|26853376|0.605|
|obj-grid-128|25296896|38043648|0.665|
|gltf-shared-32|5505024|3063808|1.797|
|ply-f64-neighbors|4128768|4456448|0.926|
|stl-repeated-1024|4390912|2818048|1.558|

All five pass the separate 3x RSS limit. The 1.2x timing objective remains open. The larger source-
association algorithm is still being prepared in a separate draft and contributes nothing to this
measurement. Integrate it only after freezing this unit; preserve exact public provenance relations
and measure it independently. No package, push or PR is published.

Candidate SHA-256:
`5e989d9b678fb642bf629afbba3e27591dd5fd7907478b88cc9c61ab8bae0341`.
Receipts use `object-key-stack-*` under `target/review/format-depth-execution/`; the added scaling
corpus, JSON schema and exact source/BIN files live under `json-object-scaling-corpus/` there.
