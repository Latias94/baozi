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
qualification freeze. Actual archive/package and final full110/RSS collection
remain pending at this implementation checkpoint. The preceding
completed-Import-storage comparison belongs to its Import-only source, not to
this Core behavior correction. No performance improvement is claimed.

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
