# Attribute the accepted line-window runtime before another change

Profile accepted `b7aa582` after its complete qualification and commit. Build
two standalone public callers with Rust 1.95.0, O3, ThinLTO, one codegen unit,
System allocation, unwind and line tables. The first imports and drops Grid128
or one binary-STL triangle; the second imports one OBJ triangle, runs the same
public missing-normal preparation options as the consumer, and drops the
result. Each fresh process runs for seven seconds; sample five seconds at
1 ms after its first successful operation. All six processes and both builds
run serially, with no other Cargo, test, sampler or collector.

Complete exclusive leaves, including small leaves, sum exactly to each root.
These are hot CPU observations, not the ordinary fresh-child latency metric.

| Workload | R1 / R2 completed operations | R1 / R2 sample roots |
| --- | ---: | ---: |
| Grid128 import and drop | 599 / 628 | 3,536 / 3,755 |
| STL1 import and drop | 522,535 / 520,790 | 3,657 / 3,667 |
| OBJ1 import, missing normals and drop | 285,564 / 303,667 | 3,406 / 3,650 |

## Remaining large-OBJ text work

| Exclusive function or group | Round 1 | Round 2 |
| --- | ---: | ---: |
| Inlined `obj::parse` | 18.50% | 18.08% |
| `TextInputLines::next` | 8.51% | 7.88% |
| Line cursor plus safe UTF-8 conversion leaves | 9.42% | 8.90% |
| Text qualification leaves | 5.20% | 5.09% |
| Source SHA256 compression | 6.36% | 6.52% |
| Integer reference resolution | 6.14% | 6.31% |

The line-cursor source bucket at `text_input.rs:528` contains 165 / 167 samples,
with representative offsets `+296,+312,...`. Disassemble the matching
executable: those visible offsets are the boundary loop's byte load and
increment around comparisons with `0x0a` and `0x0d`. The native report elides
other offsets, so do not assign its entire bucket to those two instructions.
This is current evidence for testing standard-library LF search on qualified
profiles that forbid isolated CR, while retaining actual CR grammar for
profiles that allow it. The opportunity is part of the 8% cursor, not the entire
text group. Source identity hashing remains a real public fact.

## Small imports and changed preparation

The STL1 samples attribute 93.27% / 92.66% of leaves to import ancestry and the
remainder to drop/loop work. Within import, copies are 5.25% / 5.41%, allocator
leaves 5.48% / 4.80%, mutex leaves 5.16% / 5.92%, and clock leaves
3.05% / 3.59%. The rest is distributed through session selection, root
execution, polling, retained construction and other actual work. None of
these shares justifies deleting the complete owner, ledger or control path.

In the OBJ1 caller, preparation ancestry occupies 24.49% / 22.05% of the full
import/prepare/drop roots. Within that preparation subset, action entry is
8.51% / 7.83%, action completion 4.08% / 4.84%, copies about 8.5% / 8.2%,
allocator leaves 6.24% / 5.59%, and mutex leaves 5.64% / 6.96%. Remaining
costs include real geometry/attribute preparation, edit construction and
profile retention. These percentages use the preparation subset as denominator;
they are not added to full-root percentages.

The small-STL hot loops complete about 520,000 imports and drops in seven
seconds, whereas the ordinary fresh-child import medians are
115.333 / 114.645 us. Their methods and observation windows differ: a hot
sample cannot explain the absolute first-import latency. The next fixed-cost
diagnosis needs fresh-child coarse stage spans and a direct cold-versus-warm
comparison. Do not claim a source-level 5% hot share accounts for that cold
gap, or move work outside the official clock to make it disappear.

Detailed call stacks, exact summaries and matching line-cursor assembly are
under `target/review/format-depth-execution/post-window-*-cpu-*` and
`post-window-import-cpu-lines-next.asm`. Public-caller receipts bind source,
commands and executable identities. This profile does not replace the complete
110-path or five-RSS qualification of `b7aa582`, and the 1.2-times goal remains
open.
