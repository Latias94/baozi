# Keep generated Scene data independent of accounting labels

The preceding ownership change moves actual generated buffers into canonical
storage, but its `RetainedStoreReservation<O,D>` payload propagates execution
types into geometry replacements, borrowed selection plans, metadata selectors
and space Profile plans. Those data plans do not execute accounting. Reuse the
existing inline `RetainedStorage<T>` attribution instead of making every data
caller know an owner and dimension type.

Scratch capture consumes its actual Vec through the existing reservation's
`bind_storage`, with no new allocation. Generated F32/F64 buffers own that storage
and expose the same readonly views. The actual owning selection storage retains
its typed reservation, while generated data, borrowed geometry plans and Profile
selectors lose O,D. Obsolete fixed-label test aliases and manual Clone/Copy
implementations disappear; fixtures still admit actual new backing per attempt.

Core qualifies the same numerical values, adopts the original owned array Vec,
then safely flattens it. Operation privately consumes its value/attribution pair
and reuses the original one-guard merge arithmetic. Source Arc/Weak data-pointer
identity, position, active/classification and actual capacity checks precede
destination admission and mutation. The exact original Weak keeps that allocation
header alive, preventing pointer reuse. The typed destination still supplies the
original precise Ledger error. Payload precedes attribution during destruction.
There is no Any, downcast, owner registry, second ledger, new execution service,
map framework, numerical bypass, extra work/poll or compatibility tuple route.

The model remains the actual Face/Vertex/Corner representation qualified in
[`76efd2ba`](2026-11-19-generated-face-normals.md). Metadata planning, mappings,
source identities, numerical arithmetic, control, first failure and original Scene
rollback are unchanged. Assimp mesh arrays likewise separate model values from
importing policy types; Baozi retains actual budget and physical cleanup behavior.
The concrete Interface reduction is not evidence of a principal timing cause.
The comparison uses Assimp 6.0.6, commit
`a79ff6bbce54d3e01186a918dc6374ed55317426`: `include/assimp/mesh.h` owns the
actual arrays and their destruction independently of importing policy types.
Its `GenFaceNormalsProcess.cpp` still copies a temporary normal array into the
mesh; that separate Implementation is not a reason to restore Baozi's removed
copy or its retired accounting-label parameters.

## Current verification

The first serial formatting and all-feature Operation/Core/Postprocess library
check pass. All 1,357 tests across 28 binaries pass with six existing skips,
run `7a673289-8aac-41ce-a755-4ec0edbaa6a6`, including actual backing pointers,
numeric domains, cross-dimension-type foreign ledgers and failure cleanup.
A separate bounded source review examines ten named files, including the physical
carrier, writer and producer. It finds no actionable issue; their actual hashes
match after review and the reviewer is closed. The original atomic merge text
matches after substituting only its source carrier. The suggested combined
stale-Weak/foreign-D case remains unexecuted; existing cases separately exercise
foreign dimensions and expired-ledger storage. Static review does not replace
executed qualification or claim broader coverage.
The complete workspace passes all 2,972 tests with six existing skips across
168 binaries, run `64240842-3dbf-4032-90e4-e247e649684c`. All thirty doctests,
strict all-target/all-feature workspace Clippy, Assets 146 tests/one existing
skip, strict Assets Clippy and the ordinary release build pass. Scene passes all
ten tests, including the independent format; fuzz passes sixteen library tests
and checks all binary targets. Assets/Scene/fuzz formatting passes. These checks
use the same 1,071-input freeze.

## Physical storage control

The same public CLI and two 16,384-face Flat inputs compare this Interface cut
against the qualified Face-normal source. Three fresh successful processes per
variant/input retain identical model fields and work. F32 stays at 459,512 bytes
and F64 at 656,151 bytes. These are maxima of independent operation peaks across
the full workflow, not RSS or an isolated Prepare peak. Both sources also pass
the original fixed postprocess bounds, 851,968 bytes and 1,441,792 bytes.

