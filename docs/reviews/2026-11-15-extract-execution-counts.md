# Equal extraction work has a different execution cost

The [independent descriptor ownership](2026-11-15-field-descriptor-ownership.md) repair has one
repeated ordinary regression: OBJ16384 memory extraction changes from 42.4165/44.2290 to
53.8535/53.0625 us in the two rounds.
The original consumer, inputs, typed fields and selected outputs are unchanged. A new matched
instruction/cycle observation narrows this cost: the two programs execute almost the same
aggregate instruction count while the candidate consumes more cycles. It does not identify a
new descriptor traversal, copying requirement or removable safety check.

Use the existing ordinary binaries, SHA-256 reference
`70b829c227fb24d22c9bbe8b494f9c9c4c7adf18450b1334f2a2584e0081f6be` and candidate
`48117a55ba44229e994faa9d22ee6e08cd11628438bd6cfdf3d0f076686654c5`.
Their clocks and analytical/precision validation remain unchanged. The candidate corresponds
to committed `bb8a3e3f`; no production source, allocator, compiler flag or input changes here.

## Original endpoint observer

Reuse the already qualified native `proc_pid_rusage(RUSAGE_INFO_V4)` instruction/cycle observer
from the [first-use investigation](2026-11-15-ordinary-first-use-cost.md). Its current library
and source hashes match their original build receipt. No new profiler or library dependency is
introduced. It samples the same linked start/end/parent sites used by the preceding extraction
CPU/fault observation. A separate two-child preflight passes every oracle and emits exactly
one instruction/cycle record and one CPU/fault record per completed endpoint.

Two rounds reverse OBJ1/OBJ1024/OBJ16384 order and alternate source order within each child pair.
Each source/case/round excludes three fresh children and retains twenty. All **276 complete
observations** pass the original analytical and precision checks. No agent, build, test or other
sampler overlaps collection. Counters include system and interval-observation work. Eight
adjacent-query calibrations run before the first model clock in each child; no calibration or
observer cost is subtracted. Report wall times belong to this diagnostic, not the ordinary
110-path measurement. There are no text touches, repeated extraction warmups or retained outputs.

The [132-row export](2026-11-15-extract-execution-counts.csv) retains median and IQR for every
wall, instruction, cycle, query-calibration, CPU, fault and context-switch metric.

| OBJ16384 diagnostic | Reference R1/R2 | Candidate R1/R2 |
| --- | ---: | ---: |
| Instructions | 1,290,900.5 / 1,290,894.0 | 1,290,939.0 / 1,290,960.5 |
| Cycles | 174,384.5 / 178,971.5 | 221,128.5 / 219,788.0 |
| Wall, us | 38.8545 / 39.4585 | 51.5830 / 50.6250 |
| User CPU, us | 38 / 39 | 50.5 / 49 |
| System CPU, us | 3 / 4 | 4 / 3.5 |
| Minor faults | 0 / 0 | 0 / 0 |

Major-fault and context-switch medians are zero. Adjacent-query instruction medians are
5,980/5,980 in reference and 5,980/6,005 in candidate; their overhead is retained. The observed
between-program instruction difference is tiny relative to 1.29 million and to the cycle gap;
these process counters are not source-only instruction counts or a local loop-cycle price.

OBJ1024 also has nearly identical instruction medians 93,205.5/93,212→93,269/93,276, with cycles
23,510/23,818→26,399.5/27,620. OBJ1 remains a small fixed endpoint: instruction medians
12,045.5/12,028.5→12,147.5/12,105.5, and wall 2.5415/2.5210→2.3955/2.4165 us. Do not extrapolate
the large-workload cycle observation to all six current small timing failures.

## Concrete linked path

An independent read establishes the selected path from actual fields and guards, rather than
assuming equal output proves equal execution. Both Position and generated Normal are three
Vertex-domain DenseF32 tuples. Each uses the same 49,152 explicit U32 indices, `[0,1,2]` repeated.
The same N=3 specialization gathers these values into separate reserved F64 outputs. Neither
the generic element-read path, sparse lookup nor output-capacity slow path is required here.

Both linked `copy_selected_stream` bodies are 2,296 B. The actual Mach-O sections show that
the 52-byte F32 indexed gathers, including both branch instruction words, are **byte-identical**,
SHA-256 `01a8f36c3bcc063faa74375ebe836b4090804ddb2ec8b2950b806d628f56e6fb`.
The source loads, per-index bounds check, 12-byte source stride, F32→F64 conversions, 24-byte output
stride and backedge do not change. Descriptor/payload/domain/lanes offsets also agree; the
392-byte copy entry through gather exit and the 320-byte `AttributeRef::data` prefix match.
These are bounded path facts, not a whole-program instruction-identity claim.

The gather starts at reference `0x100019304` and candidate `0x100018ffc`. The reference starts
at offsets 4/4 modulo 64/128; candidate starts at 60/124. The 52-byte loop therefore crosses those
address blocks only in the candidate. This is arithmetic location evidence. It does not
establish the relevant hardware fetch/cache boundary or its timing cost. Actual heap bases and
other process execution state are also unseparated. The earlier fixed whole-function ordering
experiment did not measure this extraction endpoint or isolate this concrete loop location.

No layout sweep, padding, forced alignment, warming or compiler-profile treatment is selected.
A custom Mach-O relocator/debugging framework would exceed the narrow question. The specific
execution cause remains unresolved; equal work with a higher cycle cost is the established
result. Preserve the measured descriptor ownership benefit and its explicit extraction tradeoff.

Machine-local `descriptor-extract-instructions-20261115-*` contains calibration, all 276 children,
source/binary/library hashes and summary. `field-descriptor-ownership-20261115-extract-loop-byte-comparison.json`
retains original section addresses and bytes. The bounded linked/input reviews are under
`.git/baozi-review/format-depth-execution/`. Current full 110-path/RSS/package qualification stays
at `bb8a3e3f`; report-only evidence does not require another full build campaign or complete the goal.
