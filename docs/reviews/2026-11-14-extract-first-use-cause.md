# Locate first-extraction faults in the unchanged ordinary consumer

The current small-model extraction gap has a confirmed contributor: first access
to two executable-image pages containing the comparison consumer. This finding
does not require another Core table, validation, accounting or format rewrite.
It also does not complete attribution of every remaining microsecond.

The ordinary executable remains SHA-256
`4f8b2a16ace442919304e6f8677dad53e52dc2d98c90a8fb077b00b2f6612f7f`,
qualified at `76cd91b`. No product library changes during these observations.
The [current qualification](2026-11-14-current-qualification.md) and its original
sixteen timing failures remain authoritative until an ordinary source treatment
is measured and accepted.

## Why the first refreshed diagnostic was insufficient

The refreshed six-region and repeated-extraction workers use the current library
inputs. Their 644 fresh-child analytic and precision checks pass. Subsequent
complete owned small outputs take child medians of approximately 0.083–0.125 us;
initial calls are substantially longer. Each repeated call creates and destroys
its own output. Only the immutable Scene is reused.

The ordinary and repeated workers both retain an outlined `extract` function:
7,196 bytes and 102 static branch-and-link sites, including inactive and error
paths. Their connected helper sequence agrees. The proposed explanation that
only the ordinary worker inlines `extract` is contradicted. These static sites
are not dynamic operation counts.

A contemporaneous comparison disables the repeated worker's optional diagnostic
entirely. Across 644 checked fresh children, ordinary small extraction remains
about 2.4–3.1 us while the other caller/link context takes about 1.35–1.85 us.
Neither source-library cost nor a production speedup can be inferred by comparing
the two programs.

A further single-program diagnostic records no small-extraction faults, and
reading its text pages has no repeatable timing effect. Its 276 checks pass.
That negative observation applies to this rebuilt diagnostic. It does not settle
the different ordinary executable.

## Observe the actual ordinary executable

An external native observer interposes `clock_gettime` without rebuilding the
ordinary executable. Existing frame pointers and the main-image slide identify
the actual linked extraction start and end calls. The observer reads `getrusage`
before the start timestamp and before the end timestamp. Trace output follows
the end timestamp. Both treatments use the same injected observer.

The untreated mode performs the normal first extraction. The other mode reads
one byte per readable main-image `__TEXT` page immediately before the original
start timestamp. It does not execute extraction, reuse an output or change any
Scene work. Twenty retained fresh children follow three excluded children for
each treatment/case/round; the second round reverses case order and treatment
order alternates within each case. All 644 analytic and precision checks pass.

Recorded extraction minor-fault medians, round 1 / round 2:

| Existing case | Untreated | Text pages read |
| --- | ---: | ---: |
| OBJ1 | 2 / 2 | 0 / 0 |
| Grid2 | 2 / 2 | 0 / 0 |
| GLB1 | 2 / 2 | 0 / 0 |
| STL1 | 2 / 2 | 0 / 0 |
| PLY triangle1 | 2 / 2 | 0 / 0 |
| F64 PLY neighbors | 2 / 2 | 0 / 0 |
| GLB32 control | 4 / 4 | 2 / 2 |

For orientation only, the observer's OBJ1 intervals change from
2.396/2.6035 us to 1.4585/1.542 us; STL1 changes from 2.3755/2.229 us to
1.3545/1.4165 us. These intervals include observer overhead. They are neither
ordinary endpoint results nor a removable-time estimate, speedup, new Assimp
ratio or authorization to move prewarming outside an endpoint.

The first observer smoke attempt incorrectly assumed dyld image zero was the
main executable. Injection places another image first. The corrected observer
selects `MH_EXECUTE`, verifies the actual start/end callers and emits exactly one
trace. Unmatched smoke traces are retained separately and excluded.

## Locate the pages before choosing a redesign

