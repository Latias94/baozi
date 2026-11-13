# Remove repeated responsibilities before tuning individual checks

Current runtime is `2d82f18`, with the [single-traversal glTF implementation and complete measurements](2026-11-13-streamed-gltf-declarations.md). The latency target remains Baozi / Assimp <= 1.2. This audit distinguishes obligations that need an implementation from intermediate protocols that merely repeat them. A whole phase's elapsed time is not an estimate of removable work.

## Directions supported by earlier changes

| Direction | Removed responsibility | Remaining owner |
| --- | --- | --- |
| One ordinary import session | Bind/attach/assembly/fallback exchanges and mirrored terminal products | The original operation, account and real Scene candidate |
| Fixed ordinal ledger rows | Runtime key domains/catalog projection and synthetic output counters | Actual owner-defined dimensions and the admitted numerical rows |
| Checked destination construction | Prepared row mirrors and repeated producer-local proof/plan protocols | Actual writers check values as they mutate; destination relations check cross-table meaning |
| Resource observations | Replay/negative/namespace certificates, transcript and graph digests | Actual acquired/request observations, authority, closure and physical snapshots |
| Direct declaration source ranges | A redundant entity table, completion writes, global sort and presence-only lookup pass | Original typed declaration ordinals and raw ranges |
| Single typed JSON traversal | Generic structural rows, child links, index field/projection replay and suffix scans used only to override an earlier error | Reader grammar and duplicate scratch; actual typed declarations and selected deferred values |
| No compulsory raw snapshot fingerprint | An entire SHA pass, digest cache, report field and hash-derived fallback labels | Immutable snapshot ownership, exact cache binding, actual authority and useful logical source paths |

The common pattern is to place each invariant at its actual mutation or use. Removing a certificate while leaving both producers and consumers rebuilding its facts would not accomplish that. Neither would introducing a new trusted fast path beside the original pipeline.

The [direct declaration replacement](2026-11-13-direct-declaration-sources.md) changes its first Unique256 import from 3173.604 / 3153.480 to 2584.563 / 2572.729 us in its paired experiment. The [independently isolated raw-hash deletion](2026-11-13-snapshot-hash-removal.md) changes Grid128 import from 11863.979 / 11836.271 to 11250.938 / 11327.146 us. The latest streamed-declaration treatment has six repeated scaling/permutation gains and no repeated regression, while its ordered first comparison remains unseparated. These experiments have different references; their deltas must not be added into a synthetic end-to-end result.

## What Assimp actually does

The reference is Assimp 6.0.6, commit `a79ff6bbce54d3e01186a918dc6374ed55317426`.

- [Importer.cpp](../../repo-ref/assimp/code/Common/Importer.cpp) dispatches a format reader, applies requested validation, preprocesses the resulting Scene and then applies requested postprocessing. Around lines 730-753 it explicitly prevents the requested `ValidateDataStructure` process from executing twice. A requested whole-scene check differs from validating every intermediate representation.
- [glTF2Asset.inl](../../repo-ref/assimp/code/AssetLib/glTF2/glTF2Asset.inl) parses a RapidJSON document and attaches `LazyDict` instances to it. Assimp is not a single-pass typed decoder. Its mature reader/handler infrastructure informs Baozi's split without making the two implementations identical.
- [glTF2Importer.cpp](../../repo-ref/assimp/code/AssetLib/glTF2/glTF2Importer.cpp), beginning at `ImportMeshes`, counts real output meshes, builds index remapping and extracts accessor data into `aiMesh` arrays. The useful comparison is the actual destination and temporary data ownership. Assimp also repeats some work per primitive; its existence does not justify assuming all repeated accessor uses are shared.
- [STLLoader.cpp](../../repo-ref/assimp/code/AssetLib/STL/STLLoader.cpp) constructs the real root, mesh arrays and material. It also reads/copies the file buffer and allocates per-face indices. Its advantage is not evidence that it has no allocations, scans or checks.

