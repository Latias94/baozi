# Identify actual first page accesses before sharing detector execution

A current-process protection-fault observation now identifies the first actual access to
each main-image page inside the unchanged ordinary endpoints. This works without the
unavailable debugger launch. It distinguishes executed instructions from data reads and
does not infer execution from neighboring symbol ranges.

It finds four distinct numerical-admission bodies actually entered during successful STL
format detection. A separate narrow measurement then prices all six detector work chunks
at about 3.9 us, including their physical callbacks. That is too small to select another
callback-erasure or numerical-sharing layer as the principal latency repair. No production
change or speedup is retained. The complete goal remains unfinished.

## Validate the observation mechanism first

The earlier native debugger gate times out after 45 seconds. Its process-specific log
ends at `task_for_pid`; no completed launch or instruction trace exists. Terminate the
verified owned orphan debugserver and confirm its target is absent. Do not infer a
particular permissions remedy or repeat that launch blindly.

Instead, validate a separate private ARM64 program containing two independently aligned
16-KiB pages: one executable function and one constant it reads. Temporarily protect only
those pages, capture the signal context, restore their original read/execute protection and
resume the original instruction. Ten fresh children each compute the original result 42
and observe exactly one instruction abort, ESR class `0x20`, and one data abort, class
`0x24`, with the expected addresses and PCs. Restore the original signal handlers.

This is a concrete macOS-host diagnostic, not a portable library facility or a general
signal-handler abstraction. It adds no dependency, target instruction patch, debugger
attachment, production code or release configuration.

## Observe the existing ordinary programs

Keep the qualified runtime `017e95a3` ordinary executable, SHA-256
`c675f75157821ba6b61053938d49e903b880ead0a34e416e8082123f8d728d9f`, and existing
Assimp 6.0.6 F32 executable, SHA-256
`f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71`.
Both are unchanged Rust/C++ release programs with their original complete callers.

Clock traces and disassembly verify every original start/end callsite, including the
parent of Rust Prepare's end clock. Locate the actual `MH_EXECUTE` image, its slide and
read/execute `__TEXT` extent through dyld. The diagnostic library protects that segment
at the original start hook. Each first-access handler records only address, PC, abort
class and signal in fixed lock-free slots, restores the original page protection and
resumes. At the end hook, restore the whole segment and original handlers before printing.
Unexpected faults, writes, excess slots or protection failures reject the observation.

Use three fresh children per engine/case/endpoint, **18 complete calls**. All analytical
and precision checks pass. Their ordered page/PC/class signatures agree exactly within
each series after normalizing external PCs. All non-time public outputs agree. Four
earlier model preflights and four clock-trace calls also pass their complete validators;
they are separate from the eighteen retained observations. No agent, build, test, sampler
or other collector overlaps capture.

| Engine / memory endpoint | Pages first used | Instruction first | Data first |
| --- | ---: | ---: | ---: |
| Baozi STL1 Import | 88 | 80 | 8 |
| Assimp STL1 Import | 18 | 15 | 3 |
| Baozi OBJ1 Import | 106 | 97 | 9 |
| Assimp OBJ1 Import | 20 | 17 | 3 |
| Baozi OBJ1 Prepare | 37 | 33 | 4 |
| Assimp OBJ1 Prepare | 23 | 21 | 2 |

The [six-row export](2026-11-15-executed-page-entries.csv) keeps these counts. Baozi's
STL/OBJ Import series share 75 used pages; STL adds thirteen and OBJ thirty-one.
Assimp's eighteen STL pages are all in its twenty-page OBJ set.

These are **forced first accesses after reprotection**, including previously resident pages
and original clock/caller continuations. They are not natural new mappings, RSS growth,
code bytes executed, instruction counts, per-function costs or ordinary timings. A page
first read as data may execute later without another fault. Instruction-first counts
therefore establish execution on those pages but do not enumerate every executed page.
Do not divide these page counts into an elapsed speedup or confuse them with the earlier
[natural mapping and page-touch study](2026-11-15-ordinary-first-use-cost.md).

Map instruction PCs through the actual section ranges. PCs in `__stubs` identify imported
entries through Mach-O indirect symbols; they must not be assigned to the nearest preceding
Rust abort or Assimp cold symbol. The first such stub is malloc in Baozi and strlen/strcmp
in the two Assimp endpoints. Other PCs identify one actual instruction in a conservative
text-symbol range, not every algorithm sharing that page.

## Follow the four actually entered work bodies

The STL observation enters these original `WorkView<D>::admit_observed_totals` bodies:

