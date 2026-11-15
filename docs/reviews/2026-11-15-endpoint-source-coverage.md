# Endpoint source regions locate a typed edit boundary, without a speedup

Three current complete endpoint calls are captured with LLVM source coverage counters reset
immediately before, and written immediately after, the original target clocks. Both OBJ Prepare
sizes enter `execute_selected` once, `materialize_request` once and Selected Writer::attribute
three times; their timed Import session count is zero. STL1 Import enters the session once and
none of those edit functions. All three maintained analytical/precision checks pass.

These source counts locate reached branches; they are not CPU shares, machine-code bytes or
page identities. No instrumented timing is eligible. The same geometry-selection dispatch
occurs for one and 1,024 faces; the space-conversion branch is zero on both. Those zero regions
remain required by real conversion callers, rather than becoming dead code.

## One private coverage build

Production stays at qualified runtime `d7f2322`. Freeze all 880 current release inputs. Apply
only the existing endpoint-reader hook overlay to the owned isolated consumer copy; the private
driver calls the matching LLVM coverage runtime to reset counters before the target clock,
write the endpoint file after that clock and change the output filename before later observation
and process exit. Startup and tail files are distinct. The driver uses no new registry dependency.
Rust1.95/LLVM22.1.2 keeps O3/ThinLTO/CGU1/System/unwind with only instrument-coverage added;
all three calls use original source files, fields, memory IO and normal policies.
The instrumented executable is not compared with ordinary `5951a16c`. All owned isolated inputs
are restored exactly afterward, without main-tree restoration or a product FFI dependency.

The installed llvm-cov export retains 35,039 raw function records despite its name-regex
argument. An initial unbounded diagnostic display unexpectedly prints those records; no
additional endpoint is run. A first follow-up glob accidentally includes the bounded extraction
and fails with KeyError before analysis. Use the exact three raw paths instead, then select
only four families by current source path, entry line and function identity. This excludes
closure/shadow placeholder instances. Preserve the original exports and both extraction
corrections; there is no generalized Rust/source resolver or rerun of the profiles.

The [twelve-row export](2026-11-15-endpoint-source-coverage.csv) records entry/region counts.
Positive source-region fractions must not be interpreted as hot/cold machine-code fractions:
regions overlap, inline and carry repeated source expressions. Private raw profiles and exact
four-family region records remain under `endpoint-source-coverage-20261115/`.

## The bounded implementation question and result

Current `build_geometry` and `build_space` already know their operation kind, but encode it in
`EditRequest` for shared `materialize_request`. That function takes optional geometry scratch,
dispatches geometry versus conversion, and returns an `EditStoragePlan`/`SceneEditFacts` pair.
Each caller immediately checks that this pair matches the kind it supplied. The observed
selection path makes those transitions real, but does not establish their time price.

The four-file candidate replaces that pairing protocol with direct private geometry and space
builders. Geometry requires its real scratch and returns its plan/SelectionFacts tuple; space
returns SpaceConversionFacts. A plain generic BuiltSceneEdit carries actual changes/origin/facts
and generation. Remove the request/storage/facts enums and impossible kind-mismatch checks.
Actual `NodeSceneEditProgram` remains: it dispatches genuinely different shared writers and
relation work. Limits, work start, finite/source/precision/morph checks, cancellation, evidence,
unchanged conversion and original-Scene failure behavior do not change. No new public API,
backend, proof, hint, skip flag or accounting definition is introduced.

The first full compile finds one internal space-facts test still using the removed enum.
Migrate its constructor/pattern to SpaceConversionFacts, keeping every actual value assertion.
Then all **1,068 Core/Postprocess tests pass with six existing skips**, with strict affected
all-target/all-feature Clippy and fmt. One selected-evidence test migrates only the private
call and typed result destructuring; no case or behavioral assertion is removed.

Build the ordinary candidate at the same absolute source path with all local crates rebuilt
without diagnostic wrappers. Baseline SHA-256 is
`5951a16c761b0432c682cf57fc026e02bc2eef3e8c83a26203c18016f2f8c9ef`, 5,681,392 bytes;
candidate is `728a34e206c828aeebf34385276fba5f293bc35c292b632712db9c6c60455ebe`,
5,681,616 bytes. No standalone materialize_geometry/materialize_space bodies remain in that
linked candidate: the compiler inlines them; Selected execution's next-symbol span grows
21,576 to 31,180 bytes. These are static outcomes, not an executed-footprint price.

Two reversed ordinary twenty-four-memory-path comparisons have **zero repeated gains and
zero repeated regressions**. Every path/engine retains twenty fresh children after three
excluded children using the unchanged runner and original analytical/precision validator.
The [forty-eight paired rows](2026-11-15-direct-edit-builders.csv) keep each variant's median,
IQR and own Assimp observation. Values below are microseconds, round one / round two.

| Memory endpoint | Ordinary reference | Direct typed builders |
| --- | ---: | ---: |
| OBJ1 Prepare | 37.6250 / 38.4170 | 38.8130 / 38.0420 |
| Repeated16384 Prepare | 557.9585 / 568.5210 | 579.2920 / 574.9160 |
| Grid128 Import | 10,628.7290 / 10,571.8125 | 10,355.9375 / 10,376.6460 |

No same-direction change separates both IQRs in both rounds. Following the pre-registered
retention rule, save the exact patch/decision, verify all frozen candidate hashes and the
four-path write set, then reverse only those owned diffs. Verify each path equals HEAD and
all 880 qualified ordinary source hashes match again. The candidate and its mechanical test
migration are entirely retired. No second builder-shape, inline or cold variant is selected.

This result closes a concrete source-interface hypothesis without claiming that typed public
methods are intrinsically slower or that every shared branch is optimal. Along with the
[neutral linker order](2026-11-15-whole-function-layout.md) and
[neutral lexical cleanup](2026-11-15-selected-fallible-scope.md), it rejects three specified
ordinary remedies. It does not undo the process-wide/external VM evidence or explain the
remaining small-model gap. Maintained complete 110/RSS/archive qualification remains d7f2322;
no new full-workspace/package campaign is claimed for the restored identical source.

Machine-local `direct-edit-builders-20261115-*` retains the source cut, initial compile failure,
successful checks, all frozen inputs, ordinary build, linked inspection, raw pairs, decision
and removed patch. No library runtime change is part of this report.