Follow the concrete ownership and validation placement. Preserve Baozi's precision, source and immutable-edit semantics where they serve real callers, while removing unused protocols that were added to support those semantics indirectly.

## Locate current common import costs

One isolated overlay adds five disjoint session clocks and one nested format clock to current production bodies. It changes no production source or service. Three inputs run 20 retained fresh children after three excluded warmups, twice with reversed input order: all 138 original analytic/precision observations pass. Diagnostic binary SHA-256 is `11f5cb8115a2564e609e1d8c799408e3d2d3ce1fcb87c7756329d999bd2bca80`. The build restores all isolated original inputs.

[All six summaries](2026-11-13-import-completion-phases.csv) retain medians and IQRs; local `target/review/format-depth-execution/import-completion-phases-receipt.json` retains individual observations. Times are microseconds, round one / round two.

| Input | Startup | Format callback, inclusive | Execution outside format | Staging + handoff + terminal |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 4.063 / 4.084 | 46.938 / 44.521 | 16.188 / 15.896 | 3.958 / 4.043 |
| GLB32 | 4.438 / 4.229 | 254.438 / 249.750 | 18.500 / 17.750 | 4.417 / 4.271 |
| Shared1024 | 4.937 / 4.646 | 3080.354 / 3120.459 | 20.271 / 19.729 | 6.126 / 5.500 |

Format includes real table construction and validation. Execution outside format is computed within each child, not by subtracting medians. Startup excludes the preceding policy/backing construction. The outside-spans residual includes that construction, call/clock overhead and the diagnostic print after terminal completion. There is no imported-scene priming or empty-clock correction. Linked layout and added clocks affect small cold measurements; these values locate work and do not replace ordinary timing or establish a gain.

Terminal/report processing cannot explain most of the current gap, particularly on Shared1024. Its complete measured span is about six us against a roughly three-ms format callback. Source necessity still determines whether an individual responsibility should remain; elapsed size determines its performance priority.

Two tempting cuts also fail the deletion test before implementation:

1. Default scratch accounting is an actual finite capacity authority, not a duplicate physical retained lease. The assets consumer reads work/peak/open evidence and exposes a work ceiling. Removing that enforcement would change useful behavior rather than remove an unused proof.
2. `try_import_store_plan` looks like repeated immutable policy compilation, but `LedgerLimits` owns the actual dimension rows, work rows and terminal snapshot staging that become each running ledger. Moving it into `ImportPlan` would require another prototype/copy or different ownership. Its name alone does not establish a redundant phase.

Earlier empty-domain owner and inline-payload experiments already removed concrete allocations without a stable ordinary gain. Their [negative measurements](2026-11-13-empty-domains.md) remain relevant. Do not recreate those wrappers or assume that fewer allocations automatically close the cold latency gap.

## Current deletions

Unobserved progress has no production reader. Its operation-local rows only validate subsequent
presentation updates and maintain their coalescing state. The earlier read-only audit recommends
preserving this because public tests exercise rejection without an observer. That receipt remains
unaltered. The implementation decision uses the user's explicit pre-release breaking-change
authorization: those tests demonstrate old behavior, not an independent need for it.

Without an observer, the revised path polls actual control and returns. It does not validate
unseen completed/total/phase values, search/update history or admit progress backing. Signal,
deadline and latched failures remain active. With an observer, the original bounded state,
monotonicity, coalescing and terminal delivery remain. Tests that exercise presentation validation
install an observer; default-control coverage uses tight state/evidence bounds and invalid unseen
values, compares actual final administrative bytes against no-report execution, and observes
signal/deadline cancellation through reporting itself. No new option or parallel control path is
introduced.

The terminal gate result cache also disappears. Consuming finish is its sole production caller;
there is no second cache read. Delete the field, its cached-result branch and cloned assignment.
The control state consequently no longer needs a ledger-dimension type parameter. Actual final
progress, post-event polling, extension disposal, terminal close and publication order remain.