The saved ordinary executable is 5,344,064 bytes versus 5,343,728, a 336-byte
increase; file size alone does not establish executed instruction or latency
cost. The candidate SHA-256 is
`a9464fdf994669ffa46e62cf91eac72dddb1d964abe3948f2bb3225458ed4639`, built
from 603 ordinary inputs with the existing Rust 1.95/O3/ThinLTO/CGU1/System/unwind
configuration.

## Paired ordinary timing

The existing original32-memory protocol runs reference then candidate, followed
by candidate then reference. Each endpoint retains twenty fresh-process samples
after three excluded warmups, using the same pinned Assimp F32/F64 probes and
model/precision checks. Every oracle passes. A stable change requires the same
direction and a median difference larger than both endpoint IQRs in both rounds.
There are zero stable gains and zero stable regressions. For example, OBJ1
Prepare is 27.4995/27.7080 to 25.9580/28.1455 us; STL1 Import is
57.1045/69.5625 to 51.5215/61.7915 us. Those nominal changes do not meet that
criterion. Retain the concrete responsibility simplification with a neutral
performance result; do not describe it as repairing the small-call difference.
The [paired export](2026-11-19-generated-storage-attribution-paired.csv)
keeps all 64 comparisons and IQRs.

## Complete current-source qualification

All 1,071 qualification and 603 ordinary inputs still match the frozen source.
Ten actual package archives match 615 Rust members and ten package READMEs byte
for byte. Twelve offline feature consumers, the independent format's eight
tests and direct glTF conformance's eight tests/one existing ignore pass. The
isolated ordinary build source was restored exactly; production source was not
restored or changed by the build.

Both original14-case/110-path rounds pass every model/precision oracle. Each
round retains twenty fresh-process samples per endpoint after three excluded
warmups; endpoints, corpus, precision, caller, work allowance and Assimp pin are
unchanged. The [complete export](2026-11-19-generated-storage-attribution-complete-lanes.csv)
contains all 220 medians, IQRs and ratios. There are 66/58 faster paths, 76/71
within 1.2x, 34/39 above 1.2x with 34 repeating, and eleven above 3x in each round
with nine repeating. These campaign counts do not establish an isolated gain or
regression over another complete campaign; the paired comparison above remains
the causal control for this cut.

| Memory endpoint | Baozi R1 / R2, us | Assimp R1 / R2, us | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 29.4790 / 27.1040 | 4.8125 / 4.1040 | 6.126 / 6.604 |
| STL1 Import | 52.5420 / 59.6040 | 12.8955 / 13.4795 | 4.074 / 4.422 |
| GLB32 Import | 278.3130 / 262.7920 | 161.0420 / 165.7085 | 1.728 / 1.586 |
| Grid128 Pipeline | 10557.4790 / 10568.3755 | 8537.5205 / 8500.1670 | 1.237 / 1.243 |
| OBJ16384 Extract | 43.2710 / 44.1875 | 174.7500 / 174.9165 | 0.248 / 0.253 |

The nine repeated 3x failures are OBJ1 Prepare file/memory, STL1 memory Import,
GLB1 Extract file/memory, PLY-triangle Extract file/memory, F64 PLY memory Extract
and STL1 memory Extract. All remain in the export, including the small absolute
Extract costs. The original timing goal is not met.

The unchanged whole-child Darwin method retains three fresh processes per
engine/case. All model/precision checks pass and all five RSS ratios are below
3x. This is a separate metric from the operation storage control above.

| Case | Baozi RSS, bytes | Assimp RSS, bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,630,336 | 26,886,144 | 0.581 |
| Grid128 | 25,460,736 | 38,076,416 | 0.669 |
| GLB32 | 4,898,816 | 3,063,808 | 1.599 |
| F64 PLY | 3,768,320 | 4,472,832 | 0.842 |
| STL1024 | 3,866,624 | 2,818,048 | 1.372 |

The [RSS export](2026-11-19-generated-storage-attribution-rss.csv) retains the
exact medians. Retain this fully qualified common ownership simplification;
U9 and the original parent goal remain active. This is neither a parser change
nor an explanation of the remaining first-call latency difference.
