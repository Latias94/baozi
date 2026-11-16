# Current direct-node source: complete qualification

Runtime `c5d79448a9ed1df7100fd63dfe6cfa1ddcc03574`, normal executable
`2394d0a5e7fe1d95bbe2f4eaf46dd15bf3810f112dfc8658346ca04c1c36d630`,
passes all original model/precision oracles in two full 110-path rounds. The
same three identities remain above 3x in both: OBJ1 Prepare file/memory and
STL1 Import memory. STL1 Pipeline memory additionally exceeds 3x in round one
only. Five same-method whole-child RSS cases pass 3x. New actual packages and
public consumers pass. The parent goal and 1.2x aspiration remain unachieved.

## Original complete timing

Use the original fourteen cases/110 paths, twenty retained fresh children per
engine/path after three excluded warmups, original engine alternation, endpoint
clocks, selected fields/normal policy, billion-unit allowance and F32/F64 oracle.
Keep Rust 1.95 O3/ThinLTO/CGU1/System/unwind and Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Verify exact source/binary hashes
before and after both rounds and RSS. No agents, Cargo/tests, recorders or other
collectors overlap timing. All observations and exact oracles are retained.

The [220-row export](2026-11-16-direct-node-complete.csv) contains every absolute
median, IQR and ratio. Selected medians follow; these are current qualification,
not a source-to-source delta against a different collection time.

| Endpoint | Baozi us R1 / R2 | Assimp us R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare file | 33.6040 / 35.5625 | 4.9590 / 5.3335 | 6.776 / 6.668 |
| OBJ1 Prepare memory | 30.8335 / 35.5205 | 5.2710 / 5.7290 | 5.850 / 6.200 |
| STL1 Import memory | 64.3125 / 70.5000 | 14.7710 / 15.8965 | 4.354 / 4.435 |
| STL1 Pipeline memory | 102.7500 / 107.1045 | 33.9585 / 38.5835 | 3.026 / 2.776 |
| GLB32 Import memory | 299.1670 / 296.7915 | 157.9790 / 160.0210 | 1.894 / 1.855 |
| GLB32 Extract memory | 5.6875 / 5.7085 | 8.4375 / 7.9795 | 0.674 / 0.715 |
| Grid128 Pipeline memory | 10,368.4790 / 10,005.6880 | 8,722.0205 / 8,442.9370 | 1.189 / 1.185 |
| OBJ16384 Import memory | 2,338.0415 / 2,343.2915 | 2,445.3960 / 2,439.2500 | 0.956 / 0.961 |

Round one/two have 4/3 paths above 3x, with three repeating. Above 1.2x there
are 42/43 paths, forty repeating. The separate
[reversed source comparison](2026-11-16-direct-node-identities.md) has zero
qualifying gains/regressions. Do not reclassify this later qualification's lower
nominal medians as a paired improvement, or claim equivalent performance. The
direct-node representation does not repair the principal cold-call difference.

## Whole-child memory

After timing, use the same five-case pipeline/memory method and three fresh
children per engine/case, with Darwin `/usr/bin/time -l` for both. All original
oracles pass. The [five-row export](2026-11-16-direct-node-rss.csv) includes
byte medians and IQRs. These are whole-child peaks, not heap-only or ledger peaks.

| Case | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.9844 | 25.6406 | 0.584 |
| Grid128 | 24.3281 | 36.3125 | 0.670 |
| GLB32 | 4.7344 | 2.9062 | 1.629 |
| PLY F64 neighbors | 3.5938 | 4.2344 | 0.849 |
| STL1024 | 3.7031 | 2.6875 | 1.378 |

All five pass 3x; GLB32 and STL1024 remain above 1.2x. These measurements do not
independently attribute a memory reduction to the direct-node source change.

## Exact source, behavior and actual packages

All 937 qualification inputs match committed c5d79448; the normal executable
matches its build's exact runtime-input hashes. Final runtime passes workspace
2,897/six skips, 29 docs,strict all-target/all-feature Clippy, Assets 145/one skip,
Scene 10 including independent format, fuzz 16/all bins and fmt. The
[implementation report](2026-11-16-direct-node-identities.md) keeps actual
red/green migrations, the real root-control review fix and source scopes. It
also states the deliberate local node identity and base-pose query contract trade.

New offline rehearsal produces ten actual Cargo archives. Member sets and exact
bytes match all 441 expected Rust source members. Twelve feature consumer
configurations build and execute, the independent format/owned-output suite
passes eight, and direct glTF conformance passes eight with its existing
export-only skip. No prior-source package bytes substitute for this result.
No registry upload, package publication, push or PR occurs.

The current original comparisons exercise shared node construction across
existing formats and include actual base-pose derivation inside Extract. The
unchanged product/extension completion evidence continues to apply to unchanged
format producers; current real consumers retain hierarchy, source associations,
all domain targets, detached output, precision and failure/cancellation behavior.
R10/U9 stays open on the three repeated timing identities; no criterion changes.

Local direct-node-identities-20261116 artifacts retain normal build/source
association, raw paired comparisons, two complete rounds and same-method RSS.
Direct-node-identities-final-20261116 artifacts retain committed source freeze,
new package rehearsal, exact archive members and combined qualification receipt.
All collection/package jobs are terminal and all agents are closed.
