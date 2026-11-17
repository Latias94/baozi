# Primary input carries its actual backing

Borrowed-byte import no longer constructs an AssetIo that cannot open an asset,
or allocates a backend domain to describe a caller-owned slice. Actual asset
input retains its real backend, frozen authority, acquired snapshot and backend
cap. Both inputs now enter the same selection, parsing, authoring and terminal
completion path through one coherent bound primary value.

The pinned Assimp 6.0.6 reference uses `Importer::ReadFileFromMemory`
(`code/Common/Importer.cpp:485`) to install a MemoryIOSystem and call ReadFile.
That adapter's Open actually serves the memory stream and can delegate sidecars
to the previous IO system (`include/assimp/MemoryIOWrapper.h:168`). The useful
precedent is shared orchestration with actual backing capabilities. Baozi's
borrowed entry keeps its explicit deny-external-dependencies policy in the
bound source value and the existing admission path.

The [execution plan](../plans/2026-11-17-real-primary-binding-plan.md) follows
runtime `d69b9949`, ordinary normal SHA-256 `0fb30c2e`. The last preceding
complete-110/RSS/archive authority is
[`5a153ec6`](2026-11-17-terminal-ownership.md). Neither previous source identity
supplies qualification for this replacement.

## Complete ownership change

`PrimaryInput` represents the actual entry input. `BoundPrimary` owns the
acquired asset snapshot and real backing, or borrows the immutable caller slice.
Its `PrimarySource` view groups the label, exact bytes and optional real asset
backing for ParseContext, ParseViews and services.

Delete `DirectBytesAuthority`, its never-openable implementation,
`PrimarySnapshot`, the duplicate `execute_bytes` orchestration and mandatory
independent primary IO/domain/source/bytes fields. Primary origins retain the
existing session issuer and Primary discriminant; they cannot independently
carry a mismatched primary backend. Nested origins retain their actual
backend/cache index.

Borrowed dependencies still poll, check issuer/role, admit their logical
reference and graph relation, enforce path limits and normalize the reference.
Only then does the shared denial helper produce the original fallible
DependencyPolicy result. No resolver, target cache or backend open follows.
Actual asset resolution, backend checks and cache isolation remain.

Graph primary matching accepts an optional actual asset identity. Borrowed input
retains node zero, accounting and work boundaries, but a real backend target
with an equal label cannot become that primary. Targets and dependency
snapshots continue to own actual backend-qualified identities.

Borrowed DiagnosticSource values refer to the existing nonzero-sized session
issuer. Asset values retain their real domain. Text reconstruction preserves
that distinction, original path and full slice identity without allocating a
replacement source identity. SourceScope retains its existing independent
issuer, source-label/cardinality checks, reservation and report ownership.

The slice is not copied or counted as an import-owned allocation. Configured
primary/total byte admission, actual acquired storage, selected limits, optional
loss eligibility, first causes, Validate/DraftBuilt, scratch release, final
control and publication ordering remain.

## Public interface migration

`DependencyFailureContext::origin()` returns
`DependencySourceIdentity::Asset(DependencyIdentity)` or
`DependencySourceIdentity::Borrowed { path }`. The common path accessor remains
available; declaring-source authority access returns Option. A borrowed label
does not establish persistent byte identity or an artificial backend namespace.
Actual target and snapshot identities keep nonoptional authorities.

The facade and actual consumers migrate directly. There is no compatibility
alias, second parser backend, alternate completion owner, new nonce or protocol
framework. ImportPlan read methods, Format parsing and public context
source/bytes/root-origin/dependency helpers retain their signatures.
All Baozi-owned prerelease contracts remain **v1**.

## Validation checkpoint

The initial all-target/all-feature Import check finds a slice-access mistake
and cfg(test) imports/old fixture call signatures. Correct these by using the
existing AccountedVec deref-to-slice and migrating actual test arguments;
no assertion changes. Preserve the initial red receipt.

The final source freeze contains 945 inputs. The workspace nextest run passes
2912 tests with six existing skips; all 29 doctests pass. Strict workspace
all-target/all-feature Clippy passes. Independent assets pass 145 tests with
one skip, Scene passes ten with all four format features, and the fuzz library
passes 16. All fuzz binaries check, strict fuzz Clippy, both fmt checks and
diff checks pass. The earlier Import/facade run passes 562 tests.

Two independent source reviews find no introduced issues. One review separately
records an existing diagnostic-location consumption concern in the baseline:
the consumer checks primary classification and bounds without a runtime issuer.
Public reachability and execution reproduction are uninvestigated. This is not
an observed regression or a reason to add another identity framework during
this input migration.

## Ordinary comparison

The saved ordinary candidate is
`real-primary-binding-20261117-candidate-baozi-probe`, SHA-256
`513bb3d430357435443a28d25f2a8de1179dcebc830164c496678a2e30f189aa`,
5,390,720 bytes. The normal build records 1013 inputs, including the new
`primary.rs`; all input hashes remain unchanged through collection. The
isolated build source is restored to its original 1011 inputs after building.
The verification freeze and normal input set both match the actual checkout.

Use the existing Rust1.95/O3/ThinLTO/CGU1/System/unwind build, original corpus,
precision and semantic oracles, stage clocks, field selection, work allowance,
20 retained fresh serial children and three warmups. Compare the preceding
`0fb30c2e` normal first, then the candidate; reverse that order in round two.
All four 32-path reports pass their original oracles.

