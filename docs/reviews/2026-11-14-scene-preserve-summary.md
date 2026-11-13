# Finish an unchanged whole-Scene request from its actual topology summary

Whole-Scene triangle preparation previously visited every primitive even when all
surfaces were already TriangleList and the caller requested no normal or tangent
change. The Scene already retains its exact immutable topology set, including
empty rows. Use that set to finish such requests unchanged, without discovery
work or storage. A seven-row mixed Scene now succeeds with zero work and zero
storage budgets instead of requiring fifteen discovery actions.

Keep this common Postprocess change as a concrete removal of unnecessary work.
Two complete 110-path ordinary comparisons establish zero repeatable elapsed-time
gains and zero repeatable regressions. It does not resolve small STL first-import
latency or complete the performance goal.

## One existing fact replaces the discovery scan

`PrimitiveTable::push` records each actual row's topology after the successful
append. Fresh construction, selected edits and space conversion build their
current table through that method. Public code has immutable reads only; the
summary is neither an ancestor union nor a new cached proof. No new table,
public query, ownership wrapper or validation protocol is introduced.

The sufficient condition is whole-Scene selection, no requested normals,
preserved tangents, and no TriangleStrip, TriangleFan or Polygons in the actual
summary. Both lowering policies then leave all remaining surfaces unchanged;
points and lines retain their fields. Complex surface kinds, including empty
rows, keep the existing per-primitive policy checks. Normal or tangent changes
keep actual field discovery. Explicit selection still performs caller-order
handle resolution, duplicate detection and supported-topology checks.

The original initial checkpoint and consuming read-only completion remain.
That completion polls before final delivery and after Continue. No canonical
operation, account, output owner, publication or generation is created for the
unchanged request. Rejections preserve the original Scene and typed causes.

The public work label advances to `typed-scene-preparation-actions/v21` in every
current code/document consumer, including the independent Scene and fuzz callers.
Removed discovery actions contribute no attempted or consumed work. Historical
review receipts retain their original labels. There is no compatibility alias or
replacement charge for the deleted scan.

## Verification and actual corrections

The changed path is covered by a mixed seven-row/four-mesh fixture with Points,
LineList, TriangleList, LineStrip and LineLoop, including zero-face rows. It checks
zero budgets, exact fields, IDs, generation, matching import evidence, unchanged
disposition and no retained output or staging. Existing complex-empty topology,
explicit selection, lookup precedence and denied-action assertions remain.

A focused control test checks rejection at the initial boundary, before final
delivery, after Continue, and success after all three polls. Its first version
incorrectly expected only two polls; the real control implementation correctly
rejected at the third. Only the test expectation changed. Preserve that red
receipt and the successful focused/full retries. The first all-feature Scene
consumer invocation also omitted `BAOZI_EXPECT_FORMATS`; its four registered
formats were compared against the default two. Supplying the existing all-format
environment fixes the invocation without changing product or test assertions.

Affected-source qualification passes330 Postprocess tests with two existing skips,
145 assets tests with one existing skip, nine all-format Scene consumer tests,
and sixteen fuzz-library tests. Strict all-target/all-feature Postprocess Clippy
passes on Rust 1.95 and stable 1.100. Final-source workspace nextest passes all 2,875
tests with six existing skips. All 29 warnings-denied doctests, strict workspace
all-target/all-feature Clippy, all fuzz-bin checks, strict assets Clippy and all
four applicable formatting checks pass. The initial failures above remain
distinct from successful retries.

The maintained offline package rehearsal builds and executes twelve feature
configurations, passes all eight independent-format tests, and passes eight
direct glTF conformance tests with one existing export-only ignore. Ten actual
archives contain exactly the same 445 `src/**/*.rs` members and bytes as the
current ten crates. This is local artifact-consumer acceptance; it does not
assert publication or another platform's qualification. All 944 frozen
validation inputs and 610 release inputs remain byte-identical across the final
checks, package rehearsal and measurements.

## Two complete ordinary comparisons

Reference binary SHA-256:
`eae9745829e46208a0bb3f173b027bc0deb0715e16d15dd0f1304ec0bc108d5d`.
Candidate binary SHA-256:
`c11c147eec5cf74e37970af4d4daa7fb8a13b8fcbb117475bcb67768da3ed256`.

