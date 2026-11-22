# Direct Profile writes and shared output admission

The two complete comparisons on `f8d46ad8` each have 108 of 110 paths within
three times the matched Assimp median. Both OBJ single-triangle Prepare paths
remain above the limit. All five whole-process RSS cases pass. The four-format
source and independent format continue to use the same public authoring path.

## Changes

`5b9b77c4` reads a primitive's stored Position directly during base-pose
bounds queries. An instance with one primitive, no morph weights and 16
logical positions now needs 18 work units instead of 19. The query still
reports the first denied logical vertex or the exact numeric failure. This
public bounds query is outside the comparison's timed Extract endpoint.

`e6d53e34` admits Profile resources, source identities and their origin rows
together. Each metadata write produces its descriptor from the actual retained
pool spans. The second descriptor cursor and separate state plan are gone.
Owner ordering, exact source ordinals and cancellation remain bounded. A bad
metadata owner is now discovered during that entry's write. When several
entries contain different errors, the first observed rejection can change.

`f8d46ad8` shares the work and cancellation preflight across output callback
types. The callback still holds its original work loan and records an
unfinished action on unwind. The integrated worker's `__TEXT,__text` is
4,009,308 B, down from 4,232,548 B on `038f1079`.

## Original comparison

The saved worker uses Rust 1.95.0, O3, ThinLTO, one codegen unit, System
allocation and unwind. Its SHA-256 is
`c13eeb402a0de2c4c3607ff66f0ac4a2d29928f4be694f2fdc7e676066dcda3f`.
The F32 and F64 controls use Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Each round retains 20 fresh
children per engine and path after three warmups. All original model and
precision checks pass. Baozi is faster on 72 and 75 paths and within 1.2×
on 81 and 80. Values are median microseconds, round one / round two.

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 24.2290 / 24.3965 | 4.5205 / 5.1665 | 5.360 / 4.722 |
| OBJ1 memory Prepare | 24.9790 / 23.1460 | 4.7915 / 4.3750 | 5.213 / 5.291 |
| STL1 memory Import | 46.7295 / 42.1875 | 16.1875 / 14.7710 | 2.887 / 2.856 |
| STL1 memory Extract | 1.4795 / 1.4580 | 0.5210 / 0.5000 | 2.840 / 2.916 |
| PLY triangle1 file Extract | 1.6040 / 1.6455 | 0.5625 / 0.5830 | 2.852 / 2.822 |
| PLY triangle1 memory Extract | 1.4580 / 1.6250 | 0.5000 / 0.6040 | 2.916 / 2.690 |
| PLY F64 neighbors memory Extract | 1.3750 / 1.4585 | 0.5415 / 0.5420 | 2.539 / 2.691 |
| OBJ Grid128 memory Pipeline | 9,880.0415 / 9,908.5420 | 8,561.2500 / 8,542.5625 | 1.154 / 1.160 |
| GLB32 memory Import | 238.3755 / 239.5000 | 147.1045 / 149.2290 | 1.620 / 1.605 |
| GLB32 memory Extract | 5.6460 / 5.6460 | 6.6250 / 6.5625 | 0.852 / 0.860 |
| OBJ16384 memory Extract | 42.1040 / 41.8750 | 177.3960 / 174.5415 | 0.237 / 0.240 |

[All 220 medians and IQRs](2026-11-22-direct-profile-and-output-admission-lanes.csv)

Darwin `/usr/bin/time -l` measures three fresh memory Pipeline processes per
case and engine. Values are whole-process peak RSS medians in bytes.

| Case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,451,840 | 26,886,144 | 0.463 |
| OBJ Grid128 | 29,048,832 | 38,076,416 | 0.763 |
| GLB32 | 4,800,512 | 3,014,656 | 1.592 |
| PLY F64 neighbors | 3,702,784 | 4,489,216 | 0.825 |
| STL1024 | 3,751,936 | 2,850,816 | 1.316 |

## Isolated comparisons

The direct Profile patch, shared admission patch and a comparison-only root
placement change each use two reversed comparisons against `038f1079`. The
respective subsets cover 28, 36 and 36 paths per round. All original oracles
pass. No repeated difference exceeds both Baozi IQRs and the relevant floor
in either direction. The root placement patch is retired. The Profile and
admission changes remove separate work in the implementation. The full timing
rounds show the new measured ratios, without assigning their change to one
patch.

