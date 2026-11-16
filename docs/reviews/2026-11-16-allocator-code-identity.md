# Same machine code, different executable identities: allocator cost

A bounded same-code control establishes that executable identity alone can change
this host's original GLB32 memory Extract cost. Four temporary copies differ only
inside the embedded code-signature region. They use one fixed launch path/inode;
all machine-code/data sections and virtual addresses are identical. Two reversed
rounds retain an identical 2.562 us range between their medians, exceeding the
compared identities' individual IQRs. Every original model/precision oracle passes.
This is diagnostic evidence, not a production speedup or a replacement for current
source qualification. No fastest temporary identity is selected for the library.

## Question and bounded control

The [selection-row experiment](2026-11-16-selection-row-storage.md) was withdrawn
at its recorded gate after an unchanged-source GLB32 Extract increase of 1.625/
1.688 us. Its actual paired native observations had exactly 30,847 main-image
instructions in each program. All additional 6,125 instructions belonged to the
same system allocator image. There were zero code Page Cache Hits and one/three
non-code Zero Fills. This narrower attribution motivated a concrete host question:
can two executables with identical program instructions nevertheless enter different
allocator paths and retain a comparable ordinary cost difference?

Read the actual host `libsystem_malloc.dylib` UUID
`22C6E10E-C6CC-3475-BDE0-270D72950E6A`. Resolve observed relative addresses using
`dladdr` on this session's own UUID-matched loaded library, then inspect that
library's actual `dyld_info` function starts and disassembly. This accesses no
other process and requires no new privilege or system setting. The formerly
unresolved top location is exactly `mfm_alloc` at its function entry; its self
instruction totals were 6,672/11,169. `__mfm_free_block` was 1,700/2,950 and
`__mfm_block_set_sizes` was 1,080/1,944. Other differences include actual xzone
chunk allocation. These function totals belong to the previous accepted native
pair; they are not new measurements of the four identities below.

Use the accepted `33bbe7f1` executable as the only program input. Copy it into four
owned temporary files and use ordinary local `codesign --sign - --identifier`
with four equal-length diagnostic identifiers. Verify all four `__TEXT` sections
and their addresses against the accepted program. Then verify **every byte outside
the embedded signature** is identical across all four copies, and their Mach-O
UUID is the same. Every copy has a different ad-hoc CodeDirectory hash. Re-signing
changes signature representation/size relative to the linker's original signature;
the controlled comparison is between these four otherwise identical signed files.
The original saved executable is never modified.

Before collecting, record four identities, orders 0/1/2/3 and 3/2/1/0, one original
GLB32 Extract memory lane, twenty retained fresh children after three excluded
warmups, and the rule: each round's cross-identity median range must exceed 1 us
and both compared IQRs. Finish all eight reports; do not stop at a favorable
identity. Between reports copy the next complete signed image into the **same**
working file, retaining its inode and path. Never modify it while a child runs.
Use the unchanged collector, argument/field/normal/work policy, F32/F64 Assimp
6.0.6 controls and original semantic validators. No allocator environment,
production source, compiler/profile, timers or model bytes change. All agents,
builds, tests and recorders are ended before ordinary collection.

## Actual ordinary diagnostic values

| Temporary identity | Baozi us R1 / R2 | Baozi IQR us R1 / R2 | Assimp us R1 / R2 |
| --- | ---: | ---: | ---: |
| 0 | 6.6455 / 6.5835 | 0.3957 / 0.9685 | 8.1665 / 7.9585 |
| 1 | 6.6665 / 6.6040 | 0.8013 / 0.7392 | 7.7295 / 7.5835 |
| 2 | 4.1045 / 4.0420 | 1.8020 / 1.7915 | 7.7710 / 7.9375 |
| 3 | 5.8750 / 6.3540 | 1.1047 / 1.0310 | 7.9170 / 8.0000 |

The [eight-row export](2026-11-16-allocator-code-identity.csv) retains each median,
IQR and signed executable/CDHash. Identity 1 is the largest and identity 2 the
smallest in both rounds; their differences are exactly 2.5620/2.5620 us. Their
IQRs are 0.80125/0.73925 us and 1.80200/1.79150 us respectively. The criterion
passes. These are distinct same-code process identities, not eight independent
source builds. The broad identity-2 distribution remains retained. One boot/host
and a finite identity sample do not establish a universal effect size.