| First PC | Symbol suffix | Actual detector caller |
| --- | --- | --- |
| `0x1000a0920` | `7bced68e027b5d17` | glTF detection / prefix work |
| `0x1001a3a88` | `a8d03e4b3322b94d` | OBJ detection |
| `0x10020fa2c` | `de3bb766c82d3395` | PLY prefix detection |
| `0x100254940` | `82c3cd67a6674d45` | STL detection |

The original image also has a fifth body at `0x100300054`, called by common Import/Core
code. Offline callsite inspection connects the first four to their actual detectors and
the fifth to `DetectionScope::check_text_input_conformance` and common construction.
Each has a 356-byte conservative next-symbol span. Normalized scalar operations match;
panic-footer relocations and callsite constants are not asserted byte-identical.
Static callers include additional construction routes that do not all execute in this
singleton import. The first-access observation establishes the narrower four executions.

The source chain is concrete. `DetectionScope` owns an `ImportRootExecution`; its `Numeric`
alias fixes `ImportOperationOwner`, `ImportProgressPhase`, `ImportProgressUnit` and
`ImportDimension` in `crates/baozi-import/src/store/root_execution.rs`. Every format calls
the generic `DetectionScope::with_work<T>` with its own callback. This reaches the same
singleton action kernel. These four instances do not represent four distinct producer
dimension vocabularies or four separate ledger owners. The original real operation is
still unique.

That suggests a possible shared concrete detector host with the typed callback/result left
at the callsite. Such a bridge would need to preserve rejected admission, callback/capture
destruction, successful-prefix recording, final poll, first cause and panic cleanup. It
would introduce dispatch/transport rather than delete a product responsibility. The
cheaper next action is to price the existing complete work regions first.

The bounded sidecar reader did not return findings before being closed. The callsite/type
conclusions above come from the parent's actual source/disassembly inspection; no independent
review receipt is claimed.

## Price the complete detector work regions

Temporarily add one outer span per `with_work` and one nested span around its physical
callback. Keep the original action kernel, detectors, amount limits, polls, failure
selection and actual work/Scene outputs. Store fixed totals and print after selection,
outside the measured work spans. This changes the diagnostic binary and the Import
interval; its wall time is ineligible for ordinary comparison.

Run two rounds reversing STL1/OBJ1 order, with three excluded and twenty retained fresh
children per case/round. All **92 complete imports** pass analytical/precision validation
and match the ordinary program's non-time output. Counts are exactly six chunks for STL1
and twelve for OBJ1 in every child.

Microseconds; medians R1/R2:

| Import detection work | All `with_work` regions | Physical callbacks | Per-child noncallback difference |
| --- | ---: | ---: | ---: |
| STL1, six chunks | 3.9375 / 3.8755 | 0.8125 / 0.8765 | 3.1250 / 3.0220 |
| OBJ1, twelve chunks | 9.1885 / 8.5420 | 3.9165 / 3.7285 | 5.1875 / 4.8140 |

The [four-row export](2026-11-15-executed-detector-work.csv) retains all medians/IQRs and
the perturbed full endpoint. Differences are computed per child before summarizing, not
by subtracting component medians. Timer/bookkeeping and changed layout remain. Noncallback
time contains required admission, control and cleanup as well as observation overhead;
it is not pure redundant work or a counterfactual saving bound. This also excludes selection
storage/ranking and detector code outside `with_work`.

The STL total is too small to select this bridge as the principal repair for its ordinary
roughly 60–70-us difference. The actual execution duplication is now established, but
static code sharing does not supply a latency result. Do not add a dynamic callback layer,
cache, new work protocol or source hint on this evidence.

Remove all temporary spans and their module. All 895 frozen source/manifest inputs match
the qualified source again. Rebuild and reproduce the exact ordinary SHA-256 above.
Current complete 110-path/RSS/archive qualification remains the
[preceding current-source report](2026-11-15-work-equivalence-and-snapshot-export.md).
No extra full campaign follows an exactly restored diagnostic. The four repeated small-model
timing failures and active goal remain open.

Machine-local `ordinary-page-entry-gate-20261115-*` preserves the primitive distinction;
`ordinary-page-entry-20261115-*` preserves original clocks, binaries, events, sections,
symbols and callsites. `executed-detector-work-20261115-*` preserves the owned overlay,
build and ninety-two complete measurements; `executed-detector-restored-20261115-*`
preserves the restoration build. The failed debugger launch remains separately recorded
under `ordinary-instruction-path-20261115-*`.
