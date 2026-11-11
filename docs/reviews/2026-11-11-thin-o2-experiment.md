# Keep O3 after the complete O2 comparison

KTD43 is rejected after complete qualification. O2 improves large grid OBJ import
and pipeline in two ordinary same-path comparisons, with no repeated affected
regression beyond both endpoint IQRs. It does not improve the unfinished short
endpoints: small OBJ extraction crosses 3x in both complete rounds and both IO
modes, and the contemporary memory A/B reproduces that threshold crossing. The
time difference remains within dispersion, so this is not claimed as a confirmed
significant regression. Keep the accepted O3 profile rather than adopt a profile
whose complete acceptance context has more repeated breaches.

All three owned isolated profiles are restored and all 1,666 accepted input hashes
match. Main profiles and runtime were never modified. Accepted runtime remains
`ec1ab0e`, with its existing 41 repeated complete timing breaches. U9 and the goal
remain open.

## Profile and affected comparison

The only source changes add `opt-level = 2` to the root, asset-consumer and
scene-consumer release profiles. Rust 1.95, ThinLTO, one codegen unit, System,
unwind behavior, workloads, clocks and control remain fixed. Both workers build
from the same absolute source directory; every input hash is verified before and
after building. Instructions decrease from 5,607,052 to 5,513,664 bytes. This is a
descriptive result, not evidence for a particular first-touch mechanism.

Two 55-memory-lane rounds use three discarded warmups and 20 alternating retained
Baozi/Assimp pairs per lane, reversing campaign order in round two. All retained
children pass semantic, precision and copied-output checks. No build, tests or
profiler runs concurrently. Three grid128 lanes improve beyond both endpoint
IQRs in both rounds; none regresses by that criterion. Medians are microseconds:

| Stage | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| Import | 21,005.917 | 20,394.000 | 20,881.479 | 20,204.542 |
| Prepare | 3.417 | 2.938 | 3.542 | 2.875 |
| Pipeline | 22,007.062 | 21,385.313 | 22,044.626 | 21,440.021 |

The [affected export](2026-11-11-thin-o2-affected-lanes.csv) retains all medians,
IQRs and decisions. Candidate memory-subset breaches are 25/25. No general tiny
import or preparation improvement is established.

## Release behavior and package evidence

Under the actual O2 release profile, workspace nextest passes 3,679 tests with six
existing skips, all 78 doctests pass, strict all-target/all-feature Clippy and
workspace fmt pass, assets nextest passes 142 with one existing skip, and scene
nextest passes nine with `BAOZI_EXPECT_FORMATS=obj,stl,ply,gltf`. The latter includes
the real independent format. Both consumer format checks pass.

The first isolated assets format command includes `--all`, which traverses a
vendored package whose workspace discovery escapes the isolated copy. Checking
the consumer's own files resolves that invocation error; no source is changed.
The failed command remains in the behavior receipt.

No package runtime source changes. Verify the hashes of all ten previously
qualified archives and compare all 718 archived Rust source members byte for byte
with this candidate. The existing 12-configuration/eight-independent-test offline
rehearsal is reused on that evidence; no new archive rehearsal is claimed. Release
consumer tests above are new executions.

## Complete timing and RSS

Two complete 14-case/110-lane rounds pass all semantic checks, including the
separate F64 PLY comparator. Baozi/Assimp median ratios exceed 3x in 44/42 lanes,
42 identities repeated. The [complete export](2026-11-11-thin-o2-complete-lanes.csv)
retains both engines' absolute medians and IQRs.

Relative to the accepted complete checkpoint, small OBJ extraction adds file and
memory repeated threshold breaches; GLB32 memory preparation no longer repeats a
breach. The contemporary affected A/B also has small OBJ memory extraction above
3x only in the candidate:

| Worker | R1 median (IQR), us | R2 median (IQR), us | Baozi/Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| Accepted O3 | 2.104 (0.730) | 2.292 (0.688) | 2.589 / 2.821 |
| Candidate O2 | 2.855 (0.813) | 2.958 (0.667) | 3.609 / 3.735 |

The 0.751/0.666 us differences do not exceed both IQRs. Keep that uncertainty
explicit; neither a significant regression nor unchanged performance is proven.
The decision uses the complete target context, not a new noise threshold or a
claim that three large-input gains solve the remaining small-input failures.

Separate Darwin `/usr/bin/time -l` whole-child memory observations use three
retained memory-pipeline pairs for each prescribed case. All semantics pass and
all five ratios remain below 3x. They are ineligible for timing:

| Case | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| repeated OBJ16,384 | 18,595,840 | 26,836,992 | 0.693 |
| grid128 | 29,966,336 | 38,027,264 | 0.788 |
| GLB32 | 6,701,056 | 2,949,120 | 2.272 |
| F64-neighbor PLY | 5,079,040 | 4,407,296 | 1.152 |
| STL1024 | 5,357,568 | 2,752,512 | 1.946 |

A contemporary accepted-worker RSS capture has GLB32 median 6,668,288 bytes,
32,768 below candidate. Candidate IQR is 49,152 bytes versus reference 16,384,
with overlapping ranges. A bounded native inspection of the unmodified frozen
workers blocks them only at final stdout after the real pipeline completes;
sampling confirms the write wait and both drained observations pass semantics.
Both have 350 live heap nodes with identical size histograms, 33,888 default-zone
bytes plus 3,264 ObjC-zone bytes, and 224 KiB dirty stack. Candidate resident malloc
zones are smaller at this snapshot. No persistent live-heap increase is observed;
this post-pipeline snapshot does not identify the cause of every peak RSS byte.
The 32 KiB median difference remains below candidate IQR, not a demonstrated
repeatable material increase.

## Frozen evidence and cleanup

Reference SHA-256 is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`;
candidate is
`5da1010de4442a9f22b3db65cd1fdb6d3cd177e6737421cee183ecd6070f85f1`.
Build/source manifests, exact three-profile patch, ordinary/full/RSS reports,
release behavior logs, package source verification and the native memory receipt
use `target/review/format-depth-execution/thin-o2-*`.

Candidate hashes are checked before restoring the three owned profiles from
their verified baselines; all 1,666 accepted hashes then match again. No runtime
or profile is integrated from this experiment. Preserve its measured large-input
benefit and short-path uncertainty without reopening layout tuning as an assumed
solution to the complete goal.
