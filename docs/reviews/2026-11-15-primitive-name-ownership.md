# Share unchanged primitive names across field edits

Generating nine Normal scalars should not copy every unrelated custom attribute name.
A public one-triangle workload exposes that coupling after the earlier primitive-local
descriptor repair: growing one primitive from zero to 8,192 unrelated custom fields
raises subsequent Normal edits from about 3 us to 1.20 ms. Numerical payloads already
share their original allocations; the flat descriptor owner still rebuilds its text.

Give nonempty primitive-local text its own immutable retained owner. Name-preserving
Selected and Space edits share it; actual named declaration removal compacts and rebases
the surviving text. This is a common Scene ownership repair exercised through glTF's
application attributes. It is not a glTF parser shortcut or a repair of small first-use
latency. Normal-only edits still reconstruct attribute descriptors and remain O(M).

## Reproduce the coupling through the public API

Keep one primitive, one implicit triangle, three F32 positions and no authored Normal,
Tangent or morphs. Add M custom scalar fields with exact sixteen-byte canonical names.
All custom fields reference the same valid glTF accessor containing `[0.125, -0.25, 0.5]`.
The GLB has two accessors and twelve source scalars, independently of M. The requested
output is always nine F32 Normal scalars, 36 logical bytes.

Use the ordinary public importer, plan and `generate_normals`. Every child imports eight
new Scenes and executes eight complete operations; import, checks and final destruction
stay outside the operation clock. Verify every custom name/value and unchanged numerical
address, original Position values, implicit topology, generated +Z bits, generation and
report. Keep first operations separate from each child's median over seven subsequent
operations. Three fresh children per case/round, two rounds reversing case order, give
**192 complete operations per source, 384 total**, with no discarded operation.

The initial private caller uses the default 256-stream limit and truthfully rejects M512
before editing. Preserve that failed receipt. The final caller explicitly configures
16,384 streams through the existing public overlay. No library default changes. Its
first struct-literal attempt fails on the public nonexhaustive type; use its supported
default-plus-field assignment and retain the compiler failure separately.

The source reader identifies four M-descriptor passes: dependency/precision preflight,
dependency discovery, destination planning and actual writing. They do not repeatedly
read custom scalar values. Reconstructing the primitive's descriptor/name owner copies
L name bytes even though adding Normal changes none of those bytes. The real source
reports **23M + 30 actions** on these inputs, with L = 16M. This is distinct from the
previously fixed traversal of unrelated primitives.

## Replace the physical boundary

`StoredPrimitive` now owns an optional `SharedRetainedStorage<Vec<u8>>` for its text.
Empty text has no allocation. Attribute descriptors and text have separate admission and
last-alias lifetimes; a shared name does not retain a retired primitive or ancestor root.
Use the existing operation owner and immutable storage mechanism, with no cache, new
account, proof, dynamic callback layer or alternate parser interface.

Fresh construction admits descriptor backing in the outer owner and nonempty name backing
in its own inner factory before allocation. The actual attribute loop retains declaration,
source-origin, name, numerical payload and push order. Source failures keep their original
typed cause. Parent admission covers attributes still alive through an inner error or panic.
Actual returned capacities and header failures follow the existing release protocol.

Selected planning computes the actual surviving text size. The private writer has only
tightly appended valid name domains: generated Normal/Tangent adds no custom name, and
retained named attributes preserve their ranges. If all text survives, share that exact
owner and keep the ranges. Removing/replacing a namespaced Tangent with real text instead
admits a new compact text buffer and rebases its survivors. Zero surviving bytes return
the empty owner. Space conversion changes no names and shares their owner directly.

Remove the obsolete raw primitive-fixture bypass and migrate test fixtures to real admitted
name owners. Keep the actual checked index writer's rejection test at its real write
boundary. New internal coverage checks both removal and replacement with surviving custom
text. The independent public consumer performs two successive Normal edits, drops import
evidence before editing and each report afterward, and checks that all name and numerical
addresses remain valid. Holding field count fixed while lengthening names must leave edit
actions and peak equal.

Canonical bytes count actual data headers using `size_of`, including the Vec data header
for each nonempty name owner. Physical attribution/shared allocation headers remain excluded
from semantic bytes but are fully admitted physically. Do not assume the optional shared
handle has a one-pointer ABI. The exact-byte tangent fixture initially reports 878 versus
its stale expected 854; update its independent formula to include its one actual 24-byte
Vec data header, retaining the exact equality. Empty/unnamed fixtures supply zero name owners.

Action contract v33 removes only deleted name writes and semantic-byte charges. Existing
descriptor planning/writing, real compacted text, finite values, metadata remapping,
cancellation, first cause and accepted generation remain. Migrate all maintained consumers,
including fuzz's stale v32 literal; its seven observed label failures retain every other
assertion and pass after that one label migration.

## Scaling result

Reference runtime is `017e95a3`; candidate is its name-owner replacement plus truthful v33
labels. Rebuild the same private driver at the same absolute path with Rust 1.95.0,
O3/ThinLTO/CGU1/System/unwind. The input bytes and driver are identical. No agent, build,
test or other sampler overlaps either capture. Assimp does not retain this same custom-field
task, so no Assimp ratio is invented for the scaling workload.

Microseconds, R1/R2 medians across three child medians. The
[384-row export](2026-11-15-primitive-name-ownership-scale.csv) retains every operation,
including all first calls and resource observations.

