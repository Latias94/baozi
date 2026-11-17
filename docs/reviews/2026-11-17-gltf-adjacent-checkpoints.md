# Remove adjacent glTF control checkpoints

Attribute sorting and duplicate-pair validation called `ctx.poll()` immediately
before `ctx.charge(WorkUnits, 1)`. The charge already polls the same operation.
Removing those explicit polls simplifies the caller, but the paired experiment
does not establish a stable performance improvement.

## Actual obligation

`ParseContext::charge` reaches `ImportStoreSessionOwner::admit_service_work`,
then `OperationInvocation::admit_service_work`. For this registered work
dimension, admission polls the coordinator before charging attempted work.
No comparison or untrusted callback occurs between the adjacent checks.

The change removes the two explicit checkpoints and their release counters
from `document/decode.rs::attributes`. Each comparison and adjacent pair keeps
its original work charge, cancellation check and error propagation. Duplicate
semantics and the test-only completed-pair hook remain unchanged. For GLB32,
this removes 64 redundant checkpoints, not 64 work units. It does not justify
removing polls from other callers.

## Paired complete-call experiment

The reference and candidate use the same uninstrumented private caller,
absolute build path, dependencies, Rust 1.95 release profile and inputs.
The sole runtime input change is `document/decode.rs`. Every call constructs
its real input, importer, request, Scene, operation and report.

Each case, variant and round uses 23 fresh children, excluding the first three.
Each child records its first call, four excluded calls, 128 subsequent calls
and a final call. The second round reverses variant and case order.
All **184 children, 24,656 complete calls and 368 first/last semantic and
precision checks pass**. Non-time summaries match across all calls and both
variants, including actual import work.

Microseconds; round one / round two:

| Input and call | Reference | Candidate |
|---|---:|---:|
| GLB1 first | 130.000 / 136.313 | 127.625 / 128.188 |
| GLB1 subsequent | 23.323 / 23.386 | 23.480 / 23.437 |
| GLB32 first | 211.937 / 229.209 | 237.688 / 210.625 |
| GLB32 subsequent | 86.958 / 87.281 | 88.417 / 87.094 |

The [CSV](2026-11-17-gltf-adjacent-checkpoints.csv) retains medians and IQRs
for first, subsequent and last calls. No change meets the existing rule:
at least 1 microsecond, exceeding both IQRs, in the same direction in both
rounds. This is **zero qualifying gains and zero qualifying regressions**,
not evidence of equivalence. Keep the deletion for its demonstrated redundancy.
The larger declaration and selected-format costs remain unresolved.

These are diagnostic caller results. They neither replace the ordinary
110-path comparison nor establish a new Assimp ratio. Assimp is not retimed.

## Verification and identity

glTF all-features nextest passes **539/539**; the public asset consumer passes
**145**, with one existing skip; fuzz library tests pass **16/16** and all
fuzz binaries compile. Strict glTF all-target/all-feature Clippy, formatting
and diff checks pass. There is no shared signature change.

Reference SHA-256:
`5d1d8c60bb0cb5344d8fb696d7b573ded4239b2a423a2022d2c8f2f24f93ae5c`.
Candidate SHA-256:
`d91ef636e76dc556e8be3aece607abf26369434c035e59ee6f8050ca9b89badb`.
Machine-local `gltf-adjacent-checkpoints-20261117-*` contains the 1,073-input
manifest, build, verification, complete observations and comparison summary.
No new ordinary timing, RSS or archive qualification is asserted.