| Isolated patch and path | Reference Baozi, µs | Trial Baozi, µs | Trial-round Assimp, µs |
| --- | ---: | ---: | ---: |
| Direct Profile · STL1 memory Import | 46.4790 / 43.0000 | 41.7915 / 40.8125 | 14.5420 / 13.7290 |
| Shared admission · STL1 memory Import | 44.8750 / 46.4585 | 42.9375 / 40.8750 | 15.2500 / 14.5625 |
| Shared admission · OBJ1 memory Prepare | 25.6875 / 23.8750 | 24.4165 / 23.9790 | 4.4580 / 4.6665 |
| Root placement · STL1 memory Extract | 1.3545 / 1.5415 | 1.4165 / 1.3540 | 0.3955 / 0.5000 |

## Current native traces

Processor Trace captures the original STL memory Import and OBJ memory
Prepare from the same release worker. The matched Assimp capture uses its
original Prepare endpoint. All three executions pass the model and precision
checks, match the loaded image UUID, and contain no trace gaps in the measured
function ranges. These are diagnostic instructions and page mappings.

| Captured region | Baozi instructions | Assimp instructions | Baozi / Assimp first-mapped main code pages |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 17,935 | 7,794 | 18 / 2 |
| Normal generation subtree | 3,479 | 4,343 | |
| Core edit materialization subtree | 4,452 | | |
| Core retained field writer subtree | 2,794 | | |
| STL1 Import session | 48,154 | | 32 / |

The inclusive subtrees overlap. The OBJ trace locates separate first-use pages
at runtime planning and invocation startup. The field writer also first maps
two pages in its general generated-field and source-projection dispatch. The
preceding Import executes one `reserve_selected_core` instantiation at image
offset `0x2f8ce8`. Prepare executes another at `0x35dcb0`. Its page also contains
action completion and resize. Sharing the type-independent arithmetic can
remove duplicated code. The page remains needed if another first-use call still
touches it. The same-binary residency experiment on an earlier revision measured
the effect of these mappings separately from ordinary timing.
[Residency experiment](2026-11-21-current-first-use-residency.md)

## Source and package verification

The focused Rust 1.95.0 run passes 973 Core and Operation tests with four
existing skips and 39 Import contract tests. Strict Core and Operation library
Clippy, formatting and diff checks pass. The complete all-feature workspace
run passes 3,114 tests with six existing skips, run
`68894b56-989b-40d8-80e2-084c5fcb9c40`. All 31 workspace doctests pass.
Strict workspace Clippy passes across all targets and features. The pinned
Assimp controls pass ten F32 and seven F64 CTest cases. Assets passes 178
tests with one skip and the separate 512-cell scale workflow. Scene passes
ten, glTF conformance passes eight with one export-only skip, and the
renderer passes 52 with 31 native-adapter skips. Both consumer Clippy
suites, 16 fuzz-library tests, all fuzz binary checks, formatting and diff
checks pass. The complete run verifies 966 frozen inputs.

Ten actual archives match 615 Rust members and ten READMEs byte for byte.
Twelve offline consumer configurations build and execute. Independent-format
and glTF conformance tests each pass eight from the archives, with one
existing glTF export-only skip.

