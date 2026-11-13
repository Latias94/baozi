# Separate repaired causes from the current import residual

One shared design defect has been causally repaired: executing the finite writer's
control protocol once per scalar. A separate intervention establishes that first-use
executable pages contribute to small-import latency. Neither finding explains every
current Baozi/Assimp difference. Current large OBJ and GLB costs have different owners;
another universal table or ownership rewrite is not justified by their combined label
of “import”.

The current qualified runtime is `4e7fa3cb29efc88621e9a2787e8d57e7fcba0481`.
Its [complete ordinary comparison](2026-11-14-scene-preserve-summary.md) retains
14 cases, 110 paths, two rounds, all analytic/precision checks and five separate
Darwin whole-child RSS observations. The whole-Scene summary change removes real
discovery work and changes zero-budget behavior; it establishes no repeatable elapsed
time improvement. Do not confuse that functional result with the earlier writer gain.

## What has actually been established

| Finding | Evidence and current status | Limit |
| --- | --- | --- |
| Finite checks and copies were coupled to scalar-sized execution management | The [bounded writer](2026-11-14-bounded-float-writes.md) changes complete subsequent STL1024 imports from 35.927/36.354 to 16.625/16.6145 us. It uses the existing finite pool and one actual action per block, retaining exact invalid coordinates and bounded control. | This is a matched warm diagnostic result. It does not replace ordinary first-import times. The old scalar loop is no longer current code. |
| The first-use execution path has a substantial page-residency contribution | The [same-binary intervention](2026-11-14-current-small-import-causes.md) reduces recorded STL1 first-import faults from 60 to 4.5 by reading executable pages before import. Real fixed construction and allocation requests remain. | The timing is dispersed. The intervention does not identify every cold instruction or justify prewarming outside the endpoint. |
| Large OBJ is primarily outside Core materialization | The new current-import samples below place 87.54/87.36% outside Core in a format call path, versus 11.80/11.76% in materialization. | These are warmed CPU samples, not cold microseconds or removable-time estimates. |
| GLB32 has material work in both format processing and construction | The new partition places 58.60/58.33% outside Core in format processing and 37.31/37.70% inside materialization. | Source callbacks invoked by construction count in the Core region. This is not all generic Core administration. |

No evidence establishes an inherent Rust penalty or an unexploited Assimp worker pool.
The pinned Assimp 6.0.6 paths are synchronous. Async does not shorten resident parsing
and construction work; concurrency across independent assets addresses throughput.

## Current six-process CPU observation

Reuse the uninstrumented public `ImportPlan::read_bytes` diagnostic built at `23fa047`.
The compiler-artifact records list nine linked Baozi product crates and no Postprocess
crate. Their source/manifests still match the original hashes, and the Git diff from
that source to `4e7fa3c` is empty for those nine crates. The driver inputs and actual
executable hash are checked before capture. The current Postprocess change is therefore
not silently attributed to an older import implementation.

Each fresh child reads one immutable preloaded input through a compiled public request,
completes its initial import, discards four further imports, and loops complete new
sessions/reports for seven seconds. Native `/usr/bin/sample` observes five seconds at
1 ms after readiness. The second round reverses case order. Every child verifies its
complete first/last Scene snapshot digest. There is no library instrumentation,
alternative allocator, omitted service, concurrent Cargo/test/collector, or Assimp
timing claim. These digest checks are not a new per-iteration analytic validator.
The ordinary matrix retains its independent full analytic checks.

The parser computes each node's exclusive samples by subtracting its direct children;
every count is nonnegative. Only stacks containing actual public `read_bytes` contribute
to the import denominator. Report destruction and driver time outside that entry are
excluded. The [six-row CSV](2026-11-14-current-residual-cpu.csv) retains original counts.

| Case | Import samples R1/R2 | Core materialization | Format outside Core | Selection | Other public import |
| --- | ---: | ---: | ---: | ---: | ---: |
| STL1024 | 3484/3500 | 46.30/46.54% | 30.86/31.09% | 9.21/8.74% | 13.63/13.63% |
| GLB32 | 3597/3549 | 37.31/37.70% | 58.60/58.33% | 1.67/1.63% | 2.42/2.34% |
| Grid128 | 3763/3775 | 11.80/11.76% | 87.54/87.36% | 0.19/0.16% | 0.48/0.72% |

Each row partitions the same import samples. The views below overlap that partition
and must not be added to its columns:

