# Distinguish ordinary first-use page cost from remaining execution work

First access to Baozi's executable image accounts for a substantial part of the small-model
gap. It does not account for the whole gap. Touching the actual new image pages before the
original endpoint changes OBJ1 Prepare from about 30–36 us to 16–19 us and STL1 Import from
about 73–78 us to 43–44 us in the same unchanged executable. This is a diagnostic intervention,
not an adopted optimization: moving first access outside a public clock does not remove work.

Allocator function entries take about 1.1 us for OBJ1 Prepare and 4.8 us for STL1 Import in
a separate observation. Those figures exclude caller-side capacity, attribution and ownership
work. They do not support replacing the allocator as the principal repair. A further SDK
process-counter observation still records more instructions and cycles for Baozi after image
touches. It includes kernel and observer work; it does not count pure Rust instructions.

No production source, dependency, compiler profile or public clock changes. The current source
is `a8f7dbf`; the measured ordinary binary remains the fully qualified `2ab9bbc` runtime.
The intervening runtime change concerns glTF morph-width association, outside both endpoints.
The [complete qualification](2026-11-15-primitive-local-attributes.md) remains the source of
ordinary Assimp ratios, full 110-path results and five RSS comparisons. Its OBJ1 memory Prepare
medians are 38.5620 / 39.3335 us versus Assimp 5.3750 / 5.2710 us; STL1 memory Import is
84.0205 / 85.3750 us versus 14.5835 / 15.9580 us. These failures remain open.

## Preserve the original binaries and clocks

Use the already built complete ordinary programs with the existing corpus, requests, fields,
normal policy, precision checks and analytical output validator. Do not rebuild a shortened
caller. Each fresh child performs one original memory endpoint; Prepare follows its own actual
Import. An injected observer identifies the original start/end callsites, including the Rust
Prepare end caller's parent. Disassembly and separate clock-site probes verify every boundary.

| Program | SHA-256 | File bytes |
| --- | --- | ---: |
| Baozi | `b718316bf288d9ec197ca32c51ee8c62f7cb57f9c199fa02511b68e187226920` | 5,723,200 |
| Assimp 6.0.6 F32 | `f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71` | 1,526,576 |

Locate the main `MH_EXECUTE` image through dyld, rather than assuming image zero. The observer
uses that image's actual slide and `__TEXT` bounds. Both modes inject the same library.
The `text` treatment reads one byte per actual OS page before the original start timestamp;
it does not execute another model operation. End `getrusage` runs before the original end
timestamp, so its overhead remains in the reported wall interval. No subtraction is applied.

Each study reverses case order in round two and alternates treatment order. Per case, engine,
mode and round, three complete children are excluded and twenty retained. All 920 full output
checks pass; all non-time summaries agree within each case/engine. Preflight, six page-mapping
children and the separate SDK counter feasibility gate are additional to that total. Builds,
agents and competing collectors are closed during collection.

The [40-row export](2026-11-15-ordinary-first-use-cost.csv) retains medians, IQRs, CPU/fault
counters and the relevant allocator/process counters. Different observer studies have different
overhead and cannot be subtracted from each other as additive cost components.

## First access to the actual image pages

The lighter whole-image observer produces the following medians. R1/R2 are separate rounds;
times are microseconds. Major faults and both context-switch medians are zero throughout.

| Endpoint / mode | Wall R1 / R2 | Minor faults R1 / R2 | User CPU R1 / R2 | System CPU R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare / none | 32.9585 / 34.5420 | 26 / 26 | 19.5 / 21.0 | 14.5 / 15.0 |
| OBJ1 Prepare / whole text | 17.3540 / 17.5620 | 0 / 0 | 17.0 / 17.5 | 1.0 / 1.0 |
| STL1 Import / none | 75.5205 / 74.6665 | 61 / 61 | 44.5 / 43.5 | 31.0 / 31.0 |
| STL1 Import / whole text | 45.3130 / 43.3955 | 6 / 6 | 39.5 / 39.0 | 5.0 / 5.0 |

Then narrow the treatment to pages demonstrably new to the endpoint. The existing host gate
for SDK `mach_vm_page_query` distinguishes separate task mappings after temporarily enabling
task-local `vm.self_region_footprint`. Save and restore that setting. Query the main image only,
using fixed arrays of at most 1,024 pages, outside the original timestamps.

Three baseline children per case produce identical sets: OBJ1 Prepare adds 26 pages / 416 KiB;
STL1 Import adds 55 pages / 880 KiB. An offline section/symbol review identifies 53 STL pages
in `__text` and two in `__const`; all 26 OBJ pages are in `__text`. The `__TEXT` segment
includes both code and constants, so these are not 55 executed instruction pages.
OS pages are 16,384 bytes. The mapping receipt retains
every address. Touch only those pages in a distinct 184-child observation, and require every
treated endpoint to add zero further main-image pages. All checks pass.

| Endpoint / mode | Wall R1 / R2 | Minor faults R1 / R2 | User CPU R1 / R2 | System CPU R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare / none | 30.0210 / 36.3545 | 26 / 26 | 16.5 / 20.5 | 14.0 / 14.5 |
| OBJ1 Prepare / selected pages | 16.1665 / 19.2085 | 0 / 0 | 15.5 / 19.0 | 1.0 / 1.0 |
| STL1 Import / none | 77.5835 / 72.9370 | 61 / 61 | 46.5 / 44.0 | 30.0 / 31.0 |
| STL1 Import / selected pages | 42.7920 / 43.7290 | 6 / 6 | 38.0 / 38.5 | 5.0 / 5.0 |

