# First successful Processor Trace: current STL import

Enabling the macOS Processor Trace setting resolves the earlier host prerequisite. One
recording of the unchanged ordinary STL1 memory Import completes normally and passes the
maintained model and precision oracle. Its exported instruction intervals cover the actual
`ImportPlan::read_bytes` call. Initial Assimp and OBJ recordings then stop during launch. A
temporary-artifact control subsequently establishes a successful Baozi/Assimp STL instruction
pair and a valid Baozi OBJ Prepare trace, with unchanged probe/input bytes. The fourth target
produces valid output, but its recorder stalls during finalization and is explicitly stopped.

This is attribution evidence, not a runtime optimization or a replacement for the
[current complete timing/RSS qualification](2026-11-16-root-reassessment.md). The three repeated
over-3x paths remain open. The full parent U1–U9 goal remains active and unachieved.

## Source and execution

Runtime remains `1beb61191ec63201501020ca167d855368c62bfe`; documentation HEAD at collection
is `c9a1fff3db5957c08cadff888e7342d974fb3020`. Use the saved ordinary Baozi probe, SHA-256
`c09423e72110b4f477cc7aae9a0407a99768ec68c1f8794c54cb52c5deb756b0`. The main image UUID
exported by Instruments is `A1E320C3-D927-3322-98A9-B91D2596BAB1`, matching `dwarfdump --uuid`
on that executable. No production source, dependency, release profile, workload, public endpoint
or formal collector ordering changes.

Launch only the owned probe with Xcode 27.2's standard Processor Trace template, its default
on-device decoding, a five-second limit and explicit trace/stdout paths. The original command
selects `stl-repeated-1.stl`, memory Import, Position, preserved normals and the billion-unit work
allowance. No Cargo, tests, other collection or subagent is active during recording. The CLI
returns zero in 7.659 seconds; the target exits zero before the limit. All original observation
facts and source scalar width pass `scripts/run_asset_profile.py::validate_observation`.

## What the successful export contains

The `processor-trace-intervals` table has 324,983 rows for the launched process. Resolve the
export's `id`/`ref` values before reading its numerical columns. The `ImportPlan::read_bytes`
interval starts at 785,123,375 ns, lasts 738,583 ns and contains 2,524 intervals at its depth or
deeper. Summing their **self** columns, without summing nested inclusive costs, gives:

| Exported quantity within the public call | Value |
| --- | ---: |
| User-space instructions | 113,013 |
| Cycles | 118,723 |
| Self durations summed | 738,583 ns |
| Worker endpoint duration | 739,792 ns |
| Trace-gap timestamps inside the interval | 0 |
| `pthread_mutex_lock` intervals | 79 |
| `_platform_memmove` intervals | 79 |

These are the quantities reported by this instrument on one execution. They are not a native
latency distribution, a count of kernel instructions, or a calibrated savings estimate.
Inlining and interval splitting also prevent treating every interval as one semantic operation.
Some shared-cache symbols appear as unrelated AVFCore names; do not attribute those names to
Baozi functionality. The main executable's UUID and named Rust entry points are separately
matched above.

The VM table reports 52 faults starting inside this call: 47 Page Cache Hits and five Zero
Fills. Matching recorded addresses to the executable's actual Mach-O load commands places
45 distinct hit pages wholly in `__TEXT,__text` and two in `__TEXT,__const`. Each page is
16 KiB. The exported fault durations sum to 652,004 ns; the median Page Cache Hit duration is
12,958 ns. Those are **instrumented** fault durations. They must not be subtracted from ordinary
latency or presented as removable library work. Context-switch rows identify a P core for this
capture; they do not establish core placement in the ordinary campaigns.

Selected named subtrees locate executed responsibilities. A subtree's instruction count sums
self-instructions in its recorded time/depth region. The following rows include descendants
and **are not additive**:

| Named subtree | Exported instructions including descendants |
| --- | ---: |
| `try_import_store_plan` | 3,288 |
| `ImportSession::select_format` | 12,205 |
| `ImportSession::parse_selected` | 71,209 |
| `SceneHead::build` | 17,065 |
| `GeometryConstruction::build_attribute_block` | 6,311 |
| `finish_import_scene_tail` | 22,705 |
| `retain_profile` | 9,437 |
| `validate_scene_relations` | 2,554 |
| `DeformationConstruction::build` | 1,352 |