A second bounded treatment reads only pages belonging to functions actually
connected to extraction. For STL1, each treatment retains five children after
one excluded child. All 54 observations pass the same analytic and precision
oracle. The page size is 16 KiB on this machine; addresses below are unslid and
specific to this exact executable.

| Page treatment | Contents establishing the candidate | Retained fault counts |
| --- | --- | --- |
| None | Original extraction | 2, 2, 2, 2, 2 |
| `0x100010000` | `DrawReader::new` entry at `0x100013f3c` | 1, 1, 1, 1, 1 |
| `0x100018000` | Stream copy and extraction entry | 2, 2, 2, 2, 2 |
| `0x10001c000` | Extraction continuation | 1, 1, 1, 1, 1 |
| `0x10005c000` | Core geometry readers | 2, 2, 2, 2, 2 |
| `0x100060000` | Core world-transform query | 2, 2, 2, 2, 2 |
| Reader entry plus extraction continuation | Both observed contributing pages | 0, 0, 0, 0, 0 |
| All text pages | Positive treatment control | 0, 0, 0, 0, 0 |

This locates a consumer executable-working-set issue. Reading a page may cover
instructions and read-only data; these results do not isolate instruction-cache,
branch-predictor or allocator costs. Nor do they price the Core world table by
subtracting independent medians.

## Implementation experiment: reject the private copy boundary

Keep the optimization at its actual owner. The comparison consumer currently
keeps partially constructed draw fields and their fallible cleanup in the same
function as the completed draw directory and placements. A private
`DrawReader::copy` candidate owns exactly the existing field allocations,
copies and partial cleanup. Field/error/allocation order and original endpoint
clocks remain. There is no inline annotation, page-touching code, model cache,
field omission or public interface.

The candidate passes all 145 existing all-feature assets tests, with one existing
skip, and formatting. Its normal release binary is SHA-256
`876bafde585d0271b47128145467cad6c6871cbc3bc6498636fdf7cf8a7ddea4`.
Two original-method comparisons cover seven cases, file/memory extraction,
twenty retained fresh children after three excluded children per engine/path,
unchanged Assimp controls and reversed source-treatment order. Every maintained
analytic and precision check passes. None of the fourteen paths has a repeated
gain or regression under the existing two-IQR rule.

The compiler retains the same reader/extraction entry addresses and function
symbols; no separate `DrawReader::copy` remains. Moving the source body has not
established a smaller executed working set. The owned source edit is restored;
all 610 accepted release-input hashes match again. No forced inline/layout
annotation or complete matrix/RSS campaign follows this neutral treatment.

This is a format-independent consumer investigation, separate from shared
library numerical work and format-owned parsing. The contributing pages are now
located, but an effective production repair is still open. No product performance
improvement is established by this report.

The subsequent concrete-error experiment changes four pure private field queries
from dynamic boxed errors to their existing `Unsupported` type, with conversion
at the existing callers. Messages, failure order, allocations and output stay the
same. All 145 assets tests, one existing skip, strict all-target/all-feature
Clippy and formatting pass. The reader shrinks from 908 to 872 bytes and extraction
from 7,196 to 7,120 bytes. Two original fourteen-path comparisons still have zero
repeated gains or regressions. This candidate is restored too; all 610 accepted
release-input hashes match before the separate Core follow-up. The
`typed-reader-errors-*` build, source patch, verification and four ordinary
reports retain this separate rejected treatment.
Do not retry private type-only or source-body rearrangements without a new
responsibility that removes actual work.

Machine-local `current-extract-v2-*`, `current-extract-contexts-*`,
`current-extract-first-touch-*`, `current-extract-original-faults-*` and
`current-extract-selected-pages-*` receipts retain input/binary/probe hashes,
linked addresses, raw traces and successful observations. Native observer
sources and compiler commands are retained beside those receipts. No test,
build or other collector overlaps performance collection.
`draw-copy-*` additionally retains the ordinary candidate build, source patch,
test receipt, all four original-method reports and 28-row paired export.
