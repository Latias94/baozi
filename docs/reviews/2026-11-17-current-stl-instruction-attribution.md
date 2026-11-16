# Current STL Import: executed paths rather than whole-image size

Current fully qualified Baozi `89ff7ea9` executes **99,212 instructions** in one
original STL1 memory Import capture, versus **85,204** for pinned Assimp 6.0.6,
about **1.164x**. During those endpoints, the observed main-executable code faults
cover **42 distinct pages versus three**. The retired geometry-sharing candidate
has a smaller executable text section but executes 100,395 instructions and
faults 46 code pages in its separate diagnostic capture. These observations do
not establish an ordinary latency improvement or a removable time budget.

This updates native evidence to the actual current runtime, rather than carrying
forward counts from `39bda189` or `1beb6119`. It follows the
[ordinary geometry-sharing comparison](2026-11-17-geometry-compilation-owner.md).
No production source change follows from the captures. The parent goal stays
active, and the [current complete qualification](2026-11-16-sparse-selected-qualification.md)
remains the timing/RSS/archive authority.

## Original endpoint and exact identities

Use the already built Rust 1.95.0 normal O3/ThinLTO/CGU1/System/unwind probe, not
the last executable in root target, which belongs to an isolated experiment.
Keep original corpus bytes, memory Import, fields, normal policy, billion-unit
allowance and caller clock. Copy the exact probe bytes without signing or
allocator changes. Launch only our own worker with the established Processor
Trace template, five-second recording limit and bounded finalization. No attach,
all-process capture, source instrumentation, prewarming or compiler change.
All agents, Cargo, tests and other samplers end before each recording.

The current Baozi/Assimp pair and subsequent single retired-candidate recording
all exit zero, pass the original model/precision oracle and export the actual
TOC, processor intervals, VM events and gap schema. Target exits are verified.
There are no gaps inside the endpoints. The previously stalled OBJ Prepare
recording route is not retried. Recorders are terminated normally and none
remain active.

| Diagnostic executable | SHA-256 |
| --- | --- |
| Current Baozi | `defaeee1522a2d946cd1a1f9649fa12a3dff21183f909392152513abf578ce7b` |
| Assimp 6.0.6 | `f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71` |
| Retired static-owner candidate | `0fb17075ace4fd10949bf87272dbae24ea3f9956bd40926802b6fea6ed9b57a8` |

Assimp source stays `a79ff6bbce54d3e01186a918dc6374ed55317426`. Each endpoint
qualifies by the actual own location or ancestor frame inside its verified
function-start range, with image UUID and load address checked. Self columns
are summed once per interval; inclusive subtrees overlap and are not added.
VM fault addresses are distinct, each 16,384 bytes, and intersect the actual
main-image `__TEXT,__text` section.

The same existing traces also expose thread-state, cpu-state and context-switch
tables. Export them without another recording and intersect them with each
verified endpoint. Both current Baozi and Assimp run throughout on **CPU 9
(P Core), Default priority 31**, with no context switch inside either endpoint.
The two table views independently cover each complete interval. Different
P/E-core placement or descheduling therefore does not explain these two native
observations. This does not establish scheduling equivalence across the separate
ordinary timing campaigns, and no affinity, priority or clock is changed.
Machine-local `current-stl-scheduler-20261117-*` retains the actual schemas and
qualified overlaps.

## What executes and faults

| One original diagnostic Import | Current Baozi | Assimp | Retired shared candidate |
| --- | ---: | ---: | ---: |
| Total instructions | 99,212 | 85,204 | 100,395 |
| Exported cycles | 105,866 | 52,436 | 129,686 |
| Instructions in main executable | 63,917 | 12,665 | 64,945 |
| Distinct main code fault pages | 42 | 3 | 46 |
| Main constant fault pages | 3 | 0 | 4 |
| Endpoint trace gaps | 0 | 0 | 0 |

