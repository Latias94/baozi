# Executable-file history conditions current first-call latency

The previous first/second launch association is confounded with the preceding executable.
A new launch-sequence control separates those conditions. Identical-byte binary aliases
then reproduce Baozi's OBJ1 Prepare association with distinct files, including a crossover
at one fixed alias path. Hardlinks to the original file do not reproduce the same large
difference. This implicates executable-file identity in the observed process-history cost;
it does not identify instruction-page residency, cache, scheduling, frequency or a removable
source responsibility.

No runtime source changes. Original complete qualification remains the
[current `1beb6119` result](2026-11-16-root-reassessment.md), including its three identities
above 3x in both rounds. The parent goal is still active and unmet.

## Why launch position was insufficient

The maintained collector alternates AB/BA pairs. Across pairs this is **A B B A A B B A**.
Except the initial start, every first-position comparison child follows the same engine;
every second-position child follows the other engine. The original retained records confirm
this exactly for both current complete rounds and both small memory endpoints: twenty
first/repeat and twenty second/switch observations per endpoint/round, across both engines.
Position does not independently identify core placement or parent scheduling.

Change only the diagnostic sequence to AB, AB, BA, BA, reversing its phase and case order
in round two. First-position children now include both repeats and switches. Each endpoint/
round retains ten first/repeat, ten first/switch and twenty second/switch children per engine,
after four excluded pairs. All workers remain fresh processes executing the original public
endpoint. The [24-row export](2026-11-16-process-transition.csv) preserves dispersion and extrema.

Medians in microseconds, R1 / R2:

| Endpoint and engine | First, same preceding engine | First, other preceding engine | Second, other preceding engine |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, Baozi | 25.3335 / 24.6460 | 36.4790 / 37.3750 | 37.8340 / 37.7085 |
| OBJ1 Prepare, Assimp | 4.2915 / 4.3330 | 5.3540 / 5.0630 | 5.4790 / 5.2505 |
| STL1 Import, Baozi | 74.1460 / 77.0210 | 80.0630 / 96.1875 | 93.7500 / 95.5000 |
| STL1 Import, Assimp | 13.8750 / 16.8540 | 19.7295 / 18.8125 | 17.3335 / 19.0210 |

OBJ's first/switch group follows the slower second/switch group despite being first in its
pair. STL retains considerable dispersion, including a first-round difference between those
two switch groups. This treatment rejects a position-only account; it does not make preceding
engine identity the only source of variation.

## Same bytes through two kinds of aliases

Use the unchanged OBJ1 Prepare endpoint for Baozi and Assimp, comparing each original with:

- a hardlink: different path, same device/inode;
- an independently copied executable: different path and inode, identical complete file bytes.

Verify SHA-256, executable mode and inode relations before each campaign. Original Baozi is
`c09423e72110b4f477cc7aae9a0407a99768ec68c1f8794c54cb52c5deb756b0`; original Assimp F32 is
`f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71`. Keep the same source
files, options, one-billion-unit work allowance, worker arguments after argv0, clocks and
endpoint cleanup. Both aliases still execute their engine's original code and report the same
engine identity. There is no library warming call inside a worker.

Alternate original/alias pair order with four excluded pairs and twenty retained pairs in
each campaign. Reverse engine and alias campaign order in round two. For a distinct copy,
the original image's first/second medians are Baozi **27.5000/37.5205** and
**27.3750/37.1665 us**; for its copy, **26.9585/36.2915** and **27.6670/37.6255 us**.
The original and copied instructions are byte-for-byte identical. Assimp's corresponding
differences are smaller and not consistently separated from dispersion. Hardlink campaigns
do not show the same large directional pattern. The
[32-row export](2026-11-16-process-image-alias.csv) retains every group, including that variation.

This first alias comparison changes path text as well as inode relation. It alone cannot
exclude a path-dependent effect, and inode identity is not an observation of physical
instruction mappings or code-page sharing.

## Fixed-path crossover