These are small responsibility deletions. The four-format ordinary comparison has zero repeated
gains and zero repeated regressions. Retain the explicit removal of unused presentation behavior
as an independently requested simplification; no latency improvement is established. The coarse
completion clocks do not price these particular instructions.

The same audit finds two smaller private leftovers. Session phase witnesses are
`PhaseProof<S>(PhantomData<fn() -> S>)`, created without any actual session binding; stage methods
ignore them and perform their real data checks separately. Remove that private trait, three marker
types, aliases and argument/result threading, keeping the explicit acquisition/selection/parse
order and actual `last_completed` facts. The completed-candidate query only returns `Ok(match
pending)` after the old projection disappeared; return its real `Option` directly. Neither cut
removes actual draft/validation evidence or duplicate-submission rejection. The reviewed five-path
patch is now applied; stale internal witness error names are updated to describe actual missing
data. These private changes are not included in the preceding progress treatment's measurements.

### Actual progress-treatment qualification

All 2859 workspace tests pass, with six existing skips. Strict all-target/all-feature workspace
Clippy and fmt pass. Independent assets 145/one existing skip and scene 9/all four formats pass.
The Operation doc command succeeds with zero doctests; it is not represented as additional
runtime coverage. A bounded independent static review of the four original code/test paths has
zero confirmed P1/P2 issues. Subsequent fixture-only corrections are parent-reviewed and covered
by the complete workspace run.

The first workspace run stops on a facade work floor still including the deleted mandatory raw
hash. Its independent correction is committed as `94ceb69`; the second run passes 2856 tests and
finds three internal/ledger fixtures still creating progress buffers or checking final regression
without an observer. Install real Continue observers and preserve their exact capacity injection,
credit-mismatch and final rejection assertions. The third full run passes all 2859. Both red
receipts remain in local `unobserved-progress-verification.json`; no production control or budget
rule is weakened to satisfy them.

The same absolute isolated source path, Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind,
20 retained fresh children after three excluded warmups and reverse variant order in round two
are retained. All original analytic/precision checks pass. Reference SHA-256 is
`2d34c2b3a51df7a60825e1c8e496b9980090cdc978a419d06067f5fe89fa30cc`; progress candidate is
`6cefcb7d91b23bf1bc9b98ce8ce41009d1f859bd05e26075a0f0c4f5e9c0a4e3`.
[All eight paired rows](2026-11-13-unobserved-progress-lanes.csv) retain exact medians/IQRs.
Times below are microseconds, round one / round two.

| Memory import | Reference | Candidate | Difference | Same-run Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: |
| STL1 | 112.854 / 113.521 | 106.855 / 108.000 | -6.000 / -5.521 | 17.437 / 19.854 | 6.1280 / 5.4397 |
| GLB32 | 362.230 / 327.688 | 352.959 / 337.000 | -9.271 / +9.313 | 165.667 / 160.292 | 2.1305 / 2.1024 |
| Grid128 | 11354.937 / 11464.250 | 11396.709 / 11417.063 | +41.771 / -47.188 | 7771.417 / 7750.875 | 1.4665 / 1.4730 |
| PLY F64 neighbors | 128.958 / 133.042 | 118.375 / 123.542 | -10.583 / -9.500 | 135.354 / 137.667 | 0.8746 / 0.8974 |

None of the differences exceeds both endpoint IQRs in both rounds. Do not expand this small
presentation cleanup into repeated same-path tuning to obtain a favorable result. The 1.2-times
goal remains open. The final combined qualification below includes the private-protocol deletion;
these eight treatment rows must not be attributed to that later source.

### Final combined source