The small relation and empty-deformation counts do not identify either as the dominant
remaining instruction cost. In particular, a long traced self-duration at a function's first
instruction can coincide with a page fault while its exported instruction/cycle count is
small. Choosing another deletion from that duration alone would repeat the earlier attribution
mistake. The profile and completion subtrees still include real storage and ownership work;
their inclusive counts do not make that work redundant.

## Other capability trials and their limits

A bounded control changes only the supported `decodeOnDevice` option to false. The STL worker
again exits zero, passes the original oracle and produces identical non-time JSON. Its traced
endpoint is 109,000 ns, but command-line interval and gap exports have zero rows. This mode
does not provide the desired instruction attribution through the observed CLI exports. Neither
instrumented duration qualifies ordinary performance, and the difference between modes does
not price the corresponding ordinary faults.

The saved Assimp F32 probe retains SHA-256
`f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71`. Its ordinary STL1 smoke
call passes the same oracle. A five-second trace with decoding disabled and a separate
20-second default-decoding trace both reach their recording limits, return CLI exit54 and
produce zero worker stdout. The exported target termination is SIGKILL. No model execution or
Assimp import cost is inferred from those bundles. Extending the limit did not establish this
route; do not extend it again unchanged.

A default five-second trace of Baozi OBJ1 memory Prepare also reaches the limit with no worker
stdout. Its exported 44,876 intervals stop in `dyld` at `__open`, with the thread subsequently
Blocked. No Baozi entry or Prepare region is identified. This failure is in the tracing launch
path, not evidence of an OBJ normal-generation hang. These initial attempts supply no
cross-engine or OBJ instruction ratio.

## Temporary-artifact launch control

The launch failure has a concrete privacy-service observation. Query only TCC message IDs
attributable to the owned failed probes. For the Assimp target PID4056, message167.117 requests
`kTCCServiceSystemPolicyDocumentsFolder` and reaches `AUTHREQ_PROMPTING`. The corresponding
Baozi PID4740 also has a denied AllFiles preflight; that result alone does not establish a
Documents decision for it. Do not infer a new global permission requirement from that preflight.

Copy the two unchanged prebuilt executables and the two generated synthetic inputs to one
owned directory under `/private/tmp`. Match every copied SHA-256; Assimp's only dynamic
dependencies are system libraries. Set the recording working directory, input, trace and stdout
paths there as well. No source rebuild, binary rewrite, privacy-setting change, protected user
data or new dependency is involved. This is a diagnostic location control, not a change to the
original formal collector or its ordinary latency authority. In particular, the
[executable-file identity result](2026-11-16-process-image-transitions.md) still prevents treating
copied-file latency as an ordinary source improvement.

Three recordings complete normally and their exported TOCs confirm target exit0. Each original
model/precision oracle passes, and each identified endpoint has zero exported gap timestamps:

| Temporary-file endpoint | User instructions | Exported cycles | Page Cache Hits | Zero Fills | Traced public region |
| --- | ---: | ---: | ---: | ---: | ---: |
| Assimp STL1 memory Import | 85,353 | 53,468 | 4 | 1 | 53.500 µs |
| Baozi STL1 memory Import | 113,167 | 223,260 | 47 | 5 | 235.208 µs |
| Baozi OBJ1 memory Prepare | 40,168 | 41,013 | 24 | 0 | 256.542 µs |

These are three single traced executions, not ordinary medians. The STL instruction ratio is
1.326x, while the observed first-touch and cycle differences are much larger. That narrows the
next question toward executed footprint and first use; it does not completely assign the
ordinary 4–6x latency difference to any one mechanism. The Baozi import instruction count is
also close to the first original-location capture, while the instrumented duration changes
substantially. Do not turn either traced duration into a source optimization result.

The temporary Baozi OBJ trace identifies the complete `prepare_scene` interval and its selected
edit path. It does not establish an Assimp Prepare instruction denominator. Shared-cache symbol
names differ between exports, so named pthread counts are not used as a cross-recording lock
counter. The source audit below establishes the actual synchronization boundary independently.