This control refutes assigning the entire earlier 1.6 us Extract increase to
additional Core checks or slower application copy instructions. It does not prove
that the two prior treatments have equivalent performance, alter their recorded
withdrawal, establish all three primary small-entry causes, or license a favorable
signing identity as a benchmark result. Repetition within one image can reproduce
its particular allocator grouping; its IQR is not uncertainty over other executable
identities.

## Concrete host mechanism and its limits

The [official Apple malloc source](https://github.com/apple-oss-distributions/libmalloc/blob/main/src/malloc.c)
passes `malloc_callsite_fallback_type_id()` to version-16 zones. Its
[internal definition](https://github.com/apple-oss-distributions/libmalloc/blob/main/src/malloc_type_internal.h)
uses the return address shifted right by two as a fallback type hash. The actual
host assembly confirms this route: the fast `__malloc_zone_malloc` takes stripped
`x30`, extracts bits 2–33 and tail-calls the zone's typed entry. The local Rust
1.95 System allocator source uses `libc::malloc` for ordinary matching layouts.
No claim about an uninspected Rust 1.100 allocator implementation is made.

Apple's [xzone implementation](https://github.com/apple-oss-distributions/libmalloc/blob/main/src/xzone_malloc/xzone_malloc.c)
documents a second dependency: pointer buckets mix the type hash with two keys
derived from `executable_boothash`, a salted boot-session UUID/main-executable CDHash.
It deliberately stabilizes a given process identity during one boot and spreads
different identities/type hashes across buckets. The actual host `_xzm_malloc_pac`
assembly reads two zone keys, mixes them with the supplied hash and selects a bucket
before allocating. Its observed branch can call `mfm_alloc`; other branches enter
xzone tiny/chunk storage. This is a concrete mechanism compatible with the same-code
identity effect and the earlier allocator-only instruction difference.

The downloaded official `main` source is hashed and retained, but its revision is
not asserted identical to this installed OS. Actual host UUID/disassembly owns the
observed instructions. No allocator key values or actual per-identity bucket indices
were read from the target children; source comments and a matching instruction
sequence alone do not prove those target values. No default allocator flag,
security configuration, global allocator, or collection rule changes.

## Failed native follow-up and exact evidence boundary

Plan a further native pair using identity 0 and identity 2 to locate their allocator
paths. Identity 0 is a near-extreme, 21/20.5 ns below the actual maximum identity 1;
it is not the exact all-four maximum. This selection is for attribution, not for
a new performance claim.

The first Processor Trace recording reaches target exit and then stalls in
finalization. The predeclared 50-second outer wait expires; the existing bounded
SIGINT cleanup ends it five seconds later with recorder exit 1. Worker stdout
contains a success JSON, but no successful recorder/TOC/UUID/gap-qualified region
exists. Count **zero accepted new native captures**, do not use its instrumented
clock as evidence, and do not retry the same stalled recording. Verify no target
or recorder remains. The eight ordinary reports and the older accepted native
pair are unaffected. The exact per-identity allocator branch difference remains
unmeasured.

## Consequence for development

Treat small cross-build differences as observations requiring attribution. This
host supplies a demonstrated executable-identity confound large enough to explain
the magnitude of the recurring Extract regression. Do not choose code layout,
signature identifiers, warmups or allocator flags for a better ratio. Keep original
full-lane results, work boundaries and raw outliers. A proposed deletion can still
be assessed for its real product responsibilities, but static size reduction and
within-image repetition cannot establish its causal latency benefit.

No production source or comparison worker changed. All 936 accepted qualification
inputs and 603 runtime inputs still match `cf5c0ab3`; the
[current full qualification](2026-11-16-postprocess-outcomes-qualification.md)
retains three repeated over-3x identities. The parent goal remains active. This
control changes the next attribution decision, not the goal or acceptance threshold.

Local `allocator-code-identity-20261116-*` records the predeclared control, raw eight
reports, exact signature-only byte verification and result. `allocator-path-symbols-20261116.json`,
`allocator-function-starts-20261116.txt` and `allocator-disassembly-20261116.txt`
retain actual host symbol/assembly evidence. `allocator-source-20261116/` retains
hashed official source and fetch receipts, including API rate-limit/wrong-path
failures and their explicit fallback. `allocator-identity-native-20261116-*` retains
the failed follow-up receipt/closure without promoting it to accepted evidence.
