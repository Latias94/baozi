# Submit single-mesh STL scenes from fixed tables

A document with one retained mesh now submits fixed local authoring and profile
arrays through the existing borrowed-batch interface. Binary STL and single-solid
ASCII share this implementation. Multi-solid ASCII keeps its metered growable
directories. The singleton path removes exactly ten allocation requests from each
complete public import, with identical complete Scene snapshot digests.

Keep this as a concrete reduction in temporary construction and accounting work.
Two ordinary reversed-order comparisons show lower nominal import medians but no
gain separating both variants' IQRs in both rounds. Do not claim a qualified
latency win or infer whole-process memory savings from the Scratch dimension.

## The responsibility removed

The previous singleton path created seven nonempty authoring vectors: material,
root, node, logical mesh, primitive, attribute and instance. Three more vectors held
source locators, identities and origins. Their cardinalities were already fixed:
one mesh/primitive/node/material, two or three attributes, one source and two
origins. No growable directory was needed to establish those facts.

The new path borrows bounded local arrays for synchronous submission. It uses the
same final construction, source readers, admission, field checks and Validate
boundary. Canonical name, primitive, attribute, graph-node and graph-edge input
declarations remain. There is no compatibility charge for removed heap storage.
Numeric arrays required by ASCII remain metered; binary retains the previously
accepted bounded source readers.

The old generic iterator and its repeated singleton descriptor construction are
deleted. The actual multi-mesh caller is ASCII, so it no longer scans for impossible
binary colors or carries a material-fallback parameter. Both paths use the same
material composition and semantic declarations.

Original source ordinals remain distinct from dense owner indices. The expanded
public regression covers both retained solids with ordinals `[1, 3]` and a sole
retained solid with ordinal `2` after two empty solids. Its Scene owner is `0`;
LogicalMesh and Primitive refer to the same original declaration. Warning codes,
profile identities, unrelated absent origins and the primary observation remain.

## Public-call allocation evidence

A separate caller uses the normal public `read_bytes`, System allocation and an
atomic request counter. It counts allocator calls, including reallocations, only
inside the complete import call. Input loading and plan creation precede that
interval; snapshot capture, observation and report destruction follow it. No
library implementation is instrumented. This diagnostic is ineligible for timing
claims.

The same caller source, absolute path, profile and input bytes are compiled before
and after the change. Each of six cases has five fresh children and three complete
imports per child: ninety reference and ninety candidate operations. Every matched
operation has the expected allocation delta, all snapshot digests agree across
variants and calls, every import publishes one actual Scene, and live operation
storage returns to zero. The [18-row export](2026-11-14-stl-fixed-tables-counts.csv)
retains the three call positions, fixture hashes and complete semantic digests.

Request counts are first / second / third import. Scratch values are ledger peak
bytes for admitted heap storage, not process RSS:

| Input | Reference requests | Candidate requests | Scratch peak, before → after |
| --- | ---: | ---: | ---: |
| Binary STL1 | 62 / 61 / 61 | 52 / 51 / 51 | 8088 → 4536 |
| Binary STL1024 | 62 / 61 / 61 | 52 / 51 / 51 | 8094 → 4542 |
| Mixed colored binary | 64 / 63 / 63 | 54 / 53 / 53 | 8100 → 4548 |
| Single ASCII solid | 68 / 67 / 67 | 58 / 57 / 57 | 10152 → 6608 |
| Single ASCII, source ordinal2 | 80 / 79 / 79 | 70 / 69 / 69 | 13450 → 9906 |
| Two retained ASCII solids | 75 / 74 / 74 | 75 / 74 / 74 | 10260 → 10260 |

This establishes the unnecessary ten-request construction path. It does not price
each request or prove that the remaining fifty-one requests are all necessary.

## Ordinary matched timing

Reference executable is the accepted binary-source runtime
`5f8cd49dc9a80b3afff378f6bedc4eab48caab8a199806ff0a8b4278dddf64b9`.
Candidate is
`7d8bb71f3eca350507a1b6e736ad1d87bab88e14511f5a25a80fa8feeb23aece`,
6,072,688 bytes. Both use Rust1.95, O3, ThinLTO, one codegen unit, System allocation
and unwinding. All611 release inputs are frozen across build and collection.