| Actual named work | Current import sample share R1/R2 |
| --- | ---: |
| STL1024 `append_finite` self | 22.70/22.77% |
| Grid128 `obj::parse` self, including inlined record/token work | 19.59/19.97% |
| Grid128 `TextInputLines::next` self | 8.00/8.26% |
| Grid128 `resolve_index` self | 7.20/6.78% |
| Grid128 direct parser service names, exclusive self samples | 14.96/14.73% |
| GLB32 JSON syntax ancestry, outside construction | 20.16/20.88% |
| GLB32 typed declaration ancestry, outside syntax/construction | 9.15/9.21% |
| GLB32 direct parser service names, exclusive self samples | 10.43/10.71% |
| GLB32 profile text writer self | 1.45/1.78% |

“Direct parser service names” includes `charge`, `charge_batch`, `poll` and the owner's
`admit_service_work` self samples. It is a reproducible machine-symbol grouping, not
all accounting, all control, or wholly dispensable administration. Inlining can put
actual model work in a wrapper and hide smaller callers. The current finite writer
still checks finite values and copies data; its remaining 22.7% is not evidence that
the removed scalar management still executes. The earlier 64% figure belongs to the
old binary and its old loop.

## Current source and the mature implementation

Current glTF declarations consume reader events directly in
`baozi-format-gltf/src/document/decode.rs`. The retired structural index and repeated
per-field object traversal are not candidates still awaiting removal. Current
`json_syntax::Reader::consume` executes cursor/frontier logic for byte advances but
admits DecodeWork in 4 KiB chunks; it does not perform a ledger admission per JSON
byte. Key recognition and duplicate comparison decode lexical values for their actual
duties. The measured syntax share does not authorize deleting duplicate or Unicode
correctness. Assimp's RapidJSON in-situ DOM is a different organization, not proof that
all those obligations disappear.

Current OBJ qualifies text, discovers lines and token ranges, resolves signed source
references, then constructs compact channel projections. The current source and the
[earlier public CPU report](2026-11-13-current-obj-cpu.md) locate these duties.
Assimp also scans/copies lines, counts numeric components, allocates temporary faces,
and copies into final mesh arrays. It avoids Baozi's general face-token staging and
uses expanded corner vertices where Baozi preserves compact source channels and
selectors. That output distinction is useful API behavior with a real construction
cost, not duplicate OBJ integer parsing.

The [corrected count audit](2026-11-14-transition-counts.md) records 451,057 parser
admissions and 455,071 control calls for Grid128, compared with 3,207/3,918 for GLB32.
Together with the new service samples, this justifies examining the granularity of
format-owned bounded work. It does not price every call as removable time. The empty
charge and single-loan experiments already establish no repeatable ordinary gain;
do not repeat those treatments under a new name.

## Concrete next responsibility question

The next OBJ question is the schedule of numeric-record/token admissions and explicit
polls, not another universal owner layout or field getter. Determine which neighboring
checks protect different facts and which only repeat the same bounded execution entry.
If a combined bounded record operation is warranted, count its actual work and preserve
source locations, finite values, signed-index semantics, admission before allocation,
cancellation, original failure detail and cleanup. Do not prepay unprocessed records
or maintain the old transcript through fake units.

Keep glTF separate: its current JSON stream and 138 actual retained factories for
GLB32 mix declaration processing, source callbacks, field allocation/check/copy and
physical ownership. The 37.5% construction partition is not a deletion budget for
generic factory administration. Existing field lifetimes and selected-edit sharing
are real consumers. A new representation needs to remove an actual intermediate
or unnecessary responsibility, not copy Assimp's absent provenance contract.

Small first-import residuals remain only partly attributed. Coarse stage clocks,
factory regions, allocation counts, first-touch intervention and current warm samples
answer different questions; their independent medians cannot be subtracted to invent
a missing stage. No present evidence selects a new empty-domain, ownership-helper,
compiler-layout or prewarming treatment. That unexplained portion remains explicit.

Local `current-residual-cpu-4e7fa3c-{receipt,summary,focus}.json` and six raw native
samples under `target/review/format-depth-execution/` retain identities and counts.
Diagnostic binary SHA-256 is
`3f191522aa9a8f32b2bafdea6730892da8801b462bf7ae53349fedde84aae02c`.
This report changes no runtime source, ordinary clock, ratio, RSS result or support claim.
