# Own Scene domains and commit actual changes

Core now edits the caller's actual mutable Scene. The original operation builds checked changes
and independent evidence, completes every fallible terminal step, then replaces the changed domain
owners and generation. Unchanged domains stay in place. The eleven domain data headers use inline
`RetainedStorage<T>`; actual numerical and topology allocations retain shared final-alias ownership.

This removes the hidden immutable-source fork, complete replacement Scene and Postprocess root
swap. The [execution plan](../plans/2026-11-15-0600-refactor-unique-scene-domains-plan.md) and current
ownership ADRs describe the breaking internal contract. There is no second implementation, undo
log, persistent overlay, source certificate or caller-selected validation bypass.

## Responsibilities removed and retained

The checked source inventory establishes eleven removed shared-domain-header constructions per
fresh STL1/OBJ1 import: four in the common head, two in Geometry and five in the common tail.
Ordinary OBJ1 Selected preparation removes ten unchanged-domain `try_share_storage`/checkpoint
calls and the new GeometryFields shared header. Its construction shares fall from thirteen to
three: actual Position, SmoothingGroup and indexed topology payloads. These are static call counts,
not a measured whole-process allocation count or an exclusive timing attribution.

Selected still maps and rewrites the complete flat primitive/attribute descriptors, builds the
new numerical field, closes changed metadata references and retains independent target/remap
evidence. The ordinary unchanged directory, appearance payloads, profile source inventory and
other domains remain owned by the Scene. The delta has nine actual replacement slots; there is
no unused slot for appearance payloads or profile sources. Retired field descriptors still destroy
their child handles after commit. Fixed-count owner replacement does not make retirement constant
time or remove the remaining full descriptor writer.

Assimp 6.0.6 gives its importers and postprocessors the existing mutable Scene/mesh. Its Normal
postprocessor installs a new numerical array on that mesh without rebuilding a global attribute
directory. This is a useful ownership precedent. It also has intermediate arrays and spatial
sorting; postprocess exceptions can delete its Scene. Baozi's returned failures preserve the
original Scene/generation, and its numerical/source/precision, invocation budgets and bounded
cancellation remain useful behavior. Those differences do not justify retaining unused forks,
nor do they prove that all remaining latency is required behavior.

## Completion and failure ownership

The transaction owns `&mut ValidatedScene` and its original operation together. Short source
borrows cannot escape execution callbacks. Space resolves target/assumptions inside that owner;
the independently pairable resolved-source API, duplicate private pointer checks, `BoundSourceSeal`
and `SceneSpacePlan.source` are removed. Generation-qualified target checks and the actual
foreign-operation candidate-origin rejection remain.

Geometry and Space have concrete candidate and evidence types. Completion returns their typed
evidence and terminal facts for the already updated Scene. Postprocess cannot discover the wrong
evidence kind after Core has committed. All size-dependent writes, remapping, numeric checks and
relations run before final control, extension disposal, generation admission, ledger completion and
snapshot extraction. Only accepted output replaces domain owners, updates generation and destroys
retired owners. Rejection and unchanged completion preserve the caller's original Scene.

Canonical-byte limits count each domain's actual data headers once. The old Appearance/Profile
formulas added their containing wrapper as well as the now-inline data headers; that duplicate
term is removed. Initialized data limits and actual Vec-capacity admission remain distinct.
Work contract `typed-scene-preparation-actions/v31` reflects the real changed-domain execution.
Space's source-resolution action is admitted under the same narrowed cumulative work limit as
construction. Exact boundary regressions exercise both Geometry and Space through their real
transaction entries. Detailed rejection and late supplemental terminal control remain readable
independently of Scene lifetime.

## Measurements

Two paired rounds over the 24 affected memory Import/Prepare/Pipeline paths show **zero repeated
gains and zero repeated regressions**. Every semantic/precision oracle passes. A repeated change
must have the same direction and exceed both variants' IQRs in both rounds. The removed domain
allocations and unchanged-domain shares therefore do not establish the main latency cause.
Keep this coherent ownership replacement for its actual interface/responsibility cut, with no
stable timing benefit claimed. The [48-row paired export](2026-11-15-unique-scene-domains-paired.csv)
contains each variant's measurements, its own Assimp observations and both IQRs.

Values below are microsecond medians, round one / round two:

| Memory path | Before | After | Assimp beside after |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 39.6040 / 38.2085 | 39.9585 / 41.1040 | 5.2705 / 4.9580 |
| STL1 Import | 82.6045 / 87.8335 | 77.8125 / 78.2085 | 16.1870 / 15.5420 |
| OBJ16384 Import | 2594.6875 / 2625.6665 | 2620.9790 / 2578.7920 | 2572.6250 / 2518.7505 |
| Grid128 Import | 11429.9170 / 11380.7085 | 11323.2500 / 11493.1665 | 7763.7710 / 7715.7500 |
| GLB32 Import | 291.6455 / 323.0630 | 308.7915 / 292.3125 | 161.6665 / 154.3540 |

