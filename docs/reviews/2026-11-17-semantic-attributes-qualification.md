# Qualify the current glTF ownership simplifications

Runtime `b5ab4949` now has current ordinary timing, whole-child RSS and actual
package-consumer evidence. The two original 110-path rounds pass every model
and precision check. Three timing identities remain above 3x in both rounds:
OBJ1 Prepare from file and memory, and STL1 Import from memory.

The two glTF ownership changes simplify real containers and duplicate work.
Their repeated-call diagnostic gains do not establish a stable ordinary
speedup: the matched original 32-path comparisons find zero qualifying gains
and zero qualifying regressions.

## Source and method

Since the previous complete runtime `4cf352e0`, this source includes the actual
text-location owner fix, adjacent glTF checkpoint deletion, flat normalized
geometry and fixed semantic slots with a shared variable declaration tail.
All Baozi-owned contracts remain v1. No old-version adapter is introduced.

Build the normal worker at the same isolated source path with the original
Rust 1.95/O3/ThinLTO/CGU1/System/unwind recipe. Restore only the builder's exact
saved isolated inputs afterward; the production checkout is unchanged.
Pinned Assimp remains 6.0.6, commit
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with the same F32/F64 libraries.

Collect two reversed reference/candidate comparisons on the original 32 memory
paths, two complete original 14-case/110-path rounds, then the unchanged
five-case Darwin whole-child RSS method. Keep original inputs, fields,
normal policies, work allowance, endpoint clocks and semantic/precision
checks. Every timing series retains twenty successful children per engine.
RSS retains three successful children per engine.

No build, test, agent or competing sampler runs during collection. The
subsequent package rehearsal runs after timing and RSS finish.

## Current absolute timings

Microseconds, round one / round two, from the complete ordinary rounds:

| Original endpoint | Baozi | Assimp |
|---|---:|---:|
| OBJ1 Prepare, file | 35.354 / 33.688 | 5.125 / 5.313 |
| OBJ1 Prepare, memory | 33.500 / 33.479 | 5.042 / 5.312 |
| STL1 Import, memory | 68.334 / 64.875 | 15.500 / 15.334 |
| GLB1 Import, memory | 188.000 / 190.104 | 123.459 / 128.188 |
| GLB32 Import, memory | 278.375 / 284.604 | 155.042 / 172.063 |
| Grid128 Pipeline, memory | 10,346.417 / 10,219.001 | 8,571.583 / 8,547.729 |
| OBJ16384 Extract, memory | 43.417 / 42.834 | 185.417 / 185.084 |

The [220-row complete CSV](2026-11-17-semantic-attributes-complete-lanes.csv)
keeps every median, IQR and ratio. Counts above 1.2x are 46/42; counts above
3x are 5/3. The two additional first-round cases above 3x are tiny STL/PLY
extraction endpoints; neither repeats that condition in round two.

The [64-row paired CSV](2026-11-17-semantic-attributes-paired-lanes.csv) keeps
the separate matched comparisons. For example, matched ordinary GLB32 Import
is 308.146 -> 295.271 microseconds in round one and 311.146 -> 311.458 in
round two; neither difference exceeds both corresponding IQRs.
Do not add the separate private repeated-call gains or substitute their
subsequent calls for these original fresh-child results.

## Whole-child memory

MiB, using the original Darwin process-peak method:

| Input | Baozi | Assimp | Ratio |
|---|---:|---:|---:|
| OBJ16384 | 14.922 | 25.641 | 0.582 |
| Grid128 | 24.219 | 36.328 | 0.667 |
| GLB32 | 4.656 | 2.906 | 1.602 |
| PLY F64 neighbors | 3.531 | 4.266 | 0.828 |
| STL1024 | 3.609 | 2.688 | 1.343 |

All five remain below 3x. This is whole-child peak memory, not isolated Scene
storage. The [RSS CSV](2026-11-17-semantic-attributes-rss.csv) retains bytes.

## Behavior, actual packages and identity

The ownership slice passes 541 glTF tests, strict glTF checks, 145 asset tests
with one existing skip, 16 fuzz library tests, all fuzz binary checks,
formatting and diff checks. The independent scoped correctness review reports
zero confirmed findings and matches all twelve changed source hashes.
The earlier text-location runtime independently passed the full workspace,
29 doctests and strict workspace checks; those results retain their earlier
source identity and are not relabeled as new full-workspace runs.

The current offline package rehearsal passes twelve independently extracted
feature-consumer configurations, eight independent-format tests and eight
glTF conformance tests with one existing skip. All ten actual archives match
all **443 Rust members** by set and bytes.

The 1,013 ordinary and 945 verification inputs have 1,069 distinct paths.
Every frozen input matches the accepted Git blob and current checkout.
The local association writer's first roundtrip assertion compared Python
tuple lanes with JSON arrays; validating the already-written JSON receipt
passes without changing its values, source, measurements or packages.

Normal worker SHA-256:
`884510c44934f2ea1c563b2629424f79c5f88e5211f0f6ff55b95d83972b0f52`.
Machine-local `semantic-attributes-final-20261117-*` retains the complete
build, source restoration, observations, collection receipts, package staging,
archive verification and accepted-source association.
No original timing-target completion, push, PR or publication is claimed.
