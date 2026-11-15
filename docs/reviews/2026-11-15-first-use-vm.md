# The first endpoint adds mostly external resident memory

At the unchanged complete endpoint, the first small OBJ Prepare adds exactly **400 KiB
of external resident memory and zero net internal memory** in all forty retained Baozi
children. Assimp adds exactly 16 KiB external and zero net internal in its forty children.
Both engines' subsequent complete calls have zero median net changes and faults. Together
with the [new-thread contrast](2026-11-15-first-thread-state.md), this identifies a substantial
file-backed first-use working-set contribution worth locating before another allocation or
stack rewrite. It does not isolate each instruction page, replace the persistent actual-work
difference, or assign a number of microseconds to one kernel category.

No maintained source, release setting or ordinary performance result changes. Runtime remains
`d7f2322`; its [current complete qualification](2026-11-15-resource-writer-closure.md) still
has the same four repeated small timing breaches. All measurements below belong to a separate
diagnostic executable.

## Current counters, original complete endpoints

A small native helper includes the actual Darwin SDK `mach/task_info.h` and calls
`task_info(mach_task_self(), TASK_VM_INFO, ...)`. Check success and returned size before
reading `resident_size`, `internal`, `external` and `phys_footprint`. Export exactly four
i64 values and status to private Rust FFI; the C++ caller links the same helper object.
No Rust copy of the platform struct, signal/trap, per-page walker, allocation trace or
production FFI dependency is introduced.

Read these counters and the existing `getrusage` immediately outside the original complete
memory Import/Prepare clocks. Keep signed net VM differences, including possible negative
changes. Task-query overhead stays outside wall time but inside the wider CPU interval;
there is no subtraction or direct CPU comparison with the previous driver. The counters
are kernel accounting categories: internal is not a complete heap-allocation total, external
is not a measurement of only this executable's instructions, and footprint is not RSS.
In particular, net internal zero does not mean no heap allocation occurred on existing pages.

Use the same original OBJ1/OBJ1024 Prepare and STL1 Import cases, fields and normal policy.
Every call creates a new complete import/Scene/operation; Prepare follows its own complete
Import outside its timer. Each child makes 38 complete calls: first, four excluded,
32 subsequent and one final checked call. Two rounds reverse case order and alternate engines;
each case/engine/round excludes three fresh children and retains twenty. All **276 children,
10,488 complete calls and 552 first/final analytical/precision checks pass**, with every
non-time summary field agreeing across all calls. No agents, Cargo, samplers or other
collectors overlap. Subsequent summaries first take a median within each child.

All 880 current production/consumer release inputs remain unchanged. Only the owned isolated
consumer endpoint-reader copy changes, and its original bytes are restored in `finally`.
Rust1.95/LLVM22.1.2 uses ordinary O3/ThinLTO/CGU1/System/unwind. Native compilation links the
same Assimp6.0.6 F32 static library and SDK helper. All helper/Rust/C++ builds have zero warnings.
An initial private C++ stream-template matcher fails before source overlay/build; correct
its exact quoted literal and preserve that failed preflight, without collecting observations.
No semantic test campaign is repeated for unchanged production source.

Diagnostic executable SHA-256 values:

- Baozi: `19f7ac547d83f0f07cb9e80fb67247e77a8c86a17e7c52707e9a74579d198e44`.
- Assimp: `d3688c5cd8b9de5619d770a7d546d7a582fe7a0dd0f30fe459dbb8d694e887e8`.

## First complete call

Values below are round one / round two medians. Time is microseconds; VM values are KiB
and represent end minus start. All IQRs, first/subsequent/last CPU, switches, faults and
VM values are in the [432-row export](2026-11-15-first-use-vm.csv).

| Endpoint / engine | Wall us | Minor faults | Resident delta KiB | Internal delta KiB | External delta KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| OBJ1 Prepare, baozi | 34.0000 / 39.3745 | 25.0000 / 25.0000 | 400.0000 / 400.0000 | 0.0000 / 0.0000 | 400.0000 / 400.0000 |
| OBJ1 Prepare, assimp | 4.6665 / 4.8330 | 1.0000 / 1.0000 | 16.0000 / 16.0000 | 0.0000 / 0.0000 | 16.0000 / 16.0000 |
| OBJ1024 Prepare, baozi | 69.8955 / 69.6250 | 25.0000 / 25.0000 | 400.0000 / 400.0000 | 0.0000 / 0.0000 | 400.0000 / 400.0000 |
| OBJ1024 Prepare, assimp | 43.1045 / 41.4790 | 12.0000 / 12.0000 | 192.0000 / 192.0000 | 176.0000 / 176.0000 | 16.0000 / 16.0000 |
| STL1 Import, baozi | 93.7085 / 95.8535 | 56.0000 / 56.0000 | 896.0000 / 896.0000 | 112.0000 / 112.0000 | 784.0000 / 784.0000 |
| STL1 Import, assimp | 17.8545 / 16.9170 | 5.0000 / 5.0000 | 80.0000 / 80.0000 | 32.0000 / 32.0000 | 48.0000 / 48.0000 |