Minor faults include mappings outside the main image. The residual six STL faults cannot be
assigned to particular allocations or library pages by this observation. Page overlap with a
function also does not prove that function executed. These interventions establish a real
first-use image contribution, not a uniform price per fault or a removable source percentage.

## Observe actual allocator entry durations

Interpose `malloc`, `calloc`, `realloc` and `free` only while the original endpoint is armed.
Accumulate fixed counters and entry durations; exclude nested entries. Initialize
`mach_absolute_time` before the operation. The host timebase is 125/3 ns per tick.
The two tick reads per measured entry, quantization and interposition can perturb execution;
retain their costs rather than estimating a subtraction.

Every OBJ1 child observes 14 malloc / 11 free entries and 2,088 malloc-requested bytes.
Every STL1 child observes 42 malloc / 18 free entries and 13,287 requested bytes.
Neither case calls calloc or realloc in the observed interval.

| Endpoint / mode | Accumulated allocator entry time R1 / R2, us |
| --- | ---: |
| OBJ1 Prepare / none | 1.1250 / 1.1042 |
| OBJ1 Prepare / whole text | 1.0833 / 1.1875 |
| STL1 Import / none | 4.8333 / 4.8542 |
| STL1 Import / whole text | 4.6042 / 4.8125 |

These durations do not include Rust capacity checks, ledger actions, ownership bookkeeping or
destruction outside the allocator entry. A source cut that removes caller work could still
matter. The observation does not establish such a cut, nor justify another general allocation
or snapshot framework. The [factory-protocol experiment](2026-11-14-actual-factory-actions-experiment.md)
already failed its matched ordinary retention comparison; it is not reopened.

## Check remaining process execution work in both engines

The SDK exposes self-process `RUSAGE_INFO_V4` instruction and cycle counters through
`proc_pid_rusage`. A separate feasibility gate uses three fresh children, each executing two
dynamic volatile loops of one million iterations. Every interval has positive monotonic
counters and about seven million instructions. This verifies availability on this host.

The observer retains eight adjacent-query calibrations per child, with median query counts
about 5,980–6,030 instructions. Both engines use the same observer, their original clocks and
complete output checks. Counts include kernel and interval-observation work. They are not
adjusted by that calibration, and cannot be reported as source-only instruction ratios.
Whole-image touches are used here; selected-page touches belong to the preceding study.

| Endpoint / engine / mode | Instructions R1 / R2 | Cycles R1 / R2 | Wall R1 / R2, us | Minor faults R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 / Baozi / none | 207703 / 207663 | 133658.5 / 142164.5 | 32.0420 / 35.6460 | 26 / 26 |
| OBJ1 / Baozi / text | 54782 / 54710.5 | 102072.5 / 108735 | 24.9995 / 24.5205 | 0 / 0 |
| OBJ1 / Assimp / none | 28834 / 28815 | 25345 / 27154.5 | 6.3750 / 6.2920 | 2 / 2 |
| OBJ1 / Assimp / text | 16281 / 16257 | 14552.5 / 18706 | 3.4165 / 4.2500 | 0 / 0 |
| STL1 / Baozi / none | 534814.5 / 534757.5 | 387301.5 / 362555.5 | 100.8330 / 88.3125 | 61 / 61 |
| STL1 / Baozi / text | 210117.5 / 210206 | 314760.5 / 315707.5 | 74.6040 / 73.8545 | 6 / 6 |
| STL1 / Assimp / none | 131226 / 131216.5 | 87822.5 / 87102 | 21.2500 / 20.5415 | 5 / 5 |
| STL1 / Assimp / text | 106103 / 106067 | 64224.5 / 56240.5 | 16.5415 / 14.8125 | 1 / 1 |

The instruction observer has substantial wall/CPU perturbation, particularly on Baozi STL.
Those values remain visible rather than substituting the lighter observer's clocks. Main-image
touches leave source work and outputs unchanged but change fault/kernel work and execution
state; the lower counts cannot be described as deleted Rust business instructions.

This closes the narrower question: the first-use gap has an image-demand component and a
remaining execution component. It does not select another implementation. Bounded independent
readers now compare actual STL construction and OBJ preparation responsibilities with Assimp,
and map the exact pages to current symbols. Existing layout, PGO, factory, catch-placement and
empty-owner experiments remain closed unless genuinely new source evidence changes the question.

Machine-local receipts under `target/review/format-depth-execution/` retain all raw children,
observers, clock probes, disassembly, mapping and counter gates. Completed studies are
`current-ordinary-page-cause-20261115`, `current-ordinary-selected-page-cause-20261115`,
`current-ordinary-allocator-cost-20261115` and `current-ordinary-instruction-cost-20261115`.
Their observer SHA-256 values, in that order, are
`b7e0739ce2a414ab75942ba2edc3672dad6fecb3c723a5f38cc73e1d75a44a6e`,
`5da0053103831c4681ce8fd48dedc04c7a1b192bc55430ab7ce096a78e8d60ff`,
`c5b6ed931a7ee80b0749677ddf8eddcbe1602b1da9e7fedf917b0ae31f5fcb3f` and
`78782138d61a9bbea0866303f489ca13b73e449703ee384a3b6ef9ed119a50d2`.
The tracked export is checked against all four complete receipts. No source tests are rerun
for these report-only changes. No new complete 110-path, RSS, archive or production speedup
qualification is claimed; the original goal stays active.
