# Current persistent float-writer cost

The accepted STL1024 warm import spends most sampled execution in the per-scalar finite writer.
This is a concrete persistent hotspot, separate from the executable first-touch contribution and
small-import fixed envelopes. It justifies changing the granularity of closed numeric construction,
not deleting destination finite checks or adding threads to small imports.

The accepted source is `e7e3dd0` (runtime unchanged from `0fdc330`). A minimal diagnostic caller
uses an immutable preloaded input and compiled public request, then repeatedly creates and destroys
complete public `read_bytes` sessions and reports. It runs four discarded warmups, announces readiness,
and executes for seven seconds. `/usr/bin/sample` samples five seconds at a one-millisecond interval.
The first and last full Scene snapshot digests must match. Neither library instrumentation nor
alternative control, parser, allocator or output path is present.

| Actual complete-import loop | Main-thread samples | `append_finite` self samples | Share |
| --- | ---: | ---: | ---: |
| STL1024, round 1 | 3,729 | 2,398 | 64.31% |
| STL1024, round 2 | 3,726 | 2,365 | 63.47% |

The public `ImportPlan::read_bytes` subtree has 3,607 / 3,627 samples; the finite writer therefore
accounts for 66.48% / 65.21% of that subtree in these runs. The sampler records whole returned
operations, including ordinary cleanup and occasional loop timing. Shares are diagnostic sampled
execution, not cold endpoint prices, exact cycles, or a promise of equivalent removable time.

The two loops complete 173,495 / 174,407 imports. The corresponding STL1 loops complete
642,918 / 651,282 imports and show dispersed fixed costs: memory movement, allocation/free, root
execution services, detection, polling and mutex operations. They have no comparable dominant
scalar-copy hotspot. All four runs preserve complete first/last snapshot digests. Loop iteration
counts are not cross-engine benchmark results.

## Executed mechanism

Current `append_finite` iterates each scalar through `TypedStorageBuildControl::run_unit`. The
actual retained builder forwards to `StoreOutputStorageBuildControl::run_bounded(1)`. Every scalar
checks sticky failure, pending action, remaining producer work and failure state, applies the
control frontier, checks pool capacity and finite bits, stores the scalar, updates the already
reserved producer row, clears pending state, and updates control debt. No new ledger reservation or
ledger lock occurs per scalar. Physical admission and binding surround the field, not each number.

The linked F32 instance is
`__ZN10baozi_core15canonical_scene5store13typed_storage8geometry5build13append_finite17h24fe22c34765f8f3E`,
at unslid address `0x100245634`. Its ordinary success loop is scalar. The finite-bit test is near
offset `0x154`; the actual F32 store near `0x3d0`; reserved-row completion, remaining-work and
control-debt updates occupy `0x3e4` through `0x434`. The hottest collapsed sample entries include
offsets 1,036 / 1,056 within that latter region. Instruction placement corroborates the executed
mechanism; the collapsed sampler does not report a precise per-instruction breakdown. Do not
attribute the entire 64% to accounting alone.

## Next construction change

Use a bounded contiguous finite append as one actual writer action. The closed writer can check
the admitted end once, scan finite values with original scalar coordinates, then append the
immutable slice. Keep the real scalar-length control cost and existing maximum 256-cost frontier;
work counters must count the actual returned blocks, not synthesize removed scalar callbacks.
Source-reader frontiers and complete pre-projection source checks remain separate. Sparse selectors
remain individually checked before values and defaults. Failed blocks publish nothing and retain
the original precise semantic cause.

The [older 32-scalar variant](2026-11-12-bounded-geometry-copy.md) was explicitly rejected after
neutral cold comparisons. This new accepted-source CPU measurement is the missing causal
evidence for revisiting numeric action granularity. A new implementation must be assessed on both
complete ordinary endpoints and the now-identified persistent writer cost, without repeating the
unrelated owner/error-layout search or introducing a transfer-proof framework.

## Evidence

Diagnostic binary SHA-256 is
`46e9fea4669d4f9d75403308247b2205c8bd78ede61f86e92cd88f76e0f2943e`.
The caller uses the same Rust1.95 O3/ThinLTO/one-codegen-unit/System/unwind profile; its absolute
path and linked layout differ from ordinary qualification. Source/driver input hashes and build
metadata are in `current-import-warm-profile-build-manifest.json`; original run commands and full
samples are `current-import-warm-cpu-*`; the exact linked disassembly is
`current-import-warm-append-finite.asm`, all under `target/review/format-depth-execution/`.
No ordinary receipt or product source is changed by this report.
