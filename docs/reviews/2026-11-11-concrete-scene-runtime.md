# Concrete Scene runtime checkpoint

The fresh import, selected geometry edit and space conversion paths now publish their actual
typed Scene owners. The Scene-specific seven-cell directory, 34-cell count mirror, generic
activation host, root/slot pairing and freeze graph are removed. The existing operation ledger,
physical account, actual table validation, original owned failures and final control remain.
This checkpoint implements KTD11 in the
[format-depth plan](../plans/2026-11-10-1234-refactor-format-depth-extension-plan.md); U9 remains open.

## Resulting contracts

- A candidate privately owns its tables and central validation result. Its operation origin
  prevents an equal-shape, same-account sibling invocation from publishing it.
- The destination and final control are qualified before generation reservation. Successful
  commit binds the generation and moves the original owners. Borrowed postprocessing constructs
  its complete report before swapping the caller's Scene once.
- Physical and logical admissions shrink to the builders' actual backing capacities before the
  single shared-header bind. New evidence scalars and references are controlled ordinary writes;
  private immutable writer receipts avoid replaying those buffers during closure validation.
- Selected failure work reserves a fixed 58 units: three members and fixed 24-unit construction
  and validation allowances. Removed model-sized evidence replay no longer withholds usable work.
- Typed factories admit the known Producer work envelope once and complete each normally returned
  action on the original row. Unused pending work is released; attempted work remains monotonic.
  The invocation-wide cancellation debt is preserved. An action panic remains terminal even if
  the builder catches it. A regression first reproduced successful publication after a caught
  panic, then passed with the private in-flight marker.
- `canonical_block_count` and old member-count accessors are deleted. Import reports
  `committed_scene_publications`; postprocessing reports `committed_scene_outputs` and
  `published_outcome_evidence_members`. A changed success commits one Scene. The preparation
  action contract is `typed-scene-preparation-actions/v8`.

Unique value, source-domain, lifetime, sibling-branch, cancellation, budget, generation exhaustion,
callback-body panic and capture-destructor panic cases run on the real Selected/Space paths.
Fixtures that only proved the removed private protocol are retired.

## Verification

On Apple ARM64 with Rust 1.95.0, the final runtime checkpoint passed:

- Workspace nextest: 3,669 passed, six existing skips.
- Workspace doctests: 78 passed.
- Workspace strict Clippy: all targets/features, no dependency linting, warnings denied.
- Workspace formatting check.
- Standalone asset consumer: 142 passed, one existing skip.
- Standalone scene consumer: nine passed, including the independent format fixture, with
  `BAOZI_EXPECT_FORMATS=gltf,obj,ply,stl` for its explicit all-feature registration expectation.
- Fuzz library lifecycle/seed tests: 16 passed.
- Strict Clippy for the asset and scene consumers.

Independent source review closed the actual-capacity, evidence-write accounting, fixed terminal
reserve and builder-caught-panic findings. No P1/P2 remained in those reviewed changes. These are
local source checks, not extracted-package or release qualification.

## Measured performance and remaining work

Two ordinary affected-subset rounds used the existing collector: nine cases, 36 memory-input
lanes, three fresh warmups and 20 alternating fresh-process retained observations per engine/lane.
The control is Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Both rounds used Rust 1.95.0 release, the System allocator, ThinLTO and one codegen unit, with no
concurrent build, test or profiler. Every lane's semantic observation succeeded.

The fixed Baozi executable has SHA-256
`fb13ab009b21fac2d2ee46489da553074a6fadbac788503a2ff5959f4c527ce8`.
Its frozen source-input fingerprint is
`1d322db0f3e32f6f1707b45d8698ed51297b828db0d00126395980ca8400e095`;
505 compiled workspace inputs were checked against the 1,645-file snapshot before and after
the actual Cargo artifact build. Machine-local raw reports and manifests are retained under
`target/review/format-depth-execution/concrete-scene-bulk-contained-*`.

| Memory-input lane | Round 1 median | Round 2 median | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ grid128 import | 20.984 ms | 21.044 ms | 2.626 / 2.628 |
| OBJ grid128 pipeline | 22.014 ms | 22.011 ms | 2.477 / 2.461 |
| OBJ repeated16384 preparation | 1.536 ms | 1.541 ms | 2.793 / 2.768 |
| OBJ repeated1 preparation | 144.167 us | 141.062 us | 26.212 / 25.744 |

The first concrete implementation regressed grid128 import to 25.286 ms. Actual import native
samples located 19.66% of total samples in generic per-scalar action-ledger handling under typed
materialization (73.28% of that stage). One-envelope factories removed most of this regression.
Compared with the preceding borrowed-API checkpoint, grid128 import is still about 0.8–0.95 ms
slower, beyond both runs' endpoint interquartile ranges, while remaining below the 3x target.
The small real edit improved from 197.417 / 193.938 us beyond both endpoint interquartile ranges.

Eighteen of the 36 lanes remain above 3x in each round. Small first imports, small changed edits,
read-only preparation and some extraction paths need separate current-source attribution.
Earlier cold/warm and format-stage diagnostics are evidence for choosing measurements, not a
substitute for this source's fresh-process timing. The two full 14-case/110-lane rounds, final
same-method Darwin whole-child RSS checks and actual package-archive rehearsal remain required.
This checkpoint does not satisfy the overall performance goal.
