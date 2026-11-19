# Attribute the integrated small Import and Prepare paths

The [qualified integrated source](2026-11-19-current-format-depth-qualification.md)
still has three repeated timing failures: OBJ1 Prepare file/memory and STL1
Import memory. Runtime is `1a2b82f9`, ordinary executable SHA-256
`5ecdb8ec7841afa751de4b471052bfd24cff35108aa570f09f5bcd36990738f3`.
This attribution uses that exact binary and the unchanged Assimp 6.0.6 control
`f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71`.
No source, timing boundary, corpus, normal policy or allocator changes.

One bounded Processor Trace recording runs each engine at each original
memory endpoint. All four targets and recorders exit zero, all original
model/precision oracles pass, actual UUID/function-start ranges qualify each
endpoint, and no endpoint contains a trace gap. Agents, Cargo and other
collectors are closed before recording. Native intervals substantially
perturb worker duration and are not ordinary latency observations.

| Original endpoint / engine | Instructions | Main-image self | Main text fault pages | Qualified memcpy descendants |
| --- | ---: | ---: | ---: | ---: |
| STL1 Import / Baozi | 84,323 | 56,260 | 40 | 11,272 |
| STL1 Import / Assimp | 86,430 | 12,901 | 3 | 379 |
| OBJ1 Prepare / Baozi | 29,645 | 17,070 | 22 | 3,572 |
| OBJ1 Prepare / Assimp | 7,918 | 3,746 | 2 | 33 |

Every text fault is an observed Page Cache Hit covering 16,384 bytes. Counts
are distinct faulted addresses intersecting the actual main `__TEXT,__text`
section. They are not elapsed cost per page. Named text ranges cover
55,552/11,701 Import self instructions and 16,662/3,638 Prepare instructions;
remaining main-image instructions stay unassigned. The memcpy columns count
qualified descendants, not bytes, dynamic calls or removable microseconds.

The normal-generation subtree is **3,620 instructions for Baozi versus 4,471
for Assimp**, while the complete Prepare endpoint is much larger. Current
named self rows include `execute_prepared` 1,403, `materialize_geometry` 1,291,
input preparation 1,125 and one `begin_action` instantiation 910. Inclusive
subtrees overlap; none is added to its descendants. The result does not select
a normal-mathematics replacement.

The external-call analyzer verifies each main-image parent PC's ARM64 direct
branch target against the original Mach-O indirect symbol table. Unresolved
parents remain explicit. Prepare attributes 1,330/1,088 instructions to mutex
lock/unlock descendants, represented by 38/34 exported rows. Those rows are
not dynamic calls. The 2,418-instruction total is about 8.2% of the endpoint,
not an attainable saving; real accounting still has to happen. Import remains
lower in total instructions while touching many more first-use code pages.
Neither observation supports a language-wide Rust/C++ claim or a threading
remedy for these tiny serial endpoints.

## Source responsibilities selected for follow-up

A local preparation inspection finds a concrete unnecessary directory:
Postprocess already separates changed payloads, but retains every selected ID,
backfills the unchanged prefix and submits a full Core edit row for unchanged
primitives. The escaping obligation is the observed selection count. Primitive
resolution after publication is generation-wide. The
[changed-only preparation plan](../plans/2026-11-19-changed-preparation-only-plan.md)
moves that count to its actual preparation owner and sends only changes to
Core, without a new trust mode or accounting framework.

A baseline execution reproduces the storage consequence: 4,095 Points plus
one changed Triangle succeeds at 2,883,584 bytes with peak live **1,409,724**
and staging **1,409,444** bytes; a new 128 KiB public-operation regression
fails on the actual ScratchBytes admission, attempted **1,409,444** bytes.
This is an operation-capacity result, not RSS or elapsed time. Source and
internal cleanup-test migration now pass the affected and full verification;
the [operation-capacity result](2026-11-19-changed-preparation-only.md) is
1,020 live bytes. No elapsed improvement is claimed before the reversed
ordinary comparison.

A separate bounded read-only review rejects a simplistic atomic-accounting
replacement. Work/control/first cause are already local; the shared storage
ledger additionally coordinates addressed live balances, classification,
migration and completion. Typed metadata need not survive for a Drop, but
separating metadata alone does not remove the real numeric transactions. That
review identifies a concrete late-release interleaving across retained
attribution retirement. Two deterministic tests reproduce typed and erased
owners reaching the state after bulk retirement: both fail on the old helper's
non-saturating subtractions, one at the retained-byte count and the other at the
reservation count. The shared helper now ignores already-retired classified
contributions under the existing Published state and lock. Before-completion
arithmetic remains unchanged. Commit `b51dbf85` passes all 244 Operation tests,
including those two regressions. Combined integration passes workspace 3,059/
six skips, 32 docs, strict workspace/Assets checks and independent consumers.
This is a correctness repair, not a measured cause of ordinary latency.

The pinned Assimp normal process allocates a normal array, builds smoothing
scratch and a second output array, then deletes/replaces the first. Its
postprocess error path may destroy the partially processed Scene. That mature
implementation supports direct physical ownership and shows that the numerical
kernel is not the main instruction excess here. It does not provide Baozi's
atomic failed-edit, bounded live-storage or typed-first-cause guarantees.

Machine-local receipts use
`target/review/format-depth-execution/integrated-primary-endpoints-20261119-`:
`native-receipt.json`, `native-summary.json`, per-engine/stage `functions.json`
and `external-call-attribution.json`. The shared-owner review is
`.git/baozi-review/format-depth-execution/integrated-physical-owner-necessity-20261119.md`.
The baseline storage failure/success log uses
`changed-preparation-only-20261119-red`. None supersedes the integrated
ordinary110/RSS report. The original goal remains active.
