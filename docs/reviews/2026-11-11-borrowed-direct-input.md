# Borrow direct input through synchronous import

KTD29 removes the second primary allocation from `ImportPlan::read_bytes`. The private session
borrows the caller's immutable slice through detection, parsing and complete input hashing.
On the supplemental 12 MiB GLB, memory import improves by 0.689 / 0.765 ms in two ordinary
same-path comparisons. Whole-child peak RSS falls by 12,648,448 bytes. Repeated OBJ16,384
instead gains about 2.7 MB of allocator-resident space despite lower requested peak storage;
the native heap attribution below retains that tradeoff. The full timing target remains open:
41 of the unchanged 110 lanes exceed 3x in both final rounds.

## Ownership and budget behavior

The private primary view distinguishes a borrowed caller slice from an acquired, accounted file
buffer. A shared Rust borrow supplies validity and immutability until the synchronous call returns.
Detection and parsing use that same backing address. Reports, canonical Scene values and retained
image bytes own their output and carry no input lifetime.

Direct input still admits PrimaryBytes and TotalAssetBytes before inspecting input. It records
their complete attempted/consumed counts, creates fresh session authority, binds the resource
graph, hashes the full input and reports the real acquisition boundary. It creates no physical
open or primary live-capacity reservation. File IO retains its owned snapshot and real physical
reservation. Dependency ownership, parser work, output allocation and final control stay on their
existing paths. Operation terminal precedence is unchanged.

This deliberately changes the unpublished physical-budget contract: `max_live_bytes` limits actual
Baozi-owned allocation, so a caller slice larger than that cap can reach a parser if its logical
byte limits and actual session allocations fit. The primary and total logical caps still reject
before graph, detector or parser work. A bounded parser's detailed rejection remains terminal,
with no publication and no retained live storage. ADRs 0020, 0029 and 0046 describe this replacement.

## Ordinary same-path comparison

Reference and candidate use the same absolute source directory, Rust 1.95, ThinLTO, one codegen
unit and the System allocator. The reference is `432992d` (production `e5660d1`); candidate base
is `50df21d`. Frozen source hashes and actual Cargo artifact paths bind both binaries. Seven
source inputs differ: the two Import files and five documentation files. Only the Import changes
affect production code. No clock, consumer workload or compiler profile changes.

Two rounds each cover 56 affected regular lanes and eight supplemental lanes, with three
discarded warmups and 20 alternating Baozi/Assimp pairs per lane. Round two reverses campaign
order. Every retained child passes the maintained analytic semantic and copied-output checks.
No Cargo, tests, profiler or other measurement runs concurrently.

Times are median milliseconds, with IQR in parentheses, for the supplemental 12 MiB GLB.
The default scene selects the original small geometry; the same BIN also holds an unselected
scene. This case does not replace any regular acceptance lane.

| Endpoint | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| Memory import | 6.038 (0.282) | 5.349 (0.093) | 6.099 (0.100) | 5.335 (0.059) |
| Memory pipeline | 6.201 (0.210) | 5.421 (0.055) | 6.223 (0.175) | 5.396 (0.116) |
| File import | 7.274 (0.122) | 7.245 (0.115) | 7.277 (0.218) | 7.414 (0.195) |
| File pipeline | 7.341 (0.206) | 7.308 (0.105) | 7.344 (0.127) | 7.387 (0.203) |

Both memory decreases exceed both endpoint IQRs in both rounds. Neither file lane changes
repeatably, as expected from its unchanged ownership. The smaller supplemental case and the
56 regular lanes show no repeated gain or regression beyond both endpoint IQRs. Small-input
speedup is not established.

Separate Darwin `/usr/bin/time -l` memory-pipeline observations use three retained pairs per
case. All semantics pass; these observations are ineligible for timing.

| Supplemental case | Reference median bytes | Candidate median bytes |
| --- | ---: | ---: |
| 768 KiB BIN | 7,880,704 | 7,045,120 |
| 12 MiB BIN | 31,473,664 | 18,825,216 |

The large drop matches the removed duplicate input buffer. This is whole-process RSS, not a
heap-stage attribution or the operation's logical/live-byte ledger.

## Integrated checkpoint

The accepted production source is `ae389ea`.

Rust 1.95 integrated nextest passes 3,679 tests with six existing skips, and all 78 doctests
pass. Strict all-target/all-feature workspace Clippy and fmt pass. Clippy first identified a
redundant named input lifetime; its elision changed the release binary hash, so both ordinary
comparisons and the final matrix were rerun on the final binary. The focused Import suite passes
all 476 tests again after that cleanup. Independent correctness review reports no findings or
testing gaps. The tests cover shared pointer identity, complete retained manifest after input
drop, both logical byte limits, physical-budget behavior and detailed parser rejection. Existing
real Validate cancellation and terminal semantic-rejection precedence tests also pass.