Verify main-image names as well. Instruments labels several offsets as Rust's `CharSearcher`,
but matching those exact offsets against the copied probe's own `nm` output identifies
`PrimitiveRef::attributes`, `PrimitiveRef::indices`, `PrimitiveRef::polygon_face_sizes`,
`PrimitiveRef::attribute`, `AttributeRef::from_stored` and `AttributeRef::data`. Do not infer
string parsing or repeated identifier validation from those wrong names. The exact entry offsets
for the three public regions match their own binary symbols: Assimp `Native::import` at
0x2eec, Baozi `prepare_scene` at 0x16780 and Baozi `ImportPlan::read_bytes` at 0x3d71b0. Region
instruction totals do not depend on the misleading leaf names. Nearest-symbol lookup alone
also does not name linker stubs or establish a containing function; it is insufficient for a
whole-profile function attribution without section/range checks.

The fourth target, Assimp OBJ1 Prepare, emits a success JSON observation that passes the model
oracle. Instruments reports target exit but then remains at finalization: the owned recorder
and helper use zero CPU, and the partial bundle and stdout have no modification for over 200
seconds. Send the documented recording-stop SIGINT to the verified owned recorder; after it
remains alive, cancel it with SIGTERM. The CLI finally returns 1. This is an intentional stop of
stalled finalization, not a terminal state inferred from a polling timeout. Its incomplete
bundle supplies no accepted instruction region or final target-exit-status evidence. Do not
repeat that recording unchanged or include it in the three successful traces.

## Decision and evidence

Use the successful current-source STL capture to bound responsibility questions. Audit the
actual repeated storage-lock owners before proposing a batch; preserving real admission,
callbacks, cancellation, first cause and physical lifetimes requires a complete replacement
boundary. The completed source audit finds one local replacement: the successful retained
factory resizes its reservation and then classifies it as output under two consecutive locks
of the same storage owner, with no callback between them. One guard can preserve the original
resize arithmetic and classification arithmetic, their distinct error/latching stages, and
the requirement to unlock before payload destruction or attribution transfer. This does not
justify holding a lock across nested factory preparation, callbacks, scratch lifetimes or
independent last-owner drops. Actual work already borrows the original scalar row without
acquiring this storage mutex per action. The local settlement change is selected separately;
its ordinary benefit remains unknown.

Do not remove central relations, profile ownership or the ledger merely because they appear
in this trace. A source treatment still needs ordinary measurements against the unchanged formal
tasks and must address a real responsibility or representation problem. In particular, this
local synchronization cut is not a prediction that all remaining 3x failures will disappear.

The subsequent [one-guard trial](2026-11-16-factory-settlement.md) passes focused Operation
checks but has zero qualifying gains across two reversed 32-path ordinary comparisons. Its
complete owned source patch is withdrawn and the accepted runtime hashes are restored. The
source audit remains useful evidence of a local duplicate acquisition, not a retained fix or
a demonstrated ordinary bottleneck.

Machine-local evidence under `target/review/format-depth-execution/` uses these prefixes:

- `processor-trace-enabled-20261116`: successful receipt, original worker JSON, TOC, interval,
  VM, context-switch and gap exports, decoded rows, import-region/subtree summaries and
  Mach-O/UUID quality checks.
- `processor-trace-postdecode-20261116`: supported option control, successful oracle,
  non-time equivalence and zero decoded interval rows.
- `processor-trace-assimp-stl1-import-20261116` and
  `processor-trace-assimp-stl1-default-20261116`: failed five-/20-second launch receipts.
- `processor-trace-baozi-obj1-20261116`: failed launch receipt and actual loader/blocking exports.
- `processor-trace-assimp-20261116-ordinary-smoke.json`: valid ordinary model output; one smoke
  call is not a new timing campaign.
- `processor-trace-launch-tcc-20261116.json`: only the specific owned probes' TCC message IDs.
- `processor-trace-temporary-20261116`: artifact-copy receipt, three completed export/region
  summaries, the comparison, fourth output check and explicit finalization-stop record. The
  receipt records the owned temporary trace directory.

All recordings and exports are terminal. Preserve failed and explicitly cancelled attempts as
such. There is no applied runtime change, source rollback, whole-workspace retest or final
performance pass in this diagnostic unit. The separately selected factory settlement owns its
own implementation and verification.
