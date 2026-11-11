# Reject the direct public attribute conversion

KTD39 is rejected. The candidate removes a confirmed unfused semantic-to-public attribute
bridge from actual reader binding, passes existing behavior/lint and independent correctness
review, but has no repeated ordinary latency gain. Its one owned isolated file is restored;
main Core was never modified. Accepted production remains `ec1ab0e`.

## Actual bridge and bounded replacement

The accepted `DrawReader::new` calls the existing geometry `tables` helper, then
`NodeSceneGeometryTables::attribute_at` at `0x100018264`. A real sequence of loads/stores
moves the resulting semantic attribute into argument storage before
`AttributeRef::from_semantic` at `0x1000182f8`. The latter remains a separate 304-byte body.
Thus source duplication is backed by an actual two-call representation bridge. These facts
alone do not price its contribution to extraction.

The one-file candidate replaces only that public path with `AttributeRef::from_scene`,
borrowing the original published immutable Scene. It constructs the existing public fields
directly from the stored attribute. Checked row, TextRange and TableRange reads remain,
including custom/tangent names, versions, all eight dense/sparse F32/F64/U32/I32 cases,
explicit sparse indices/defaults, logical counts, lanes and metadata row/generation.
The raw semantic reader and construction/central validators are untouched.

The public path stops constructing semantic-only kind/count/cursor wrappers; it adds no
public API, type, cache, proof, allocation, unsafe code or scalar conversion. Removed derived
count checks are consequences of the published table's existing complete validation. Independent
review traces those facts to actual row, sparse-order/count and range-coverage checks.

The first isolated compile exposed a private semantic error constructor. The corrected
same-file reader retains its existing invariant-panic message without widening private
visibility or deleting range checks. Failed source/build receipts remain separate.

In the corrected candidate's actual `DrawReader::new`, only `from_scene` remains at
`0x100018154`; the intermediate helper calls and transfer are absent. The preparation caller
shrinks from 21,344 to 21,008 bytes. Again, this establishes deletion, not a performance win.

## Behavior and ordinary comparison

Core/postprocess all-feature nextest passes 1,029 tests with six existing skips, and strict
all-target/all-feature Clippy passes. Independent correctness review reports zero findings,
residual risks and testing gaps. Existing precision, sparse/default, custom/tangent and
borrow-lifetime cases are reused rather than mirrored.

Both ordinary workers are built from the same absolute source directory with Rust 1.95,
opt-level 3, ThinLTO, one codegen unit and System. Exactly one source file differs; all 1,666
input hashes match their frozen source before/after building. Two 55-memory-lane rounds
each use three discarded warmups and 20 alternating Baozi/Assimp pairs per lane, reversing
build order in round two. Every retained child passes the maintained semantic, precision and
copied-output checks. No Cargo, tests, profiler or other measurement runs concurrently.

Representative extraction values are median microseconds (IQR):

| Case | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 2.854 (1.250) | 3.188 (0.865) | 2.917 (0.771) | 3.375 (0.563) |
| GLB1 | 2.979 (1.052) | 3.646 (0.823) | 2.771 (0.709) | 3.208 (0.854) |
| GLB32 | 10.562 (0.844) | 10.729 (1.187) | 10.500 (1.135) | 10.938 (0.781) |
| F64-neighbor PLY | 2.812 (1.062) | 3.438 (1.052) | 3.126 (1.021) | 3.042 (0.895) |

No lane has a gain or regression exceeding both endpoint IQRs in both rounds. Candidate
breaches remain 24/24 in this affected subset. The conversion is structurally removable,
but this implementation does not advance the measured target. Do not retain it as an
unqualified cleanup, infer a reader-wide rewrite, or repeat final package/memory/full-matrix
campaigns for this losing candidate.

## Evidence and exact cleanup

The frozen candidate SHA-256 is
`051dd8e6cedc7d8a2dfe4975ba5a837e666dc05772337b1bdda0a196dc9cd040`; reference is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`.
Exact patch, before/after source hashes, build/static receipts, focused logs and four ordinary
reports use `target/review/format-depth-execution/direct-attribute-view-*`. Bounded source
and correctness reports remain in `.git/baozi-review/format-depth-execution/`; both reviewers
are closed.

Candidate hashes are checked before restoring the single geometry file, then all 1,666
accepted hashes match again. Main remains the qualified `ec1ab0e`, with 41/41 full timing
breaches and five passing selected RSS checks. U9 and the goal remain incomplete.