The five-path private cleanup passes all 466 Import tests, strict all-target/all-feature Import
Clippy and formatting. Existing tests retain actual cancellation milestones, wrong submission,
source/authority, finite-budget and physical release assertions. No new tests mirror the private
empty-marker deletion. [ADR0046](../adr/0046-import-session-lifecycle-and-outcome-ownership.md)
records actual lifecycle facts without witness plumbing. The final ordinary source SHA-256
matches its build manifest; binary SHA-256 is
`04816924f2c1c54f5ea8dac97c2201e6f888f0242af1baf16b3f924988c611db`.

[All 220 final observations](2026-11-13-private-phase-cleanup-full-lanes.csv) cover two complete
110-path rounds, preserving every original semantic/precision check. There are 52/53 paths above
1.2 times, with 51 repeated; 17/18 exceed 3 times. These are current-source qualification values,
not a paired estimate of the private cleanup's effect. In particular, the lower final STL1
medians cannot be booked as a speedup from removing zero-sized markers.

| Memory import | Baozi us R1/R2 | Assimp us R1/R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ repeated16384 | 2651.959 / 2741.021 | 2583.000 / 2673.751 | 1.0267 / 1.0252 |
| Grid128 | 11420.355 / 11258.396 | 7821.396 / 7703.251 | 1.4601 / 1.4615 |
| GLB1 | 194.230 / 207.375 | 109.375 / 130.521 | 1.7758 / 1.5888 |
| GLB32 | 289.521 / 333.104 | 143.125 / 147.105 | 2.0229 / 2.2644 |
| STL1 | 82.042 / 85.479 | 16.666 / 14.729 | 4.9225 / 5.8033 |
| STL1024 | 120.542 / 150.375 | 37.355 / 39.771 | 3.2270 / 3.7810 |
| PLY F64 neighbors | 102.334 / 110.459 | 129.770 / 125.895 | 0.7886 / 0.8774 |

Five separate whole-child Darwin RSS cases remain below the existing 3 times memory ceiling:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated16384 | 16220160 | 26869760 | 0.6037 |
| Grid128 | 25346048 | 38043648 | 0.6662 |
| GLB32 | 5308416 | 3031040 | 1.7514 |
| PLY F64 neighbors | 4112384 | 4456448 | 0.9228 |
| STL1024 | 4407296 | 2818048 | 1.5640 |

Local `private-phase-cleanup-verification.json` and `private-phase-cleanup-final-summary.json`
retain exact commands, raw observations and source/build identities. The isolated build restores
all 1666 original inputs; no main-tree restoration or concurrent toolchain/collector runs occur.
The latency goal remains open. Locate the actual base-geometry staging/construction contribution
before selecting the larger destination-interface rewrite below.

## Larger next ownership cut

The current glTF base-geometry F32/U32 pools have one producer and one submission consumer.
`parser.rs` decodes the complete selected numbers into format-owned pools;
`parser/normalized.rs` reconstructs borrowed slices for Core; Core allocates final fields and
checks/copies those values during actual mutation. Source-profile construction, morph inputs,
influences and node mapping do not require the completed base numerical pools. There is no
additional finite-only final sweep to disable: finite checks are part of necessary final writes.

Assimp extracts Accessor data directly into final `aiMesh` arrays. The corresponding Baozi cut
requires a format-neutral checked numerical destination at the existing construction input.
Conversion stays format-specific; capacity, finite final values and actual final ownership stay
in Core. Include attributes, custom U32 streams and primitive indices so that neither current
base numerical pool remains as a fallback. Preserve descriptors and independent final field
owners; do not combine this with inter-field sharing.

This is a candidate, not an implemented or measured gain. The existing slice-only interface
cannot express it. Resolve source-byte lifetimes through synchronous construction, the one
operation's writer/control loan, source-preserving failure translation and short/long emissions
before implementation. Keeping the real document/buffer alive longer changes peak overlap;
removing staging does not guarantee lower RSS. Declaration-derived used staging bytes are
110592 for Shared1024 and 27648 for Unique256; they are not measured allocation or traffic
totals. The latest normalization/submission clocks contain many unaffected responsibilities and
must not be claimed as available savings.
