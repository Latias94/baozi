# Refresh OBJ cost attribution after direct Corner sources

Current Grid128 import still spends most sampled CPU in format-owned work. Four new native
observations against `ae3b62d` place 89.27% / 89.86% under the visible OBJ call chain, and
9.96% / 9.50% under a separately classified Core ancestor. This does not support another central
table rewrite as the dominant Grid treatment. It does not make the parser's real obligations
dispensable or establish how much ordinary time can be removed.

The [current complete comparison](2026-11-15-closed-appearance-values.md) records Grid Import
9.862063 / 11.650125 ms versus Assimp 7.356521 / 9.090167 ms, or 1.3406 / 1.2816. Large
Repeated16384 Import is 2.606167 / 2.591438 ms versus 2.586042 / 2.606437 ms. The original
per-path IQRs and differing round conditions remain in its full export. These absolute clocks
are separate from the CPU experiment.

## Actual current diagnostic

The existing complete `ImportPlan::read_bytes`/drop loop is copied without changing its caller
body into a new uniquely named private driver. Each child reads its input, creates an importer
and plan, checks the first Scene's complete snapshot digest, then performs four excluded calls.
It announces readiness and loops complete import/drop for seven seconds, using the same input
bytes and immutable plan. It finally imports and checks the last complete snapshot digest.
That driver is a warmed attribution tool; it does not recreate the ordinary fresh-process
importer/request clock or serve as its throughput replacement.

The uninstrumented production libraries match all 880 current ordinary release input hashes.
The diagnostic uses Rust 1.95.0, O3/ThinLTO/CGU1/System/unwind. Executable SHA-256 is
`59d93bdb1741d38dc1a4e3a4670c9696d9bd51a96a052c3d11e831cfba45e068`, 4,770,048 bytes.
The driver is compiled before any sampling. All agents, ordinary collectors and Cargo are
closed during the four serial captures. Native `sample` observes five seconds at one-millisecond
intervals; case order reverses in round two. All four children/samplers pass, 8,740 complete
loop calls finish, and all eight first/last digest observations agree.

The [four-row export](2026-11-15-current-obj-cost.csv) keeps the actual exclusive leaf percentages.
Each sample tree is reconciled: node self count is its count minus direct-child counts, and
all nonnegative self counts sum to the root total. Named leaves and ancestry columns overlap;
the following columns must not be added together as separate stages.

| Case / round | Samples | Parse leaf | Line cursor | Text qualification | Index resolver | Token append | Visible Core | Visible OBJ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Grid128 / 1 | 3,745 | 22.67% | 9.64% | 5.58% | 7.64% | 4.83% | 9.96% | 89.27% |
| Repeated16384 / 1 | 3,734 | 16.18% | 5.46% | 6.27% | 5.20% | 5.17% | 3.21% | 94.64% |
| Repeated16384 / 2 | 3,758 | 15.38% | 5.96% | 5.72% | 5.56% | 5.88% | 3.27% | 94.81% |
| Grid128 / 2 | 3,746 | 21.97% | 9.05% | 6.97% | 8.09% | 3.92% | 9.50% | 89.86% |

Grid's separate charge, charge_batch and service-admission leaves are 6.11/6.14%, 4.22/4.97%
and 2.80/2.54%. They are actual parser admission/control work, not the ordinary action
completion algorithm that the previous neutral experiment simplified. Their names alone do
not establish duplicated work. Inlining can place numerical/model work under service symbols.

## Bounded source/instruction interpretation

Current Grid resolver PCs still land in genuine signed decimal conversion and its source bounds.
The emitted small-integer loop already has no per-digit overflow check for the proven short
literal length. `resolve_index` converts each slash component exactly once; positive and negative
references use the actual current source lengths. Assimp 6.0.6's direct parser also interprets
digits and resolves source-relative indices, with different saturation/error behavior. No new
numeric parser, index cache or whole interpretation pass is selected from this evidence.

Representative Parse PCs still identify the ASCII token-body backedge. The earlier chunk-slice
and direct-cursor treatments already tested that responsibility without an adoptable gain.
Updating symbol locations does not turn them into a new candidate. A merged Parse leaf contains
multiple source responsibilities; its whole 22% cannot be assigned to one instruction sequence.

The independent sidecar instead examines whether the shared text qualification performs generic
per-byte classification for ordinary ASCII and whether bounded ASCII runs can retain UTF-8,
BOM, NUL/control, line-length, error-coordinate and cancellation obligations with less repeated
branching. Its conclusion must precede implementation; this capture does not price a deletion or
authorize skipping text qualification. The row/record admission, newline-mask and direct-cursor
experiments already on disk are not reopened.

Machine-local `current-obj-cost-20261115-*` receipts retain exact driver and production inputs,
raw stacks, reconciled self counts, symbol-relative instruction excerpts and child output.
No production source is changed by this diagnostic, no first-call cause is established, and
no performance improvement is claimed.