| Unrelated custom fields M | Reference subsequent | Shared names subsequent | Reference actions | Shared names actions |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 3.125 / 3.166 | 3.708 / 3.708 | 30 | 30 |
| 32 | 7.458 / 7.416 | 5.041 / 5.959 | 766 | 254 |
| 512 | 72.375 / 73.875 | 36.500 / 37.833 | 11,806 | 3,614 |
| 8,192 | 1199.000 / 1198.000 | 544.500 / 571.833 | 188,446 | 57,374 |

Actions become **7M + 30**: 131,072 actual name-copy actions disappear at M8192.
Invocation-owned peak drops **1,705,028 to 1,573,948 B** there; staging remains 732 B.
M0 peak changes 1,376 to 1,368 B. The approximately 52–55% subsequent latency reduction
is specific to this complete scaling observation, not a per-byte price or a new result
for the original 110 paths. The small M0 increase remains visible; import and recent
process state also affect these diagnostic contexts.

The remaining descriptor coupling is real: at M8192 only 36 new numerical bytes still
require roughly 57,000 actions and 1.50 MiB of new storage. This cut removes the measured
name-copy term, not the whole descriptor reconstruction. A later representation decision
must address actual dependencies, ordering, metadata and safe publication together.

Two reversed ordinary comparisons cover the original eight cases and 24 memory
Import/Prepare/Pipeline paths, retaining twenty fresh children after three excluded
children per lane/variant/round. All original analytical/precision checks pass. There are
zero repeated gains and zero repeated regressions beyond both endpoint IQRs.
The [48-row export](2026-11-15-primitive-name-ownership-memory.csv) retains all absolute
medians/IQRs and each variant's contemporary Assimp result. OBJ1 Prepare is
40.354/36.8125 → 36.854/37.2495 us; STL1 Import is
94.1045/102.375 → 91.917/96.437 us. Neither establishes a latency gain.

## Verification and completion boundary

Workspace all-feature nextest passes 2,889 tests/six existing skips; all 29 doctests,
strict workspace all-target/all-feature Clippy and formatting pass. Assets passes
145 tests/one skip, independent Scene ten including the new name-owner consumer,
fuzz library sixteen and every fuzz binary check. The bounded independent review finds
no confirmed defect in reservation/destruction order, source errors, sharing, actual
removal or Space. Its numerical ABI caution is addressed by reporting actual sizes and
observations without assuming a pointer-sized outer Option.

Strict all-target/all-feature lint also passes for both independent consumers. Ten actual
archives match 440 Rust members; twelve extracted feature configurations build and execute,
the independent format passes eight tests, and glTF conformance passes eight/one existing skip.
All 896 final frozen source/manifest inputs match after builds and collection.

Both original 14-case/110-path rounds pass every analytical and precision check. There
are 43/45 paths above 1.2x and four above 3x in each round, retaining exactly the same four
small-model identities. The [220-row export](2026-11-15-primitive-name-ownership-complete.csv)
keeps every absolute median/IQR and ratio. Current memory medians, microseconds:

| Original endpoint | Baozi R1 / R2 | Assimp 6.0.6 R1 / R2 |
| --- | ---: | ---: |
| OBJ1 Prepare | 38.5000 / 35.5005 | 5.4580 / 4.8960 |
| STL1 Import | 90.7290 / 91.1460 | 17.8335 / 18.4585 |
| STL1 Pipeline | 146.0000 / 137.5210 | 40.5835 / 40.9375 |
| Grid128 Pipeline | 10248.7500 / 10140.7920 | 8466.4790 / 8304.1875 |
| GLB32 Import | 315.2710 / 299.6875 | 162.7920 / 153.9795 |

OBJ1 file Prepare is the fourth repeated failing identity: 36.4375/36.8750 us versus
5.4375/5.3340 us. These complete observations do not establish an ordinary speedup
against a historical report, nor a language-wide limit.

The five prescribed same-method Darwin whole-child RSS cases pass all oracles and the
original 3x gate. MiB medians:

| Case | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ16384 | 15.265625 | 25.609375 |
| Grid128 | 24.531250 | 36.281250 |
| GLB32 | 4.921875 | 2.906250 |
| F64 PLY | 3.828125 | 4.265625 |
| STL1024 | 3.937500 | 2.703125 |

The [five-row RSS export](2026-11-15-primitive-name-ownership-rss.csv) retains byte
medians/IQRs. These are current whole-child values, not a matched old/new attribution
of the name-owner cost. Fresh imports with nonempty attribute text now allocate one
additional shared name owner per such primitive; empty text has no extra allocation.
Its real header/capacity is admitted. The edit's lower peak does not imply every fresh
named model has a lower import peak or fewer allocations.

The original goal remains active: this measured extension/ownership repair does not close
the four small-model timing failures or meet the 1.2x ambition. No production warming,
clock change, compatibility owner or synthetic work count is introduced.

Machine-local `single-primitive-attribute-scale-20261115-*` preserves initial/default and
configured observations, exact inputs, build failures and baseline. `primitive-name-sharing-scale-20261115-*`
preserves the new capture. `primitive-name-ownership-20261115-*` preserves qualification,
ordinary source/build/patch identities and paired controls. Source and independent reviews
remain under `.git/baozi-review/format-depth-execution/` as
`single-primitive-attribute-scale-read-20261115.md` and
`primitive-name-ownership-review-20261115.md`; all agents are closed.
