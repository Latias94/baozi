# Final node identities without a retained permutation

Fresh Scene construction now retains producer-local node identities and builds
ordered final adjacency directly. Delete the BFS compiler and cross-domain map,
rather than move them into another retained object. Two reversed ordinary
32-memory-path comparisons produce **zero qualifying gains and zero qualifying
regressions**. This is a shared construction simplification with an explicit
derived-query trade; it does not repair the principal cold-call latency gap.

## Direct domain ownership and public trade

The [plan](../plans/2026-11-16-direct-node-identities-plan.md) replaces five
input-sized compiler scratch vectors with one temporary VisitState vector for
explicit roots, parent ranges, cycles and depth. Iterative parent-chain walks
resolve each new link a bounded number of times. That payload drops before its
reservation and before final node storage. Empty node input allocates no graph
scratch. The outward NodeBuildShape contains only numeric capacity/count facts;
no input borrow, map, schedule, graph proof or reservation survives the domain.

Final stored row is checked local+1 and public index is local. The synthetic row
remains zero. Actual final row child fields count and delimit adjacency; final
slots receive declared roots and ordinal-addressed children directly. Range and
duplicate checks at those writes fill the complete partition. The common head
owns only final spatial/node/appearance values, so its former owner/dimension
generics disappear. Geometry instances, skin roots/joints, animation targets and
profile owners use one checked count/offset helper. Profile's existing final
layout is the only node-count source; its constructor takes no redundant count.
There is no identity-map replacement or format-specific shortcut.

Node enumeration and numeric IDs deliberately change to batch-local order.
Declared root/child order, arbitrary non-topological producers, names, Matrix/TRS
bits, source association, valid spatial/skin/animation targets and generation
qualification remain. Diagnostic node-scene snapshot schema changes from 3 to 4.
Equivalent batches with different node numbering no longer get the same diagnostic
digest. Identical final data still ignores generation/account allocation history.

Base-pose derivation now admits N matrices and an N-entry usize traversal queue,
checks requested/actual combined capacities, initializes N slots and evaluates
and enqueues N nodes. Its public work bound is 2N. It writes the original F64
parent/local composition at each actual final index and drops the temporary queue
before returning. Returned allocated_bytes remains matrix-only; the query byte
cap includes the queue. The former one-allocation/N-action optimization is
explicitly retired. No hidden import schedule or uncharged scratch preserves it.
Both buffers drop on failure, with Scene/generation unchanged.

Assimp's final node construction has no library-wide permutation across all
reference domains. Its STL binary path writes final mesh owners directly, while
its ASCII path still has real parser staging. Baozi already has direct binary
numerical sources. That comparison supports deleting this coupling, not a claim
that every domain plan or temporary Vec is unnecessary. The six other current
domain descriptions borrow inputs and contain scalar facts; they already write
the final owners. No universal replacement builder is introduced.

## Actual checks, failures and review fix

Final runtime source passes workspace **2,897 tests with six existing skips**,
29 doctests and strict all-target/all-feature Clippy. Assets passes 145/one skip,
Scene passes ten including the independent format, fuzz passes sixteen library
tests/all binary checks, and fmt passes. All 937 qualification inputs match the
frozen source before and after ordinary collection. Final strict checks follow
the pure test-only len-zero assertion correction; the final complete workspace
precedes that equivalent assertion change. The later Scene consumer migration
changes only its expected local enumeration, leaving runtime source unchanged.

The first real Core/Import run has 1,197 passes and five failures out of 1,202.
They are old BFS graph/transform assumptions, old snapshot numbering invariance,
the handwritten OBJ revision-3 framing, a canonical-byte fixture after spatial
storage now precedes nodes, and a new geometry projection fixture incorrectly
using forbidden empty logical meshes. Valid Point primitives repair the latter;
the domain rejection remains enforced. Five targeted tests then pass. Six
handwritten digest expectations are independently recomputed from their exact
expected byte vectors after changing only revision byte 40; production encoder
output is not used to manufacture those expectations. Snapshot tests still check
the full transcript and generation exclusion.

