# Typed Scene terminal carrier deletion

The typed Scene path now carries its destination commitments directly in the original operation's
assembly slot. It no longer opens an empty canonical source batch or an absent-evidence source
batch. This candidate is retained after correctness qualification and two ordinary comparisons;
the remaining small-path target and final U9 acceptance are still incomplete.

## Behavior and ownership

The typed opening request names its numerical roles and optional real evidence plan. It does not
manufacture zero-block table plans or allocate their generic batch vectors and capacity covers.
Changed selection and space conversion retain their actual evidence table and attribution batch.
Fresh import has no domain evidence table. Its numerical ledger evidence remains real and retains
its original terminal owner.

Finalization verifies invocation origin, publication set and actual evidence closure, then performs
the original full destination preflight with an inline pair: one Scene and the actual evidence
member count, including zero. The pair is staged without changing the baseline. Final control and
generation follow in their original order. Only afterward does a transactional direct bind recheck
the current graph and append both rows to the admitted baseline, absorbing only real evidence.
Cancellation, destination denial and generation rejection leave no success commitment in fallback.

The final account-bound eligibility and joint-commit mechanism, actual retained-output coverage,
physical-before-attribution cleanup, finite failure/residue, original fallback and post-root owner
lifetime are preserved. Requested remains provisional under the unchanged first-trusted-runtime
failure recorder; import's SceneValidation-primary and supplemental late-control rule is unchanged.
Core's Validate/WorkUnits and DraftBuilt behavior is unchanged.

Seventeen existing Operation files change. No dependency, production source file, numerical
backing/cache, snapshot algorithm, parser API, physical release mechanism or production format is
added. The deleted carrier lifecycle includes fake plans, source admission, covers, absorption and
deferred empty shells; it is not replaced by zero-capacity compatibility batches.

## Correctness evidence

All checks used Rust 1.95.0 and the normal shared checkout targets:

- Workspace nextest: 3,675 passed, six existing manual skips; workspace doctests: 78 passed.
- Strict workspace Clippy, all targets/features with warnings denied, and fmt: passed.
- Assets consumer: 142 passed, one existing skip; scene consumer: nine passed; fuzz library: 16 passed.
- Strict all-target/all-feature Clippy for both standalone consumers: passed.
- Independent frozen-source review: zero remaining P1/P2 findings.

Six new tests cover the changed seam: staging without mutation; zero-evidence unknown/foreign
keys and aggregation with baseline numerical evidence; direct-bind rejection without partial
mutation; and both sides of final physical eligibility with absent and actual domain evidence.
Existing finite changed output, generation rejection, residue, literal-prefix, source/drop and
import-cancellation tests continue through production wrappers. No old test or semantic assertion
was removed. The exact original failure-precedence function was verified byte-for-byte.

The independent review found no new finite-specific poison interaction requiring another
combination test: the pair is consumed before the existing finite proof and exact-account
eligibility transaction. This is bounded evidence, not exhaustive concurrency qualification.

## Ordinary measurements

The accepted concrete-runtime binary and this candidate were measured in the same session, in
two rounds. Each uses nine memory-IO cases and four stages: 36 lanes, three discarded fresh-child
warmups and 20 alternating retained engine pairs per lane. All semantic observations succeeded.
Rust 1.95.0 release, System allocator, ThinLTO and one codegen unit were identical. Cargo's actual
executable artifact and all 505 compiled workspace inputs were verified against the frozen 1,648
source inputs before and after building. No build, test or sampler competed with retained timing.

Values are median / IQR in microseconds. Ratios divide the candidate median by the corresponding
Assimp 6.0.6 median.

| Endpoint | Round 1 reference | Round 1 candidate | Round 2 reference | Round 2 candidate |
| --- | ---: | ---: | ---: | ---: |
| OBJ16384 preparation | 1,571.4 / 41.9 | 1,489.5 / 49.7 | 1,558.9 / 28.8 | 1,497.7 / 56.2 |
| GLB32 extraction | 12.000 / 1.177 | 10.271 / 1.041 | 12.041 / 0.906 | 10.167 / 0.895 |
| One-face OBJ preparation | 142.6 / 36.3 | 148.2 / 35.9 | 143.3 / 36.3 | 147.7 / 38.6 |

The first two improvements exceed both endpoint IQRs in both rounds. No regression does so in
both rounds. OBJ16384 preparation is 2.722 / 2.751x Assimp; grid128 import stays below the target
at 2.615 / 2.643x. The one-face operation does not improve. Candidate rounds still have 17 / 18
lanes above 3x, so this is not final full-lane acceptance.

These are whole-path results. The experiment does not assign the entire preparation or extraction
difference to four deleted reserve requests, and it does not establish a general tiny-import win.
Source layout and compiler effects remain possible contributors. Allocation counts and RSS were
not measured in this candidate experiment.

## Reproducible artifacts

Machine-local files under `target/review/format-depth-execution/` retain
`typed-terminal-carriers-source/`, its tracked patch, executable and build manifest;
`typed-terminal-carriers-reference-ordinary-{1,2}/report.json` and
`typed-terminal-carriers-ordinary-{1,2}/report.json`; and `typed-terminal-carriers-decision.json`.
Qualification logs are under `typed-terminal-carriers/`. Implementation and independent review
receipts remain under `.git/baozi-review/format-depth-execution/`.

The candidate executable SHA-256 is
`f2d16814e4730541308e5e129a50fc62889649e94b9725ea39d8dc09485fc451`.
The accepted reference is
`fb13ab009b21fac2d2ee46489da553074a6fadbac788503a2ff5959f4c527ce8`.
The candidate source fingerprint is
`76cfcef8143c9b68455aa803a77d25fed516817d58a35ef388290cc62bde756c`.

Final two-round 110-lane timing, selected same-method whole-child RSS and actual `.crate` archive
rehearsal remain required on the final source. The next diagnostic investigates first touch;
prefaulting or warming library operations cannot qualify ordinary performance.
