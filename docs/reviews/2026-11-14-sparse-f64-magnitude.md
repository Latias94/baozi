# Reduce sparse F64 normal magnitudes through physical storage

Status: implementation, affected checks, independent consumers and paired
public/ordinary measurements complete.

## Confirmed responsibility error

Both normal-generation routes derive a single primitive-wide scale for F64
positions. The scale includes every logical Position, including vertices unused
by the draw. The old `primitive_scale` visits `0..positions.len()` and calls the
sparse binary-search reader at every row. Repeated implicit defaults do not add
information to an absolute maximum.

For an indexed triangle with 100003 logical positions, two explicit tuples and
one used default, this means 100003 tuple lookups and 300009 scalar magnitude
observations. Bounded seven-row actions admit 14287 magnitude chunks. The
complete public normal operation consumes 14319 actions.

The source representation already supplies strictly increasing, unique,
in-range indices and finite three-lane tuples. The complete logical-domain
maximum is exactly the maximum of all explicit tuples and one default if any
logical row uses it. If explicit storage covers the whole domain, the retained
default must not influence that maximum. Repeated absolute maxima introduce no
rounding-dependent accumulation; source width and the primitive scale stay
identical.

This is shared normal-generation work, independent of the file format.
Tangent magnitude collection already traverses physical sparse storage and
needs no replacement controller or common visitor.

## Implementation and removed work

`PositionSource::maximum_magnitude` owns representation-aware traversal and its
bounded admission. The existing dense/instrumented-source loop remains its
default implementation. `BoundPositions` specializes only the actual SparseF64
payload and reads each explicit tuple directly. A used default occupies a slot
in that same bounded sequence.

Each action contains at most 64 tuples and 256 conservative control credits.
An input-sized pre-scan is unnecessary: a constant first-gap index advances
while the explicit indices cover the contiguous prefix. A default error uses
the first missing logical vertex; explicit errors use the original index.
The 64-explicit-plus-default boundary requires two actions.

Magnitude collection changes from O(N * (1 + log(K + 1))) to O(K + 1), with
constant auxiliary storage. The same `primitive_scale` still owns F32 early
return and F64 scale conversion. General and direct normal generation use that
same query. Face reads retain their actual sparse binary lookups; exact
scaling, face arithmetic, output rounding, cancellation, scratch ownership
and atomic publication keep their existing responsibilities.

The previous public regression required at least `ceil(N / 7)` actions and
therefore treated the inefficient implementation as a correctness condition.
It now compares two logical sizes with the same stored payload and checks
equal real work and staging, exact normal bits, unchanged sparse Position
storage and one actual publication. Additional tests cover an unused explicit
maximum, used and completely covered defaults, empty/all-default domains,
first-gap diagnostics and admission/completion at the 64-row boundary.

Current preparation labels advance to `typed-scene-preparation-actions/v27`
and the manual normal diagnostic to `bounded-normal-actions/v5`. Historical
measurements retain their original labels. Removed logical reads introduce
no replacement actions, budgets or compatibility path.

## Complete public operation measurements

The source baseline is `37e1253`, whose release runtime equals qualified
`75eab09`; the intervening commit adds independent numeric tests only.
Both variants compile the identical public caller and lockfile at the same
absolute path with Rust 1.95, O3, ThinLTO, one codegen unit, System allocation
and unwinding.

Each child imports a fresh Scene, times one complete public `generate_normals`
operation and checks both full imported/prepared Scene snapshots outside the
timer. Two rounds reverse variant order. Each logical size and variant uses
20 retained fresh children after three excluded children. No build, test or
other sampler overlaps collection.

| Logical positions / explicit tuples | Reference us, R1/R2 | Candidate us, R1/R2 | Consumed actions | Peak staging |
| --- | ---: | ---: | ---: | ---: |
| 7 / 2 | 24.1250 / 24.6040 | 23.6245 / 23.2500 | 33 → 33 | 960 → 960 bytes |
| 100003 / 2 | 399.2710 / 423.3960 | 24.5205 / 23.7080 | 14319 → 33 | 960 → 960 bytes |

The large sparse operation improves 93.859/94.401% in the two rounds.
Its 374.7505/399.688 us reductions exceed both variants' IQRs:
23.97925/4.333 us in round one and 47.15575/4.917 us in round two.
The small control has no repeated qualified gain or regression.
All 184 child operations agree on complete imported/prepared snapshot digests
for their logical size, including Position encoding, values and generated
normal bits.

These are diagnostic public-operation comparisons. The caller adds no library
instrumentation and does not replace the ordinary Assimp executable or corpus.
Reference binary:
`745047339c66b032889597af16502468008272f687153590941a3b853e6d644d`.
Candidate binary:
`26718348903436d8ecd8457f892668a146cde27b50727a011f5ae043516bc8d4`.
The [four-row export](2026-11-14-sparse-f64-magnitude-public.csv)
preserves medians, IQRs, real work and staging.

## Ordinary controls and qualification

The ordinary candidate is
`a46e6eaeaf61f7cccf30da8233b95fcc10ef245643485905851af56526f3f9af`,
6154784 bytes, compared with the qualified triplet-reader reference
`1e2d52e5e384d8c9224c8857741c305d973218380b9bdde1978803c9573d6ecc`,
6138208 bytes. The 16576-byte code-image increase is not a timing inference.

Eight original OBJ/GLB/F64-PLY Prepare/Pipeline paths and four supplementary
nonindexed missing-normal paths complete two reversed ordinary rounds against
the same Assimp 6.0.6 controls. Every maintained semantic and precision oracle
passes. The twelve paths have zero repeated qualified gains and zero repeated
regressions. Their [original controls](2026-11-14-sparse-f64-magnitude-controls.csv)
and [nonindexed controls](2026-11-14-sparse-f64-magnitude-nonindexed.csv)
retain every median and contemporary Assimp price.

All 353 Postprocess all-feature tests pass with two existing skips, run
`9cbc647a-2c31-4dc8-b45d-fa8608be0100`. The four focused tests, strict affected
all-target/all-feature Clippy and formatting pass. The first compile exposed
one temporary-borrow error in the new assertion; its original red receipt
remains, and the corrected assertion passes without a production workaround.

Actual assets 145/one skip and independent Scene 9 pass. The first fuzz-library
run exposes a missed live v26 contract assertion: nine tests pass and seven
fail on that string alone. After migrating the assertion, all 16 fuzz-library
tests and all fuzz binary checks pass. Original red receipts remain unchanged.
Root/assets/Scene/fuzz formatting and final diff checks pass.

Full original 110-path/RSS/archive qualification remains attached to its actual
previous source checkpoint. This bounded sparse repair establishes a specific
complexity and complete-operation improvement; it does not resolve the
remaining small-model or many-mesh Assimp gaps or complete the active goal.

A bounded adjacent-path audit finds two unpriced projection candidates in
Core's selected geometry writer: selector/value construction independently
rediscovers sparse membership, and Face projection walks destination triangles
whose explicit ranges are already described by qualified face offsets.
These require topology origins and retained sparse Corner/Face fields, which
the ordinary normal-only controls do not contain. They are concrete follow-up
questions about projection, not established causes of the remaining original
timing failures. Space conversion and tangent scale collection already use
physical sparse traversal.
