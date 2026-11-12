# Search short OBJ reference components without generic character dispatch

The [current-source CPU capture](2026-11-12-obj-current-cpu-profile.md) locates 8.25%/8.72% of
hot grid import samples in slash character search and comparisons. Replace the native `split('/')`
pattern with `split(['/'])` for faces and point/line references. Rust's character-set pattern selects
the predicate searcher without adding a custom iterator, parser state or dependency. Both patterns
preserve every empty/extra component and UTF-8 boundary. Numeric conversion, exact index/finite
checks, work/storage admission, original coordinates and bounded cancellation stay unchanged.

Assimp 6.0.6 directly advances face-reference digits and slashes. This grid has 98,304 references
and 294,912 integer component conversions, compared with 83,208 float conversions. The measured
candidate changes delimiter dispatch only. It does not copy Assimp's lenient numeric-prefix parsing,
ignored smoothing records or different object/group semantics.

## Executed checks and normal release comparison

All 196 complete OBJ nextest cases pass, with strict all-target/all-feature OBJ Clippy and workspace
format checks. Two normal 55-path memory comparisons retain all original full geometry/precision
checks. Each path/engine has 20 fresh retained children and 3 excluded warmups. Run accepted account
source `bd392e9` then candidate in round 1, reversing order in round 2. Build at the identical isolated
absolute source path with Rust 1.95.0 O3/ThinLTO/one codegen unit/System/unwind. Cargo, tests and
samplers do not overlap collection. The builder verifies candidate inputs and restores all 1,666
isolated baseline inputs afterward. No diagnostic clock or disabled service enters the candidate.

The [110-row export](2026-11-12-obj-reference-delimiter-lanes.csv) contains every absolute median,
delta, IQR and Baozi/Assimp ratio. Values below are microseconds:

| Path | Before R1 / R2 | After R1 / R2 | Delta R1 / R2 | Assimp R1 / R2 | Ratio R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| grid128 import |14245.021 /14270.021|13442.959 /13325.729|-802.062 /-944.292|7524.229 /7527.333|1.787 /1.770|
| grid128 pipeline |15166.916 /15182.542|14275.396 /14322.062|-891.521 /-860.480|8448.834 /8413.271|1.690 /1.702|
| OBJ16384 import |2913.688 /2906.791|2856.584 /2896.208|-57.105 /-10.584|2605.104 /2643.625|1.097 /1.096|

Grid128 import and pipeline improve in both rounds beyond both compared IQRs. There are two
repeated separated gains and zero repeated regressions. Do not claim a stable improvement for
OBJ16384 from its smaller nominal changes. Retain the two-line standard-library pattern change.
The 1.2x timing objective remains unmet; 36/33 candidate memory paths exceed it in these two rounds.

No new full 110/file/RSS campaign is claimed for this bounded parser change. The account report
still owns the last complete qualification. Continue text-scan attribution before selecting the
next intervention. A complete final qualification remains required for the overall goal.

Candidate executable SHA-256:
`369c72e79158e6e6e81845d3a3cfee4344d087bab281c54687307f63c4baf16f`.
Local build, check and comparison receipts use `obj-reference-delimiter-*` under
`target/review/format-depth-execution/`.