A bounded independent source review finds one real P2 cancellation omission:
the child-placement pass skips roots before entering control. Valid all-root
forests could therefore create an unbounded scan. The fix puts each root check
inside the existing bounded action and removes the final filled-slot replay:
R distinct checked roots plus N-R distinct checked ordinals fill N partitioned
slots. The final actual writer quote is 5N+R+2+name_bytes. No second poll scheduler
or dummy charge is added. The existing deep-chain/star test extends to all-root
forests, with original interruption/cleanup tests retained. Its focused 146 tests
pass, followed by the final full 2,897-test run. The original review receipt stays
unchanged; its findings-closure file records later hashes and executed checks.

A six-node non-topological public test binds actual geometry, skin, animation,
profile and query results in one Scene. Base-pose tests additionally retain exact
F64 residual/underflow behavior, high-fanout traversal, combined byte/work limits,
empty-input allocation, failure cleanup and original Scene preservation. The
independent Scene consumer initially fails one explicit BFS-name-order assertion;
only that expected enumeration changes before all ten pass. Independent Assets
source-to-application correspondence now walks actual root/child pairs rather
than assuming either file IDs or BFS storage IDs.

## Ordinary comparison

Reference is normal ae5f1b8b from production 39bda189. Candidate is normal SHA-256
`2394d0a5e7fe1d95bbe2f4eaf46dd15bf3810f112dfc8658346ca04c1c36d630`,
5,508,736 bytes, 16,368 bytes smaller. File size is not an executed-page or latency
claim. Keep Rust 1.95 O3/ThinLTO/CGU1/System/unwind, original corpus/endpoint clocks,
fields, normal policy, billion-unit allowance and Assimp 6.0.6 F32/F64 controls.
Each campaign retains twenty fresh workers after three excluded warmups per
engine/path; reverse source order in round two. Every original model/precision
oracle passes in all four 32-path reports. All agents/builds/tests/traces and
other collectors end before collection. Extract includes the real base-pose query.

| Memory endpoint | Reference us R1 / R2 | Candidate us R1 / R2 | Candidate's Assimp us R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 34.5205 / 36.7710 | 33.0415 / 35.2710 | 5.0410 / 5.1255 |
| STL1 Import | 69.5420 / 69.1665 | 72.9375 / 68.6670 | 17.6045 / 16.5830 |
| GLB32 Import | 318.8755 / 322.5420 | 332.0620 / 328.8750 | 166.6670 / 174.0835 |
| GLB32 Extract | 6.1040 / 6.2085 | 6.2710 / 6.1245 | 8.2920 / 7.8540 |
| Grid128 Pipeline | 10,422.1040 / 10,265.0415 | 10,375.8540 / 10,369.3540 | 8,682.8125 / 8,615.5420 |
| OBJ16384 Import | 2,325.7080 / 2,385.4580 | 2,434.4170 / 2,428.3745 | 2,535.6040 / 2,499.4795 |

The [64-row export](2026-11-16-direct-node-identities.csv) includes every median,
IQR, control and delta. The unchanged practical screen requires the same direction
twice, at least 1 us, and a change above both source IQRs. Zero paths qualify
either way. Nominal OBJ Prepare falls 1.479/1.500 us within 9.146–13.136-us IQRs;
large OBJ and GLB Import rise within dispersion. Neither speedup nor equivalence
is established. The first-call deficit remains, and adding thread/async execution
is not supported by this result. The separate
[batch-owner diagnostic](2026-11-16-selected-batch-scaling.md) identifies a genuine
different scaling issue that does not execute for the one-primitive endpoint.

Retain the independently justified identity/ownership simplification with these
explicit public tradeoffs and measured limits. At this implementation checkpoint,
complete authority still belongs to baseline 39bda189. Subsequent [current-source qualification](2026-11-16-direct-node-qualification.md)
covers committed c5d79448 with new actual archives, two 110-path rounds and five RSS
cases. It retains the same three repeated timing failures. Parent R10/U9 and every original requirement remain active; the
1.2x aspiration and principal cold-call difference are not achieved by this unit.
Local direct-node-identities-20261116 artifacts preserve all red/green receipts,
source freezes, normal binary association, review closure and complete raw paired
samples. No push, PR or package publication occurs.