There are **zero qualifying repeated gains and zero qualifying repeated
regressions** under the existing rule: the absolute difference must exceed
one microsecond and both IQRs in both rounds. This does not establish equality.
The [64 paired rows](2026-11-17-real-primary-binding-paired.csv) retain the
individual medians and IQRs, including nominal differences:

| Memory path | Before µs R1 / R2 | After µs R1 / R2 | Same candidate-run Assimp µs R1 / R2 |
|---|---:|---:|---:|
| OBJ1 prepare | 33.979 / 34.9375 | 33.396 / 33.667 | 5.2495 / 4.9795 |
| STL1 import | 57.6875 / 66.2915 | 62.2085 / 59.4165 | 17.6665 / 15.25 |
| GLB32 import | 308.6875 / 292.979 | 283.3125 / 275.875 | 154.4375 / 157.729 |
| Grid128 pipeline | 10216.229 / 10352.167 | 10167.188 / 10156.7915 | 8529.5415 / 8590.687 |
| GLB32 extract | 6.1875 / 6.166 | 7.375 / 7.0415 | 7.4165 / 7.521 |

The GLB extract median increases in both rounds; the second absolute difference
is 0.8755µs and does not pass the existing one-microsecond screen. Retain that
observation rather than describing the result as equivalence or an across-path
speedup. The architectural benefit is an accurate input contract and one shared
execution path, with no measured stable latency improvement.

## Complete current timing and memory

Both original 14-case/110-path rounds complete with every input, semantic and
precision oracle passing. Each round has 41 paths above 1.2x and three above 3x.
The three paths above 3x repeat. The complete
[220 rows](2026-11-17-real-primary-binding-complete.csv) include both medians
and IQRs; representative absolute medians are:

| Path | Baozi µs R1 / R2 | Assimp µs R1 / R2 | Baozi / Assimp R1 / R2 |
|---|---:|---:|---:|
| OBJ1 prepare, file | 33.437 / 33.625 | 5.125 / 5.396 | 6.524 / 6.231 |
| OBJ1 prepare, memory | 35.146 / 35.979 | 5.2295 / 5.0205 | 6.721 / 7.166 |
| STL1 import, memory | 62.9375 / 63.25 | 16.084 / 13.8745 | 3.913 / 4.559 |
| GLB32 import, memory | 306.229 / 299.25 | 171.4585 / 163.813 | 1.786 / 1.827 |
| Grid128 pipeline, memory | 10385.9375 / 10113.917 | 8683.729 / 8468.6665 | 1.196 / 1.194 |
| OBJ16384 extract, memory | 41.667 / 40.7495 | 177.3755 / 175.896 | 0.235 / 0.232 |

These are separate complete-run samples, not the preceding paired-run samples.
Neither the overall 3x condition nor the user's 1.2x aspiration is achieved.
Deleting the fabricated backend does not explain the remaining tiny-input gap.

The unchanged separate Darwin `/usr/bin/time -l` method records three fresh
children per engine for each of the five cases. These are whole-process peak
RSS medians, including setup, validation and serialization, not heap or stage
peaks. All original oracles pass. Instrumented timings are excluded from speed
claims. The [five rows](2026-11-17-real-primary-binding-rss.csv) retain bytes:

| Case | Baozi bytes | Assimp bytes | Ratio |
|---|---:|---:|---:|
| OBJ16384 | 15,646,720 | 26,886,144 | 0.582 |
| Grid128 | 25,411,584 | 38,060,032 | 0.668 |
| GLB32 | 4,898,816 | 3,047,424 | 1.608 |
| PLY f64 neighbors | 3,686,400 | 4,440,064 | 0.830 |
| STL1024 | 3,801,088 | 2,818,048 | 1.349 |

The collection process has ended; the seven reports, executable identity and
both source input sets are independently rechecked in
`target/review/format-depth-execution/real-primary-binding-20261117-verified-collection.json`.
Actual package/archive qualification for this source follows the scoped runtime
commit. Earlier source's archive receipts do not qualify this replacement.

The retry passes Import and complete workspace all-target/all-feature checks.
Current Import/facade nextest passes **562 tests**. After that run, only the
Import README and maintained technical documentation change. The final frozen
source then passes **2,912 workspace tests / six skips**.

Two independent bounded reviews inspect the actual new source and complete
input/dependency and diagnostic/graph slices. Both report zero introduced
defects within their scopes; their full reports are read and agents closed.
These are source reviews, not whole-repository certification or performance
equivalence.

Review B separately records a baseline diagnostic-location consumption gap:
a location projected in one internal Context can be attributed to another
Context's primary without checking a runtime issuer. The source-derived
two-context counterexample is not executed; public nested-import reachability
is uninvestigated. The same representation exists at `d69b9949`, and this
refactor does not change that location-consumption path. Keep it as a separate
reproduction follow-up instead of adding a new identity framework here.

Strict checks, standalone consumers/fuzz, current normal comparison, complete
110/RSS and actual archive qualification remain pending at this checkpoint.
No elapsed improvement is inferred from deleting a fabricated backend.
Machine-local `real-primary-binding-20261117-*` retains exact source freezes,
initial failure and subsequent checks. The independent full reports are
`.git/baozi-review/format-depth-execution/real-primary-binding-input-review-20261117.md`
and `real-primary-binding-diagnostic-graph-review-20261117.md`.
The parent goal remains active and unmet.
