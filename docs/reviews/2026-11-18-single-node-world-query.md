# A single-node world query needs no heap table

The existing public base-pose query now owns one actual F64 matrix inline when
the Scene has one source node. It needs neither a heap transform table nor a
traversal queue, accepts a zero-byte query limit and truthfully reports zero
backing bytes. Generation/range checks, exact root math and post-Scene lifetime
remain. Multi-node queries retain their original Vec-backed forest traversal.

This removes a real allocation obligation from a general query. The two reversed
original 32-path comparisons establish **zero stable gains and zero stable
regressions**. It is not a claim of a stable ordinary extraction speedup or a
repair of the remaining small-model Import/Prepare difference.

The [bounded plan](../plans/2026-11-18-single-node-world-query-plan.md) owns this
change. Reference runtime is `a62cb7bd`, ordinary executable SHA-256
`ce790359c774c715b626d8017fa45bf5b251150a3e74ae28ea2b3b9afedeedeb`.
The candidate SHA-256 is
`50bdd194cc51a6a3209be0c9d1c366232d9d45dff2a92cff3a476365920152c5`.
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

## Located responsibility

Current original STL1 memory Extract records 3,721 Baozi instructions versus
Assimp's 2,122, with successful original numerical oracles, verified image UUIDs
and function starts, zero endpoint gaps and no endpoint main-image code faults.
Baozi's base-pose query envelope has 1,518 inclusive instructions. It includes
real matrix/limit/output work and both Vec allocations; it is not a pure allocation
price or removable-microsecond estimate.

The source confirms that every validated one-node forest has its sole source
node as a root and no source children. The world matrix is its existing
`local_columns` result; no parent composition is needed. Previously that shape
still allocated the matrix Vec and a one-index queue, initialized identity,
overwrote it and visited the queue. Assimp's actual extraction visitor computes
placements directly and creates no detached all-node transform table. Baozi's
result remains owned, generation-bound and independently usable rather than
switching to an Assimp-like borrowed result or changing the comparison caller.

The query's private `Single`/`Many` representation stores the actual matrix or
the original Vec. There is no approximate identity inference, format special
case, cache, generic small-vector framework, unsafe initialization or second
public query. One-node construction admits two actual work steps before effects,
evaluates the same local matrix, initializes its owned result and performs final
cancellation polling. The allocation-byte metric already excludes inline owners;
it does not charge a fictional heap matrix or queue. Multi-node requested/actual
capacity checks and traversal remain unchanged.

## Behavioral proof and representation risk

Before changing production, the existing generation/range/lifetime test was
strengthened to require zero actual heap allocation for its one-node result.
It fails on the accepted implementation with two allocations versus zero. The
initial post-change compilation found one private test literal still assigning
a Vec to the representation field. Only that constructor migrated; its lookup
assertions remain. The subsequent thirty public/private base-pose tests pass,
including numerical width/residual/underflow, hierarchy, bounds, cancellation,
generation, range and lifetime cases.

The original combined-byte/work test now covers both actual representations:
zero-byte single-node success, exact work refusal, zero allocations, and a
two-root Scene with the original real matrix/queue allocation and requested-byte
denial before allocation. Its bounds, source generation and snapshot assertions
remain. Core/PostProcess's affected suite also passes 1,109 tests with six
existing skips on frozen source. No layout-only test is added.

Owning the matrix inline makes the return carrier larger. A probe against the
Core rlib named by the ordinary build measures 144 bytes for both
`BasePoseWorldTransforms` and its Result, and 48 bytes for `SpatialQueryError`.
The baseline type was not measured by that probe; no before-size value is
inferred by adding source field widths. The ordinary caller and native extraction
below assess actual transport, rather than assuming fewer allocations must win.

## Native mechanism and ordinary values

The ordinary candidate uses Rust 1.95/O3/ThinLTO/CGU1/System/unwind and the same
established absolute isolated source. The builder restores only its saved
isolated source; all frozen production inputs remain unchanged. All agents and
toolchains finish before the original single native recording and four serial
ordinary collectors. No caller, model, precision, field, normal policy or endpoint
clock changes.

The candidate native original STL1 Extract passes the same exit/oracle/UUID and
zero-gap checks. Its complete endpoint has 1,988 instructions, versus the
reference's 3,721; its base-pose query envelope has 106 versus 1,518. The input
and complete application output remain the original ones. Both captures have
no main-image code-fault events. Native counts and instrumented durations are
diagnostic only; they are not substituted for ordinary elapsed-time values.

Round one samples reference then candidate; round two reverses the order. Each
original path retains twenty successful fresh children per engine after three
excluded warmup pairs. All original model and precision oracles pass. Microseconds,
round one / round two:

| Memory endpoint | Reference Baozi | Inline query Baozi | Same candidate-run Assimp |
| --- | ---: | ---: | ---: |
| STL1 Extract | 1.1875 / 1.3960 | 1.2085 / 1.1040 | 0.4165 / 0.5625 |
| OBJ1 Extract | 1.5625 / 1.3960 | 1.1670 / 1.3750 | 0.6660 / 0.6665 |
| PLY F64 neighbors Extract | 1.1670 / 1.1875 | 0.8125 / 1.0210 | 0.5000 / 0.5625 |
| GLB1 Extract | 1.4375 / 1.5000 | 1.9580 / 1.6460 | 0.7710 / 0.8330 |
| GLB32 Pipeline | 330.3335 / 337.5625 | 328.0000 / 339.3750 | 195.3750 / 201.7290 |

