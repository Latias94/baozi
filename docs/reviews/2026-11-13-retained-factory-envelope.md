# Reject shared retained-factory envelopes after linked and ordinary checks

Two payload-independent helpers achieve real linked sharing, but the complete
candidate has a larger relevant named-code footprint and no stable ordinary
latency gain. Reject the one-file treatment and restore accepted `b7aa582`.
Neither helper nor its inline-control attribute remains in production.

The first-use investigation finds substantial executable text-page sensitivity
and distributed per-domain demand. This treatment differs from the previously
rejected broad concrete executor: it changes only Operation's retained-factory
capacity/admission prelude and actual-backing reconciliation. Private helpers
have the existing owner/progress/dimension generics, without payload `T`, rejection
`R`, preparation/closure types or const-array length. Only those two helpers use
`inline(never)` to test actual sharing. Capacity checks, overflow precedence,
semantic charging, backing reservation, resize and physical shrink still run.
Entry checkpoint, typed header, generic checked writer, prepare/build/panic,
work/frame settlement, sticky rejection, value destruction, physical binding and
ledger attribution remain. No work, progress, public API, datatype, dependency,
backend or cache changes. This removes duplicated machine bodies rather than
claiming to remove their actual arithmetic.

All **256 Operation tests** across six binaries, strict all-target/all-feature
Operation Clippy and formatting pass. No tests are added for this body extraction.
The bounded worker's source reversal restores the exact baseline; parent testing
exercises the actual moved code. Source equivalence is not its performance gate.

Actual disassembly finds four helper addresses: two instances of each method,
with **eight distinct actual callers per helper address**. Address-deduplicated
named factory/helper/wrapper/closure spans grow **159,244→173,028 bytes**, a13,784
byte increase. These spans include alignment and are not exact removable bytes
or a whole-executable text metric. The linked result establishes shared entry
bodies, but not smaller total caller code. Sharing can change optimization and
calling costs; this experiment does not isolate each cause of the growth.

Normal builds retain the established absolute source path, Rust1.95.0, O3,
ThinLTO, one codegen unit, System allocation and unwind. Compare with the accepted
line-window binary over two55fixed and two8dependency memory rounds. Each lane
retains20freshchildren after three excluded warmups; round two reverses order.
All original input/output/precision checks pass. Build, tests, static gate and
normal collectors run serially. Stable differences must exceed both endpoint
IQRs in both rounds.

Selected medians in microseconds; delta is candidate minus reference and Assimp
6.0.6 is independently measured in that candidate round:

| Endpoint | Round | Before | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| STL1 import | 1 | 102.271 | 88.188 | -14.084 | 13.687 | 6.443 |
| STL1 import | 2 | 105.167 | 104.166 | -1.000 | 15.250 | 6.831 |
| GLB32 import | 1 | 448.812 | 399.062 | -49.750 | 141.083 | 2.829 |
| GLB32 import | 2 | 477.625 | 455.750 | -21.875 | 157.292 | 2.897 |
| Grid128 import | 1 | 11,894.209 | 11,707.916 | -186.292 | 7,382.062 | 1.586 |
| Grid128 import | 2 | 11,991.709 | 11,909.646 | -82.063 | 7,527.395 | 1.582 |
| OBJ1 changed prepare | 1 | 55.022 | 54.541 | -0.480 | 5.104 | 10.685 |
| OBJ1 changed prepare | 2 | 56.666 | 53.750 | -2.917 | 4.292 | 12.525 |

There are **zero stable gains and zero stable regressions** in both suites.
Several medians decrease, but do not separate from both endpoint distributions
twice. Do not retain the helper boundary merely because actual sharing exists,
or describe its code-size increase as a speedup. No further inline/layout sweep
is authorized by this result; it is a complete negative treatment.

The [126 paired rows](2026-11-13-retained-factory-envelope-lanes.csv) retain every
absolute value, delta, IQR and Assimp ratio. `retained-factory-envelope-*` artifacts
under `target/review/format-depth-execution/` retain the source freeze, one-file
patch, normal binary/build identity, exact call targets, static groups, test/lint
logs, observations and restoration. Executable SHA-256 is
`51b7267adafc60dd553cd904656c44d5b88a2f9e7d96bb56e98395eb9c635219`.
The owned file matches its treatment/baseline hashes before exact restoration.
No full110/RSS campaign runs on rejected source. Accepted runtime and the open
1.2-times goal remain unchanged. Next test bounded contiguous finite writes with
truthful reduced action admission, preserving the complete source preflight and
all semantic/error/control duties.