Assimp also faults one main cstring page. Main-executable counts include stubs;
UUID-qualified mapped text is 63,077 Baozi instructions and 11,465 Assimp
instructions. Baozi executes 35,295 instructions outside its main executable;
Assimp executes 72,539. Thus comparing only application text sizes omits a large
and different part of the actual paths. These counts do not prove that library
residency, cycle rates or memory-access costs are otherwise equivalent.

The smaller candidate's one materializer/writer and 428,780-byte whole-text
reduction do not reduce the actually faulted first-use code range in this
observation. Its extra 1,183 instructions and four code fault pages are retained
as observations, without assigning them solely to descriptor dispatch or
inferring statistical confidence from one recording. Different allocator paths
can also follow executable identity; the earlier
[allocator finding](2026-11-16-allocator-code-identity.md) remains relevant.
No identity selection or allocator treatment is attempted.

For current Baozi, disjoint mapped self-instruction groups are Operation 19,985,
Core 17,797, Import 15,991, STL 2,038, other caller/project code 3,940 and other
executable code 3,326; another 840 instructions are in main-image locations
outside mapped text. With the 35,295 external-image instructions, they sum to
99,212 exactly. Inlined work belongs to its containing function, so these groups
are linked-code ownership, not independent source-responsibility costs. In
particular, do not add the materializer's 48,394-instruction subtree to its
12,236-instruction common head or 15,475-instruction tail.

A second read of the same VM export names only backtrace PCs actually inside
each faulted code page, then resolves their real function-start range. The 42
first fault-PC owners are Core fourteen, Import eleven, Operation seven, STL two
and other executable code eight. The latter includes trait wrappers and other
formats' detectors. One page can contain several functions; these are first
fault-PC names, not exclusive page ownership or attributed latency. Operation's
seven include position validation, retained backing, reservation admission,
polling, two factory-host instantiations and a checkpoint. The spread does not
identify one redundant twenty-percent stage that can simply be deleted.

One cheap locating check also prevents a different speculative rewrite: the
observed 1,296 from_utf8 self instructions are 981 across ten FormatId::as_str
intervals and 315 in format detection. They are not repeated canonical-name
TextRange reads in this fresh Import. Retaining validated strings elsewhere may
be a separate design question, but this capture does not select a text-table
migration as a principal latency repair.

## Scope of the conclusion

The evidence supports investigating first-use executed footprint and actual
execution/retention responsibilities. It does not support a language-wide
Rust/C++ speed claim, a parallelism remedy for a single tiny model, or another
whole-image size optimization. Neither instruction counts nor instrumented
cycles/page-fault durations convert directly into ordinary elapsed savings.
This is one successful recording per executable, not timing medians or a
repeated native experiment.

The bounded source follow-up on exclusive failure/execution/action ownership
finds zero complete removable protocols. KnownError can coexist with an empty
cause slot until the real host supplies its semantic code; a locally caught
action panic still needs its unfinished-action fact; identical attempted/completed
counters can describe different pending events; and a prior Ledger terminal
cause can coexist with later detailed cancellation. These are distinct retained
consumer obligations. Three repeated successful-path guard observations are
identified, but they do not retire a protocol or establish an untouched code
page. No runtime implementation is selected. The exact source witness and
counterexamples are retained in machine-local
`current-execution-state-single-owner-20261117.md`; its reviewer is closed.

Machine-local `current-qualified-stl-native-20261117-*`,
`current-stl-native-20261117-comparison.json`,
`current-stl-fault-pc-20261117.json` and
`geometry-static-owner-native-20261117-*` retain launch receipts, actual worker
oracles, UUIDs, schemas, function data and exact counts. The initial unfiltered
UTF8 sample file includes observations outside the endpoint; only the separately
qualified `utf8-endpoint.json` supplies the numbers above. The retired candidate
remains retired. No new complete-110/RSS collection is needed to qualify an
unchanged production source, and no package upload, push or PR occurs.