The [64-row paired CSV](2026-11-18-single-node-world-query-paired.csv) retains
all medians, IQRs and contemporaneous Assimp values. No path changes by at least
one microsecond beyond both sides' IQR in the same direction in both rounds.
For STL1 Extract, candidate IQRs are 0.53075 / 0.87475 microseconds versus changes
of +0.021 / -0.292 microseconds. GLB1's nominal increases also remain within
the applicable IQRs. The original screen establishes neither a stable speedup
nor a stable regression, and is not an equivalence test.

Retain this only as the verified public zero-heap, zero-byte-query capability,
with its assessed return-carrier risk. The smaller executed instruction path
supports the mechanism; it does not repair the unresolved original first-call
latency target.

## Integrated checks and remaining qualification

All 1,070 frozen qualification inputs still match after the completed checks:

- Core/PostProcess all-features nextest: 1,109 passed, six existing skips.
- Workspace all-target/all-feature Clippy with `-D warnings`: pass.
- Workspace all-features doctests: 29 passed.
- Assets: 145 passed, one existing skip; Scene: ten passed, including the
  independent format under the original four-format feature expectation.
- Fuzz library: 16 passed; all fuzz binaries compile.
- Workspace formatting and diff checks: pass.

The completed scoped simplification review and formal lite review report zero
findings. The latter returns `Ready to merge`; its final-integration caveat is
closed by the completed checks above, without rewriting the historical receipt.
The parent separately inspects this new plan, report and complete 64-row paired
CSV. No production or test bytes changed after the reviewed source freeze.

The implementation is committed as `c15490b6`. Its 605 ordinary runtime inputs
and all 1,070 qualification inputs match accepted Git bytes. The initial bounded
acceptance above did not relabel the reference's complete executions. The later
current-source qualification below supplies the missing broad evidence.

## Complete current-source qualification

The unchanged committed source subsequently passes workspace all-features nextest:
**2,930 passed, six existing skips**. The actual offline package rehearsal also
passes. Ten archives contain exactly 616 matching Rust members, including 443
source and 173 integration-test/example/benchmark members, and ten matching
README files. Twelve extracted-package feature configurations build and execute.
The independent format/application passes eight cases; the direct glTF conformance
consumer passes eight with one documented skip. All frozen inputs remain unchanged.

After all agents, builds, tests and package consumers finish, two original
fourteen-case/110-path ordinary rounds pass every original model/precision oracle.
Each engine/path retains twenty successful fresh children after three excluded
warmup pairs. The five-case Darwin whole-child peak method retains three successful
children per engine, no warmups and the original Pipeline endpoint. Compilation,
callers, fields, precision, normal policy, billion-unit allowance and endpoint
clocks remain unchanged. These are current absolute qualification runs, not a new
paired treatment attributing improvements to the query representation.

Microseconds, round one / round two:

| Original endpoint | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 32.1250 / 30.1460 | 4.4170 / 4.8955 | 7.273 / 6.158 |
| OBJ1 Prepare, memory | 33.4790 / 32.2290 | 5.2290 / 5.1455 | 6.403 / 6.264 |
| STL1 Import, memory | 60.1875 / 64.3750 | 14.8955 / 15.9375 | 4.041 / 4.039 |
| STL1 Extract, memory | 1.0420 / 0.8955 | 0.4165 / 0.4170 | 2.502 / 2.147 |
| GLB32 Import, memory | 264.6040 / 283.3335 | 154.6665 / 163.0210 | 1.711 / 1.738 |
| Grid128 Pipeline, memory | 10,469.6250 / 10,430.2920 | 8,524.0000 / 8,498.7290 | 1.228 / 1.227 |
| OBJ16384 Extract, memory | 41.2915 / 41.9165 | 177.7080 / 180.9795 | 0.232 / 0.232 |

Each round has 58 paths faster than Assimp. There are 43/46 paths above 1.2x,
with 42 repeated identities. Three paths exceed 3x in both rounds: OBJ1 Prepare
file/memory and STL1 memory Import. The prior repeated STL1 Extract crossing
is absent in these rounds; the separate paired comparison still establishes
no stable gain, so this crossing change is not claimed as a causal speedup.
The [220-row complete CSV](2026-11-18-single-node-world-query-complete-lanes.csv)
preserves all medians, IQRs and unrounded ratios.

Whole-child peak MiB:

| Input | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.969 | 25.641 | 0.584 |
| Grid128 | 24.266 | 36.313 | 0.668 |
| GLB32 | 4.656 | 2.922 | 1.594 |
| PLY F64 neighbors | 3.563 | 4.234 | 0.841 |
| STL1024 | 3.656 | 2.688 | 1.360 |

All five ratios pass the original 3x requirement. They establish no measured
whole-process memory saving from removing two tiny query allocations. GLB32
and STL1024 remain above the 1.2x aspiration. The [RSS CSV](2026-11-18-single-node-world-query-rss.csv)
retains original byte medians.

The complete qualification now belongs to `c15490b6` / ordinary binary
`50bdd194`, superseding the reference for current-source claims. The original
timing goal, 1.2x aspiration and parent U9 remain unfinished. Machine-local
`single-node-world-query-20261118-*` retains actual command receipts, frozen
sources, exact archive members, original observations and source associations.
No push, PR or upload occurs.