Raw measurements, source freezes, archive members and traces are under
`profile-descriptors-and-output-admission-20261122` in
`target/review/format-depth-execution`. The two remaining timing paths keep
U9 open. [Public requirement mapping](2026-11-21-format-depth-acceptance.md#plan-and-acceptance-examples)

## Combined edit-path trial

One isolated build combines direct edit startup, fewer scratch-owner states,
separate generated and source field writers, common dense Position triplet
binding, and shared byte admission arithmetic. Two reversed comparisons
each cover 24 original Prepare and Pipeline paths. Every model and precision
check passes. For each path, the difference stays inside at least one source
IQR in one or both rounds. Values are elapsed medians in microseconds.

| Path | Reference Baozi | Trial Baozi | Trial-round Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 23.6455 / 22.8540 | 28.2085 / 23.9585 | 5.5415 / 4.2705 |
| OBJ1 memory Prepare | 24.5420 / 24.2920 | 28.8125 / 27.7920 | 5.2080 / 5.4375 |
| OBJ1 memory Pipeline | 155.8335 / 158.5210 | 177.0835 / 168.6875 | 859.5830 / 830.1250 |

The trial executable has SHA-256
`e78520fd15991fe4cab2e9ca50fda3f5fd3354a7836fefc88b5f9f657641babc`.
Its native OBJ1 memory Prepare trace observes 17,994 instructions and 20
first-mapped main-image code pages. The reference trace observes 17,935
instructions and 18 pages. Core field retention accounts for 2,846
inclusive instructions in the trial and 2,794 in the reference. The
trial's model, image identity and gap checks pass. The release and native
observations support retiring the combined patch. Source and archive
qualification belongs to `f8d46ad8`.

The `prepare-edit-owners-20261122` artifacts retain the exact patch, release
identity, both paired rounds and native counts.

## Action and storage trials

The first trial reused the output writer's scoped work borrow for selected
geometry actions. The second replaced two fixed-edit ledger vectors with
inline rows and enlarged the shared ledger state. Both used fresh processes,
two reversed rounds and the original endpoint clocks. The subsets cover 24
and 36 paths respectively per round. All model and precision checks pass.
Median elapsed times are in microseconds.

| Trial and path | Reference Baozi | Trial Baozi | Trial-round Assimp |
| --- | ---: | ---: | ---: |
| Scoped actions, OBJ1 file Prepare | 23.9160 / 22.2920 | 25.2080 / 26.5000 | 4.8125 / 5.0840 |
| Scoped actions, OBJ1 memory Prepare | 24.0000 / 25.0420 | 25.6870 / 25.2710 | 4.8330 / 4.8750 |
| Inline rows, OBJ1 memory Prepare | 23.8960 / 23.3125 | 24.1245 / 24.4580 | 5.3335 / 4.8750 |
| Inline rows, OBJ Grid128 file Import | 9,928.1460 / 9,682.0620 | 10,299.1250 / 10,104.1875 | 7,932.8125 / 7,917.3545 |
| Inline rows, OBJ Grid128 memory Import | 9,672.3960 / 9,441.1875 | 9,924.1455 / 9,940.7710 | 7,768.1670 / 7,797.1870 |

Neither trial improves a path beyond both Baozi IQRs and its timing floor
in both rounds. Both Grid128 Import regressions meet that threshold. The
scoped action trial passes 1,168 library tests with six skips, strict
library Clippy and formatting. The inline row trial reaches release build,
formatting and comparison checks. Both worktrees were removed after their
changes matched the archived patches byte for byte. The artifacts use the
`lexical-geometry-actions-20261122` and `inline-edit-roles-20261122` prefixes.

## Cost of the three first-use page groups

An intervention on the unchanged `f8d46ad8` worker reads selected main-image
code pages before the original memory Prepare clock. First-touch stacks from
the Processor Trace assign each of the 18 pages to one group. The observer
verifies the remaining set on every invocation. Each of two reversed rounds
keeps 20 fresh processes per treatment after three warmups, with identical
model and precision output. Timings are diagnostic medians in microseconds.

| Pages read before Prepare | Pages | Elapsed R1 / R2 | System CPU R1 / R2 |
| --- | ---: | ---: | ---: |
| None | 0 | 16.8540 / 14.9790 | 9.5 / 9.0 |
| Generation | 6 | 12.1245 / 13.6670 | 7.0 / 8.5 |
| Field installation | 6 | 12.0625 / 11.8960 | 6.0 / 6.5 |
| Startup and completion | 6 | 13.0415 / 12.1250 | 7.0 / 6.0 |
| All three groups | 18 | 5.5625 / 6.7085 | 1.0 / 1.0 |

The treatment keeps the same arithmetic, allocation and final checks while
changing page residency. The differences are non-additive because pages
can contain functions used by more than one stage. These are instrumented
observations. Ordinary acceptance still uses the unmodified clock and
fresh child process for each sample. Machine records are in the
`profile-descriptors-and-output-admission-20261122-prepare-page-groups.json`
artifact and the sibling `-prepare-clock-mappings` directory.

## Combined shared-header and backing admission

An isolated Operation and Core trial admitted the new shared header in the
same ledger update that transfers an existing vector into final storage.
Owned F32 authoring and generated F32/F64 directions both used the trial.
Numeric qualification preceded the combined byte admission. The vector
allocation and scalar bits were preserved, and no final header was allocated
before byte admission. The field still used the original transaction and
terminal control.

Two reversed 36-path rounds pass the original model and precision checks.
The closed-interval medians below are elapsed microseconds.

| Path | Reference Baozi | Trial Baozi | Trial-round Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 27.3330 / 25.4375 | 27.0205 / 25.2500 | 6.1665 / 5.3125 |
| OBJ1 memory Prepare | 27.4370 / 25.9375 | 27.7920 / 25.2500 | 5.4790 / 4.8535 |
| OBJ Grid128 file Pipeline | 10,334.6670 / 10,077.3960 | 10,848.7295 / 10,425.8540 | 9,089.8125 / 8,738.5835 |

No path shows a repeated gain beyond both IQRs and the practical floor.
The Grid128 file Pipeline regression passes that screen in both rounds.
Retire the trial after the release comparison. The candidate's new unit
assertions were drafted and remained unexecuted. The detached worktree was
removed after confirming its complete diff matched the archived patch.
The `combined-vector-admission-20261122` artifacts retain the source diff,
the release hash and the raw comparison reports.
