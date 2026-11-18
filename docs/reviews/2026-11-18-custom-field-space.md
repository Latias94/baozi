# Preserve opaque fields during numeric space conversion

Numeric coordinate conversion used to reject any Scene containing a Custom
geometry attribute. Real PLY temperatures/IDs and glTF application vectors
therefore prevented reflection or unit conversion, despite having no spatial
meaning. Remove that common rejection and preserve opaque field values through
the existing semantic dispatch and owned-field reuse.

## Actual failure and implementation

The bounded U3-U7 source audit finds importer and topology-handoff coverage,
but identifies weak direct assertions for imported custom fields followed by
numeric space conversion. Adding the two actual public workflows exposes a
production defect rather than just a missing assertion. Before the fix, both
files import successfully and then reject with
`SpaceConversionIssue::CustomAttribute`: PLY reports attribute 7 and glTF
reports attribute 1. The real nextest run executes two tests and both fail at
the conversion, with no staged bytes allocated.

`GeometrySpacePlan::try_new` is the single rejecting owner. Delete its blanket
Custom guard, private error variant, transaction mapping and public rejection
variant. The existing `spatial_tuple` dispatch transforms only Position,
Normal and Tangent. Other fields keep their actual payload, names, type, domain
and source origin. Existing Corner projection still follows a required winding
reversal. No format-specific exception, inference from lane count/name, policy
flag, compatibility alias or replacement validation framework is introduced.

The public `SceneSpaceConversionIssue::CustomAttribute` variant is removed
before release; `SpaceConversionIssue` exposes that same issue type through
Postprocess. Actual numeric, unsupported-topology and tangent-encoding failures
retain their precise causes and original-Scene rollback. Existing tests for the
retired rejection remove only that obsolete case. The Core numeric test keeps
every dense/sparse overflow and underflow assertion.

Assimp 6.0.6's `MakeLeftHandedProcess::ProcessMesh` at
`repo-ref/assimp/code/PostProcessing/ConvertToLHProcess.cpp:147` transforms known
position, normal, tangent and bone fields. `ScaleProcess.cpp:118` similarly
scales position data. This is the mature semantic-dispatch precedent; it does
not establish that Assimp exposes Baozi's arbitrary custom fields. Baozi's
namespaced custom fields remain opaque until a future explicit semantic
defines another transform.

## Executed regressions

`crates/baozi/tests/format_domain_postprocess.rs` now includes:

- `ply_numeric_space_conversion_preserves_case_sensitive_custom_domains_types_and_bits`:
  real ASCII PLY with Vertex/Face custom fields, exact F64/F32 values, signed
  zero and signed/unsigned integer data.
- `gltf_numeric_space_conversion_preserves_case_sensitive_custom_vectors_and_integers`:
  real glTF with an external binary buffer, distinct `_TEMPERATURE` and
  `_temperature` VEC3 values and unnormalized U16 IDs. The IO owner drops
  before conversion.

Each runs the actual public coordinate operation with reflection and a
100-fold unit change. Positions must become `(-100x, 100y, 100z)`, generation
must advance, and the report must match the final Scene. Public borrowed
readers check custom names, domains, scalar types and original bits. Three
custom lanes do not grant direction semantics. The PLY case keeps its mixed
polygon face boundaries and source indices because this target requires no
winding reversal.

The same two tests fail on the original guard and pass after its removal.
All four tests in the complete facade handoff binary pass. All 120 selected
Core/Postprocess space regressions pass, including numeric failures, unknown
tangent encodings, winding-only custom fields, partial staging, cancellation,
generation rejection and host unwind. Formatting passes. The preserved red and
green receipts are `custom-field-space-20261118-*` under the machine-local
review directory.

## Integrated source verification

The frozen 1,069-input combined source passes 2,945 workspace nextest tests
with six existing skips and all 29 doctests. Strict workspace all-target,
all-feature Clippy, formatting and diff checks pass. Assets passes 145 with
one existing skip; Scene passes ten including the independent format; fuzz
passes sixteen library tests with every binary checked. Each command verifies
the same frozen inputs before and after execution. All agents are closed
before later timing collection.

The new ordinary combined-source executable is
`cba2e3755baf69d8a12aea3f86bbb115fdcfb7fb67d3e26900db3784bde4fcbd`.
Its 602 ordinary source inputs are preserved separately from the broader
qualification freeze. Implementation `c00b1615`, following Import implementation
`f1639b59`, matches all 1,069 qualification and 602 ordinary inputs in both
working files and committed Git blobs. The preceding completed-Import-storage
treatment comparison belongs to its Import-only source, not to this Core
behavior correction. No performance improvement is claimed.

The separate bounded extension audit finds concrete implementations and
assertions for U1/U2/U8/U9 and R7-R11 without another reachable source defect.
It does not execute verification or establish a forced public unknown
publication/generation-failure scenario. The existing typed mappings, Core
generation rejection and original-Scene recovery checks remain; no public
failure-injection mechanism is added.

## Comparator rejection observations

The maintained CMake pin guard rejects a caller-declared v6.0.5 revision.
Its release-version guard separately rejects three exact v6.0.5 Git files
that satisfy the preceding source-file existence checks. This executes the
actual version guard without claiming an entire old checkout or engine build.

A configured eight-byte consumer, compiled from the actual comparison source
against double-precision headers, compiles and then fails linking to the
original four-byte Assimp library. The unresolved
`Assimp::Importer::SetPropertyFloat(char const*, double)` is the observed ABI
rejection. The diagnostic driver initially expects that link to succeed before
calling the runtime guard and exits at that mistaken assumption. Preserve its
original failed receipt and the verified negative result; do not add permissive
linker options or replacement ABI symbols to force execution. The runtime
mixed-width guard is not executed. Correct reference sources, library and
probe hashes are unchanged.

