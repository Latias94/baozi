# Import bootstrap policy attribution

KTD28 finds approximately 11 µs in the complete import bootstrap on the current tiny inputs.
Most of that span builds the mutable ledger catalog and its initial numeric backing; computing
policies alone is about 2 µs. This does not justify a reusable authority, policy cache or new
ledger backend. Every import still needs an independent key domain and numeric state.

The isolated Rust 1.95 release worker is built from `432992d` (production `e5660d1`), with
ThinLTO and one codegen unit. Eight diagnostic overlays add inclusive boundaries to actual
bootstrap construction and the outer public import. All 1,667 frozen source inputs are
verified before and after building. Six existing memory-import lanes rotate through three
discarded warmups and 20 retained fresh processes each. All 138 children pass the existing
analytic semantic and copied-output checks. No build, test or profiler runs concurrently.
Only the diagnostic clock and thread-local counters are prewarmed.

Values are medians (IQR), in microseconds. Policy, domain, startup-value, ledger-catalog and
catalog-freeze spans are children of Bootstrap. Account/entry is separate. The complete import
also includes parsing, source hashing, construction and publication.

| Actual boundary | STL1 | OBJ1 | GLB32 |
| --- | ---: | ---: | ---: |
| Complete bootstrap | 11.166 (1.010) | 11.854 (1.343) | 11.584 (1.375) |
| Policy values and work totals | 2.042 (0.301) | 2.188 (0.281) | 2.125 (0.188) |
| New domain and vocabulary | 0.250 (0.167) | 0.250 (0.198) | 0.291 (0.125) |
| Protected failure/startup values | 0.041 (0.041) | 0.021 (0.041) | Below resolution |
| Ledger catalog and initial backing | 7.021 (1.833) | 7.729 (1.948) | 7.542 (1.760) |
| Freeze phase catalog | 0.292 (0.094) | 0.354 (0.250) | 0.334 (0.167) |
| Account and entry preparation | 0.375 (0.083) | 0.438 (0.125) | 0.396 (0.052) |
| Whole import | 197.312 (23.240) | 254.125 (64.834) | 727.979 (39.177) |

STL1024, F64 PLY and GLB1 have bootstrap medians of 11.459, 10.584 and 11.812 µs. These
similar values identify a fixed stage but do not establish that its whole cost is redundant.
The empty diagnostic clock spans resolve in roughly 42 ns steps; a zero value is below useful
resolution, not proof that a routine does no work.

`LedgerLimits` currently owns both policy and numeric zero state in its four vectors. A reusable
request could precompute immutable policy, but fresh operation identity, independently mutable
limits/counters, evidence backing and live reservations would remain. The previously rejected
exact-catalog preallocation and fixed numerical backing experiments already cover distinct
mechanical changes here. Do not replay them or move unchanged construction before the import
clock to claim an endpoint gain.

The diagnostic binary SHA-256 is
`dd58933017be02d4779c0ce2499ac0cdd2e6367b5b00f01169cbf85c73de03f8`.
Frozen inputs, isolated source, Cargo/build metadata and all observations are under
`target/review/format-depth-execution/bootstrap-policy-attribution*`. The adjacent
`collect_bootstrap_policy.py` uses the maintained corpus validator. The summary is explicitly
`timing_eligible: false` with 138 semantic successes. No runtime changes are retained.