The asset consumer passes 142 tests with its existing skip; the scene consumer passes nine with
the explicit all-format expectation. Offline packaging passes ten archives, 12 consumer
configurations and eight independent format tests. Both changed Import source files in the actual
archive match the final measured source hashes.

The complete 14-case matrix passes semantics in both final rounds, with 43 / 41 timing breaches.
The 41 repeated identities comprise eight import, 18 prepare, ten extract and five pipeline
lanes. One-face OBJ memory extraction is no longer above 3x in both rounds, but the affected
A/B does not establish a repeatable gain there. The
[full lane export](2026-11-11-borrowed-direct-input-lanes.csv) retains both engines' medians and IQRs.

All five prescribed same-method Darwin whole-child memory checks pass:

| Case | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated 16,384 | 18,595,840 | 26,836,992 | 0.693 |
| OBJ grid128 | 29,933,568 | 38,027,264 | 0.787 |
| GLB32 | 6,701,056 | 2,932,736 | 2.285 |
| F64-neighbor PLY | 5,079,040 | 4,407,296 | 1.152 |
| STL repeated 1,024 | 5,324,800 | 2,752,512 | 1.935 |

## Regular RSS increase and native heap attribution

A contemporaneous same-path reference RSS capture identifies one increase that the absolute
3x gate alone would miss. The ordinary three-pair OBJ16,384 peak medians are 15,925,248 bytes
for reference and 18,595,840 for candidate, a 2,670,592-byte increase. Grid128 instead drops
from 31,670,272 to 29,933,568 bytes; GLB32 is 49,152 bytes lower, and the selected PLY/STL
medians are equal. The OBJ increase is retained as an observed tradeoff.

A separate same-path diagnostic counts Rust allocation requests while forwarding every operation
to `System`, including its native `realloc`. It neither uses the logical ledger as heap evidence
nor changes realloc into allocate-copy-free. Three fresh processes per source all pass the real
pipeline semantics. Each reference requests 454 allocations and 19,916,817 total bytes; candidate
requests 453 and 19,654,673. Requested simultaneously live peak is 8,239,657 versus 7,977,513
bytes, and both end at 2,364,615. The removed accounted input capacity is exactly 262,144 bytes.
These counters exclude allocator metadata, foreign allocations and transient storage inside a
native realloc; they are not RSS or eligible latency measurements.

Native `heap` and `vmmap` also inspect the **original frozen ordinary executables**. A prefilled
stdout pipe blocks each at its final response after the actual Scene/report drop, without
patching the worker or prewarming import. The response is then drained and passes the original
semantic validator. Both have 117 default-zone live allocations totaling 2,373,248 bytes, with
identical size distributions. Yet that zone has 5,984 versus 8,624 KiB resident/dirty storage;
`vmmap` classifies 3,666 versus 6,306 KiB as fragmentation. Its virtual capacity is equal.
The excess is unoccupied resident space in malloc's small regions, not a larger live output.
The held native footprint is 10.8 versus 13.4 MiB; this snapshot is separate from `/usr/bin/time`
peak RSS and must not replace its values.

This locates an allocator occupancy/reuse effect after the allocation sequence changes, rather
than a canonical-data or requested-capacity increase. It does not isolate the exact allocator
placement decision. All prescribed RSS ratios still pass; the large-GLB time/storage gains,
lower requested peak and smaller grid128 RSS justify retention with the explicit repeated-OBJ
resident-memory cost. No allocator tuning, fake input allocation or accounting exemption is added.
Diagnostic sources, both binary manifests, six request observations, native snapshots and exact
owned-source cleanup are under `target/review/format-depth-execution/direct-input-heap-*`.

The reference binary SHA-256 is
`1793ff7bde0c4d564295b873c87c10dd4f29ffbde5a378f8c19998a9639e0d3e`;
candidate is `b5c358b19aea1163bc46493ad78617e098620e2dc2329924ff6b4e86f3920e3d`.
Exact source snapshots, patch, hashes, build manifests, ordinary pairs, RSS and qualification
receipts remain under `target/review/format-depth-execution/direct-bytes-borrowed-final-source-*`.
Earlier pre-cleanup results remain separate and do not qualify the final source.
U9 and the active goal remain incomplete on timing.
