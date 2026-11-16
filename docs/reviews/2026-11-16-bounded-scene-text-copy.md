# Copy trusted Scene text in bounded byte spans

Six copy-only Scene writers now use contiguous copies instead of one execution callback per
byte. Byte-based work and semantic allowances remain unchanged. This removes actual repeated
callback work across formats, but neither completed ordinary comparison establishes a stable
latency improvement. The final native STL1 capture executes 4.7% fewer user instructions and
faults one more code page. The principal small-model latency differences remain unresolved.

## Shared responsibility and real semantic checks

The common byte sink copies prevalidated names and retained byte pools with
`extend_from_slice`. It serves initial node, mesh and appearance names plus Space edits of
node, animation and deformation names. Profile resource/source text and metadata use `push_str`
on valid UTF-8 boundaries. Selected attribute-name compaction copies bounded slices; its
existing unchanged-name sharing path still returns the old range.

Each span is at most `MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS` bytes, currently 256. Admission and
weighted control debt use its actual byte count. A normally returned copy completes that
amount; denial or unwind never completes the unexecuted suffix. Retained factories keep their
original exact work and string allowances. Ordinary output string callbacks borrow the
original work row during the copy and retain the existing unfinished-action marker through
unwind. No new owner, ledger, token, registry or type-erasure layer is introduced.

Animation and deformation's checked-name writers retain their actual Unicode-control checks,
original source offsets and rejecting-action completion. The Core singular helper is their
one-byte specialization. Operation's unused raw singular string methods are removed after
all callers migrate. Real capacity admission, preallocated backing, final exact lengths,
physical destruction order and source representation remain enforced. Failed copies can now
stop at a whole span rather than a private byte prefix, within the existing control bound.

Assimp 6.0.6's `aiString` bounds lengths and copies contiguous bytes before appending its
terminator (`repo-ref/assimp/include/assimp/types.h`). That is useful precedent for avoiding
per-byte services. Its fixed buffer, clipping behavior and lack of the same work/cancellation
contract are not copied into Baozi.

## Correct the implementation boundary before retaining it

The first implementation also generalized every ordinary one-unit output callback to admit
an arbitrary amount. That is unnecessary for the copy-only boundary. Its normal executable
grows from 5,607,648 to 5,723,232 bytes; actual `__text` grows from 4,055,164 to 4,173,348 bytes.
Its two reversed 32-path comparisons complete every oracle but establish zero qualifying
gains and zero qualifying regressions. Preserve those complete results; do not replace them
with the refined candidate's observations.

Restore ordinary single-unit callbacks to the original shared Begin/Complete helpers. Keep
the lexical multi-byte row loan only in the string method. The refined executable is
5,590,896 bytes with `__text` 4,054,188 bytes. It is SHA-256
`aaa88eff10967bc654f38863beb8d4200d58f903de4c74586b57c3a5ce3bd61b`.
The first candidate is SHA-256
`8d7a8005e34db9257853714db440b22fe0ed26bbd684b17a13e7bbf69ffb2bb7`.
Static size does not measure executed code or price latency; this refinement removes an
unnecessary generalization rather than adding an inline/layout directive to rescue a score.

## Ordinary comparison: absolute values and remaining gap

Both candidates use the unchanged Rust 1.95 ordinary release profile, consumer, inputs,
precision, field/normal policies, endpoints and clocks. Reference is saved `c09423e7…`, runtime
`1beb6119`. The source treatment includes the preceding admitted-event preflight cleanup
`f6d65b3d` as well as this text-copy change; these campaigns do not isolate their effects.
All agents are closed, and build, test, trace and collection jobs do not overlap timing.
Each candidate has two source-order campaigns, reference→candidate then candidate→reference,
over the original 32 memory paths, twenty retained fresh children and three excluded warmups
per engine/path. Every original analytical and scalar-width oracle passes.

Selected refined-candidate medians in microseconds:

| Endpoint | Round | Baozi reference | Baozi candidate | Reference/candidate IQR | Assimp in reference/candidate campaign |
| --- | ---: | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | 1 | 34.7500 | 36.2910 | 11.6258 / 13.6773 | 5.5620 / 4.9790 |
| OBJ1 Prepare | 2 | 32.5205 | 37.4375 | 15.2295 / 8.7395 | 5.1870 / 5.5625 |
| STL1 Import | 1 | 71.1665 | 86.3125 | 21.9785 / 33.6043 | 14.7085 / 15.6250 |
| STL1 Import | 2 | 73.5630 | 79.5835 | 25.6150 / 36.9795 | 14.9585 / 14.8330 |
| GLB32 Import | 1 | 292.5205 | 340.0620 | 69.2810 / 50.5628 | 151.3130 / 167.2710 |
| GLB32 Import | 2 | 327.6250 | 337.0000 | 44.6463 / 61.9070 | 164.7705 / 173.5000 |
| Grid128 Pipeline | 1 | 10,362.9165 | 10,303.2080 | 305.7185 / 401.5000 | 8,575.8330 / 8,694.9375 |
| Grid128 Pipeline | 2 | 10,219.5205 | 10,328.4375 | 266.8228 / 331.4785 | 8,514.0205 / 8,543.4580 |