The original eight binary STL1/1024 memory endpoints cover Import, Prepare,
Extract and Pipeline, with twenty retained fresh children after three excluded
children per engine/path. Round two reverses reference/candidate order. Pinned
Assimp6.0.6 F32/F64 probes, endpoint clocks and every original analytic/precision
check remain. All builds, tests and collectors run serially.

Microseconds, round one / round two; the
[16 paired rows](2026-11-14-stl-fixed-tables-lanes.csv) retain both IQRs:

| Memory endpoint | Reference | Candidate | Assimp in candidate run |
| --- | ---: | ---: | ---: |
| STL1 import | 81.771 / 92.500 | 69.1045 / 73.8125 | 14.6665 / 14.9375 |
| STL1 pipeline | 133.6255 / 126.625 | 120.208 / 123.4165 | 35.583 / 35.375 |
| STL1024 import | 96.4585 / 98.3335 | 92.2505 / 90.729 | 38.3125 / 37.5835 |
| STL1024 pipeline | 151.104 / 144.1245 | 139.7505 / 137.729 | 88.4585 / 83.5415 |

All semantic/precision checks pass. Zero gains and zero regressions separate both
variants' IQRs in both rounds. ASCII has allocation and semantic evidence above;
these original timing cases do not establish its latency.

## Current complete checkpoint

The same frozen executable completes two fourteen-case/110-path rounds, including
both IO modes and the original F64 comparisons. All retained observations pass the
maintained independent oracles. The
[220 rows](2026-11-14-stl-fixed-tables-complete-lanes.csv) contain all medians and IQRs.
These are absolute checkpoints; changes from a prior complete report are not
matched source-treatment gains or regressions.

Microseconds, round one / round two:

| Memory endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| STL1 import | 84.271 / 85.7285 | 15.146 / 16.8955 |
| STL1024 import | 95.8125 / 101.9995 | 38.0625 / 38.208 |
| STL1 pipeline | 142.1875 / 134.459 | 35.854 / 37.417 |
| OBJ1 prepare | 38.7915 / 43.4375 | 4.9795 / 5.354 |
| OBJ16384 pipeline | 3289.042 / 3262.625 | 3353.271 / 3363.6875 |
| GLB32 pipeline | 407.812 / 406.2085 | 187.667 / 194.4165 |

Fifty identities remain above1.2 in both rounds, and the same sixteen identities
remain above3. The full goal remains active.

Separate Darwin whole-child peak-RSS observations retain three fresh children per
engine/case with zero warmups. MiB below are medians:

| Input | Baozi MiB | Assimp MiB |
| --- | ---: | ---: |
| OBJ16384 | 15.296875 | 25.640625 |
| Grid128 | 24.03125 | 36.265625 |
| GLB32 | 5.000 | 2.90625 |
| F64 neighboring PLY | 3.8125 | 4.265625 |
| STL1024 | 3.90625 | 2.6875 |

## Qualification

Current STL all-feature nextest passes82 tests, including the strengthened public
provenance case and all real source-read cancellation/budget regressions. Assets
passes145 tests with one existing skip; the independent Scene consumer passes9
with all four builtins enabled. Strict affected all-target/all-feature Clippy
passes on Rust1.95 and1.100. An initial missing mutable closure binding is fixed;
Clippy's subsequent unnecessary named lifetime is elided. No API or runtime rule
is added for either compile correction.

A bounded independent read-only review reports zero P1/P2 findings and is closed.
Earlier whole-workspace, archive, fuzz and conformance receipts remain historical;
they are not relabeled as runs of this private-format change.

Machine-local `stl-fixed-tables-*` artifacts retain the complete build/source
identity, initial red and later green checks, both count callers, all180 allocation
observations, ordinary paired/complete reports and RSS. The data reduction is
verified; the residual cold fixed-construction and small-task costs still require
attribution. Closed quota, owner-layout, empty-domain and warming treatments remain
closed rather than being selected again from a coarse inclusive price.
