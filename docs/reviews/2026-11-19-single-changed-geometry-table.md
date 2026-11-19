# Prepare changed geometry in one table

The `a667a919` Prepare path retains only changed primitives, then copies their
descriptors from a Postprocess scratch vector into a Core selection vector.
The first vector keeps origin buffers alive while the second vector holds the
replacement descriptors and mappings. Preparation now moves each replacement
into the Core vector as it finishes, including the original leased origin
buffers and generated fields. Core fills the mapping in that row and uses it
through construction and detached evidence. Postprocess still owns the observed
selection count.

The change removes the first vector, its capacity charge and the second
descriptor capture region. Selection growth admits both actual backings while
it moves rows. The existing transaction consumes the selection and checks its
reservation against the receiving invocation. Failed construction and final
cancellation preserve the source Scene. The replacement owners release their
temporary storage before terminal completion.

On the existing 4,095 Points plus one changed Triangle workflow, the operation's
peak live charge fell from **1,020 to 740 bytes**. Peak staging fell from
**740 to 460 bytes**. The reported selection covers 4,096 primitives and
includes one reconstruction and one Face Normal write. The same check reads
the exact original positions and resolves the unchanged siblings in the final
Scene. The quad test verifies that the published Normal uses the original
generated allocation and that the detached remap contains the original origins.

## Ordinary comparison

The reference is `a667a919` with worker SHA-256
`05cf908cdc65425b249578cb38194cc85a51fc956dc6f335e50f571718439981`.
The one-table worker is
`a9ab1a6da39897ffa8e06e8abb7e424823b82edf70e7283f8318e1d8a9769376`.
Both use Rust 1.95.0, the original release settings and the pinned Assimp
6.0.6 F32 and F64 controls. The 32 memory paths each retain twenty fresh
successful children after three warmups. The second round reverses the order
of the two Baozi versions. All model and precision checks pass.

Values are median microseconds. The Assimp columns use the corresponding
candidate campaign.

| Memory path | Reference R1 / R2 | One table R1 / R2 | Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 28.2915 / 28.5000 | 25.7085 / 24.3120 | 4.2295 / 4.3955 |
| OBJ16384 Prepare | 572.7290 / 576.0000 | 585.9165 / 583.8750 | 544.3545 / 538.5000 |
| Grid128 Prepare | 1.8335 / 1.8960 | 1.7290 / 1.6670 | 31.1040 / 31.5415 |
| STL1 Import | 60.9375 / 64.6875 | 53.7290 / 54.7500 | 13.5835 / 13.3755 |
| GLB32 Import | 211.9165 / 266.4580 | 211.6670 / 266.9170 | 138.4375 / 165.4795 |
| F64 PLY Prepare | 0.9370 / 0.8750 | 1.0000 / 1.0415 | 0.4170 / 0.3335 |

Zero gains and zero regressions exceed both versions' IQRs in both rounds.
The 280-byte reduction and removal of the duplicate table justify retaining
the ownership change. The OBJ1 timing remains above the acceptance limit.
Grid128 differences in this pair stay inside the joint dispersion rule.
The previous complete matrix and RSS measurements still describe `a667a919`.

The local evidence prefix is
`target/review/format-depth-execution/single-changed-geometry-table-20261119-`.
It contains the source hashes, build manifest, four raw reports,
`paired-lanes.csv`, and the verification logs.

## Verification

Rust 1.95.0 passed 3,059 workspace nextest cases with six skips, 32 doctests,
strict workspace Clippy, and formatting. The independent Assets suite passed
159 cases with one skip and strict Clippy. The Scene consumer passed ten cases,
including its independent format, and the fuzz library passed 16 cases. All
fuzz binaries checked. The worker and current runtime source share the same
603 input hashes.

An independent review also identified two obligations at the Core integration
entry. Table admission still takes a caller-supplied scratch row and marks the
table as retained immediately. A follow-up moves staging admission to the
execution policy and checks that a live, unsubmitted table prevents completion.