The refined candidate also has zero qualifying gains and zero qualifying regressions. The
predeclared screen requires at least 1 µs and a difference beyond both source IQRs in both
campaigns. IQR is sample dispersion, not a confidence interval or proof of equivalence.
Several medians rise, including STL1 Import in both rounds; those increases remain visible
and are not described as established neutrality. The [128-row export](2026-11-16-bounded-scene-text-copy.csv)
retains every initial and refined comparison, absolute Assimp control and dispersion.

The source change removes copy-only callbacks that have no separate semantic consumer.
It is retained on that responsibility basis, without a speedup claim. It does not establish
the user's 1.2x aspiration or close any original full-comparison timing requirement.

## Native follow-up

Launch one saved refined executable and the identical original STL1 input from the established
temporary diagnostic directory, with the standard Processor Trace template, default decoding
and five-second cap. Target and recorder exit zero, the original oracle passes, all non-time
worker JSON agrees with the accepted native call, and the identified endpoint has no exported
gap timestamps. Verify the actual main-image UUID and `ImportPlan::read_bytes` address against
Mach-O function starts, rather than relying only on Instruments' displayed names.

| Single traced STL1 memory Import | Accepted reference | Refined candidate |
| --- | ---: | ---: |
| User-space instructions | 113,167 | 107,855 |
| Page Cache Hits in code | 45 | 46 |
| Page Cache Hits in constants | 2 | 2 |
| Zero Fills outside main `__TEXT` | 5 | 5 |

This is 5,312 fewer user instructions in the whole recorded call. It does not isolate the
text writer from the preceding event cleanup, price ordinary faults, or convert traced time
to an ordinary median. The unchanged non-time JSON includes the same reported work. Code-page
demand has not fallen. Together with the ordinary results, this bounds the conclusion:
removing real per-byte callback work alone has not solved the observed latency gap.

## Verification and evidence ownership

The first complete implementation passes 2,884 workspace tests with six existing skips,
29 doctests, strict all-target/all-features workspace Clippy and formatting. The refined
Operation implementation separately passes all 229 Operation tests, strict Clippy and fmt.
The new tests cover byte-denied spans without copying, shared weighted control credit and
a 263-byte UTF-8 value whose four-byte character crosses the 256-byte boundary. Existing
checked-name semantic/error-prefix expectations remain unchanged. A bounded independent
Operation source review of the initial loan implementation finds no correctness defect. The
refinement keeps that loan only for strings and restores the preceding shared one-unit path;
the source review is distinct from executable tests.

On the refined production source, the four affected packages pass 1,779 tests with six existing
skips. Assets passes 145 with one existing skip, Scene passes ten including the independent
format, and the fuzz library passes sixteen; every fuzz binary checks successfully. Extend
the existing factory allowance table with multi-byte exact, excess and incomplete spans;
its targeted run and strict Operation Clippy pass after that test-only extension. Final fmt
and diff checks pass. No unchanged full suite is repeated solely for that table extension.

The first Scene all-features command omits its documented `BAOZI_EXPECT_FORMATS` override;
nine tests pass and the format-set assertion correctly rejects its default OBJ/STL expectation
against the enabled four formats. Rerun with `gltf,obj,ply,stl`, without changing source or any
assertion, and all ten pass. Both command receipts remain in the verification record.

Machine-local artifacts use `bounded-scene-text-copy-20261116` for the first candidate and
`bounded-scene-text-copy-narrow-20261116` for the refinement. They include frozen contracts,
owned source hashes, build manifests, full ordinary reports, verification receipts, initial
source before refinement, static ranges and the valid native trace/exports. At implementation
closure, complete 110-path/RSS/archive authority still belongs to runtime `1beb6119`.
The subsequent [current-source qualification](2026-11-16-bounded-text-qualification.md) completes
those observations for committed runtime `66e680f3`; it retains the remaining timing failures.
The parent U1–U9 goal remains active.