Resolve the path-text confound with one further predeclared Baozi control. Keep the exact
same absolute alias path and the original path for all four campaigns. Change only how the
owned alias is created: **hardlink, copy, copy, hardlink**. All file bytes remain identical.
Replace only the experiment's own alias atomically between terminal campaigns, checking its
expected inode and hash first. Each campaign again has four excluded pairs and twenty
retained pairs under the original AB/BA ordering. No process, callback or measurement runs
while an alias is replaced.

The following table uses the original worker's unchanged path/argv in every row. Both retained
groups have ten fresh children; values are microseconds. The complete original/alias groups
and extrema are in the [16-row export](2026-11-16-process-alias-fixed-path.csv).

| Campaign | Alias relation | Original after original: median / IQR | Original after alias: median / IQR | Difference of medians |
| --- | --- | ---: | ---: | ---: |
| 1 | Same inode, hardlink | 30.3960 / 7.3853 | 31.9790 / 9.8968 | +1.5830 |
| 2 | Distinct inode, same bytes | 29.1045 / 2.2608 | 39.2085 / 1.5628 | +10.1040 |
| 3 | Distinct inode, same bytes | 29.6870 / 6.1353 | 39.3125 / 3.7180 | +9.6255 |
| 4 | Same inode, hardlink | 27.6040 / 16.0108 | 28.7085 / 5.8330 | +1.1045 |

The two copy differences exceed both groups' IQRs; the hardlink differences do not. This is
a descriptive practical comparison, not a confidence interval, equivalence test or randomized
estimate. The four campaigns use an explicit crossover order, not random assignment. They
reproduce the file-identity association while controlling worker bytes, alias path and argv.
The predeclared campaign ends here; no subgroup or repeat is added to obtain a preferred result.

## Interpretation and limits

The original collector's order effect involves executable-file history. It can occur without
changing a single Rust instruction, scene duty, validation check, allocation algorithm or
output. Path spelling alone is insufficient to account for the fixed-path result. Ordinary
fresh-child latency therefore includes machine/process-image state, as well as real work.
The observation does not support assigning this difference to additional semantic checks or
the Rust language.

Actual page sharing, natural faults, instruction-cache misses, core placement, frequency,
loader behavior and their interactions remain unobserved. A matching inode does not prove
which pages are shared; distinct inodes do not prove that every physical code page differs.
Both source/image history and temporal drift matter, and large cross-engine gaps remain in
the matched transition groups. A median difference here cannot be subtracted from another
program, added to an older diagnostic, or used as the saving from a future code deletion.

No production warming, hardlink-based deployment workaround, cache flush, QoS override,
benchmark exception, new report state, or collector-order change is retained. Existing raw
command order and binary identities already contain the information needed to reconstruct
transitions. Document their interpretation rather than adding a duplicate predecessor field
to every stored record. Future source treatments should control predecessor images in balanced
blocks as well as retain original pooled qualification.

The useful next native question is the actual current endpoint's execution and image state,
not a new primitive rollback protocol. Processor Trace still has its
[explicit host setting prerequisite](2026-11-16-processor-trace-capability.md); it is not retried.
The failed System Trace launch is not repeated, and no custom tracer replaces it. Reading the
installed `taskpolicy` manual establishes that it can alter QoS/I/O policy, not retrospectively
observe the endpoint's actual core/frequency. No such policy is changed for these controls.

## Execution evidence

The three bounded campaigns execute **928 complete original workers**, with 800 retained and
128 excluded fresh children. Every original analytical/source-width check passes. Every worker's
entire non-time JSON equals its original oracle-passing control. Every campaign ends normally;
all 606 ordinary runtime inputs and all probe hashes remain unchanged. No agent, Cargo build,
test, profiler or other collector overlaps execution. These are diagnostic sequence/image
interventions, not new timing-eligible 110-path observations or a source speedup. No full test,
RSS or package campaign is repeated for unchanged runtime source.

Machine-local receipts under `target/review/format-depth-execution/` retain all commands,
worker logs, schemas and hashes: `process-transition-20261116-*`,
`process-image-alias-20261116-*`, and `process-alias-fixed-path-20261116-*`. The original
two-campaign closure is `process-image-transition-20261116-final-receipt.json`; the additive
fixed-path closure is `process-image-transition-20261116-closure.json`. Preserve both.