`assimp-negative-guards-20261118/{receipt,result}.json` and logs preserve these
observations. They are comparator rejection checks, not ordinary performance
samples. The parent goal remains active.

## Actual packages and complete current comparison

Ten actual offline archives match all 613 current Rust members, including
tests outside `src`, and ten README files. Twelve package feature configurations
build and execute. The unchanged independent format passes eight tests against
extracted products; direct glTF conformance passes eight with one existing
ignore. The original qualification logs and archive identities remain under
`custom-field-space-final-20261118-*`; no package is published.

Both original 14-case/110-path rounds pass every model and precision check,
including the separate F64 PLY control. Baozi is faster on 56/58 paths and
within 1.2x on 69/65. Each round has eleven paths above 3x, with nine identities
repeating. This is more than the preceding complete source's three repeated
breaches. The [220-row export](2026-11-18-custom-field-space-complete-lanes.csv)
preserves all absolute medians, IQRs and ratios in nanoseconds; no path is
removed because it is small or inconvenient.

| Memory endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 26.8955 / 26.5205 | 4.9795 / 4.6250 | 5.401 / 5.734 |
| STL1 Import | 60.6875 / 59.7915 | 14.4580 / 13.9375 | 4.198 / 4.290 |
| GLB32 Import | 241.0835 / 265.5625 | 150.5420 / 160.2290 | 1.601 / 1.657 |
| GLB32 Extract | 6.0625 / 7.2705 | 6.8750 / 7.7705 | 0.882 / 0.936 |
| Grid128 Pipeline | 10,652.9995 / 10,571.2085 | 8,585.0625 / 8,474.2080 | 1.241 / 1.247 |
| OBJ16384 Extract | 42.3745 / 41.8755 | 175.5835 / 179.1040 | 0.241 / 0.234 |
| PLY F64 neighbors Import | 76.4375 / 90.1670 | 131.6880 / 134.8330 | 0.580 / 0.669 |

The original three persistent failures remain: OBJ1 Prepare in file and memory
mode, and STL1 memory Import. Six further small Extract identities now exceed
3x in both rounds:

| Extract endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| GLB1, memory | 1.9580 / 2.4375 | 0.6250 / 0.6870 | 3.133 / 3.548 |
| STL1, memory | 1.3535 / 1.8540 | 0.3955 / 0.4580 | 3.422 / 4.048 |
| PLY triangle, file | 1.6460 / 1.8960 | 0.4375 / 0.5000 | 3.762 / 3.792 |
| PLY triangle, memory | 1.7910 / 1.9170 | 0.4375 / 0.5205 | 4.094 / 3.683 |
| PLY F64 neighbors, file | 1.6870 / 2.0415 | 0.5205 / 0.6665 | 3.241 / 3.063 |
| PLY F64 neighbors, memory | 1.5835 / 2.1455 | 0.4580 / 0.4590 | 3.457 / 4.674 |

The two additional round-one breaches are Grid2 memory Extract and STL1 file
Extract; round two additionally breaches OBJ1 memory Extract and GLB1 file
Extract. These remain in the export. Do not call the earlier paired screen's
zero qualifying repeated regressions proof of equivalence or current full
compliance. It requires a one-microsecond difference beyond both IQRs; absolute
sub-microsecond changes can still cross a ratio threshold.

## Representative small-Extract attribution

After full collection ends, two bounded native captures compare the exact
accepted `d6386fae` executable with current `cba2e375` on original PLY F64
neighbors memory Extract. Both pass the original model/precision checks, exit
successfully and have zero endpoint trace gaps. Total instructions are
1,908/1,909; qualified malloc instructions are 1,033 in both. Copy-reader,
attribute-data and base-pose main-function self counts are unchanged. This
does not establish repeated new application work.

The same 6,956-byte Extract function moves from `0x100020620` to
`0x10001fe24`: the full function fits one 16-KiB page in the reference and
spans two in the candidate. Current entry is 476 bytes before the boundary.
The actual loaded-base mapping places the candidate's one observed code fault
on the following `0x100020000` image page, not its entry page; the reference
endpoint has no fault. This identifies a first-use/code-placement difference
in these two diagnostic calls. It does not price ordinary per-fault time,
prove the cause of every new slow path, or justify a function-order, alignment,
prewarm or benchmark-identity intervention.

`completed-outcome-extract-20261118-*` retains captures, exact function starts,
external attribution and loaded-page mapping. Preserve the new ordinary
regressions explicitly while retaining the useful completed-owner and product
corrections; no principal latency repair is claimed.

## Whole-child memory and remaining acceptance

The original five-case Darwin Pipeline method uses three fresh children per
engine without warmups. All model checks pass and every median is below 3x.
These are whole-process RSS observations; the
[RSS export](2026-11-18-custom-field-space-rss.csv) retains exact bytes.

| Input | Baozi (MiB) | Assimp (MiB) | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.890625 | 25.640625 | 0.581 |
| Grid128 | 24.265625 | 36.328125 | 0.668 |
| GLB32 | 4.625000 | 2.906250 | 1.591 |
| PLY F64 neighbors | 3.578125 | 4.234375 | 0.845 |
| STL1024 | 3.703125 | 2.687500 | 1.378 |

The two product/ownership implementations, integrated behavior, actual external
artifacts and complete measurement delivery are qualified. The original timing
criterion is not achieved: eleven paths exceed 3x in each current round.
The 1.2x aspiration is also unmet. U9 and the full goal remain active; these
measurements do not redefine completion around the work already delivered.
