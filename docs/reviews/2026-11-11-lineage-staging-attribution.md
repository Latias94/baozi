# Lineage staging and read-only endpoint attribution

glTF's final lineage staging repeats some bookkeeping, but the measured local portion does
not justify a new owner directory. The current read-only timings also bound two smaller ideas:
resolving ordered preparation IDs and avoiding repeated draw-coordinate mapping. Neither
explains the small endpoints in general. No runtime code changes in this diagnostic.

The isolated Rust 1.95 release worker is built from `35c1f2b` (production `189b988`) with
ThinLTO and one codegen unit. Twelve diagnostic overlays add spans to actual glTF submission,
Core Profile construction, ordered preparation inspection and copied output. All 1,663 inputs
are hashed before and verified after the build. The first diagnostic compile hit a shadowed
trace variable; the retry changes only that diagnostic variable's name and use.

Nine existing memory lanes rotate through three discarded warmups and 20 retained fresh
processes. All 207 pass the existing analytic semantic and copied-output checks. No build,
test or profiler runs concurrently. Only marker clock and thread-local counters are prewarmed.
The build and raw records are timing ineligible. Observation of imported geometry uses
`DrawReader` outside the import clock; its marker is not an import phase.

## Lineage

Times are inclusive medians (IQR), in microseconds. The source-row, counting, owner, generated
operation and descriptor spans are children of format Profile staging. The selected-source
expansion span is a child of owner staging. Core's three Profile boundaries are separate from
that staging and do not include geometry, nodes or other retained tables.

| Boundary | GLB1 import | GLB8 import | GLB32 import |
| --- | ---: | ---: | ---: |
| Format Profile staging | 11.646 (1.500) | 14.416 (3.271) | 25.750 (1.250) |
| Source identity and leaf rows | 2.021 (0.261) | 2.542 (0.573) | 2.584 (0.480) |
| Count nonprimary resource references | 2.375 (0.187) | 2.667 (0.791) | 4.208 (0.344) |
| Build owner rows and values | 3.749 (0.438) | 6.208 (1.260) | 15.688 (0.677) |
| Expand selected sources within owners | 1.000 (0.219) | 3.063 (0.219) | 10.353 (0.588) |
| Generate operation rows and evidence | 1.583 (0.229) | 1.437 (0.282) | 1.333 (0.312) |
| Final borrowed owner descriptors | 0.834 (0.178) | 0.750 (0.250) | 1.083 (0.176) |
| Core Profile preflight | 9.375 (1.062) | 15.416 (2.166) | 36.292 (1.907) |
| Core Profile retention | 7.312 (1.364) | 8.958 (1.823) | 14.958 (1.812) |
| Core Profile central validation | 5.792 (0.312) | 9.084 (0.354) | 20.000 (1.530) |

GLB32 expands 136 owner ranges. Format staging separately combines source leaf zero,
external resource references and structural source references. The count pass only sizes
nonprimary resources, while owner expansion must still write actual attachments. A shared
primary-resource sentinel in parser scratch is a plausible cleanup, but the observed counting
span and descriptor projection are small. The Core spans include necessary owner coverage,
reference domains, generated ancestry, metadata and retained writes. Their aggregate is not
the cost of an identified duplicate pass. Keep the current source association and do not add
another owner map or replay the earlier association tuning.

## Read-only endpoints

On GLB32 standalone preparation the ordered-ID validation pass is 0.479 µs (IQR 0.145) and
the second lookup plus effect-discovery pass is 0.812 µs (0.166). The entire inspection takes
1.480 µs (0.167). GLB1's single-target inspection also takes 1.480 µs (0.218) with neither
ordered pass. Thus the cost of the duplicate lookup is below the whole second span and does
not explain the fixed small-target cost. This does not justify changing the comparison's
point handling, removing explicit ID error precedence or adding an all-Scene API for the
probe. The earlier whole-Scene feasibility decision remains.

In actual standalone extraction, GLB1 reader binding takes 1.042 µs (0.209), tuple reads
including the copied-field visitor take 0.334 µs (0.125), and world transforms take 0.500 µs
(0.155). The extract body totals 3.396 µs (0.677). STL1 and F64 PLY reader binding take
1.125/0.980 µs and their tuple reads take 0.208/0.250 µs. The position-only tasks have no
repeated selected-field mapping to remove. GLB32 binds 32 readers for 4.500 µs and reads their
tuples for 1.541 µs; its body totals 13.104 µs. The remaining draw allocations, placement
assembly and entry work are still inside the endpoint. The complete tuple span is a loose
ceiling for scalar-loop proposals, and the earlier per-tuple mapping contrast stays closed.

The diagnostic executable SHA-256 is
`a8adf50e65b44a90b23c8b01b5a901fd8797c59b78d3de4ad9e33a3c1e7a5b7c`.
The binary, frozen input hashes, Cargo manifest and every observation are under
`target/review/format-depth-execution/lineage-staging-attribution*`. The adjacent
`collect_lineage_staging.py` uses the maintained corpus validator. The summary records
`timing_eligible: false` and `semantic_successes: 207`.