All forty retained Baozi children for each OBJ size have exactly 409,600 external bytes,
zero internal/footprint bytes and 25 minor faults on the first timed Prepare. The corresponding
Assimp children have exactly 16,384 external bytes and one minor fault. The 1,024-face Assimp
case additionally has 176 KiB median internal growth; its kernel counters distinguish actual
larger numerical scratch from its one external page. Byte values divided by the host's
16-KiB page size match these counts in this observation; this arithmetic is not individual
fault tracing or a per-fault cost.

STL1 Baozi has 784 KiB external in all forty retained children, with 96–112 KiB internal
and 55–56 faults. Assimp has 48 KiB external in all forty, with 16–48 KiB internal and
4–6 faults. Resident delta equals internal plus external in each retained first observation,
not merely after adding independently summarized medians. Footprint follows the internal
changes here; it is retained separately in the export.

The first small Baozi Prepare has approximately 13–13.5 us system CPU, then zero VM/fault
medians on subsequent calls. Its subsequent wall remains 2.375–2.385 us versus Assimp
0.531–0.541 us. STL subsequent wall remains 7.677–7.708 us versus 3.761–3.865 us. The
persistent work gap is real, while net new resident memory alone cannot explain the complete
elapsed gap or identify which source responsibility should change.

## Close an unverified allocator-option treatment

The current execution environment explicitly contains `MallocNanoZone=0`. Do not infer this
value retroactively for earlier observations that did not record it. A preceding separate
caller build tests inherited configuration versus removing only that option in fresh children,
with both engines using the same treatment. Before timing, query the allocator zone of an
already owned CLI-root buffer, without allocating a dummy model or a size-class trace.

All four preflight children complete 152 fresh calls and eight maintained first/last analytical
checks, but every observed block has `DefaultMallocZone` under both configurations and engines.
The pre-registered actual-zone difference gate therefore fails. Stop before full collection,
retain the result, and do not try a different flag/value. This does not prove that all model
requests use the same backend or that the environment has no effect. It provides no allocator
cost, source optimization, OS-setting adoption or ordinary release change. Its binaries and
raw preflight remain under `allocator-first-use-20261115-*`.

A small SDK mincore feasibility check separately confirms that `MINCORE_REFERENCED` can
distinguish a touched versus untouched page in a fresh two-page anonymous mapping: flags
128/128 become135/128 after one live store. This is a primitive feasibility result only,
with no application page identity or further collector in this report. It does not revive
the failed signal-based page trap or provide permission to infer instruction-page counts.

A subsequent read-only alias test maps the first two pages of its own executable and
queries the same bits before/after one read. It returns 3/1 before and 3/1 after: the
selected page is already referenced through the live executable. This fails the new-reference
verification gate for that test, without proving the API cannot distinguish any file page.
No application page collector follows this unverified primitive, and no reference/fault
identity is inferred from it. Keep both feasibility results and stop without a page-walker
or signal-tracer retry.

## A bounded linked-sharing read selects no source cut

A separate reader inspects exactly three current function families and six linked bodies,
checking the ordinary `5951a16c` binary and eighteen directly read source inputs. Four fresh
Scene-construction bodies have 15,852–16,408-byte next-symbol spans and repeated geometry
measurement machinery. They share the same Scene head/tail, geometry-limit and capacity
helpers. All four use the same Import owner/progress/dimension vocabulary; the source error
type remains meaningful. These are not four unused-accounting-type specializations.

Only one constructor is selected per target Import. Changed OBJ Prepare executes none of
those fresh-construction bodies inside its clock. Profile measurement and complete relation
validation each have one standalone linked instance in this bounded read. Exact
constructor-to-format address assignment and any uninspected inlined copies remain unknown.
Static cross-format duplication could affect layout, but it identifies no second executed
copy or interchangeable pure kernel to remove from the target interval. The reader selects
zero concrete cuts; no broad executor erasure or source-hint experiment is reopened.
The detailed six-body address inventory stays in the machine-local
`current-linked-sharing-after-vm.md` report.

## What changes next

Give the file-backed execution working set priority over another empty-domain, owner-layout,
stack, temporary-string or generic accounting deletion. Existing source inspection confirms
that Selected edits already close affected profile relations instead of replaying a full
immutable Scene. That old revalidation hypothesis is absent in the current code.

The combined evidence is stronger than the earlier statement that the first call is simply
slow, but still does not identify individual file mappings or their necessary hot bytes.
A bounded direct observation of which current executable pages become referenced would be
more useful than another broad code hint or guessed predicate deletion. It must distinguish
this process's mapping state rather than merely system-wide file-cache residency, and avoid
signal handling, permission changes or a general tracing framework. No implementation,
prewarming route or threshold change is selected by this report.

Machine-local `vm-first-use-20261115-*` retains the SDK helper, exact driver/source hashes,
preflight correction, builds, raw child results and reconciled net counters. Maintained
full110/RSS/package evidence remains bound to the unchanged source and ordinary5951a16c binary.