The candidate's610 release inputs are frozen before and after the actual Cargo
artifact build. Both use Rust1.95, O3, ThinLTO, one codegen unit, System allocation
and unwind. Assimp remains6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with its separate F64 PLY control.
Each comparison covers14 cases/110 stage-and-IO paths,20 retained alternating
fresh engine pairs after three excluded children. Variant order reverses in
round two. Builds, tests, diagnostics and retained timing do not overlap.
Every original analytic/precision check passes.

Values below are ordinary candidate/Assimp memory-path medians in microseconds,
not warm-loop or count-diagnostic estimates. Complete paired medians, IQRs and
deltas are in the [220-row CSV](2026-11-14-scene-preserve-summary-lanes.csv).

| Case and endpoint | Baozi R1 | Assimp R1 | Baozi R2 | Assimp R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 import | 87.6250 | 15.6665 | 89.9995 | 14.5625 |
| STL1024 import | 106.2710 | 37.9370 | 109.7085 | 37.7085 |
| OBJ1 normal preparation | 44.0205 | 4.7920 | 48.3750 | 4.9170 |
| OBJ16384 import | 2396.6875 | 2311.5625 | 2391.7290 | 2432.0625 |
| OBJ16384 complete pipeline | 3654.2500 | 3368.7290 | 3631.1250 | 3364.3750 |
| Grid128 import | 11217.8960 | 7620.3330 | 11187.7705 | 7670.6460 |
| Grid128 complete pipeline | 11339.3540 | 8451.9375 | 11244.8750 | 8253.8125 |
| GLB32 import | 319.8120 | 143.7085 | 331.6875 | 150.3335 |
| GLB32 unchanged preparation | 0.5000 | 1.0205 | 0.4790 | 0.9585 |
| GLB32 extraction | 7.0410 | 6.0420 | 7.5630 | 5.6870 |
| GLB32 complete pipeline | 393.7710 | 189.5830 | 400.7705 | 189.2915 |
| F64 PLY complete pipeline | 165.8335 | 142.6460 | 155.1250 | 140.8330 |

None of the source treatment's differences exceeds both endpoint IQRs with the
same sign in both rounds. There are43/47 candidate paths above1.2,42 common to
both rounds. Sixteen exceed3 in both rounds. These include tiny extraction in
both IO modes, OBJ1 normal preparation and STL1 memory import/pipeline. The
functional zero-work result is established by literal tests, not by relabeling
these remaining latency differences.

## Whole-child memory

The separate unchanged Darwin `/usr/bin/time -l` method measures three retained
children per engine/case. All thirty observations pass existing semantic checks.
Medians are bytes; these are whole-process peaks, not stage or heap attribution.

| Case | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,056,320 | 26,853,376 | 0.598 |
| Grid128 | 25,182,208 | 38,060,032 | 0.662 |
| GLB32 | 5,210,112 | 3,047,424 | 1.710 |
| F64 PLY | 4,014,080 | 4,456,448 | 0.901 |
| STL1024 | 4,308,992 | 2,818,048 | 1.529 |

No memory-saving claim follows. Every selected median remains below the original
three-times guard. This neither closes the sixteen remaining timing breaches nor
proves the1.2 aspiration.

## Remaining causes and evidence

The [small-import study](2026-11-14-current-small-import-causes.md) causally
establishes a contribution from executable first-touch faults, together with real
fixed construction. It does not identify all remaining cold time or prescribe
prewarming. The [bounded floating writer](2026-11-14-bounded-float-writes.md)
removes a confirmed per-scalar management loop and halves warm STL1024 import;
that result must not replace the cold times above. The
[corrected count audit](2026-11-14-transition-counts.md) separates fixed session
work from hundreds of thousands of OBJ parser admissions and polls. Counts alone
do not price deletions. Current warm GLB1 samples still locate most execution in
format processing outside Core materialization.

Further work needs a concrete responsibility and current causal evidence.
Retesting neutral getter, loan-layout, empty-owner or empty-charge variants is
not a response to these findings. Keep real source/precision, budget, cancellation,
physical lifetime and first-cause behavior while removing an actual duplicate
step. The active overall goal remains open.

Machine-local source/build identities, four raw ordinary reports, corrected and
initial verification receipts, final-source qualification and RSS use
`target/review/format-depth-execution/scene-preserve-v21-*` and
`scene-preserve-summary-verification.json`. The isolated earlier two-file draft
is an input to this implementation, not an executed historical optimization.