For OBJ1 Prepare, before IQRs are 14.5940 / 12.89575 us and after IQRs are
10.1975 / 11.67725 us. STL1 Import before IQRs are 33.55225 / 26.13525 us and after IQRs are
24.1250 / 26.5515 us. Those observations do not support claiming either an improvement or a
repeated regression. Nominal STL1 Pipeline increases also fail the two-round separation rule;
the exported values remain available rather than being omitted.

Both variants are built at the same absolute isolated source path with Rust 1.95.0, O3, ThinLTO,
one codegen unit, System allocation and unwinding. Source/binary hashes and actual rebuilt Core,
Operation and Postprocess artifacts are recorded. Round one runs reference then candidate;
round two reverses the order. Each engine/path retains twenty fresh children after three excluded
children. There is no concurrent Cargo, test, sampler or subagent during collection. Ordinary
public endpoints, corpus, analytical outputs and precision checks are unchanged.

The complete current candidate is separately qualified over the original fourteen cases and
110 paths in each round. All output/precision oracles pass. The
[220-row complete export](2026-11-15-unique-scene-domains-lanes.csv) records absolute medians and
IQRs. There are 39 / 38 observations above 1.2x Assimp, and the same four above 3x in both rounds:

| Complete path | Baozi R1 / R2, us | Assimp R1 / R2, us |
| --- | ---: | ---: |
| OBJ1 Prepare, memory | 43.9585 / 42.0000 | 5.4795 / 5.0625 |
| OBJ1 Prepare, file | 40.4370 / 38.7500 | 5.1870 / 4.8340 |
| STL1 Import, memory | 84.3125 / 78.8540 | 15.8125 / 16.1250 |
| STL1 Pipeline, memory | 120.1455 / 122.5415 | 33.8120 / 33.6045 |
| OBJ16384 Import, memory | 2506.3335 / 2481.8745 | 2409.5625 / 2519.5625 |
| Grid128 Import, memory | 11446.9585 / 11275.9165 | 7754.9375 / 7647.1040 |
| GLB32 Import, memory | 283.5835 / 312.8125 | 148.3125 / 155.3960 |

The latter three rows are controls, not additional 3x breaches. The complete parent goal remains
unfinished. Removing actual unused responsibilities has not explained the remaining small-model
first-use cost, the full Selected descriptor writer, or Grid128's approximately 47% gap.

The unchanged five-case Darwin whole-child peak RSS method retains three successful samples per
engine/case and uses the original Pipeline/memory boundary. These are process peaks, not a claim
about live Scene bytes or exclusive import allocation:

| Case | Baozi median, MiB | Assimp median, MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.296875 | 25.625000 | 0.5970 |
| Grid128 | 23.968750 | 36.281250 | 0.6606 |
| GLB32 | 4.812500 | 2.906250 | 1.6559 |
| PLY F64 neighbors | 3.765625 | 4.265625 | 0.8828 |
| STL1024 | 3.859375 | 2.687500 | 1.4360 |

`size_of` against the exact release Core artifacts reports the Scene value growing from 96 to
1,928 bytes, alignment eight: data headers move inline while eleven separate shared headers
disappear. The existing one-MiB-stack tests pass, including all five Postprocess stack regressions
run again under the release profile after timing/RSS collection. No speculative containing heap
shell is added. The ordinary executable shrinks from 5,752,656 to 5,702,448 bytes; code/file size
is not a latency metric. Binary SHA-256 values:

- Reference: `ef8b5e0726257b47a38e5d69767aab4ebc07e8ac13f4cfd454c526e9c34d1c62`.
- Candidate: `81b7495b28e79db8c7b962e822361e8dac00b477a9f9a1dfb160bf9570be5cad`.

## Qualification

The integrated Rust 1.95.0 workspace passes 2,880 tests/six skips; Assets passes 145/one skip,
Scene including independent format passes nine, and fuzz passes sixteen. Strict workspace and
Assets Clippy, docs, all fuzz binaries, four formatting scopes and installed Rust 1.100 library
Clippy pass. Twelve offline package consumer configurations build and execute; independent format
tests pass eight, glTF conformance passes eight/one skip, and ten actual archives contain 439 Rust
source members identical to the frozen checkout. The complete timing/RSS observations above qualify
this source without closing the unresolved parent goal.

The package-reused test cache initially pointed at the preceding isolated capacity source.
That stale 353-test Postprocess result is excluded. Local package build caches were cleared;
the rebuilt binary discovers and passes all 355 current Postprocess tests, including the two new
regressions. The verification receipt retains the original fuzz version-assertion failure and
two obsolete test-only lint findings alongside their successful retries. No production source
changed after integrated behavior qualification; the later cleanups affect only those test cases.

The bounded independent production review examines forty files and twelve failure/ownership
boundaries, with no additional constructible defect found. It is a static review, not a runtime
qualification. Machine-local `unique-domains-*` artifacts under
`target/review/format-depth-execution/` retain frozen source, validation and measurements. The
static cost and safety memos are in `.git/baozi-review/format-depth-execution/`. After measurement,
two bounded read-only follow-ups examine common first-use and format-local Grid128 costs separately;
their unmeasured hypotheses do not alter this result.
