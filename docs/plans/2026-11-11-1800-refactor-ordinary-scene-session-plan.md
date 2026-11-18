---
title: "Replace ordinary Scene execution and repeated validation"
type: refactor
date: 2026-11-11
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: c5b7a2433f3e0e8d76117269f47e8017f2e0fad8
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Replace ordinary Scene execution and repeated validation

## Decision and authority

Ordinary model import will own one concrete session. That session directly owns control, the
resource budget, the physical account, the pending Scene, and the eventual report or error.
Remove ordinary import's general Store bind/attach, detached publication assembly, empty-evidence
closure, and separately published numerical fallback/evidence product. Keep the numerical and
physical ownership mechanisms that enforce real limits and lifetimes.

Construction will measure required storage, validate local data while writing actual tables, and
close the remaining relations against those tables once. Retire the seven-domain validated-batch
pipeline and the second production proof of writer-generated layout. A parser's identity never
grants permission to bypass input checks.

The user explicitly delegated this responsibility decision on 2026-11-11, including breaking
interfaces and deletion. This is the next architectural work under the parent U9, not a new
performance goal. It replaces the previous policy of considering only small changes that preserve
all internal Store protocols and failure schedules. Historical experiments retain their results;
their scope restrictions do not prohibit this newly authorized replacement.

On 2026-11-13 the user clarifies the product objective: build a model-loading library that is more
useful and easier to extend than Assimp. Performance exposes design problems and verifies changes;
it is not the final purpose. The earlier **1.2x** aspiration remains a reported comparison, with
unchanged corpus, precision, outputs and clocks, rather than an instruction for an endless search.
Separate shared improvements from format-local changes. A common execution/ownership defect belongs
in its common owner; a glTF decoding rule belongs in glTF. A new shared interface needs actual
callers, including a practical independent-format example, before implementation. Keep absolute
medians, before/after changes and the separate Darwin RSS evidence. Earlier threshold-only status
statements below record historical checkpoints and do not override this decision.

The [2026-11-18 Assimp implementation guidance](2026-11-10-1234-refactor-format-depth-extension-plan.md#assimp-implementation-guidance--2026-11-18)
now governs conflicting design, documentation and tests. Use Assimp's actual
producer/storage/consumer behavior as the primary reference, prefer its simpler
responsibility placement, and justify any additional Baozi restriction by a real
format requirement or exercised capability. An outdated internal contract is
not a reason to add validation or retain compatibility machinery. Keep the
pinned performance comparison distinct from later reference-checkout changes.

The [invocation-local storage plan](2026-11-15-0300-refactor-invocation-local-storage-plan.md)
now replaces this plan's persistent physical-account, factory/slot, quota/lease, lineage and
public terminal-audit responsibilities. Three executed public reproductions establish a plan
retention cap, inherited import quota on independent edits, and an early shared-alias refund.
The alias defect is fixed independently in `0be051c`; the coordinated contract migration keeps
real per-invocation budgets and final-owner attribution. It explicitly withdraws aggregate
retained-memory governance across completed Scenes/reports. Read that plan for the current
ownership/API cut; account-preservation instructions below describe the earlier stages.

Latest implemented-source evidence is the
[primitive-local ownership qualification](../reviews/2026-11-15-primitive-local-attributes.md).
The common flat attribute owner and no-change metadata scan are replaced by primitive-owned
descriptions, one fixed prepared child swap and a metered query of actual sorted metadata rows.
The same public 8,192-primitive single-target operations fall from 1,265.167/1,273.917 us to
24.416/23.583 us, versus Assimp 26.500/30.584 us; actual actions fall 81,950 to 51 and
invocation-owned peak 3,605,452 to 1,500 B. New physical owners have an explicit import-memory
cost. Two reversed 32-path ordinary controls show no repeated gain/regression.

Current workspace 2,889/six skips, 29 docs, strict checks, independent consumers and ten archives
with 440 exact Rust members pass. Both complete 110-path rounds pass all analytical/precision
oracles; 48/44 exceed 1.2x and 5/4 exceed 3x, with the same four small-model identities repeating.
Five same-method RSS ratios pass. Current small OBJ Prepare is 38.5620/39.3335 us versus
5.3750/5.2710, and STL1 Import is 84.0205/85.3750 us versus 14.5835/15.9580. The original
goal remains active; the selected-owner repair does not close these first-use costs.

Earlier implemented-source evidence is the
[resource writer closure qualification](../reviews/2026-11-15-resource-writer-closure.md).
Private graph commits already establish IDs, live endpoints and counts; finalization no longer
rescans those facts. Actual request, authority, cycle/depth, storage and final-control gates
remain. Workspace 2,878 tests, 29 docs, independent consumers, strict checks and ten archives with
438 exact Rust members pass. Two affected 24-path rounds are neutral, so this is a responsibility
deletion without a speedup claim. Current complete rounds pass all 110 oracles, with 40/38 ratios
above 1.2x and 5/5 above 3x; the same four small-model identities repeat. Five same-method RSS cases pass.
The active goal stays unfinished. The separate fixed-profile compiler localization is diagnostic
only, with no PGO adoption or new runtime framework selected.

The later [actual endpoint TEXT mapping capture](../reviews/2026-11-15-endpoint-text-mappings.md)
locates main-image pages under the current task's page-query mode. Its host alias gate passes;
18 children, 36 complete calls and all maintained checks pass. OBJ Prepare adds 25 pages /
400 KiB versus Assimp's two / 32 KiB; STL Import adds 49 / 784 KiB versus four / 64 KiB.
These diagnostic callers do not replace ordinary timings or price overlapping symbols.
Three bounded actual-page reviews finish with zero selected implementation cuts: the suspected
Prepare writers are alternative branches; actual binary STL detection avoids text parsing;
empty deformation/animation factories execute without their nonempty row algorithms.
All 880 qualified inputs still match. These results narrow source interpretation without a
speedup claim or another empty-owner experiment. Production and its qualification remain d7f2322.

Earlier implemented-source evidence is the
[invocation-local storage qualification](../reviews/2026-11-15-invocation-local-storage.md):
workspace 2,873 passes/six skips, 29 docs, independent consumers, strict checks and ten archives
with 439 exact Rust members. Paired Import/Prepare/Pipeline has no repeated change; paired
extraction has 18 repeated gains and no regression. Both complete 110-path rounds pass all
oracles, with 38/40 above 1.2x and 4/6 above 3x (four repeated identities). Five same-method RSS
cases pass. Small-model fixed Import/Prepare costs remain open; the resource contract is complete.

The subsequent [fixed-table capacity cleanup](../reviews/2026-11-15-fixed-table-capacity.md)
removes duplicated private capacity qualification. Its two 24-path affected comparisons show
zero repeated gains or regressions; 713 Core and 353 Postprocess tests pass. This shared cleanup
does not close the remaining fixed-cost gap. The
[unique Scene-domain replacement](../reviews/2026-11-15-unique-scene-domains.md) now completes that
separate ownership/API change with 2,880 workspace passes, strict checks and actual archives.
Its affected paired comparison also has zero repeated gains or regressions. Current complete
rounds retain four repeated timing breaches; same-method RSS cases pass. Common small-model
first use and format-local Grid128 remain the next attribution questions; the parent goal stays open.

The subsequent [OBJ native Corner-source replacement](../reviews/2026-11-15-obj-direct-corner-sources.md)
at `f793f56` removes optional-channel compaction and reordering whose only consumer expanded it
again. Two paired rounds establish 8.03% / 9.76% Grid Import gains and Pipeline gains, with zero
repeated regressions across 24 paths. Complete Grid Import reaches 1.3280 / 1.3243 times Assimp;
Pipeline reaches 1.2020 / 1.2154. The explicit tradeoff is a 0.531250-MiB Grid process-peak increase
to 24.500000 MiB versus Assimp's 36.281250 MiB. Integrated checks and actual archives pass. Four
small-model timing breaches repeat; the new format-local cause does not close the shared first-use
or changed-preparation questions, and the active goal remains unfinished.

Earlier implemented-source evidence is the [glTF active-reader qualification](../reviews/2026-11-13-gltf-active-reader.md),
following the complete [direct numerical source cut](../reviews/2026-11-13-direct-numeric-sources.md).
It passes 2,871 workspace tests, 29 docs, consumer/fuzz checks, the stated both-compiler lint scopes,
and ten actual archives with 445 exact Rust source members. Its final two complete 110-path rounds
preserve all outputs/precision; 55/58 exceed1.2 and 18/18 exceed3, with five RSS cases below3.
The format-local lifetime correction saves112KiB requested heap peak in Unique256 and has no
repeated ordinary time change. Shared input responsibilities and glTF interpretation stay separate.

S1 is committed as `9058646`: ordinary import consumes one direct session, and its affected
55-memory-lane comparison records 32 repeated gains and one repeated regression. S4 replaces
resource/replay products with observations and migrates detection results; its
[qualification](../reviews/2026-11-11-resource-observations.md) records two repeated gains,
no new repeated regression and 24/55 then 23/55 endpoints still above 3x Assimp.
S2 now uses fixed Import enum rows on that original operation. Its
[qualification](../reviews/2026-11-11-fixed-import-rows.md) records a corrected indexed-service
regression and a final two-round subset with zero repeated gains or regressions; 23/55 then 22/55
endpoints remain above 3x Assimp. S3 now completes checked construction and actual relations;
its final integrated subset has no repeated gains or regressions and 19/55 endpoints above 3x
in both rounds. S5 now uses direct edits and removes the retired generic publication products;
its two affected comparisons establish one repeated OBJ preparation gain and no repeated regression,
with 19/55 paths still over 3x in each. The final numerical cleanup now removes four zero-only
columns, their two policy axes and the one-value work grant. Its two affected comparisons establish
no repeated time change; 20/55 and 19/55 paths remain over 3x. Diagnostic-residue work and final S6
acceptance remain open.
Until each affected route switches, its current ADR describes the current implementation. Amend
ADRs 0044–0047 and the format onboarding material with the corresponding implementation change.

## Initial evidence and limits

The accepted measured runtime is `f3bc310`; later source maintenance deletes inaccessible helpers.
Two full comparisons still breach 3x in the same 41 of 110 lanes. All five prescribed Darwin RSS
comparisons pass. The [complete lane export](../reviews/2026-11-11-domain-local-key-complete-lanes.csv)
contains the actual medians and dispersion. Representative memory results are:

| Endpoint | Baozi R1 / R2, us | Assimp R1 / R2, us |
| --- | ---: | ---: |
| One-facet STL import | 220.750 / 238.500 | 17.063 / 16.959 |
| One-face OBJ import | 283.875 / 282.146 | 930.750 / 886.813 |
| Shared GLB32 import | 755.604 / 734.417 | 144.959 / 143.584 |
| One-face OBJ normal preparation | 138.021 / 137.167 | 5.771 / 5.833 |

These are different execution paths, not a language comparison. The
[current stage capture](../reviews/2026-11-11-post-key-import-attribution.md) locates fixed startup,
selection, source qualification, table construction, validation and terminal work. Its inclusive
parents are not removable-time estimates. Earlier first-touch intervention also identifies real
code working-set costs; prewarming remains ineligible as a product optimization.

Read-only source review identifies three concrete responsibilities introduced by the general Store:
runtime schema registration for a fixed import enum; independently pairable candidate/policy/
assembly/closure values; and a second retained product used to publish immutable terminal numbers.
Core separately prepares seven validated batches, derives storage and validation plans, writes
tables, and rechecks local facts and layout. These are deletion opportunities, not a speedup promise.

The local Assimp 6.0.6 checkout and maintained comparator show synchronous sequential import and
relevant preparation for all four admitted formats. No internal Assimp worker scheduling explains
these lanes. Async does not accelerate resident CPU work. Independent files already can use
separate Baozi sessions with one immutable plan; that changes throughput, not this latency target.

## Responsibility decisions

| Responsibility | Keep | Replace or remove |
| --- | --- | --- |
| Session | One owner; one terminal latch; parser rejection/panic cannot publish a candidate | Bind/attach and retry/open protocol for a separate publication product |
| Physical account | Actual capacity admission, last-owner release, shared output lifetime, late-poison containment | Repeated immutable role/label association checks after their owning construction |
| Resource budget | Aggregate work/live ceilings, non-refundable attempts, actual completed prefixes, bounded final error resources | Dynamic import schema registration and protocol-only header/share/evidence micro-unit charges |
| Detection | Bounded order-independent selection, forced-format contradiction, ambiguity and selected-format detail | A second materialized candidate directory; retain no bookkeeping merely to replay the old selection protocol |
| Source and dependency records | Actual declaring origin, authorized target, shared immutable snapshots, truthful source identity, complete-content digests and losses | Canonical graph quotient/transcript/hash, negative replay proofs, and their general publication proof |
| Source preflight | Count/overflow/capacity safety, necessary graph normalization, facts lost by projection | Full semantic passes that repeat unchanged facts at the writer or final closure |
| Actual tables | Typed contiguous storage; checked writes; allocation reconciliation | Row-sized prepared descriptor mirrors and temporary absent-domain tables |
| Final validation | Actual deferred cross-table, graph and provenance relations; a real cancellable Validate phase | Repeated scalar/text scans and production re-proving of private writer layout |
| Terminal evidence | Move truthful immutable facts and actual error storage into the result | Retained fallback graph, atomic write-once numerical evidence cells, and empty evidence commitments |
| Concurrency | Independent-file concurrency; future bounded kernels where work is large enough | Runtime/scheduler insertion as a proposed fix for tiny single-file latency |

This is one ordinary route for built-ins and independent formats. Do not add fast/trusted modes,
validation switches, a second budget state, shadow counters, a compatibility facade, or an old-route
retry after new-route failure. Keep a real check at each necessary trust or mutable-state boundary;
do not multiply it across independently movable proof objects.

## Behavior that survives

- Admit allocations and growth before their actual effects. Reconcile real capacity and simultaneous
  old/new backing. Moving numerical facts never releases a still-owned physical allocation.
- Preserve configured aggregate and per-resource limits. Attempts do not refund; consumption
  describes actions that actually returned. Grouping and work totals describe the new real work.
- Preserve bounded polling, deadline/observer cancellation, and final control before publication.
  The existing provisional Requested/trusted cause rule is unchanged by this work.
- Reject bad indices, nonfinite data and invalid source references with typed original coordinates.
  A projected-away NaN or source reference is still an input obligation. A default row must not
  make an invalid explicit producer ID valid.
- After real tables exist, emit Validate before performing actual remaining relation work. Entry
  cancellation and cancellation during that work return DraftBuilt, zero published Scenes, and
  released validation scratch. Failure before complete tables cannot claim DraftBuilt.
- Preserve declared scalar widths, exact source names/domains, authored/default distinctions,
  dependency origin, actual source coverage, immutable result lifetime and explicit postprocessing.
- Keep one accepted Scene and one generation. Duplicate submission, parser failure after submit,
  caught terminal failures, generation rejection and final cancellation publish no Scene.
- A failed edit preserves the caller's original Scene. Successful edits retain real transformation
  correspondence, remaps and physical sharing; general output validity alone is insufficient.

Internal ABI, exact removed-operation counts, multi-error traversal ordering, prepared-batch types,
independent count mirrors and artificial corruption/fault schedules are not compatibility promises.
Do not change terminal-cause precedence or remove unique input/lifetime coverage under that label.

## Execution order

S1 is the first delivery. S4's independent resource-record reduction follows it before the larger
S3 construction migration; S2 changes the same numerical owner without waiting for S3. No unit
requires a second ordinary import route during this sequence.

### S1. Complete ordinary imports without the retained publication protocol

This is the first independently deliverable vertical slice. Keep the existing numerical ledger
representation initially. Separate its execution and physical-allocation capabilities from the
fallback baseline that currently supplies account/share roles. The old actual Store callers and
the direct session borrow the same mechanism; they do not maintain different accounting states.

Replace the lifecycle shared by all four formats in `baozi-import`. The direct owner holds its
one coordinator, account, candidate and failure state. Core uses the same table materializer and
central validator during this slice. Change the import-facing integration seam so construction
and completion are bound to that owner; do not leave `candidate.publish(arbitrary_assembly)` as
the new ordinary interface with its comparison merely removed.

Consume that owner to finish. Destroy parser scratch and rejected candidates, reconcile actual
outstanding work and output admission, observe final control, reserve generation, check final
account eligibility, commit real output attribution, and move the admitted snapshot backing.
Failure moves its original typed cause/storage and terminal facts without constructing a generic
fallback output. Prepare bounded reporting resources within the hard total, not by late allocation.
Counter/snapshot backing that survives the session must itself retain its actual physical lease.
If existing administrative ledger storage is moved into the result, admit that retained lifetime
when constructing the direct owner; moving a Vec cannot convert administrative coverage into a
physical owner. Avoid keeping an identical mutable ledger array and a second terminal copy.

`take_terminal_snapshot` alone does not retire retained attribution or establish account eligibility.
Reuse the existing physical ownership/retirement mechanisms through the direct finish transition.
Keep late poison checks; startup health cannot replace checks of changing account state.

Primary write scope:
`crates/baozi-operation/src/{coordinator,ledger,retained,concrete_store}.rs` and their actual execution/
physical-owner modules; `crates/baozi-core/src/canonical_scene/store/{api/integration,construction/
node_scene/publication}.rs`; `crates/baozi-import/src/{session,store,ledger,outcome}.rs` and
`src/store/{execution,root_execution,scene_activation}.rs`. Follow necessary real call sites rather
than freezing this list as a substitute for the compiler.

Delete ordinary import's retained start plan, bind/attach adapters, generic assembly-open/retry,
empty-evidence seals and numerical fallback/evidence publication in this slice. Keep generic Store
code only for identifiable surviving consumers. No ordinary import reconstructs it for compatibility.

Verification: affected operation/core/import nextest; existing wrong-session, cancellation,
post-submit rejection/panic, duplicate submission, generation, real allocation/physical release,
semantic detail and late terminal cause tests. Run all four formats and the independent format
through public submission. Then compare ordinary uninstrumented affected import/pipeline lanes in
both orders. Code deletion alone does not qualify a latency gain.

### S2. Give the same session fixed semantic resource rows

Remove import's dynamic `StoreKeyDomain`, runtime vocabulary translation, sparse key membership and
catalog construction. Use the existing compile-time import phases/dimensions and one set of policy/
counter rows. Share the existing checked arithmetic, work kernel and reservation mechanisms.
Session identity still protects transferable containers/reservations; counter labels do not need
their own independently minted authority.

Move the actual immutable counters into `ImportLedgerSnapshot`; numerical facts need no second
shared mutable atomic publication. Preserve the useful public semantic dimension queries. Remove
Store-only startup/evidence dimensions and version changed accounting units honestly. Apply this
representation to the same direct owner, not another backend. Measure separately from S1.

### S3. Replace prepared batches with checked construction and final relations

Measure actual descriptor lengths with checked arithmetic for storage/work admission. Do not scan
every scalar or string byte merely to establish a future semantic schedule. Necessary node graph
compilation and source-to-canonical maps remain real algorithms. A capacity description is tied to
the same immutable input and one construction call, not publicly paired with an independent input.

Write actual rows/pools and perform local checks there: indices while copying, sparse order while
writing sparse indices, polygon sums while writing boundaries, finite/time-order checks while
writing animation, local weight/matrix checks while writing deformation. Preserve complete-source
qualification where projection can discard invalid values. Keep closed semantic values intact.

After tables exist, validate only deferred destination relations: node attachments, material/
texture references, skin-instance and palette compatibility, animation targets/widths, provenance
and metadata owner closure. Return typed semantic errors from this phase; today's boolean central
failure cannot replace the detailed authoring errors when checks move here. Use source coordinates
already available or controlled error-path reconstruction, not a new success-path proof directory.

Retire `SceneStorageBatches`, the seven validated/prepared domain types, the `*_limits_after_*`
chain, full central-plan inheritance and separately pairable `NodeSceneValidationProof`. Keep
required factual reader metadata in its actual owner; derive cheap counts from table lengths.
Emit absent deformation/default profile data into final storage without temporary table expansion.

Migrate edits that currently reuse the central plan in the same unit. Retain Selected/Space
transformation correspondence, one aggregate Scene budget and the genuine final relation closure.
Do not leave the old validator behind a skip/proof-inheritance branch. Delete protocol-only tests;
migrate unique semantic/limit/cancellation cases to the public construction or actual writer seam.
This unit can land by complete domain. Animation is a bounded first domain: its writer owns finite
samples and time ordering, while final validation owns target/width/uniqueness relations. Delete
its old validated wrapper and channel-plan pipeline together. This domain establishes the shared
construction interface; it has no claimed speedup for the static comparison inputs. Geometry and
profile then remove costs actually exercised by those inputs. Only the last domain's migration
retires the complete old central plan/proof, rather than fabricating it for unaffected callers.

The final integration must carry the existing Scene work remainder through actual relation sizing,
scratch initialization and closure, before those actions execute. Current construction aggregate
checks and the separate final-validation work amount do not yet form that cumulative Core envelope;
the original Operation ledger still enforces its one hard total. Extend the existing checked
remainder arithmetic when deleting the last central plan, without a second ledger or full allowance
per domain. Emit Validate before data-sized relation sizing, using an unknown progress total when
necessary. Exact and one-short cumulative Core limits need a focused regression independent of the
Operation's larger test limit.

After appearance, implement the deformation and node/spatial leaves as one final S3 integration.
Their source-bound writers and actual relations have disjoint implementation scopes; the parent
wires the one lexical constructor, readers, changed edits and final relation scratch. This avoids
adding an intermediate deformation-to-old-central-plan adapter that the immediately following
node/spatial cut would delete. Delete the last full plan/proof only when all real consumers have
moved; qualify this integrated runtime against the committed appearance runtime.

The animation subdomain implements this cut; its
[qualification](../reviews/2026-11-12-checked-animation-construction.md) records the source-bound
measurement/writer, actual destination relations, both finite consumers and deletion of the old
batch/channel/storage plans. The geometry subdomain now measures and consumes one input, builds
actual geometry before deformation compilation, and closes only material/instance targets at the
destination. Its [qualification](../reviews/2026-11-12-checked-geometry-construction.md) records
writer, edit and lifetime coverage, including a measured batching correction. The final two-round
55-memory-endpoint subset has four repeated gains and no repeated regressions, with 20/55 still
above 3x Assimp in each round. Profile now checks its DAG and local metadata at actual writes,
normalizes directly into final owner buckets, and closes actual destination addresses without
depth/count mirrors or inherited validation work. Its
[qualification](../reviews/2026-11-12-checked-profile-construction.md) records 3,702 passing
workspace tests and two ordinary rounds with zero repeated gains or regressions; 19/55 endpoints
remain above 3x Assimp in each round. Appearance now binds original resource snapshots, checks
local values while writing the two real owners, and closes only actual targets and binding
ownership. Its [qualification](../reviews/2026-11-12-checked-appearance-construction.md) records
3,714 passing workspace tests and two ordinary rounds with zero repeated gains or regressions;
20/55 endpoints remain above 3x Assimp in each round. The final integrated cut now replaces
node/spatial/deformation writers, removes the last central plan/proof and derives reader bounds
from actual owners. The action contract is v13. Its
[qualification](../reviews/2026-11-12-checked-scene-relations.md) records the actual cumulative
Core work boundary and Validate/sizing cancellation tests, 3,750 passing workspace tests,
78 doctests, both consumers, sixteen fuzz workflows/all binaries and strict lint/format. Two
ordinary rounds establish zero repeated gains or regressions, with 19/55 endpoints still above
3x Assimp in each. S3 implementation is complete; S5 and final performance acceptance stay open.

### S4. Simplify resource and detection records at their product boundary

Retain one actual resource acquisition/cache and all declaring-resource relationships. Retain the
document/source evidence needed by the four formats and independent adapters. An optimization may
not replace real source identity with geometry equality or merely omit unsupported/lost input.

Replace `SuccessfulInputManifest` with an observational resource result, such as `ImportResources`.
It owns a primary local resource ID, acquired resource rows, and original admitted dependency
requests with their declaring origin, frozen role/requirement, safe reference, target or typed
unavailable outcome. Resource rows preserve sanitized identity, honest stability, complete-snapshot
byte length and content digest. Distinct authority acquisitions remain distinct local rows even
when their public labels or bytes match. Report-local IDs are neither source-object ordinals nor
Scene resource IDs. Reuse the actual snapshot/content digest; do not hash an encoded resource graph.

Delete semantic quotient classes, canonical multiplicity/order, relation/node transcript encoders,
aggregate manifest digests, negative replay/namespace proofs and proof-only ledger dimensions.
Remove eager immutable-namespace fingerprinting after its last actual proof consumer disappears.
Keep same-session first-failure caching, per-request authorization before cache access, required/
optional loss rules, actual resource/storage/work limits and private expansion cycle/depth guards.
The cache's in-flight Resolving marker alone does not replace recursive dependency protection.

The resource review finds no inspected production consumer of the quotient digest or Replayable
claim. Ordinary primary identity is currently SessionOpaque, so the inspected ordinary route
cannot reach whole-manifest Replayable anyway. This supports retiring an extra product commitment;
it is not permission to fabricate a stable identity or to omit an acquired resource.

Remove the old accessors/types rather than silently change their digest/replay meanings. Update
ADR 0041 and its IO/source/accounting cross-references with this implementation. Persistent import
caches, portable replay bundles, namespace absence proofs and build attestation require a concrete
future consumer; none belongs in this replacement by default. Add no evidence-level switch,
compatibility alias, hidden canonicalizer or new cache product. The admitted geometry task and its
complete-content source evidence remain unchanged.

Detection keeps its existing bounded, order-independent selection and contradiction checks.
Retain selected-format detail and useful ambiguity/failure facts; ordinary success need not own a
full transcript of every unsuccessful detector. Remove that report contract explicitly rather than
replaying the rejected borrowed-candidate ranking experiment as another local performance variant.

Primary scope is `baozi-import` resource graph/manifest, dependency, resource hash, report and scope
modules, plus the proof-only `baozi-io` semantic-identity/immutable-memory code and public consumers.
Verify nested OBJ-to-MTL-to-texture resolution, authorization-before-cache, alias sharing, distinct
authority domains, changed resources across fresh sessions, required/optional failure behavior,
complete-content digest changes, private depth/cycle limits and physical lifetimes. Replace graph
digest/proof vectors with assertions about actual joined resource facts; do not implement the old
encoder inside a new test. No speedup or memory reduction is assumed before ordinary measurement.

### S5. Migrate edits and remove the last unused generic publication product

Move real edit/postprocess execution onto the same direct operation mechanisms and physical owners.
Retain the lean unchanged-operation route. A changed edit stages its replacement privately and
consumes one finish transition after the report and final control are ready; failure leaves the
original Scene untouched. Keep real edit/remap evidence, not a synthetic empty evidence product.

List each remaining production Store caller. Migrate actual supported uses or remove unreleased
general Store APIs with no product consumer. Tests of those APIs are not production consumers.
Delete their generic block-directory, arbitrary publication/retry, detached proof and fallback
machinery when the last actual consumer exits. Preserve the minimal capacity, numeric, control,
physical storage and sharing mechanisms used by Scene/import/edit.

S5's direct-edit replacement and generic-product deletion are implemented and qualified in the
[direct-edit review](../reviews/2026-11-12-direct-scene-edits.md). The same original owner handles
changed and started-unchanged edits; concrete target/corner/face buffers replace encoded evidence.
The obsolete finite backend, fallback graphs, block directories, detached publication APIs and
protocol-only fixtures are removed. The workspace passes 2,990 tests (six manual skips), 52 docs,
strict lint/format, assets 142/one skip, scene nine, fuzz 16/all binaries, ten extracted archives and
the independent-format application. Two memory55 comparisons establish one repeated OBJ preparation
gain and no repeated regression; 19 paths still exceed 3x in each round.

The [final numerical cleanup](../reviews/2026-11-12-numeric-publication-cleanup.md) removes the four
publication-only dimension columns with no production nonzero writer, two unused policy axes and
the one-value private work grant, including their getters/arguments/checks/injected fixture.
Actual Scene/evidence counts, pending work, ordinary sealing, storage shape/live/physical/evidence
budgets and typed causes remain. Workspace 2,989/six skips, 52 docs, maintained consumers/fuzz,
strict lint/format and ten archive products pass. Its two ordinary55 comparisons establish zero
repeated gains/regressions, with 20/19 candidate breaches versus simultaneous reference 18/20.
S5's implementation and numerical cleanup are complete. Final integrated S6 acceptance remains open.

### S6. Qualify the integrated source without changing the target

One source-established diagnostic cut precedes the final campaign. After S5, numerical
`last_completed_phase` has no writer and always returns `None`; remove it while keeping actual
phase-byte accounting and Import session completion. `AccountPoisoned` embeds an entire account
statistics snapshot, but its sole product reader needs only original first evidence. Narrow it to
that original mandatory inert evidence without allocation, keeping all real account state, independent
finalization reason, retained-charge classification and error-source ownership. This deliberately
retires atomic rejection-time statistics from the error accessor/Display/Debug/Eq contract; a later
explicit account snapshot is not the same observation. Qualify it as a separate source unit with
actual poison/control/lifetime tests and ordinary comparison. A smaller error is not itself a
runtime attribution or target win.

This cut is implemented in the [compact runtime diagnostics review](../reviews/2026-11-12-compact-runtime-diagnostics.md).
The existing Poisoned state already guarantees first evidence, so no absent-evidence state or
fallback remains. Operation 342 and the integrated workspace 2,989/six skips pass. Actual native
compiler layouts show default runtime errors 128 → 64 bytes and quarantine errors 112 → 32 bytes,
with the explicit account snapshot unchanged at 112 bytes. Two ordinary55 rounds establish one
repeated large-OBJ pipeline gain (about 5–6.5%) and no repeated regression, with 19/55 still over3x
in each round. All workspace/docs/strict lint/consumer/fuzz/ten-archive checks pass. The diagnostic
implementation is complete. Its [complete qualification](../reviews/2026-11-12-direct-scene-full-qualification.md)
passes every semantic check and all five RSS cases, but both full rounds retain 34/110 timing
breaches (33 repeated). The absolute goal remains open.

Run the parent workspace/consumer/doctest/strict Clippy/fmt/package checks once after the changed
source stabilizes. Use the existing independent-format archive rehearsal. Update docs/examples and
remove superseded APIs, fixtures and abandoned candidates. Commit coherent completed units precisely;
no push, package publication or PR is authorized.

Use the maintained collector, corpus and pinned Assimp 6.0.6. The final source still requires two
complete 14-case/110-lane rounds and the same five Darwin whole-process RSS cases. Every specified
timing median must be at most 1.2x; prescribed RSS medians must be at most 3x. Intermediate attribution is diagnostic; no prewarming, moved
clock, output omission, scalar-width change or throughput substitution can satisfy this criterion.

Run one Cargo/test/measurement activity at a time; use normal Rust build and nextest parallelism,
the existing target directory, and Rust 1.95.0. No sampler or build runs during retained timing.
Use affected subsets between substantive changes and full qualification at the integrated boundary;
do not repeat full campaigns for documentation or inaccessible-code deletion.

### S6 continuation: close Selected output at its actual private constructor

The [current 35-boundary attribution](../reviews/2026-11-12-remaining-scene-cost-attribution.md)
locates one-triangle OBJ's changed construction near 47 µs: planning about 15 µs, actual tables
20 µs and full relations six µs. STL's final relations are only about three µs of its 119 µs import.
Do not delete a validator and claim that all fixed overhead is explained. Keep these diagnostic
spans separate from ordinary acceptance; they include marker/layout effects.

Deepen the existing private Selected constructor as the first bounded source unit. It owns source
binding, real geometry/profile writes, unchanged domain sharing and actual remaining destination
obligations, and yields the existing Scene candidate only when closed. Stop sending its output
through a common fresh/Space dispatcher solely because both return `SceneTables`. Delete replay
over immutable preserved placement/appearance/material/instance/animation arguments only after
the complete Selected writer establishes those correspondences by construction. Cover all existing
multi-target topology/normal/tangent changes, rather than adding a one-triangle or format-specific
backend. Keep changed geometry shape/numerics/precision, morph-base compatibility and actual new
profile owner/address/parent closure. Fresh input and Space keep their actual full relation closure.

Remove the eliminated algorithms' real sizing, scratch initialization and charged actions together;
keep the original cumulative Core/Operation ceiling and accurate attempted/consumed prefixes.
No caller skip flags, inherited proof, count-plan transport, semantic cache, new general checker or
shadow ledger is needed. Preserve typed failures, source/options provenance, cancellation, late
account health, generation and physical storage lifetime. Adapt only meaningful behavior/budget
assertions to actual removed work. Measure the source unit before further profile/staging changes.

The selected boundary now passes the integrated behavior/consumer gates and two ordinary55 rounds;
it has zero repeated gains and zero repeated regressions, with 20/19 paths still over3x. Do not
claim a speedup. Next inspect the still-priced planning/profile construction and STL parser/submission residuals,
using the measured locations and existing negative experiments. Smaller read-only preparation and
extraction need their own current endpoint attribution. Do not repeat broad profile/getter/inline
experiments or adopt concurrency without a real independent kernel and measured crossover.

The [complete Selected qualification](../reviews/2026-11-12-selected-construction-full-qualification.md)
now has 35/34 timing breaches, 33 repeated, and five passing RSS cases. The
[parser/extraction attribution](../reviews/2026-11-12-parser-and-extraction-costs.md) measures actual
STL decode, authoring, profile, submission and table construction separately. Service-loan
entry/close totals about two microseconds for small STL, and direct parser admissions already avoid
those frames. Do not rebuild the entire parser owner for that envelope. Reuse an existing exact
document identity and borrow the unchanged resource table during completion as a separate bounded
source unit; retain real fallback identities, snapshots, fine provenance and original-ID rejection.

### S6 continuation: remove the remaining dynamic edit vocabulary

Postprocess is the sole remaining production user of the Store catalog/domain identities. Its
accounting schema is fixed: Planning, Validation and Publication; Work, ScratchBytes, SceneOutput
and OutcomeEvidence. Use those concrete enums through the existing operation's P/D seam, as Import
already does. Finish and measure the preceding resource-completion unit before editing this slice.

Propagate P/D through Core edit execution, mapping reservations and terminal snapshots, and D
through the original runtime/work/ledger errors. Keep geometry/profile plans, actual Scene tables,
source lineage, candidates and evidence readers independent of accounting labels. Core must not
depend on Postprocess. Expose the fixed Postprocess dimension in its public typed errors so callers
can inspect a work/storage rejection directly.

Delete RuntimeKeys, the Postprocess catalog, domain ownership, vocabulary-creation failures and
dimension-resolution accessors. Then remove the unused Store semantic catalog/domain/key types,
their canonical-encoding tests and dynamic generic defaults from Operation/Core. Migrate real
ledger/source/owner rejection tests to fixed labels; do not retain a dead production vocabulary
for fixtures. Keep the generic RetainedStoreSharePlan and its two real work roles.

This changes labels and diagnostics, not the underlying operation or algorithms. Preserve Planning
staging scratch, Validation output scratch, Publication evidence/snapshot, exact work/storage
ceilings, source-bound sharing, physical release order, original typed errors, callback containment,
control precedence, generation and consuming finish. Operation identity and branded layouts still
reject foreign candidates and reservations; a catalog brand is not their replacement. Update the
assets consumer's actual typed error downcasts and the fuzz/public consumers with the new labels.
Do not add a compatibility facade, second ledger, replacement count plan or new validator.

Qualify the integrated Core/Postprocess/Operation slice with the existing changed/unchanged/Space,
exact/one-short budget, source/owner, cancellation, late poison and lifetime regressions; then run
workspace/docs/strict lint/maintained consumers and archive qualification. Compare the normal
same-path release in two affected 55-path rounds. Current policy/start/planning spans are only
upper envelopes; no speed gain is promised. Final two-round 110-path and five-RSS acceptance still
belongs to the final integrated source, and unmet timing paths require further attribution.

## Concurrency decision

Do not add async or an internal thread pool in this replacement. Multiple independent files can
already be imported on application workers with independent sessions. A later large-file proposal
must name a real independent kernel, retain deterministic errors/merge/limits, and measure its
crossover using the existing workload tools. Binary STL facet ranges and independent glTF accessors
are plausible candidates, not established gains. OBJ lexical state and relative indices need real
dependency analysis before parallel partitioning. Keep the baseline single-file latency goal intact.

## Review and acceptance boundaries

The primary architectural risk is deleting a check without assigning its actual obligation to an
input writer, a final relation algorithm, or a mutable-state/ownership boundary. Use a concise
source-backed obligation map and existing behavior tests; do not build a proof framework or a
Rust-analysis script. Runtime-size reduction is diagnostic, not a prerequisite to compiling a sound
responsibility change. Ordinary latency and memory measurements decide performance qualification.

The four original format-depth units and the independent format remain the scope. Source-only
projected values, invalid explicit IDs colliding with defaults, bad animation targets with valid
samples, insufficient skin palettes, true Validate cancellation, post-submit parser failure and
last-owner release are the distinguishing regression cases. Historical micro-counts and internal
layout corruption matrices do not require reconstructing removed protocols.

The parent goal remains active until its behavioral, package and updated absolute performance
criteria are met. This plan records a chosen replacement and a bounded first delivery; it does not
declare the remaining timing breaches solved.


The fixed edit roles are now implemented and qualified in the
[fixed-role review](../reviews/2026-11-12-fixed-edit-roles.md). The final dynamic Store vocabulary,
its defaults and thin wrapper are deleted; actual ledger/source/account/layout identity and typed
causes remain. The integrated source passes 2,986 workspace tests, 51 doctests, strict lint/format,
maintained consumers/fuzz and the ten extracted archives. Two affected comparisons establish no
repeated gain and one initial large-OBJ preparation regression; its one bounded confirmation has
smaller overlapping deltas and does not resolve the nominal increase. The current source's two
complete rounds have 33/34 timing breaches, 32 repeated; all five RSS cases pass. This closes the
vocabulary cleanup, not the timing goal. Continue from actual remaining responsibilities and
current evidence without reviving rejected array/header/reader/code-layout variants.


### S6 continuation: native whole-scene surface preparation

The whole-scene follow-up identified real caller gating/ID collection but deferred its product
semantics. Settle them for the existing assets application: add `prepare_scene_triangles`, which
walks canonical source primitives directly, prepares surfaces under the original options and
preserves points/lines. Explicit ID selection keeps its current lookup/error/duplicate contract.
Both selections share the existing effect discovery, preparation and one source-bound transaction;
there is no whole-scene backend or trusted validation route. A mixed changed report retains actual
selected targets and final-generation remaps; empty/non-surface-only input closes control unchanged.

Store the actual topology-kind set as compact reader metadata in the immutable geometry owner,
computed at actual primitive writes without a second scan. Expose it through
`ValidatedScene::topologies()` so callers need no preliminary Scene walk. Selected and Space outputs
must keep it consistent by construction. This is not an author-supplied proof or count-plan product.
Remove the assets normal policy's all-ID Vec while retaining its actual format/morph/skin/tangent
rules. The comparison keeps its complete clocks/output/precision and point-only endpoint rule,
using the actual topology set for the old gate. Qualify the feature and same-method performance;
the earlier locating span does not establish a speedup.

After that coherent unit, evaluate the separate current fixed-ledger inventory: only the fixed
Import/Postprocess schemas remain, but eight backing Vecs still carry duplicated labels/maps.
Remove open schema and independently transferable layout responsibilities end to end while keeping
the same numeric owner, real work/storage state, terminal backing and physical lifetimes.
This differs from the rejected array-layout experiment; do not recreate a directory, key trait,
proof product or second ledger. Scope/measure it separately before claiming a latency result.


The independent phase-necessity audit changes the next numerical cut's responsibility decision:
remove the complete numerical phase-byte axis as well. No product configures a phase-specific
byte ceiling or exposes a normal phase-byte query. Production does maintain/check that partition,
and Import Debug/equality and tests observe it; delete those projections and their checks together
rather than calling them unreachable. Preserve aggregate/dimension current/peak/retained totals,
reservation counts, atomic resize/rollback and original source/account/ledger identity. Keep
observer progress, session `DraftBuilt/Validated`, actual leases and payload-before-release.
Remove accounting P/LP, both LedgerPhase enums, all phase maps/counters/snapshot backing and
phase-only API/error branches. Do not replace them with one dummy phase, extra dimensions or a
cache. This deliberately supersedes the earlier requirement to retain numerical phase attribution;
its lost diagnostics and changed real metadata/limit boundaries are accepted breaking changes.
The dense owner can retain three genuine numeric Vecs, without a schema/key trait or second ledger.


The native Scene preparation unit is implemented, cleaned and qualified in the
[Scene surface preparation review](../reviews/2026-11-12-scene-surface-preparation.md). It uses
actual topology reader metadata and canonical primitive enumeration, with no caller ID directory.
The final cleanup removes unnecessary empty-mesh marker steps under the real nonempty-range
construction invariant. Integrated workspace2,991/six skips and all maintained gates pass before
that two-file simplification; final Postprocess330/assets142 and strict lint/format pass afterward.
Two ordinary55 comparisons establish ten repeated unchanged-preparation gains and no repeated
regressions; those preparation paths all fall below3x. Across all affected paths14/15 breaches
remain. No current full110/RSS is inferred from the affected subset. Continue the separately
scoped dense numerical owner and full numerical-phase deletion; the goal remains active.

### S6 continuation: delete numerical directories and phase attribution

The user explicitly extends the responsibility review to all tables and accounting. Existing
storage is not a requirement by itself. Retained Scene tables must serve actual reading or
relations; intermediate tables and accounting projections must justify their own consumers.

The chosen numerical cut deletes runtime key registration, sorting, lookup directories, the
entire numerical phase-byte axis, and independently transferable work layouts. Import and
Postprocess select positions from their closed dimension enums. The original ledger owns work
rows, storage rows and one admitted outgoing dimension buffer. Row labels supply typed error
details without serving as lookup keys. No dummy phase, replacement directory, second backend
or generic key trait is introduced. Observer progress and session lifecycle evidence remain.

Actual linear frames privately own admitted positions and pending suffixes. Duplicate positions
are aggregated within a transaction, including the two real retained-sharing events. Preserve
atomic numerical projection, completed prefixes, unresolved-work rejection and producer exclusion.
Remove the generic checkpoint, interim full capture, generic finish and arbitrary reservation
transition/split products through their final test-only callers; retain unique behavioral coverage
on the real direct operation and physical ownership boundaries.

Reservation admission, resize, classification, rollback and drop keep aggregate/dimension limits,
counts and original Arc/Weak identity. Final capture moves the admitted backing, with its actual
physical lease, rather than producing another keyed result. Final control, first-cause precedence,
source/generation eligibility and payload-before-release remain on their existing owners.
Administrative bytes and exact rejection boundaries follow the actual smaller storage. The lost
phase diagnostics are intentional breaking changes. Implementation and qualification are in
progress; no timing or whole-process memory improvement is established for this cut yet.

### Next table responsibility cuts

After the numerical owner is independently qualified and committed, remove binary STL's
`facet_colors` transport Vec. Its uncolored path never reads the contents. The existing optional
composition pass can read the original fixed records and write the final Face color buffer,
preserving both channel conventions, tint/fallback, existing work/control boundaries and failure
order. No decoder backend, retained source view or new table is required. Qualify separately.

The source inventory also supports a complete representation change for globally empty
deformation input. When all five authoring collections are empty, the same retained deformation
owner can hold its existing seventeen empty columns. Remove the three geometry-sized default
row backings and their construction/relation work. Concrete reads bind the actual Scene geometry
and synthesize the existing logical empty/absent values for valid indices. Store no absence flag,
parallel counts, geometry handle, proof or additional owner. Every nonempty authored batch keeps
its full checked construction and explicit alignment, including independently omitted collections
and `Some(empty)` distinctions.

This change must include semantic/public readers and cursors, actual relation sizing/alignment,
animation zero-width diagnostics, Selected dependency checking and logical snapshot traversal.
The snapshot transcript, provenance owner counts and attachment addresses remain logical geometry
facts. Real closure still executes; default deformation contributes no physical rows to its loops.
Keep the independent physical header, source sharing and actual leases. Empty-owner aggregation
and validation inheritance remain rejected. This is a separately scoped implementation candidate,
with no measured allocation or latency improvement claimed yet.

The numerical cut is implemented and qualified in the
[dense numerical owner review](../reviews/2026-11-12-dense-numerical-owner.md). The integrated
source passes workspace2,920/six skips,30 docs, all maintained consumers/fuzz, strict lint/format
and ten actual archives. Six fixture let-and-return statements are simplified after the full
tests; production is unchanged at that boundary. Initial ordinary55 sampling exposes five
repeated OBJ regressions. Source tracing finds a newly added per-position storage lookup on
work-only service admission. The two-file correction validates the actual local work rows instead,
retaining bounds rejection before polling/effects. Final Operation/Import743 and strict lint
pass. Two final ordinary55 rounds have zero repeated gains/regressions and14/13 breaches.
The initial measurements remain recorded. This closes the responsibility cleanup without an
overall speedup claim. No new complete110/RSS result is inferred. Proceed to the separately
scoped STL transport and default deformation representation cuts above; the goal remains active.

Binary STL's color transport table is removed and qualified in the
[STL staging review](../reviews/2026-11-12-stl-color-staging.md). Existing79 STL tests, strict lint
and formatting pass; the one-file source freeze and same-path two ordinary55 rounds retain all
semantic/precision checks. There are zero repeated gains/regressions and12/13 remaining breaches.
The removed backing has no claimed elapsed-time gain. Continue implicit default deformation;
the complete110/RSS acceptance still belongs to the final current source.

Implicit default deformation is implemented across the writer, actual relations, concrete
geometry-bound reads, semantic cursor/public API, animation diagnostics and Selected dependency
checks. No physical default rows are written for a globally empty source, while logical snapshot
digests/previews and profile2/3/3geometry/16owner/16attachment observations match equivalent
explicit defaults. Full workspace2,928/six existing skips, thirty doctests, strict lint/format,
maintained consumers/fuzz and ten actual archives all pass. The independent source review
finds zero confirmed reachable regression. Its [actual ordinary comparison](../reviews/2026-11-12-implicit-default-deformation.md)
has zero repeated gains/regressions; small-STL import is119.751/116.062us versus16.125/17.666us
for Assimp in the affected campaign. Two further complete110 rounds pass every semantic check
but72/68 paths exceed the updated1.2x target; five same-method RSS cases retain their actual
whole-child results and pass the separate memory limit. The new Selected fixture's initial
Vertex-normal assumption was corrected to the existing Corner generator without changing
production validation or precision obligations. Default-row deletion has no measured speedup.

The user additionally directs referencing mature Assimp implementation patterns rather than
independently designing every ownership mechanism. For the next geometry cut, start with
`repo-ref/assimp/code/PostProcessing/GenVertexNormalsProcess.cpp`: its smooth-normal path reads
existing vertices/faces and replaces only its normal array. Baozi should remove pooled-storage
coupling that forces unchanged-field copies. Decide move/exclusive replacement versus immutable
field sharing from actual current consumers, physical leases and original-Scene error behavior.
A generic sharing framework or universal copy-on-write mechanism is not a prerequisite.

### Assimp-shaped geometry field storage — implemented and measured

Base is `856eecc`. The user confirms that necessary coupling may be replaced outright. Adopt
Assimp 6.0.6's separate field replacement boundary (`GenVertexNormalsProcess.cpp` and `mesh.h`),
using the existing immutable retained owners and final root swap. Keep one representation across
fresh construction, Selected and Space: a five-buffer current directory directly retains complete
attribute and primitive-topology children. Sparse selectors, values and defaults stay one field.
Share actual unchanged children, construct affected/generated/projected children, and retain no
ancestor geometry root. Public contiguous typed slices and original precision remain.

The common types, fresh writer, Selected writer, Space writer and semantic readers are now
implemented. The first Core library check exposed a missing bounded-execution method and a moved
non-Copy primitive access; the parent uses the existing Copy-action interface and captures the
topology before moving the row. The second check passes, with three newly test-only helpers being
removed from production compilation. The full verification and timing results follow below.
Existing test-only Normal/Tangent/Triangulation facades are retired rather than ported as
compatibility implementations. Meaningful field/precision/projection/failure coverage
migrates to the actual selection and retention path. The truthful work contract advances to v16.

Required boundary evidence includes same-source payload address reuse, independent replaced-field
release with surviving branches, both Scene drop orders, F32/F64 and sparse/default presence,
original source-projection errors, topology/Corner remaps, Space correspondence after an edit,
real budget/cancellation prefixes and original-Scene recovery. Measure against the committed
implicit-default-deformation executable before claiming any speedup. Additional field headers,
allocations and share actions are real costs, particularly for small imports.

The field-owned implementation is now fully checked. Workspace nextest runs 2,932/2,932 with six
skips; 30 doctests, strict workspace and consumer Clippy, assets/scene/fuzz consumers, all fuzz
binary checks, formatting and the offline package rehearsal pass. The candidate's two affected
55-lane rounds have 35/55 and 37/55 paths above 1.2x, with no repeated separated gain or loss.
The final two 110-lane rounds have 71/110 paths above 1.2x in each round and 70 repeated paths;
the separate five-case whole-child RSS ratios are 0.625x, 0.753x, 1.828x, 0.930x and 1.552x.
Compared with the previous complete source (72/68 paths above 1.2x), this is not a goal-complete
latency result. The full report and absolute medians are in
`docs/reviews/2026-11-12-field-owned-geometry.md` and its 220-row complete CSV.

The next narrow, Assimp-shaped experiment is bounded contiguous value copying in the fresh geometry
writer. Assimp fills independent arrays in contiguous slices; Baozi currently invokes one control
action per scalar for dense and sparse values/defaults. Use the existing bounded action API with a
maximum 32-scalar chunk and the existing finite pool's atomic tuple check. Keep sparse selectors
and projection selectors' exact per-element coordinates and error order. Change the measured work
envelope to the actual chunk count, retain cancellation at chunk boundaries, and qualify the
affected 55 lanes before any full run. This is a measured writer cut, not a new validation mode or
an async/thread-pool design. If it does not improve absolute medians, keep the correctness-only
change only if its interface simplification is justified; otherwise revert that unit without
touching the field ownership result.

That bounded-copy variant is now measured and rejected. Its corrected workspace run passes
2,934 tests with six skips, but both affected 55-lane rounds have zero repeated separated gains and
zero repeated separated losses. Large OBJ import medians change from 3470.417/3361.417 us to
3336.875/3346.855us, with deltas smaller than the paired IQRs in each round. The candidate is
37/36 paths above 1.2x and 14/14 above 3x. The extra integer-copy helper and changed scheduling
do not justify retention on those results, so their inspected owned production/test patch is
removed; no rejected runtime is qualified as current. The source-accurate existing OBJ growth
test removes its obsolete six-pass/heap-sort assumptions and retains a stricter affine bound.
The [experiment record](../reviews/2026-11-12-bounded-geometry-copy.md) and 110-row affected export
preserve all evidence. The latest accepted runtime remains field-owned geometry.

Next use eight coarse spans on the current accepted OBJ runtime, covering primary text, record
parsing, scene assembly, segment geometry, OBJ authoring/submission, common submission, actual
Core tables and relations. Derive residuals per child before summarizing. These diagnostic clocks
and TLS are explicitly ineligible for ordinary speed claims; no per-line/token/scalar timers or
product controls are added. Attribute large OBJ imports before changing another loop or storage interface.

The [current large-OBJ attribution](../reviews/2026-11-12-current-obj-import-attribution.md)
locates grid128 record parsing at 9.68 ms, paired text preparation at 3.20 ms, actual Core tables
at 1.27 ms and actual remaining relations at 5.85 us. It also confirms release stores that
initialize all sixty-four temporary token descriptors after every document line. The existing
token Vec is document-owned; this separate scan batch was still local to each tokenize call.
Move the same batch to that document owner, with unchanged refill/admission/grammar/control.
No new allocation, representation or backend is needed.

That one-file lifetime correction passes OBJ 195, strict lint/format, integrated workspace 2,932,
assets142 and scene9. Two affected55 comparisons establish five repeated separated gains and no
repeated regression. Large OBJ import changes from 3463.167/3454.313 us to 2955.271/2972.583 us
against Assimp 2533.167/2555.229 us (1.167x/1.163x). Grid128 import changes from
16.688/16.322 ms to 14.706/14.806 ms. Final full110 rounds have 68/65 paths above1.2x,64 repeated;
five same-method RSS cases all pass their separate3x limit. The
[current qualification](../reviews/2026-11-12-obj-document-scan-batch.md) includes actual medians,
before/after deltas and all330 affected/complete round/lane rows. The goal remains open.

### Delete the retained-sharing work protocol

The latest source necessity audit supersedes the earlier narrow keep decision for two sharing
roles. Both actual products assign reference cloning and typed-handle construction to the same
general work row. No independent clone limit, typed-handle limit or live-reference bound consumes
them. The successful Arc clone and inline handle construction have no recoverable extension or
allocator step between them; their post-clone failures belong to the numerical completion protocol.
Actual account/source checks, physical capacity, admitted lease and last-owner release are separate.

Delete `RetainedStoreSharePlan`, the raw sharing plan, `AdmittedShareWork`, both completion roles,
their borrowed frames and owner-bearing partial-completion failures. Derived startup and physical
reservation acquire the original owner through the existing health/action gate directly. Storage
sharing retains its explicit checkpoint and exact source/account/allocation checks, then clones
that actual private allocation. Keep physical counter/action ordering, poison eligibility and
pending-admission rollback; remove only rollback/error branches whose sole cause was the deleted
numerical completion callback. Do not replace the protocol with a one-role plan or another counter.

Once that final production Internal-work consumer leaves, remove `InternalWork`, the Internal lane,
the independently counted open envelopes and their forwarding wrappers. The original numerical
owner retains one producer-open fact and its actual host-owned frame, positions, pending suffix,
duplicate aggregation, strict limits and completion/unwind behavior. Retire tests that instantiate
parallel Internal frames; preserve real cumulative counters, foreign ownership, pending cleanup,
final Validate/control, finite/source coordinates, generation and physical lifetime coverage.
The preparation action contract becomes v17; successful work totals lose two units per former
share event. Exact exhaustion and first-failure boundaries may change with that actual vocabulary.
This is an authorized breaking accounting change, with no performance claim before measurement.

The independent text ownership audit also identifies a subsequent concrete direction: one native
borrowed/acquired conformed-text representation can avoid a decoded copy for unchanged valid UTF-8.
The existing source and session lifetimes must remain distinct for dependency snapshots. Preserve
complete selected-source conformance, logical decoded/line limits, replacement/recovery/source
coordinates and actual acquired-storage budgets. Safe whole-slice UTF-8 conversion still traverses
the source without internal polls; bounded checked line views are another possible interface.
Choose that real control/API boundary before implementing. Historical zero-allocation-before-error
assertions or fixed two-pass counts do not themselves justify keeping redundant storage, and no
unsafe-policy exception, new parser backend or unmetered source rescan is implied by this direction.


The retained-sharing deletion is now complete and fully qualified. All twelve maintained gates
pass:2,923 workspace tests/6skip,30 doctests, strict workspace/consumer Clippy, assets142/1skip,
scene9, fuzz16/allbins, formatting and actual offline archives. The two affected55 rounds have
zero repeated separated gains and zero losses; this is an execution/ownership simplification,
not an established speedup. Two complete110 rounds have70/69 paths over1.2x and68 repeated.
OBJ16384 import is2843.709/2897.438us against Assimp2560.938/2553.312us; grid128 import remains
14243.938/14772.146us against7530.146/7802.020us. All five separate whole-child RSS ratios pass3x.
The [report and330 exported rows](../reviews/2026-11-12-direct-retained-sharing.md) preserve the
actual medians/IQRs, work-contract break and retained physical/control/source obligations.

Next choose one native source-borrowed/acquired byte representation and delete full line starts.
A forward fallible line cursor charges boundary scanning in4096-byte blocks and checked UTF8
conversion for the actual returned line. Safe Rust's final line conversion has before/after
polls and the existing configured line-length bound (default1MiB); it must not claim an internal
4096-byte conversion checkpoint. Replacement metadata owns original raw line/column, independent
of cursor progress. Only actual replacements require acquired decoded storage. Selected-source
conformance and logical decoded/line limits remain; fixed preflight/allocation/two-pass schedules
are deliberately retired. No unsafe exception or whole-source poll-free str conversion is added.


The source-borrowed text unit is now implemented across Import and OBJ/MTL/ASCII STL/PLY. It deletes
full decoded copying on valid input, full line starts, metadata capacity-count replay and the emission
classifier. Actual replacements retain acquired text and original raw line/column. The all-target
workspace check passes; the affected850 run passes848 and exposes only two obsolete metadata-error
projections, both corrected to exact live Ledger limits and verified by targeted tests. The bounded
source review finds one extra linear replacement walk, now deleted in favor of its final absolute
raw coordinate. Final integrated gates and same-path performance qualification are still pending;
this cut has no measured speed result yet. See the [current implementation record](../reviews/2026-11-12-source-borrowed-text.md).


Final text-cut checks now pass:2,924 workspace/6skip,30 doctests, strict workspace and consumer
Clippy, assets142/1skip, scene9, fuzz16/allbins, formatting and offline archive consumers. A narrow
inline-owner size allowance and test-only Copy cleanup close lint findings without runtime changes.
The normal same-path release is building; no text-cut latency/RSS result exists yet. The next
bounded candidate is ordinary canonical payload destruction: actual retained Scene types are
private numeric/string/host-owned containers, while user control/reader/error-producer destructors
have separate boundaries. Withdraw arbitrary-owning-T quarantine from hidden integration before
removing its payload-only catch/forget/outcome protocol. Keep real shared accounts, byte/allocation
caps, final-owner storage-before-refund and remaining counter/construction/terminal errors. This
next cut is not implemented and has no timing claim.


The qualified borrowed-text binary is6642e11f... . Both affected55 rounds pass all semantic/precision
checks, with zero repeated separated gains/losses. Grid import changes14416.041/14293.854us to
14291.979/14258.854us, within paired IQRs. Final full110 rounds have67/68 paths above1.2x and66
repeated; goal remains open. Same-method whole-child grid RSS changes28,655,616→25,378,816bytes;
large repeated OBJ changes16,809,984→16,269,312bytes. These are independent three-child RSS medians,
not two-round matched memory attribution. Keep the native representation and removed duplicate
owners without claiming a latency win. The [final report and330 exported rows](../reviews/2026-11-12-source-borrowed-text.md)
retain exact absolute values, deltas, IQRs and ratios.

Before the separate canonical payload release cut, test the concrete short-line overhead introduced
by the fallible cursor: one extra DecodeWork admission and poll per line. Admit boundary discovery
and checked-record work together at the existing4096-byte frontiers, retaining explicit polls for
long atomic checked conversions and final control. No new frame/role/policy or unmetered scan is
needed. This narrower source-backed candidate remains unimplemented and requires its own ordinary
same-path comparison against the just-qualified borrowed-text executable.


The checked-line byte-frontier batching variant is measured and rejected. Affected850 tests and
strict lint/fmt pass; two ordinary55 rounds pass all semantics/precision but establish zero repeated
separated gains and two repeated extraction losses. Grid32extract changes51.833/51.813→55.376/
55.396us; grid128extract changes840.854/849.104→909.292/911.938us. Import improvements do not
separate in both rounds. The exact two-file owned patch is reversed after candidate hash checks;
the accepted runtime remains006793b. The [rejection record and110rows](../reviews/2026-11-12-borrowed-line-work-batches.md)
preserve all absolute values. Proceed with the separately scoped canonical payload-release cut;
do not retain the rejected work schedule or relabel its performance as accepted.


The canonical payload-release cut is implemented. Hidden generic integration explicitly supports
concrete host-owned storage and withdraws arbitrary payload-destructor quarantine. Payload and
private checked-counter release catches, the destructor-derived reason/outcome/observer, and four
obsolete tests are removed. Real counter-error lease/attribution retention, actual source/account/
sharedcaps/final-owner order and genuine extension disposal remain. Initial workspace passes2,920
with6skip; remaining maintained gates are running. No performance claim exists yet. Broader account
action/event-domain replacement remains separately specified; do not merge unmeasured runtime cuts.


Canonical payload release now passes all twelve maintained gates and final Operation257. Two
ordinary55 comparisons pass semantics/precision with zero repeated separated gains/losses.
Final110 rounds have68/66 paths above1.2x and65 repeated; five separate RSS cases pass3x.
OBJ16384import2843.854/2877.896us vs2537.396/2516.896us; grid128import14366.709/14504.354us vs
7615.270/7680.104us; GLB32import519.042/514.292us vs159.292/158.270us. No elapsed-time win is
claimed. The [report and330 exported rows](../reviews/2026-11-12-canonical-payload-release.md)
preserve all exactvalues/IQRs. The next ordinary-account cut removes applicationfault/event/action
protocols with nativeMutex/invariant semantics, realcheckedcaps/rollback/lastowner and typedlocal
completion errors; no replacementfaultlatch or quarantineevidence product is planned.

The ordinary physical-account cut is now fully checked and measured. It removes application
quarantine, action/preflight capabilities, event domains and account locks over numerical completion.
One native counter mutex retains actual shared limits and single-use rollback; local completion
preserves its original typed Ledger cause. All twelve maintained gates pass: 2,922 workspace tests
with six skips, 30 doctests, strict lint/format, public consumers, fuzz and actual archive acceptance.
The two affected 55-path comparisons establish zero repeated separated gains and zero regressions.
Retain the simpler contract without claiming an elapsed-time improvement. The
[report and 330 exported rows](../reviews/2026-11-12-ordinary-physical-account.md) include absolute
medians, before/after deltas and IQRs. Final 110-path rounds have 70/65 paths above 1.2x, 65 repeated;
all five separate RSS ratios pass 3x. OBJ16384 import is 2898.188/2842.146 us against
2599.792/2548.854 us (1.115x/1.115x); grid128 import is 14249.084/14369.376 us against
7644.958/7709.875 us (1.864x/1.864x). GLB32 import remains 3.411x/3.371x. The goal remains open.

Source reads identify the temporary detection-candidate vector as a duplicate of the frozen
registry view, and repeated document-default provenance as a separate native storage opportunity.
Neither is a measured speedup. First locate current startup, parser/authoring and concrete domain
writer costs on the qualified ordinary-account source. Do not reopen rejected short-line batching,
geometry-copy chunks, full LTO or the already priced empty-domain header representation.

The current-source 32-span capture now passes all 92 original output/precision observations.
Grid128 spends about 9.09 ms in record parsing, 1.28 ms in concrete tables, 15.5 us in profile
construction and 5 us in remaining relations. The
[attribution and 154 exported rows](../reviews/2026-11-12-ordinary-account-cost-attribution.md)
include per-child residuals and explicitly exclude ordinary timing claims. Do not prioritize a
profile-default representation rewrite for this several-millisecond gap. First test whether the
existing document-owned 64-token batch can directly serve short records, spilling only actual longer
records into the existing token vector. Keep token/decode admissions, grammar, original coordinates,
recovery and bounded long-record behavior; ordinary paired qualification decides retention.

The direct token-batch variant is measured and rejected. OBJ 197, strict lint and formatting pass;
both ordinary 55-path rounds pass all original outputs/precision but establish no repeated gain
or regression beyond both IQRs. Grid128 import changes 14213.771/14300.271 us to
14013.542/13953.604 us; extraction changes 831.104/839.792 us to 839.480/850.917 us. The added
active-view/spill state is not justified by an established latency benefit. The exact two-file
owned patch, including its experiment-only test, is reversed after hash checks. The
[rejection and 110 rows](../reviews/2026-11-12-direct-obj-token-batch.md) retain actual medians/IQRs.
Accepted runtime remains `bd392e9`; no complete 110/RSS campaign runs on this rejected variant.
Before another parser change, locate the cost of per-record nonempty admissions and empty poll
services using a diagnostic-only same-binary intervention with original output/precision checks.
Disabling those services is an attribution control, not an allowed production implementation.


The same-binary record-service intervention is complete: all 414 original output/precision checks
pass. Skipping nonempty admissions and empty polls reduces grid128 import from 14663.584/14572.438
to 13127.021/13146.938 us. These modes intentionally violate production budget/control obligations
and remain diagnostic only. The [attribution and 54 rows](../reviews/2026-11-12-obj-record-services-attribution.md)
show that this service layer cannot explain the remaining several-millisecond Assimp gap. Next use
current-source native CPU sampling and compare Assimp's actual scanner/numeric/index algorithms.
Do not prioritize more small allocation/account changes without a measured cost share.


Current-source native sampling locates slash character search/comparisons at 8.25%/8.72% of grid
import CPU, versus 3.92%/4.13% for float conversion. The native one-element delimiter-set pattern
now passes 196 OBJ tests, strict lint/format and two ordinary 55-path rounds. Grid128 import
14245.021/14270.021 becomes 13442.959/13325.729 us, compared with Assimp 7524.229/7527.333 us
(1.787x/1.770x). Both import and pipeline gains exceed both IQRs in both rounds; no repeated
regression is found. Retain the two-line change; no additional parser state or changed grammar/work
contract. The [report and 110 exported rows](../reviews/2026-11-12-obj-reference-delimiter.md)
record actual medians. Continue with concrete text conformance/line traversal duplication, which
occupies 18.64%/19.33% in the previous CPU sample. Rejected short-line work batching stays rejected.


Safe 16-byte ASCII reduction at the sampled scalar preflight loop now passes 851 related tests,
strict lint and format checks; the generated release contains actual NEON comparison/reduction.
Two ordinary 55-path comparisons establish one repeated grid-import gain and no repeated loss:
13437.521/13311.458 becomes 12895.583/12794.687 us, Assimp 7605.001/7456.270 us (1.696x/1.716x).
Retain the local change without changing text/control/storage semantics. The
[report and 330 rows](../reviews/2026-11-12-text-ascii-block.md) include two new complete 110-path
rounds: 69/68 exceed 1.2x, 67 repeated; five separate Darwin RSS cases pass 3x. Current CPU
sampling for shared GLB and tiny STL plus a bounded necessity audit of parser per-element terminal/
session checks will decide the next intervention. A full record-cursor rewrite is still unmeasured.


The pure scalar/admitted-vector preflight deletion is measured and rejected. Import 476, strict lint
and formatting pass; two ordinary 55-path rounds pass all outputs/precision but establish zero repeated
gains and one GLB32 extraction regression: 11.813/11.272 becomes 13.625/13.646 us. Reverse only the
six exact owned source/test/ADR paths after matching candidate hashes; accepted `6ad747d` is restored.
The [rejection report and 110 rows](../reviews/2026-11-12-parser-element-mutation.md) record actual
medians. No new full campaign runs on the rejected binary. The semantic necessity audit remains
an opportunity, not an adopted API. Follow the measured GLB charge/poll entry cost next.


Aggregate counters now quantify the current GLB callback frequency: three GLB1 and three GLB32
fresh pipelines pass original geometry/precision checks with deterministic counts. GLB32 performs
17,847 direct charge/poll calls for its 3,012-byte input: 14,200 WorkUnits charges and 3,477 empty
polls. The [count report and 34 class rows](../reviews/2026-11-12-gltf-work-admission-counts.md)
are diagnostic only; no service is skipped and inserted atomics disqualify timing. The next cut
must distinguish immediate arithmetic/limit refusal from repeated state/layout/poll work without
introducing another ledger or deferring budgets. Reuse the existing bounded control mechanism.


Single-transaction array and native-slice admission variants each pass 732 related tests, strict
lint/format and two ordinary 55-path comparisons with all outputs/precision. Neither establishes a
repeated gain; the slice has one repeated OBJ16384 import loss (2857.855/2874.750 becomes
3030.208/2998.250 us). The [joint rejection and 220 rows](../reviews/2026-11-12-work-admission-variants.md)
record all values. Reverse only the ten owned source/test paths; accepted `6ad747d` is restored. The bounded
source review is cancelled after rejection, with no claimed verdict. Do not repeat equivalent
sharing variants. Next partition actual control-poll and numerical-ledger costs in a diagnostic-only
accepted-source binary; no service omission is a production implementation.


The accepted-source control/ledger partition completes 552 original cold output/precision checks,
then 72 warmed children execute 18,720 complete pipelines with identical observations/scalar widths/
output sizes within each child. GLB32 warm import 291.609/299.269 us becomes 264.312/257.015 us
without numerical validation/update and 252.276/248.639 us without both root services. These are
intentional diagnostic omissions, not adoptable code or ordinary speedups. Cold differences vary
substantially, so do not infer additive cold cost. The [partition report and 168 rows](../reviews/2026-11-12-gltf-service-partition.md)
retain both methods. Callback work outside completion still takes 236.441/242.731 us normally and
195.979/193.067 us with both services omitted. Next price 18 coarse glTF-native phases to locate
that residual before another intervention. Main runtime remains `6ad747d`.


Eighteen glTF-native coarse boundaries now complete 18 warmed children/4,680 original full
pipelines with identical per-child observations/precision. Current GLB32 admission takes
65.130/62.758 us, typed decode 21.710/21.992 us, source association 71.378/71.979 us and geometry
normalization 32.701/33.598 us. The [stage report and 300 rows](../reviews/2026-11-12-gltf-current-stages.md)
are diagnostic only; nested spans are not additive savings. The next algorithmic source cut must
target repeated owner/accessor closure construction rather than another generic counter-sharing
variant. Keep exact identities/ranges, owner coverage, extras and actual budget/cancellation.


JSON duplicate keys now use only the current object's active suffix and reuse parent-prefix scratch.
Remove global object IDs and document-wide sorting. Import's fallible sort gains a native admitted
range operation; existing whole-vector sort reuses it. All 1,033 Import/glTF tests, strict lint and
fmt pass. Fixed 55-path comparisons establish zero repeated gains/losses; a separate valid GLB object-
count comparison establishes a repeated 4,096-object import gain: 1592.104/1586.375 becomes
1031.104/1042.292 us, about 35%, with no repeated loss. Retain that demonstrated scaling benefit
without claiming a fixed GLB32 win. The [report and 336 rows](../reviews/2026-11-12-object-key-stack.md)
include new complete 110-path rounds (68/69 above 1.2x, 68 repeated) and five same-method RSS passes.
Keep this unit frozen while the separate source-ordered final-parent draft is prepared and tested.

The source-ordered final-parent candidate is now tested and rejected. It removes both intermediate
owner/source representations and passes 546 glTF cases plus strict lint/fmt, but two ordinary55
rounds find no repeated affected GLB import/pipeline gain. GLB32 import changes from
495.479/530.667 to509.771/530.333us against169.938/157.416us Assimp; one unrelated OBJ prepare
gain is not attributed to this algorithm. All eight owned paths are hash-verified and restored to
`f3fb9ac`. The [decision and110-row export](../reviews/2026-11-12-source-ordered-association.md)
preserve the failed candidate; no graph/count/fill implementation is adopted. Continue actual
dependency-sharing and parser-work-necessity analysis, and separately qualify the bounded
unescaped schema-key comparison. The1.2x timing goal remains open.

The separate guarded schema-key byte comparison passes558glTFtests and strictlint/fmt but its
two ordinary55rounds show zero repeated endpoint gains or regressions. GLB32import
539.062/527.479 becomes548.083/547.125us against165.728/162.417us Assimp. Restore its two
owned paths after candidate-hash checks; the [decision and110rows](../reviews/2026-11-12-schema-key-bytes.md)
retain the counterexample and exact measurements. Next implement truthful Source dependencies
through the existing provenance parent pool, eliminating repeated closure references at both
producer and retained-owner boundaries. Direct attachment semantics change explicitly;
Source identities/metadata and actual Operation meaning stay intact. Core/glTF drafts are isolated
and have no compile/test/performance qualification yet. No repeated batching ABI experiment is reopened.

Current-source scaling attribution now completes9,360warm diagnostic pipelines and36original
output/precision validations. The [scaling report and600stage rows](../reviews/2026-11-12-gltf-source-scaling.md)
distinguish shared1024's2.28ms source association and1.05ms each formatgeometry/Coretables from
unique256's2.00ms JSON admission and0.98ms typeddecode. A separate normal reference round validates
all8new import/pipeline paths; shared1024import is6730.083us against739.980us Assimp, unique256
4878.125us against1156.104us. These are reference/diagnostic facts, not a candidate win. NativeSource
dependencies stay the next isolated structural change; repeated schema lookup/index/decode work
remains the following question. Final fixed110/1.2x goal is still open.

NativeSource dependencies now pass all12maintained checks, including workspace2933/6skip,
30doctests, strictlints, assets142/1skip, scene9, fuzz16/bins and ten actualarchives/offlineconsumers.
Source authoring gains borrowed actualdependencies in the same parentpool; public Sourcekind and
identity/metadata remain, while directglTFroots become compact. Full effective-source expectations
and actualOperationparents remain tested. Two ordinaryscaling8rounds confirm4shared256/1024
import/pipelinegains: shared1024import6848.021/6983.480 becomes5665.854/5672.938us. Diagnostic
association2276.077/2295.733 becomes1133.841/1147.248us; JSON/geometrycosts remain.
The [implementation and726rows](../reviews/2026-11-12-native-source-dependencies.md) retain fixed55
and scalingevidence, breakingsemantics and gridextract's854.250/844.542→915.625/913.105us tradeoff.
Retain the truthful model and measured scalinggains; immediately qualify the independentconsumer
denseF32/F64stream copier to address extraction, then separately assess sameSHAASCIIspaningress.
Neither draft is timed yet, and no newfull110/RSS or1.2xgoalcompletion is claimed.

The consumer-native dense extraction cut is now validated and measured:144assets tests/1skip,
strictconsumerlint/fmt pass; two ordinary55rounds confirm8gains/0loss. Grid128extract
901.626/904.792 becomes93.542/93.188us versus541.084/525.125us Assimp, resolving the Source
tradeoff through actual typedloops over existingpublicdata. All binding/allocation/copy/transform
work stays timed; sparse/default paths remain general. The [report and330rows](../reviews/2026-11-12-native-dense-extraction.md)
include two complete110rounds:60paths above1.2x each,58repeated; five same-methodRSS cases pass.
Currentgrid128pipeline is12907.334/12950.271us versus8279.938/8416.750us; GLB32import
482.042/490.896us versus156.312/153.854us. Import/changedprepare costs remain; independently
qualify sameSHAASCIIspans next. Finaltiminggoal remains open.

The sameSHA≤64borrowedASCIIspan candidate passes565glTFtests and strictlint/fmt but is rejected:
two55fixed and two8scaling comparisons show0repeatgains/0loss. Shared1024import5750.292/5754.208
becomes5750.979/5758.375us; Unique256nominalchanges do not separate twice. The
[decision and126rows](../reviews/2026-11-12-json-key-hash-buffering.md) retain realhashstate/control/
rawlimit tests and source. Both owned paths are candidate-hash verified and restored to635b94a.
Next audit reuse of scanner member classification in typed decoding and actual closedCorewriter
containment necessity; no repeatedSHAingress or oldstorage/execution experiment is reopened.

The standalone shared-member-tag candidate is now rejected after 564 glTF tests, strict lint/fmt
and two fixed 55-path plus two scaling 8-path comparisons: zero repeated gains or losses. GLB32
import changes from 497.125 / 489.209 to 496.438 / 496.250 us. All three owned paths are
hash-restored; the [decision and 126 rows](../reviews/2026-11-12-json-member-tags.md) retain the result. A fresh
[current-source CPU profile](../reviews/2026-11-12-json-current-cpu.md) puts Unique256 syntax at
33.02% / 33.05% and typed decoding at 19.80% / 19.72%; JSON-key SHA compression is only 1.50% / 1.44%.
Next test one bounded native projection per declaration object, removing repeated traversal and
per-candidate service calls together. No hash-backend or scalar-equality retry is selected.

The [current OBJ CPU profile](../reviews/2026-11-12-post-dense-obj-cpu.md) locates representative
dominant inlined offsets in the ASCII token-body loop. The next OBJ candidate replaces complete
token collection plus interpretation with a single advancing record cursor. Under the authorized
break, remove whole-record lexical-before-semantic failure priority and private 64-token transcripts;
an unvisited suffix error need not override an encountered field error. Delete the old descriptor
array/vector, replay, slash splitting and text-integer route rather than keeping a fallback. Preserve
whole-selected-surface text conformance, successful grammar/numeric precision/source coordinates,
actual bounded work and storage guards, the existing first-trusted terminal rule and real face-event
cancellation. Document changed multiply-invalid-input behavior; migrate only obsolete transcript
assertions and retain real rejection/release/no-publication checks. The isolated implementation has
not yet been compiled or timed. Main runtime remains `635b94a`; the 1.2x goal remains open.

Native declaration-object projection now passes 565 glTF tests, strict lint/fmt, assets 144/1 skip,
glTF conformance 8/1 skip and fuzz library 16. The combined member representation plus one bounded
traversal per Accessor/sparse/Buffer/BufferView removes repeated lookup work and service calls.
Two paired scaling rounds establish three gains with no repeated regression: Unique256 import
4,697.021 / 4,694.292 becomes 4,451.042 / 4,303.521 us; its pipeline also improves. Fixed 55-path
results have no repeated gain or loss. The [report and 346 rows](../reviews/2026-11-12-json-object-projection.md)
include two complete 110-path rounds with 59 / 62 paths above 1.2x, 59 repeated, and five RSS passes.
Retain this demonstrated scaling benefit while keeping the fixed small-GLB limitation explicit.
The independent OBJ streaming cursor passes its 203 format tests and strict format lint/fmt;
combined workspace validation is running. No OBJ cursor timing is available yet.

The direct OBJ cursor is now rejected after three measured variants. Its initial implementation
passes 203 OBJ tests and the combined workspace 2,943 tests/6 skips, 30 doctests, strict lint/fmt,
but has six repeated OBJ regressions. Matching CPU samples locate 28.18% / 29.15% in three new
per-byte helper functions. Extracting chunk admission and ordinary inline hints leaves the calls;
requiring the four tiny helpers inline removes their actual reference-loop calls, yet Grid128 import
still changes from 12,833.792 / 12,854.542 to 14,084.083 / 14,093.083 us, a repeated regression.
All seven owned paths are hash-checked and restored to `1c62f1b`; no fallback remains. The
[decision and 378 rows](../reviews/2026-11-12-obj-record-cursor.md) preserve the failed variants,
verified behavior and exact CPU/assembly limits. Return to accepted-source text/line processing
and qualify a concrete native change there. No direct-cursor speedup, full matrix rerun or 1.2x
completion is claimed.

Bounded safe UTF-8 line windows now establish three repeated gains and no regression in two
55-path comparisons. Short lines borrow one checked window instead of repeating safe conversion
and service calls; long crossing lines keep the original safe conversion, and actual replacement
text reuses its owned `str`. No unsafe code, line directory, new dependency or owner is added.
Grid128 import changes from 13,156.187 / 12,808.459 to 11,981.188 / 11,843.688 us; OBJ16384
import becomes 2,640.708 / 2,652.438 us against 2,498.979 / 2,501.458 us Assimp. The
[report and 346 rows](../reviews/2026-11-12-text-line-windows.md) retain the paired results and two
complete 110-path rounds: 58 / 57 paths exceed 1.2x, 55 repeated, and five RSS cases pass. Complete
workspace 2,937 tests/6 skips, 30 doctests, strict lints/fmt, assets 144/1 skip, scene 9, fuzz 16/bins,
ten archives and all selected offline registry-consumer build/execution cases pass. Retain the
measured text reduction. An isolated follow-up may use
the frozen profile's actual newline policy and the standard library's byte delimiter search;
it has no build/test/performance result yet. Current fixed small-STL and changed preparation
costs need separate native CPU attribution. The 1.2x goal remains open.

The profile-specific standard-library LF-search candidate passes all 852 affected tests and strict
lint/fmt, but two paired 55-path rounds find zero repeated gains and two OBJ16384 regressions.
Import changes from 2,716.605 / 2,720.375 to 2,808.209 / 2,843.500 us; Grid128 has no qualified
gain. Matching release assembly still calls the general CharSearcher entry. Both owned paths are
hash-checked and restored to `b7aa582`; no profile flag/scanner is retained. The
[decision and 126 rows](../reviews/2026-11-13-text-profile-newline.md) retain the result. Current
post-window CPU attribution supports separating hot parsing from fresh-child fixed cost; prepare
bounded current-source coarse spans for the latter before another implementation change.

### Small first-import attribution: actual construction domains (2026-11-13)

The [first-use report and 520 summary rows](../reviews/2026-11-13-small-first-import-spans.md)
separate fresh imports from repeated public calls and whole-process footprint.
Two twelve-span rounds and two twenty-span rounds each complete 184 original
output/precision checks; the public cold/warm diagnostic completes 72 children,
18,792 imports and 72 matching first/final full Scene digests. These are diagnostic,
not ordinary latency. STL1 remaining relations take about 1.9/2.0 us, while actual
profile construction takes 8.75/8.90 us and singleton node compilation 4.25/4.29 us.
The next isolated candidate removes Import's copied/sorted/completed owner table
by providing borrowed defaults to the final Core writer. A separate singleton
candidate removes general forest scratch/traversal for the exact trivial shape.
Neither has passed compilation or ordinary timing yet. Accepted runtime remains
`b7aa582`, with full110 58/57 above1.2x and five separate RSS passes; goal open.

### Owner-default writer candidate rejected (2026-11-13)

The complete fourteen-file Core/Import unit removes copied/sorted/completed owner
authoring tables and passes2941 workspace tests/6existing skips,30docs,strict
alltarget Clippy andfmt. Both normal55fixed rounds and both8dependency rounds
find0stablegains/0stablelosses. STL1 changes104.625→100.645us and102.708→102.416us,
versus16.355/15.208us Assimp. The [decision and126pairedrows](../reviews/2026-11-13-profile-owner-defaults.md)
record the result. All14owned source files match their frozen treatment hashes
before exact restoration to accepted`b7aa582`; no defaults API remains. No new
full110/RSS campaign on the rejected unit. Next measure the separate singleton
compiler, then empty-domain owners; continue attribution rather than retaining
an unearned public metadata/validation interface. The1.2xgoal remains open.

### Exact singleton compiler candidate rejected (2026-11-13)

The private exact-shape compiler deletes five scratch buffers and ten actions,
while preserving the retained writer and real limits/control. After migrating
five allocating-scratch fixtures to real forests,747Core/4existing skips and37
Import boundary tests,strictCoreClippy/fmt pass. Both55fixed and both8dependency
rounds find0stablegains/0stablelosses; STL1 changes111.104→113.625us and
101.063→99.980us. [Decision and126rows](../reviews/2026-11-13-singleton-node.md)
preserve all values. All5owned paths are hash-checked and exactly restored;
accepted runtime remains`b7aa582`. No new full110/RSS on the rejected candidate.
Continue direct public-import CPU/fault counters, excluding snapshots/output,
and the independent empty-domain header deletion; the1.2xgoal remains open.

### Empty-domain owner candidate rejected (2026-11-13)

The complete ten-file unit removes two actual empty shared-header allocations,
zero-capacity construction/admission jobs and empty edit sharing. Core747/4skip,
Import/postprocess808/2skip,strictCoreClippy/fmt pass. Both55fixed and both8dependency
rounds find0stablegains/0stablelosses; STL1 changes110.500→101.146us and
103.626→120.562us. [Decision and126rows](../reviews/2026-11-13-empty-domains.md)
retain the result. All10owned source paths match frozen hashes before exact
restoration to accepted`b7aa582`; no empty wrappers, revised byte definitions or
checkpoint schedule remain. No full110/RSS rerun on rejected source. Next directly
measure CPU/fault deltas around publicread_bytes on accepted uninstrumented source,
excluding snapshot/destruction/output. The first-use cause and1.2xgoal remain open.

### Public-call CPU/fault attribution (2026-11-13)

Accepted uninstrumented-source counter capture passes72freshchildren,4968imports
and72first/final fullSceneDigest/geometry/precisionpairs. STL1 first call is
115.729/106.479us wall,79/72us userCPU,37/34.5us systemCPU and67/67minor faults;
repeated calls are11.760/12.386us with0faults andnearly0systemCPU. The
[168row report](../reviews/2026-11-13-import-cpu-faults.md) excludes snapshots,
destructors and output from counters, reports empty calibration without
subtraction, and marks every observation diagnostic-only. Cold userCPU also
increases substantially, so faults are not the entire explanation. Next use one
identical binary's no-import text/stack pretouch contrasts to classify the cost;
no hidden warmup or ordinaryclockchange is proposed. Goal and accepted runtime
remain unchanged.

### Text/stack contrast and Assimp counter control (2026-11-13)

One identical accepted-source diagnostic binary passes288children/19872imports
andfullSceneDigestpairs across no-import text/stack/neither/both pretouchmodes.
STLimport68minor faults/32us systemCPU becomes5–5.5/3.5–4 afterreadonlyTEXTtouch;
stackalone retains64/28.5–30.5. Pretouch itself incurs199/207faults outsideclock,
so this locates cost and never qualifies as anoptimization. UnmodifiedAssimp6.0.6
staticlibrary diagnostic passes368originalchecks:STLimport12.521/11.938us4faults,
wholepipeline33.916/34.895us28faults;OBJ1import787/751.854us1036faults. The
[896+112row report](../reviews/2026-11-13-import-text-pages.md) preservesmethodsandlimits.
The bounded initialization comparison findsno newcheapdutydeletion:registrations,
compiledoptionsandaccountfactory arealreadyplanowned. Continueactualfirst-touch
function/userwork attribution; donotmoveclock,warmuporrevive3rejectedcuts.

### Line-boundary masks rejected after one bounded repair (2026-11-13)

The16-byte retained-mask cursor passes852relatedtests/strictaffectedlint/fmt,
but both55fixed and both8dependency rounds find0stablegains/losses. Matchingasm
reveals a general64-byte loop despite boundedinput; one actual`&[u8;16]`repair
removes that loop andpassesTextcontract/lint/fmt. Its independent55/8rounds again
find0stablechanges:Grid128import11845.854→11891.208us and11895.396→11800.396us.
The [252row decision](../reviews/2026-11-13-line-boundary-masks.md) retainsbothvariants.
All2ownedpaths arehashchecked/restoredtob7aa582; no maskstate ornewscanner remains.
Next independentlycheckonefilepayload-independentfactorycode sharing,then bounded
contiguousfinite-writer actions; nofull110/RSSonrejectedsource,goalopen.

### Payload-independent factory helpers rejected (2026-11-13)

Theonefiletwohelperextraction passes256Operationtests/strictlint/fmt. Actual
linkedsharingexists:eightcallersperhelperaddress,twomonomorphspermethod;named
factory/helper/wrapper/closure spansgrow159244→173028bytes. Both55fixed and8
dependencyroundsfind0stablegains/losses;STL1import102.271→88.188us and
105.167→104.166us. The [126row record](../reviews/2026-11-13-retained-factory-envelope.md)
retainsstaticlimitsandordinarydata. Theoneownedfileishashchecked/restored;
nohelpers/inlineattributesremain. Donotrevivethelargeexecutororinlinesweeps.
Next qualify128scalarcontiguousfinitewriteactionswithactualreducedworkadmission;
sourceprojectionfullprecheck/bounds/controlremain. Acceptedb7aa582andgoalopen.

### Contiguous finite span actions rejected (2026-11-13)

The4file128scalarFLOATwriter+actualceilworkadmissionunit passes747Coretests/4skip,
strictCoreClippy/fmt. Fullprojectedsourceprecheck/selectoractions/integersremain.
Both55fixed and8dependencyroundsfind0stablegains/losses;Grid128changes11834.501→
11694.062us and11834.104→11607.251us,belowbothIQRstwice. The
[126row record](../reviews/2026-11-13-finite-span-actions.md) retainsvalues/contracts.
All4ownedpathsishashchecked/restored;nochangedfiniteactionsremain. Next test
glTFJSONduplicatekey exactlexicalsortinginstead ofperbyteSHA256partitioning;
sourcecontentdigestsremain. No full110/RSSonrejectedsource;acceptedb7aa582,goalopen.

### Exact decoded-key sorting qualification (2026-11-13)

The two-file glTF candidate deletes private per-key SHA partitions and 32-byte
digests, sorting the existing active-object suffix by exact decoded scalars
instead. Adjacent equality retains the earliest later duplicate's raw range;
real source digests, admission, bounded cancellation and physical release remain.
It removes 167 net source lines. Both 55-path fixed and eight-path dependency
comparisons have zero repeated gains or regressions. The existing 4,096-object
import improves from 1,062.375 to 848.979 us and 1,029.209 to 843.772 us, exceeding
both IQRs twice; Assimp is 337.938 / 334.312 us. The
[report and paired/full rows](../reviews/2026-11-13-json-lexical-keys.md) preserve
the scope of that 20.1% / 18.0% gain.

Two complete 110-path rounds still have 57 paths above 1.2x in each, with 55
repeated paths; all five separate RSS cases pass 3x. Current memory GLB32 import
is 464.021 / 471.250 us against 154.646 / 152.625 us, and Grid128 import is
12,018.250 / 12,012.604 us against 7,503.958 / 7,425.812 us. The frozen candidate
passes 2,935 workspace tests with six skips, 30 doctests, strict workspace and
consumer lint/format checks, 144 assets tests with one skip, nine scene tests,
16 fuzz tests and all fuzz binary checks. Ten real archives pass the offline
registry rehearsal, including eight independent-format/owned-output tests.
Retain this candidate. Continue current-source glTF CPU attribution and the
bounded Assimp algorithm comparison after this qualification. The 1.2x
goal remains open; this scale-specific gain does not close the ordinary gap.

For subsequent private-format experiments, use affected parser tests and relevant
public consumers first. Repeat workspace, archive and independent-format checks
when shared contracts change or a concrete failure justifies them; complete them
again for the final accepted state. Rebuilding every consumer and archive after
each isolated byte-loop change is not an attribution step. Keep the ordinary
paired comparisons, frozen source identities and actual correctness boundaries.

### Current glTF CPU and rejected ASCII-run treatment (2026-11-13)

Eight current-source public-import CPU roots complete successfully with exact
exclusive leaf accounting. Visible string ancestry is 16.09% / 17.38% in
Object4096 and 6.85% / 7.23% in Unique256. The
[current attribution](../reviews/2026-11-13-post-lexical-gltf-cpu.md) separates
scanner, typed decoder, geometry, format source-profile and Core profile work;
it is hot diagnostic evidence, not cold latency or removable-time accounting.
Assimp also uses DOM then typed objects, with scalar interpretation retained
in the DOM; there is no established redundant whole parsing phase.

The bounded ASCII-run candidate passes 563 glTF tests and strict lint/fmt,
with zero concrete bounded source-review findings. Both fixed55, dependency8
and object3 ordinary rounds have zero repeated gains or regressions. Object4096
changes 851.271 to 806.604 us and 865.062 to 798.979 us, within paired IQRs;
Unique256's 128.542 / 144.583 us nominal decreases are also within dispersion.
The [rejection and 132 rows](../reviews/2026-11-13-json-ascii-runs.md) retain
the exact result. Both owned source/test paths are hash-checked and restored.
No new complete110/RSS claim belongs to this rejected implementation.

Accepted runtime remains `8e2dbde`. Next audit the product necessity and real
consumers of mandatory complete owner provenance, preserving actual resource
identity, authorization, precision, raw payload and semantic error duties.
Do not merely re-label existing source-sort/cache/executor experiments, or
derive removal authority from a CPU percentage. The 1.2x goal remains open.

### Replace universal provenance with direct facts (2026-11-13)

The product/consumer/Assimp audit distinguishes actual resource/source identity,
raw metadata and edit correspondence from universal contributor tracing. Adopt
the [source-facts implementation plan](2026-11-13-0340-refactor-scene-source-facts-plan.md):
remove the mandatory Source/Operation DAG, all-owner nonempty coverage and
accumulated history API; retain direct authored origins, exact source inventories,
raw extras, actual resources and edit remaps. This explicitly revises the earlier
graph-specific surviving clauses, without relaxing precision, authorization,
real input validation, cancellation, terminal precedence or physical lifetime.
It is a breaking product simplification, not another sorting/cache variant.
The vertical replacement passes all 14 maintained qualification gates, 2,852
workspace tests, 29 doctests, strict Clippy, independent consumer formatting and
ten real archives/offline rehearsals. Two paired rounds establish seven repeated
gains and no regressions across eight dependency lanes; 55 fixed memory lanes
have no repeated gains or regressions. [Absolute results and remaining ratios](../reviews/2026-11-13-scene-source-facts.md)
keep the latency target at 1.2 times: final full rounds leave 56 / 54 paths above
it, with 52 repeated. Five separate RSS lanes pass. The source-facts cut is
complete; the overall performance goal remains open. Current-source attribution
prioritizes origin sorting and format geometry staging. An isolated geometry
value-pool draft is ready for main-thread validation, without an accepted gain.


### Pool actual decoded glTF geometry values (2026-11-13)

The private normalized model now owns one F32 and one U32 value pool. Existing
selected preflight counts actual decodes, and attributes/indices borrow typed
ranges for the unchanged Core authoring route. This removes per-stream temporary
value allocations without a cache, shared-payload protocol or public interface.
All 529 glTF tests, 145 assets tests, 16 fuzz tests, affected strict lint and
format checks pass. Two paired rounds establish four dependency-lane gains and
no repeated regressions across 55 fixed plus eight dependency lanes.
[Absolute before/after and final results](../reviews/2026-11-13-gltf-flat-values.md)
retain the remaining gap: final full rounds leave 55 / 54 paths above 1.2 times,
with 51 repeated; all five separate RSS lanes pass. The overall latency goal
remains open. An isolated bounded numeric heap-repair candidate is next; it has
no accepted performance result.

### Bound numeric source-origin heap repairs (2026-11-13)

Each fixed numeric heap repair now runs as one bounded action through the
existing executor. Its actual successful action count is zero for at most one
row, otherwise `floor(n/2)+n-1`; the control bound covers a complete repair.
String and payload comparisons retain their original boundaries. The original
prepared-storage and failure-index paths remain, and the real work contract
advances to v19. No new factory, error protocol or prepaid consumed work is added.

All 14 maintained checks pass, including 2,856 workspace tests, 29 doctests,
strict lint, independent consumers and package archives. Two contemporary
paired rounds establish two Shared1024 gains and no repeated regressions:
import falls from 3992.563 / 4014.688 to 3747.834 / 3764.771 us, while Assimp
is 778.854 / 779.438 us. The 55 fixed memory paths have no repeated gain.
[Absolute results and residual CPU attribution](../reviews/2026-11-13-source-origin-repairs.md)
retain the remaining 4.8120 / 4.8301 ratio on that scaling case. Final complete
110-path rounds leave 59 / 60 paths above 1.2 times, with 58 repeated; the five
separate RSS cases pass. This cut is retained, but the overall latency goal
remains open. Current-source sorting ancestry is about 3.5–3.9% on Shared1024;
the next representation experiment addresses per-primitive temporary attribute
descriptors, followed by the separately located JSON consume call boundary.

### Reject temporary glTF attribute descriptor pooling (2026-11-13)

The five-file private candidate passes 529 glTF tests, strict affected lint,
145 assets tests, 16 fuzz tests and formatting. Both 55-path fixed-memory and
eight-path dependency rounds have zero repeated gains or regressions. Shared1024
import changes 3755.562 / 3771.146 to 3566.813 / 3695.229 us, within the paired
IQR rule; GLB32 changes 375.416 / 372.396 to 310.062 / 376.438 us. The
[rejection and 126 paired rows](../reviews/2026-11-13-gltf-flat-descriptors.md)
retain the result. All five owned paths are hash-checked and restored to
217c5a1; no global descriptor collection remains. No final 110/RSS run belongs
to this rejected source. Continue the located consume call boundary, then the
audited raw-only descendant index representation. The latter has no production
consumer for 8,192 of Object4096's 8,270 rows, but no executed candidate or gain
yet. The overall 1.2-times latency goal remains open.

### Reject forced JSON consume inlining (2026-11-13)

The one-attribute normal build removes the standalone consume symbol and all
six calls from scan_string. Its named span grows 1388 to 1628 bytes. The first
three-case Object-scaling comparison has zero repeated gains or regressions:
Object4096 changes 803.833 / 797.667 to 779.125 / 793.083 us, within both IQRs;
smaller cases have nominal increases. [The six rows and linked evidence](../reviews/2026-11-13-json-consume-inline.md)
retain the result. The only owned source file is hash-checked and restored;
no forced attribute remains, and no larger campaign is justified for it.
Next apply and measure the separate consumer-free opaque descendant index cut
when its isolated draft is ready, preserving the existing grammar and real
control/limit duties. The accepted runtime remains 217c5a1; the goal stays open.

### Locate current OBJ residual cost (2026-11-13)

Four prebuilt current-source native observations complete successfully, with
reverse order in round two. [The report and four rows](../reviews/2026-11-13-current-obj-cpu.md)
locate Grid128's visible OBJ ancestry at 82.50% / 81.96%, with a separately
classified Core region of 11.07% / 11.54%. Parse-body leaves are 18.51% / 18.09%,
line cursor 8.08% / 7.57%, index resolution 6.35% / 6.21%. These are warmed CPU
observations, not cold latency or removable-time estimates. They do not nominate
central Scene tables as this case's dominant residual. The bounded next audit
checks actual token/record consumers against Assimp and the rejected cursor,
newline and line-mask receipts; no new parser change is accepted. The ordinary
Grid128 1.5637 / 1.5793 ratio and overall 1.2-times goal remain open.

### Retain raw JSON ranges without unused descendant index rows (2026-11-13)

The same scanner now creates no descendant index rows beneath existing opaque
payloads or unrecognized direct document members. Their root kind/range and
direct-member links remain. Typed contexts and deferred recognized extensions
retain full trees; real grammar frames, duplicates, UTF-8, number/depth/token/
record/work limits, source-map ranges and cancellation remain. This removes
8,192 source-derived unconsumed rows from Object4096 without another parser.

All 531 glTF tests, strict affected lint/fmt, 145 assets tests, 16 fuzz tests,
nine independent scene tests, eight conformance tests and all fuzz binary
checks pass. Bounded review finds zero substantiated P1/P2 issues. Two ordinary
paired Object4096 imports fall 818.313 / 819.771 to 665.042 / 662.958 us; Assimp
is 341.688 / 341.438 us. Both fixed55 and dependency8 comparisons have zero
repeated gains or regressions. [All paired/full results and limits](../reviews/2026-11-13-raw-json-index.md)
retain the remaining 1.9463 / 1.9417 Object4096 ratio. Complete110 rounds leave
57 / 59 paths over 1.2 times, with 56 repeated; five separate RSS cases pass.
Retain this representation cut. The overall goal stays open. Next validate
the independently located OBJ bounded-chunk slice representation; its isolated
one-function draft has no executed correctness or performance result yet.

### Reject actual chunk slices in OBJ token scanning (2026-11-13)

The one-function candidate passes all 197 OBJ tests, strict affected lint and
formatting. Its ordinary machine code removes the targeted repeated bounds
sequence in the ASCII token loop, with parse span 16608 to 16680 bytes. The
first four-path comparison has zero repeated gains or regressions: Grid128
import changes 11780.458 / 11675.854 to 11941.250 / 11616.125 us. The
[eight paired rows and linked evidence](../reviews/2026-11-13-obj-token-chunk-slices.md)
retain the result. The one owned file is hash-checked and restored; no larger
campaign is justified. Current OBJ inspection finds one conversion per numeric
field and distinct source/output index spaces. Do not reopen a fused parser
without new evidence. Next check actual Rust layout for dense-only inline
storage within existing sparse-arm capacity, before selecting any capacity or
implementation. Accepted runtime remains 794eeab; the 1.2-times goal stays open.

### Measure actual dense-pool populations and retained layout (2026-11-13)

The [five actual diagnostic imports](../reviews/2026-11-13-dense-pool-layout-counts.md)
pass the existing analytic geometry/precision checks. The baseline and concrete
Dense-only wrapper both measure 80-byte payloads at alignment eight and the
original retained-header calculation returns 136 bytes for each on this target.
The 14-F32/7-F64 capacities derive from the old three-Vec sparse-arm budget,
including nested tag and logical length. Shared1024 has 3072 eligible baseline
Vec allocations with 98304 actual capacity bytes; GLB32 has 96 with 3072 bytes,
STL1 two with 48 bytes. Grid128's three large fields and the nine-scalar F64
precision field remain heap-backed. No elapsed benefit is established.

Proceed with one bounded Dense-only wrapper implementation. Sparse pools stay
Vec-backed; one module-local checked write cursor serves both backings. Keep
independent field owners, full source qualification, original finite/selector
coordinates and work/control boundaries. Separate destination logical length
from actual heap plans; inline backing reports zero bytes/allocations. Update
the existing canonical-byte pass to count inline data once. Migrate all three
writer families and actual fixtures, then price normal endpoints against
794eeab. Reject without repeated gains; do not add spill routes, another factory,
ledger, proof or storage registry. The overall 1.2-times goal remains open.

### Reject dense-only inline finite fields after actual implementation (2026-11-13)

The eighteen-path candidate completes all three writer families, private common
finite cursor, real backing plans, exact canonical bytes and fixture migration.
715 Core tests and 797 Import/postprocess tests pass, along with strict Core
lint/format and a zero-finding bounded physical review. The first eight-path
ordinary comparison has zero repeated gains or regressions: Shared1024 import
changes 3751.083 / 3820.584 to 3748.667 / 3769.000 us, within both IQRs. The
[sixteen price rows and rejection](../reviews/2026-11-13-dense-inline.md)
retain implementation and diagnostic limits. All eighteen owned paths are
hash-checked and restored, including ADR changes; no inline cursor/storage route
remains. No larger campaign is justified. Continue the newly located caller-local
initial decoded-key admission batch using the existing ordered API, preserving
the individual failing increments and all real work/control duties. This is
unimplemented and has no performance result. Runtime 794eeab and goal stay open.

### Reject initial decoded-key admission coalescing (2026-11-13)

The one-function candidate retains two individual attempted increments through
the existing ordered batch API. All 531 original glTF tests, strict affected
lint and formatting pass. The first dependency-eight comparison has zero
repeated gains or regressions: Unique256 import changes 3405.542 / 3412.709 to
3359.312 / 3399.833 us, within both IQRs. [The sixteen rows and fixture limits](../reviews/2026-11-13-decoded-key-batch.md)
retain the negative result. A new test's incorrect global-zero-work assumption
is explicitly removed; the original test file is unchanged. The scanner is
hash-checked and restored, with no larger campaign. Next implement one local
adaptive adjacent-key pass: actual corpus ordering allows Unique256's
source-derived 20006 heap-plus-adjacent comparisons to become 6409, with the
old heap path retained at first inversion. This is an algorithm hypothesis,
not a measured gain, and preserves all real validation/control duties. The
separate raw-UTF8 draft stays independent. Runtime 794eeab and goal remain open.

### Adapt duplicate-key validation to existing object order (2026-11-13)

The local validator checks adjacent exact decoded keys once. A complete
nondecreasing pass also establishes the earliest later duplicate; the first
inversion selects the original heap-plus-adjacent path. Both passes share the
same real compared-byte control debt. No persistent sorted flag, global sorter,
proof or second parser is introduced. All actual comparisons retain budget,
source-range, duplicate-scope and cancellation duties.

532 glTF tests, strict affected lint/fmt and the real ordered/permuted-budget
test pass. Bounded source review finds zero substantiated P1/P2 issues. Two
ordinary dependency comparisons establish Unique256 import/pipeline gains:
import changes 3429.709 / 3391.104 to 3151.833 / 3191.458 us, against Assimp
1242.896 / 1230.146 us. The fixed55 and eight reverse/late-inversion control
paths have no repeated regression. [All 142 paired and 220 final rows](../reviews/2026-11-13-ordered-object-keys.md)
retain the absolute data and limits. Full110 rounds leave 58 / 57 paths above
1.2 times, with 56 repeated; all five separate RSS cases pass. The 145 assets,
16 fuzz, nine independent scene and eight conformance tests, all fuzz binary
checks and final formatting pass. Retain this candidate. The
overall goal stays open; the separate raw-UTF8 comparator draft must be priced
against this outcome and contribute no unmeasured gain to this report.

### Reject raw UTF-8 key comparison at its first price (2026-11-13)

The private scan-time escape bit and bounded raw/raw key slice comparison pass
535 glTF tests, four focused cases and strict affected lint/fmt. Either escaped
key retains the original scalar route. The declared first Unique256 import
comparison has zero repeated gain or regression: 3096.562 / 3163.333 becomes
2994.709 / 3109.750 us, below the paired IQR threshold in both rounds. The
[two rows and test correction](../reviews/2026-11-13-decoded-key-raw.md)
retain the negative result. All three owned paths are hash-checked and restored;
the accepted adaptive validator is preserved, with no escape bit/raw branch or
new test remaining. No larger campaign is justified. Next finish the read-only
audit of repeated accessor payload ownership before choosing another structural
change. Runtime 71c7ef4 and the 1.2-times goal remain open.

### Price cold geometry and glTF phases before another interface rewrite (2026-11-13)

The repeated-Accessor audit confirms Shared1024's 3072 field descriptors have
only three exact Accessor/use inputs, while Unique256 has 768 distinct inputs.
Assimp6.0.6 also copies fields per primitive. An explicit authoring payload table
could express sharing, but this is a new breaking capability rather than an
explanation of the reference advantage. Defer that broad implementation until
its cost fits the actual distribution.

[Ten geometry observations / 230 real imports](../reviews/2026-11-13-cold-geometry-retain.md)
locate whole Core geometry retention at 663.667 / 687.979 us on Shared1024,
170.042 / 172.250 us on Unique256, and 2.979 / 4.354 us on STL1. The region
includes necessary work and is not wholly removable. A separate clean
[seven-phase capture / 230 real glTF imports](../reviews/2026-11-13-cold-gltf-phases.md)
finds Unique256 admission at 1486.750 / 1516.687 us, versus typed decode
332/336 us, source preflight 178/177 us, normalization 238/242 us and submission
490/490 us. Shared1024 has admission 744/747 us, normalization 639/657 us and
submission 1230/1256 us. All analytic/precision checks pass; isolated original
inputs are restored. These instrumented clocks never replace ordinary timing.

Next audit the existing exact SourceMember tags as duplicate-key identities:
known names may use one finite local set while unknown names retain exact
fallible comparison. Preserve earliest later raw ranges across both sets,
all grammar/source/counter/physical duties and bounded real work/control.
No implementation or gain is established yet. Current ordinary runtime remains
71c7ef4, with 58/57 full paths above 1.2; the overall goal stays open.

The recognized-name duplicate candidate is now priced and rejected. It reuses exact
source tags in honestly metered key rows, classifies slices of at most 64 rows,
and retains the original adaptive scalar comparison only for unknown names.
All 533 glTF tests, strict affected Clippy and formatting pass. The first paired
Unique256 memory-import rounds change 3164.563 / 2989.979 to 3128.667 / 3090.667 us;
neither difference exceeds both IQRs and the direction reverses. Both owned source
paths and their additional test are restored after frozen-hash checks. The
[rejection and two rows](../reviews/2026-11-13-recognized-key-duplicates.md) record
the candidate, actual Assimp values and limits. Do not expand this rejected loop
into a full qualification campaign. Continue the bounded read of structural-index
field obligations and mature representations; no index rewrite or new gain is
accepted yet. Runtime 71c7ef4 and the 1.2-times goal remain open.

Current attribution after that rejection establishes a larger numeric source-map
sort cost. Eight fresh native sampling loops complete, and 230 cold diagnostic
imports retain all original geometry/precision checks. Unique256 source-map finish
takes 291.855 / 297.750 us over 2,310 actual entity rows; Shared1024 takes
112.105 / 115.396 us over 1,038 rows. All these inputs have zero payload rows.
GLB32's same region is only 3.980 / 4.042 us. The [scope, CPU and all child
observations](../reviews/2026-11-13-source-map-sort-cost.md) distinguish instrumented
location from ordinary qualification. Examine the actual entity/range consumers
and construction order before choosing table removal, grouping or a narrower
numeric repair. The separate optional-link layout opportunity remains unpriced
and deferred. Production remains 71c7ef4; no new speedup or goal completion is
claimed.

The direct typed-declaration replacement now removes the admission entity table,
its range-completion writes, growth and numeric heap sort. Sixteen real typed
declarations keep their existing JSON value IDs; Document retains the original
raw base and projects selected ranges from the actual index. An ordered bounded
ID visitor preserves parent/local ordinals and charges empty parents. Raw payload
owner/site/ranges and sorting remain; actual empty payloads skip only their
search/policy population after image checks and a real poll. The old existence-only
binary-search preflight loops and test-only entity producer are deleted.

All533 glTF tests, strict affected all-target Clippy and formatting pass, including
real signal cancellation before empty animation-parent traversal and typed nested
JSON/GLB source-order fixtures. Independent assets145/one skip, fuzz16, scene9,
conformance8/one skip and all fuzz binaries pass. Bounded source review and its
ID-only/empty-payload follow-up have no confirmed P1/P2 findings. Paired first
Unique256 import improves3173.604/3153.480 to2584.563/2572.729us; wider dependency8
has three separated gains, permutation8 five, fixed55 one linked preparation
observation, and object3 none, with zero repeated regressions throughout.

The [implementation,150 paired and220 final observations](../reviews/2026-11-13-direct-declaration-sources.md)
include two complete110 rounds:57/56 paths above1.2,55 repeated; all five separate
Darwin RSS cases pass3x. Final GLB32 import is340.730/364.084us against
153.459/155.146us Assimp; Grid128 is11709.230/11915.292us against
7437.980/7600.188us. Retain the demonstrated scaling improvement, then refresh
the existing cold glTF phase partition before another treatment. Small first-use
cost and repeated payload work remain separate questions. The1.2-times goal is
still open.


### Locate cold phases after direct declaration sources (2026-11-13)

The refreshed [seven-phase partition / 230 checked fresh imports](../reviews/2026-11-13-post-direct-source-gltf-phases.md)
uses the actual99442ee parser. Unique256 admission remains1243.875/1215.646us,
about48% of its instrumented import; typed decode346.667/340.312us, preflight
88.855/87.375us and submission517.708/516.438us. Shared1024 submission remains
1327.542/1324.313us. All original analytic/precision checks pass; the isolated
baseline is restored. These are location clocks, not ordinary gains.

Next price one local structural-index representation change: depth-first rows
already define each subtree contiguously, so one exclusive subtree-end ID can
replace retained first/tail/next optional links. Keep real row count, source
bytes/ranges, deferred reads, grammar, limits and bounded control. Do not assume
that the admission share is wholly removable or that a smaller row guarantees
a latency gain. The independent Grid128 audit remains read-only. Current
ordinary runtime stays99442ee; the1.2-times goal remains open.


### Reject smaller preorder index rows at the first price (2026-11-13)

The three optional child/tail/sibling links can be replaced by one exclusive
preorder subtree-end ID while preserving IDs, ranges, actual child counts,
grammar, duplicates, deferred reads and bounded real storage/control. The
compiler1.95 same-declaration layout probe observes96-to56-byte rows. All533
glTF tests, strict affected all-target Clippy and fmt pass; bounded static
review has no confirmedP1/P2 finding.

The [two first-price observations](../reviews/2026-11-13-preorder-json-index.md)
change Unique256 import2645.417/2620.584 to2475.396/2516.687us. Round one
clears both IQRs; round two does not. This is no declared stable gain. All
three owned paths are hash-checked and restored with no extended campaign.
Keep accepted runtime99442ee and its full qualification. Refresh current
native scanner attribution, then examine whether syntax traversal and typed
declaration construction can merge while retaining real deferred extension
and source duties. The independent Grid audit finds no repeated numeric parse;
one unpriced dense-discovery fusion remains conditional on better location.
The1.2-times goal remains open.


### Replace index replay with streamed typed declarations (2026-11-13)

The current [native CPU partition](../reviews/2026-11-13-post-direct-source-gltf-cpu.md)
confirms Unique256 syntax at43.92/43.38% and typed decode at11.86/12.13%.
A bounded actual-consumer audit finds no mandatory arbitrary-tree reader:
source/extras need raw ranges, while material/transform/light payloads can
retain typed values or owner-local deferred semantic issues. Implement the
complete private glTF replacement in one structural syntax traversal, removing
JsonIndex/IndexedValue/ValueId/FrameIndex, field replay and index-only tests.
Use one schema context for typed dispatch and source owner/site classification.
Do not add a DOM/event tape fallback, schema compiler, proof/skip cache or new
dependency. Assimp itself uses DOM/LazyDict; RapidJSON Reader/Handler is the
relevant mature mechanism for the new ownership split.

Preserve complete successful-input grammar/UTF8/duplicate handling, exact numeric
conversion, null/default and selected/omitted semantics, source/raw ranges, real
storage/work admission, bounded cancellation and required checks before IO.
Intentionally select the first content error actually known by the new schedule;
remove suffix-UTF8 scans performed only to override an earlier syntax error.
Required fields wait for close, references for completed tables, selected issues
for selection. Do not manufacture global earliest-offset ordering. Competing-error
winners and failed-prefix costs may change; global operation cause precedence
and real Validate/DraftBuilt remain unchanged. This is authorized pre-release
behavior revision, not a reason to preserve dead validation solely for old tests.

Main owns all serial toolchain/qualification; one implementation owner has only
private glTF Rust sources and relevant tests. Verify all533 existing cases plus
focused competing-fault coverage, affected strict lint/fmt and consumers, then
price original Unique256 ordinary import before a broader campaign. No gain is
claimed until measured. The [separate138-import hash span](../reviews/2026-11-13-primary-hash-span.md)
locates Grid128 SHA at640/638us (~5.5%) but Unique256 at48/48us (~1.9%) and STL1
below1us. Hash necessity is being examined separately; do not credit its whole
span as an available saving. Accepted runtime remains99442ee, goal open.


### Delete compulsory raw snapshot fingerprints (2026-11-13)

Remove importer SnapshotDigest/report hashes, shared digest cache, complete raw
hash implementation, mandatory submit threading and hash-derived fallback labels.
Keep actual authority/cache-owner/slice/length/node checks and immutable snapshots.
Preserve suitable logical source paths with CallerLabel opacity. Only invalid,
colliding or reserved labels use generated dense session-local ordinals. Reserve
session/resource/ for these generated fallbacks so caller labels cannot collide.
Explicit resource-image tables supply their aligned actual snapshots; delete
implicit primary-label byte repair. Core optional source digests and canonical
Scene hashing remain separate. No unrequested optional hashing subsystem remains.

The [150 corrected ordinary paired rows](../reviews/2026-11-13-snapshot-hash-removal.md)
isolate this deletion using frozen99442ee glTF. First Grid128 improves11863.979/
11836.271 to11250.938/11327.146us, yielding1.4524/1.4722 versus same-runAssimp.
Broader fixed55 has three repeated gains, dependency8 and permuted8 one each,
object3 none, with zero repeated regressions. All original analytic/precision
observations pass. The STL1024 separation barely clears the declared threshold;
do not describe this as fixing small first-call overhead.

An initial generated-only label treatment lost useful MTL provenance paths.
Three real source tests expose this consumer; preserve the paths and requalify
rather than weaken those tests. Earlier6f30c7 measurements remain historical.
Corrected Import465, a new reserved-prefix regression, and OBJ/PLY/STL376 tests
pass. Strict joint Import/glTF lint, importer docs and fmt pass. A bounded review's
real P2 cancellation-coverage omission is restored withoutSHA: cancel at every
actual first-dependency completion poll including the last, with no publication
or physical leakage. Its original receipt and source closure remain intact.

Retain the corrected deletion as an independent unit. The streamed-declaration
replacement has535 cases covered after a single malformed UTF8 fixture correction,
strict lint and zero confirmed bounded-review findings. Its first ordinary
Unique256 price improves2472/2503 to2270/2292us against the no-hash reference,
but still takes2.01/2.04 timesAssimp. Remove unused issue-only range metadata,
rebuild/reprice that final source and perform wider controls/consumers plus
combined full110/RSS. Historical last complete qualification remains99442ee.
The1.2-times latency goal remains open.

### Qualify the final streamed declarations and remaining costs (2026-11-13)

The final source removes unused issue-only range metadata while preserving actual
declaration, deferred and payload ranges. All 535 glTF tests, strict affected
all-target Clippy and fmt pass. Independent assets145/one existing skip, fuzz16,
scene9/all four formats, conformance8/one existing skip, all fuzz binaries and a
bounded ASAN256/ten-seed smoke pass. The source and ordinary binary hashes are
frozen together; the earlier pre-cleanup result remains separate.

The final first ordered Unique256 comparison changes2496.771/2519.521 to
2323.646/2344.354us, within both IQRs. Preserve that inconclusive result. One
bounded distinct scaling/permutation comparison finds six repeated gains,
including Shared1024 import3506.792/3556.437 to3380.083/3398.604us. Fixed55 and
object3 show no repeated gain or regression; no control has a repeated regression.
The [150 paired and220 final rows](../reviews/2026-11-13-streamed-gltf-declarations.md)
record all actual values and limits. Final full110 rounds leave53/56 paths
above1.2, with53 repeated. Five independent whole-child Darwin RSS medians pass
the existing3x memory criterion. Retain the demonstrated structural simplification;
the latency goal remains open.

The refreshed230-import diagnostic partition includes typed construction in
admission, with only global checks in the subsequent document region. Unique256
admission is1297/1336us; Shared1024 normalization652/661us and submission1298/1296us.
These include necessary work. Do not subtract complete spans as an available gain.
Continue two bounded actual-consumer audits: default startup/progress/terminal
reporting, and glTF normalized construction versus final table responsibilities.
Compare the actual Assimp path and remove duplicate responsibilities where found,
without rebuilding certificates, generic intermediate trees or compatibility routes.

### Remove unobserved presentation work and audit remaining intermediates (2026-11-13)

The [responsibility audit](../reviews/2026-11-13-repeated-responsibilities-audit.md)
summarizes the successful deletion directions and current Assimp ownership paths.
Its138 checked fresh imports locate current terminal completion at about4us for
STL1 and5.5-6.1us for Shared1024, while the actual format callback is45-47us and
3.1ms respectively. Completion cannot explain most of either gap. The numerical
snapshot already moves its original admitted backing once; per-operation
LedgerLimits owns actual mutable backing rather than a duplicate frozen template.

Delete unseen progress presentation state under the user's pre-release breaking
authorization. No observer means a real control poll followed by return: no
progress-value checks, history search/update or progress backing growth. Keep
signal/deadline/latched causes. An observer retains existing monotonicity, capacity,
coalescing and final cancellation behavior. Remove the terminal gate's unused
repeat-call result cache and its resulting dimension generic. Migrate tests of
actual observed progress to installed observers, keeping precise failure and
cleanup assertions; default progress proves no hidden storage under tight bounds.
Full workspace2859tests/6existing skips passes after those migrations and the
separate stale-hash work-floor correction. Strict workspace Clippy/fmt, assets145/
one existing skip and independent scene9/all four formats pass. The ordinary
four-format comparison has zero repeated gains and regressions: STL1 changes
112.854/113.521 to106.855/108.000us within IQRs; GLB32 changes362.230/327.688 to
352.959/337.000us. Retain this independently requested responsibility simplification
without a speedup claim. Delete the separately identified private empty phase
witnesses and always-Ok candidate query next; neither is included in these
ordinary observations. Qualify that combined final source without repeating
the inconclusive four-path treatment.

A larger source read identifies one complete additional ownership cut: selected
base glTF numbers enter format-owned F32/U32 pools whose sole production consumer
reconstructs slices for final Core copying. Assimp extracts into actual aiMesh
arrays. Resolve one synchronous checked destination at the existing construction
input before implementing the corresponding Baozi deletion. Remove both base
attribute and topology/custom-U32 transport pools together, retain real descriptors
and separate final owners, and avoid inter-field sharing or a general producer
framework. Source lifetimes, one-operation borrowing and detailed format failures
must fit that interface; source-derived110592/27648staging bytes are not an elapsed
gain. There is no final finite-only pass to disable under the existing slice seam.

### Close private phase cleanup and qualify combined runtime (2026-11-13)

Remove PhaseState/PhaseProof, three private empty markers, aliases and stage argument/result
threading. Explicit bind/select/parse calls retain all actual data checks, effects and milestone
updates. The candidate-boundary query returns Option directly; real rejection and duplicate
submission remain. Rename internal missing-data codes that referred to the deleted witnesses.
All 466 Import tests, strict affected all-target Clippy and fmt pass. No implementation-mirroring
tests are added for this private simplification.

The [complete combined qualification](../reviews/2026-11-13-repeated-responsibilities-audit.md)
uses frozen binary 04816924 and records 220 timing rows, all original semantic/precision checks
and five separate whole-child RSS cases. Timing rounds leave 52/53 paths above 1.2, with 51
repeated; RSS ratios 0.6037/0.6662/1.7514/0.9228/1.5640 remain below 3. Memory-input import is
OBJ16384 2651.959/2741.021us versus 2583.000/2673.751us Assimp; Grid128 11420.355/11258.396us
versus 7821.396/7703.251us; GLB32 289.521/333.104us versus 143.125/147.105us; STL1 82.042/85.479us
versus 16.667/14.730us. This is the final current-source qualification, not a paired speedup
attributable to the private marker deletion. The 1.2-times goal remains open.

Next isolate actual glTF base-geometry format construction and retained Core geometry on this
runtime before selecting a direct numerical destination. Keep original source/data contracts
and public clocks. Whole normalization/submission spans include necessary profile, node and
other-domain work; do not treat them as removable numerical staging. No new sharing model,
proof inheritance, validation-off mode or generic producer framework follows from this audit.

### Measure geometry versus profile before the next interface cut (2026-11-13)

The current-source [four-region capture](../reviews/2026-11-13-geometry-source-regions.md)
completes 230 checked fresh imports without production changes, per-item clocks, priming or
omitted services. Shared1024 format geometry costs 471/479us and actual Core geometry 757/765us;
the two regions cover 39.0/39.5% of this diagnostic's import. Its format source profile is 142/143us
and retained Core profile 380/376us. Unique256 geometry covers only 14.6/14.5%, with 126/125us in
format geometry and 189/188us in Core geometry. GLB32 geometry covers about 20.7%; STL1 actual
Core geometry is 4.2us. All these regions contain necessary work and are not available savings.

The concrete problem is format-owned F32/U32 numerical transport followed by final replay copying.
Include indices/custom U32 in any replacement so an old numerical pool does not survive beside a
new route. Retain real descriptors, source ordinals and independent final owners. Measurements
establish where work occurs; they do not select a public producer abstraction.

The 2026-11-13 caller check distinguishes three actual shapes. glTF has pre-bound, typed Accessor
streams; PLY decodes row-ordered mixed properties and variable-length face lists; the independent
binary fixture has fixed F64/U32 blocks. PLY's current accumulators are also used to collect those
rows, unlike glTF's submission-only numerical transport. Do not force every parser to mimic a
glTF Accessor or expose mutable final Vecs to erase that difference. Core already owns the shared
finite/index, allocation and lifetime checks. Before changing that seam, show the complete glTF
and independent-format calls, including errors and source lifetimes, and explain how the existing
PLY slice input remains a simple client of the same checks. Keep the public surface smaller than
the choreography it replaces. This interface is not yet selected or implemented.

Resolve these three actual interface issues first: bound source bytes must live through writing
without a self-referential owner; conversion and destination work must borrow the same original
operation, with no recursive ParseContext or second executor; source-owned format failures must
escape with their original details while runtime/ledger first causes and real DraftBuilt facts
remain exact. A pre-bound accessor can carry immutable byte slices and copied interpretation
without retaining a generic JSON tree. The existing failure-storage loan is distinct from ordinary
parser mutation and remains available for terminal format evidence; do not create another failure
registry or an unadmitted boxed error to bridge the call.

Do not pad work removed with staging, trust a producer's finite flag, omit projected-source
qualification, expose mutable final vectors or infer field equality from pointer/range identity.
Use actual checked destination mutation and exact emission completion. Keep full necessary
pre-IO qualification, sparse ordering, precise values and source failure coordinates. Qualify
the complete source-to-final path before ordinary comparison. No speedup is established yet;
this cut cannot explain Unique256's or STL1's whole remaining latency gap.

The first local step removes ParseContext from `document::read::bind`: byte binding returns its
own bounded GltfFailure, and the parser's thin adapter captures that error through the existing
host boundary. That is a glTF separation of responsibilities, not a new common writer. Existing
finite input checks and real work admission remain. Do not replace redundant dimension emissions
with a source credit/permit or completion protocol merely to reproduce previous snapshot numbers.

### Write directly from actual numerical sources (2026-11-13)

Complete glTF and independent binary calls now select `GeometryValueSource<T, E>` on the existing
checked writer. The format supplies synchronous bounded scalar reads; Core owns final allocation,
finite/index checks and actual destination relations. Source errors remain original stack values
until the host's bounded format-failure capture. Final tables and Scenes retain no source or error
type. Slice-only and empty constructors keep their inference-friendly Infallible form; PLY remains
a real slice consumer. No source registry, proof/credit protocol, second executor or inter-field
sharing accompanies this cut.

Both complete glTF base F32/U32 transport pools, including custom unsigned fields and indices,
and all three independent binary numerical vectors are removed with their consumers. glTF buffer
owners live through synchronous submission; readers retain only their binding and one actual
cursor state. Morph, influence and animation storage still has real consumers. Keep the original
pre-IO source caps and source-coordinate semantics. Ordinary body execution remains stopped after
a source error; a narrow loan captures only failure storage under the original budgets/control.

Initial executed checks pass Import15, Core/Operation23, the three common crates1446, glTF537 and
the independent format8. The final source is frozen after removing duplicate initial cursors.
Workspace qualification, package rehearsal, ordinary paired measurements and final110/RSS are
still pending. Their results decide the numerical claims; deleting transport alone establishes
neither a speedup nor reduced peak memory.

The complete first implementation then passes2870 workspace tests,29 docs,145 assets,9 Scene,
16 fuzz-library tests and strict lint. Two ordinary12-lane rounds show zero repeated gains or
regressions. Its full110/RSS receipts remain an intermediate source checkpoint. Heap measurements
find a concrete counter-cost: Shared1024 requested peak4312229->5362053B, from per-field reader
metadata replacing small range rows. Linked machine code3957300->5250076B retains four copies of
several formerly shared common construction algorithms. These costs require two bounded repairs:
reuse only actual glTF Accessor/role bindings while retaining independent final payloads, and keep
source-independent Core construction at concrete Import head/tail function roots. The typed source
error stays in the geometry step. Do not introduce decoded-value sharing, a registry, erased error
slots or a general virtual executor. Corrected-source qualification is pending.


### Qualify the complete numerical source cut and price its remaining metadata (2026-11-13)

The [final report and numerical exports](../reviews/2026-11-13-direct-numeric-sources.md) close
this source's behavior, independent-format, actual archive, two-round full110 and five-case RSS
qualification. Core's18 and glTF's10 corrective targeted tests pass; the complete workspace passes
2,871 tests with six existing skips. The later one-file binding follow-up passes glTF538,
public control9, strict library lint on1.95/1.100 and formatting. All ten final archives contain
the exact445 current Rust source members; all12 feature consumers, external8 and glTF conformance8
pass, with the same one export-only skip. Final ordinary SHA-256 is
`c3203f0636b092786bbe90f349bc40aaffd8a5662eed5eccc70379f19775ba98`.

The first corrected final binary reveals a genuine Unique256 ordinary regression. The source
then removes capacity-fit reserve calls which still entered the host. Its two-round12-path
comparison is unseparated overall:0 repeated gains/0 repeated regressions; Unique256 import is
2,457.520/2,457.396us versus contemporary base2,431.333/2,248.583us. The prior stable regression
and all attempts remain recorded rather than overwritten or assigned wholly to polling.

Final complete ratios are55/52 paths above1.2,50 repeated, and17/18 above3,17 repeated. Absolute
values and dispersion are exported; five RSS cases pass3. This establishes practical source input
and complete transport deletion, not general performance parity. The remaining metadata cause
is concrete: Unique256's three binding tables grow25 times, versus two old pre-reserved pools,
matching+23 allocation requests;768 attribute rows leave256 large unused capacity slots.
Every binding retains cursor, observed extrema and partial tuple state through submission.
Assimp's extraction-local state informs the next bounded glTF lifetime correction. Keep immutable
checked descriptions and final independent owners; use the existing Core source contract, without
an error registry, decoded cache, extra validation protocol or public scheduling API. That next
change still needs actual implementation and measurements.


### Keep only the active glTF field's dynamic decoding state (2026-11-13)

The [qualified implementation and numerical exports](../reviews/2026-11-13-gltf-active-reader.md)
replace per-binding cursors/observed extrema with immutable descriptions and one stack-owned active
reader. Source model lifetimes, Core interfaces and the actual Accessor/role lookup stay unchanged.
No adapter vectors, decoded cache, completion protocol or source-error slots are added. Fresh
Bound projections start at zero; the old rewind calls and helpers are deleted. Morph/influence
consumers retain their actual local observations through the same bounds interface.

All10 existing source regressions, glTF538 and facadecontrol9 pass. The final whole workspace
passes2,871 with six existing skips; docs29, assets145/one existing skip, Scene9, fuzz16/allbins,
strictworkspace1.95lint/fmt and stable1.100libraries/Scene pass. An independent five-file source
review finds no confirmed issue. The actual ten archives match all445 current Rust source members;
all12 feature consumers/external8/glTFconformance8 pass, with the same one export-only skip.

Unique256 requested peak2472091->2357403B saves114688B (112KiB); requests remain2916, and total
requested bytes4655546->4426714B. Shared1024 and GLB32 each save544B; STL is unchanged. All24
original diagnostic checks pass and remaining-after-drop bytes are unchanged. The12-path ordinary
pair has0 repeated gains/0 repeated regressions; retain the concrete lifetime correction without
a speedup claim. Final ordinary SHA-256 is
`ad3bfd1ff68736ea66af018cd569b749002a052fa3ab7461d9a65aeddfe0d5e2`.
Two complete110 rounds preserve every original analytic/precision check, leaving55/58 paths
above1.2 and18/18 above3; five separate RSS medians pass3. No new timing ceiling is declared met.
The finite source/format implementation is qualified; remaining acceptance and performance status
must be audited explicitly before any overall goal completion.

### Read final geometry without construction projections (2026-11-13)

The [bounded factory attribution](../reviews/2026-11-13-retained-factory-cost.md) selects no
factory change. Its four non-overlapping protocol regions do not explain the complete small
import gap; typed builders and actual physical/work ownership cannot be counted as generic
duplication from symbol size alone.

The [direct public geometry reader](../reviews/2026-11-13-direct-geometry-reads.md) instead removes
an actual intermediate representation. Mesh, primitive and instance readers borrow final rows;
the existing eager AttributeRef is constructed directly from its descriptor and payload. Public
const APIs, checked external lookup, original-precision slices and construction/snapshot consumers
remain. A real first-draft node-offset regression produces19 existing test failures, then closes
by restoring the canonical-to-public checked subtraction, without changing tests. Corrected
Core/Postprocess1048, assets145, eleven relevant doctests, strict lint and fmt pass.

Two reversed-order complete110-path pairings identify two repeated gains and zero repeated
regressions: GLB32 memory extraction14.208/14.1455->11.3545/11.6665us and file
extraction14.104/13.646->11.5415/11.7295us. That fixture has32 draws and64 placements; this is a
common reader change, not a format-specific parser speedup. Candidate ratios remain47/48 above1.2
and17/17 above3. Five fresh whole-child RSS cases remain below3. Final source also passes
workspace2871/6 existing skips, docs29, assets145/one existing skip, Scene9, fuzz16/allbins,
strictworkspace1.95lint, stable1.100libraries/Scene and fmt. Ten actual archives match all617
packaged Rust members; all12 feature executions, external8 and glTFconformance8 pass, with the
same one exporter skip. The frozen runtime is qualified for the precise implementation commit.

The next borrowed-attribute experiment is isolated in a draft and is not part of this source.
It must price both binding and actual element reads before any retention decision. Do not add a
compatibility view, a descriptor cache or a new proof protocol merely to preserve the current
eager private layout. The overall timing goal remains open.

### Borrow attribute descriptions and bind actual numerical loops (2026-11-13)

The [borrowed attribute report](../reviews/2026-11-13-borrowed-attribute-views.md) records both
the first rejected performance shape and its separately priced correction. AttributeRef keeps
the current-generation metadata token and borrows its stored descriptor/names together; semantic,
tangent and data projections are on demand. Three projection getters lose const, while scalar
metadata getters retain it. No format branch, compatibility view, proof token or value cache is
added. Existing six element tests use real Scenes and retain independent authored-bit, integer,
index/default and physical-pointer oracles.

The first light view improves GLB32 extraction but causes two repeated large-OBJ preparation
regressions. Actual linked code shows PositionSource::read calling data() for each position read.
NormalInput now binds count and borrowed payload once, replacing that old adapter. The follow-up
passes Core/Postprocess1048 and strict lint; its two full110-path comparisons have zero repeated
gains or regressions. The existing full-asset element consumer adds184 successful fresh children
with no separated repeated change. Five whole-child RSS cases pass3. Retain the concrete lifetime
correction without a speedup claim. Frozen final-source workspace2871/6existing skips, docs29,
assets145/one existing skip, Scene9, fuzz16/allbins, strictworkspace1.95lint, stable1.100
libraries/Scene and fmt pass. Ten actual archives match all617 packaged Rust members; all12 feature
executions, external8 and glTFconformance8 pass, with the same one exporter skip.

The 17 repeated timing breaches remain open. A separate one-file draft removes a lower selected
tangent-dependency scan already satisfied by the typed transaction on the same immutable source.
It is not part of the measured borrowed-view source and must receive its own actual-work/control
verification and ordinary measurement. Do not assign the roughly49us small-OBJ preparation gap
to that scan from source inspection alone.

### Keep tangent policy at the actual selected transaction (2026-11-13)

The [14-line duplicate scan deletion](../reviews/2026-11-13-selected-tangent-scan.md) retains the
earlier typed transaction refusal and all real local-shape/writer work. One stale private-test
Invariant assertion is removed after an actual1,047-pass/one-failure run; the corrected affected
suite passes1,048/6existing skips, strict Core lint and fmt. Two eight-path reversed-order ordinary
comparisons have zero repeated gains or regressions. Retain the real work deletion without a
speedup claim or a new full-matrix claim. A separate normal finite-source contract draft must
preserve F64 global magnitude/scale computation while deleting only redundant F32 finite reads.

### Consume qualified positions without a repeated F32 finite pass (2026-11-13)

The [normal source-contract change](../reviews/2026-11-13-normal-finite-source-contract.md) uses
the actual immutable finite pools as its input boundary. Its private PositionSource requires
fixed valid finite width-faithful rows; only the F32 full-logical finite pass disappears. F64
keeps every logical magnitude and one common scale, including unused rows/defaults. Actual
selector/numerical/rounding checks and surviving action costs/frontier remain. The unreachable
public NonFinitePosition error spelling and two raw-nonfinite kernel tests are deleted; one
public precision test protects unused dense/sparse-default MAX changing the common scale.

All1,047 affected Core/Postprocess tests and strict lint pass, including literal budget/cancel
prefix migrations and zero failure publication. The original two110-path ordinary pairs have
zero repeated gains/regressions and17/17 timing breaches. Separate normal-grid derivatives remove
authored normals from the original analytic grids without changing geometry/UV expectations.
Finalv20Grid128 preparation improves3.022/3.025->2.883/2.900ms versus Assimp5.848/5.851ms;
the extra four paths have one repeated gain/no regression. They do not replace the fixed110.
Five fresh whole-child RSS cases pass3. The complete algorithm source passes workspace2,870 with
six existing skips, docs29, assets145/one existing skip, Scene9, fuzz16/allbins, strictworkspace
1.95lint, stable1.100libraries/Scene and fmt. Ten actual archives match all617 frozen Rust source
members; all12 feature consumers/external8/glTFconformance8 pass with one existing exporter skip.
The final metadata follow-up identifies the actual smaller vocabulary as
`typed-scene-preparation-actions/v20` and `bounded-normal-actions/v4`, updating existing public
consumer assertions together. It leaves the five qualified algorithm/test files unchanged;
Postprocess8/affectedassets3/Scene9, strictstablePostprocesslint and fmt pass. The final executable
and four-path pair are recorded separately from the already measured pre-label full110/RSS.

### Keep one shared-allocation destruction path (2026-11-13)

The [direct shared-allocation cut](../reviews/2026-11-13-direct-shared-allocation.md) removes the
outer absent-allocation state, manual Drop and three sole cleanup adapters. It uses the existing
generic last-owner extraction and payload/physical/attribution release order. Real inner unarmed
and taken states, actual header/account admission and immutable sharing remain. No new test,
owner, proof, compatibility path or producer interface is introduced.

Operation258, workspace2,870/6existing skips, strictworkspace1.95Clippy, assets145/one existing
skip, Scene9, stable1.100libraries/Scene and fmt pass. A real7/16fuzz failure exposes the previous
v20 migration's missed fuzz literal; the separate7a484e4 correction preserves that red receipt and
passes all16, strictalltarget/allfeaturefuzzClippy and fmt. The three owner files require no fix.
Two complete110-path pairs have zero repeated gains/regressions;17 paths exceed3 in both rounds,
and the1.2 aspiration remains open. All five fresh whole-child RSS medians pass3. The ordinary
executable is98,160 bytes smaller, without a loading or heap-saving claim. Next price normal
generation versus actual checked-field retention; a separate base-pose query draft has not landed.

### Price generated-normal storage before another ownership change (2026-11-13)

The [two-function diagnostic](../reviews/2026-11-13-generated-normal-stage-costs.md) preserves the
actual generation and final-field bodies in an isolated overlay. All 184 fresh-child analytic and
precision checks pass. OBJ16384 generation takes 939/965 us and final checked-field retention
98/110 us, about 86% and 9.4% of each instrumented preparation respectively. Missing-normal
Grid128 generation takes 2,612/2,667 us and retention 203/204 us, about 91% and 7%. Fractions are
computed per child; these intervals include real allocation/control and are not pure arithmetic
or memcpy. The instrumented outer clocks do not replace ordinary acceptance.

Do not open a larger producer/adoption protocol on this latency evidence. First execute the
separate common base-pose query draft, then inspect actual generation-loop code before selecting
another kernel change. All 1,666 isolated baseline inputs are restored and main product source
is unchanged. The current ordinary source remains the shared-owner cut, with 17 repeated timing
breaches; no overall goal completion or new speedup is claimed.

### Build final world matrices from qualified retained nodes (2026-11-13)

The [common query cut](../reviews/2026-11-13-direct-world-transforms.md) appends final matrices in
the stored complete breadth-first order. Deleted identity initialization contributes no work or
polls; the public world-table bound changes from 2N to N actual final-node units. Closed finite
F32 Matrix/TRS values derive finite local F64 columns below the conservative 2^388 bound, so the
private local Result/finite scan disappears. Cross-hierarchy composition and F64 Position checks,
precise errors, requested/actual capacity, cancellation, source and result lifetime remain.

Core715/4 existing skips, strict Core Clippy on1.95/1.100, seven Core docs,35 assets world/reader
cases, Scene9 and fmt pass with no post-run correction. The existing hierarchy oracle extends to
six independently checked nodes in a branched two-root forest. Two full110 pairs have two stable
OBJ16384 preparation gains and no regressions; that path does not execute the query, so their
cause stays unattributed. No extraction path has a stable query gain. Seventeen timing breaches
repeat and five whole-child RSS medians pass3. No overall completion or query speedup is claimed.

An independent bounded read of the prior qualified ordinary binary confirms a full Output::publish
call on every Smooth corner and three Flat calls per face; conversion/unit checks were not hoisted.
The measured cached Smooth path does not repeatedly copy a Position descriptor. A two-file private
bounded group-output draft is separate and has not changed this query candidate or its readings.

### Check each repeated normal within its actual bounded output action (2026-11-13)

The [private group-output implementation](../reviews/2026-11-13-normal-group-output.md) removes
the repeated width conversion/zero canonicalization/finite-unit predicate identified in actual
linked corner loops. Each existing Flat face or Smooth64 action writes its first original corner,
checks that rounded value once, then copies identical bits to its remaining original IDs.
First-write refusal, FMA arithmetic, F32/F64 bits, every work count/cost, Begin/Complete and the
256-credit frontier stay unchanged. No proof token, cross-action cache or public API is added.

Postprocess328/2 existing skips, strict relevant Clippy on1.95/1.100, assets145/one existing skip,
Scene9, fuzz16 and fmt pass without correction. Existing literal control/numeric tests remain;
one independent [4,1,3] test protects width/zero bits and first-write-only refusal. Two complete
110-path pairs show one repeated gain, OBJ16384 file preparation1,138/1,147->1,083/1,081 us,
and zero repeated regressions. Memory preparation and the separate four normal-grid paths do
not establish repeated improvement. Seventeen original breaches remain; five whole-child RSS
medians pass3. This is a bounded work deletion, not a general generation speedup or completion.

A source-call audit also finds no production uncached Smooth or cached Flat. A separate six-file
private required-cross-slice draft will delete those test-only execution forms while preserving
the existing Smooth allocation and every actual cost/frontier. It is not in this measured source.
Further CPU attribution should use the maintained public comparison caller and actual generation
subtrees, without treating full-loop hot throughput as official fresh-child latency.

### Attribute the current generation subtree before changing exact math (2026-11-13)

The [current public-consumer CPU read](../reviews/2026-11-13-normal-generation-cpu.md) samples four
real complete comparison loops at d62cba0, with matched dependency versions and four validated
initial outputs. All children and 5,001 subsequent calls succeed. Generation's exact determinant
has 41.33%/41.70% of its exclusive subtree samples for OBJ16384 and 29.64%/32.16% for missing-normal
Grid128. The grouped publisher is only 2.39%/2.44% and 2.40%/0.81%. These are warm CPU proportions,
not cold latency or promised savings; run_action also contains real inlined body arithmetic.

Next inspect exact determinant axes/expansion execution with its existing precision contract.
No approximate cross, fixture cache, work-budget increase or second numerical backend is selected.
The independent private cross-slice cleanup remains source-supported by absent production callers,
not by the cost of the unused fallback. No library source changes in this attribution report.

### Require the crosses used by every production Smooth operation (2026-11-13)

The [six-file private cleanup](../reviews/2026-11-13-required-normal-crosses.md) removes uncached
Smooth and cached Flat, neither of which has a production caller. Workspace borrows a required
slice: faces entries for Smooth, empty for Flat, checked once at entry. The real optional scratch
owner, admission/init/drop order, original F64 unit qualification before cross storage and all
actual costs/events/frontiers remain. No fallback, strategy, public unit change or proof is added.

Postprocess328/2 existing skips, strict MSRV Clippy, assets145/one existing skip, Scene9 and fuzz16
pass with original production prefix literals. Stable1.100's cache-iteration suggestion would skip
Flat's faces; a narrow reasoned loop allow is the only follow-up. Both strict versions and fmt
then pass, retaining the initial red receipt. Two complete110 pairs show four repeated gains and
zero regressions: OBJ16384 memory prepare1,128/1,111->951/959 us, with both full pipeline modes
also improving. The separate normal-grid128 preparation2,925/2,898->2,561/2,594 us is its extra
four-path comparison's one repeated gain. These measured changes are not attributed to the unused
branch's Input copy. Seventeen original timing breaches remain; all five whole-child RSS medians
pass3. Next isolate the exact six-scalar determinant interface; do not bundle numerical changes.

### Reject the six-scalar determinant interface (2026-11-13)

The [bounded one-file experiment](../reviews/2026-11-13-scalar-normal-determinant.md) passes 328
Postprocess tests/two existing skips, strict relevant Clippy on 1.95/1.100 and fmt. Linked code
receives six FP coordinates directly, but two complete 110-path pairs and the separate four-path
grids show zero repeated gains or regressions. Exact products/expansion/output/control stay unchanged.
Reverse only the owned kernel hunk and verify it byte-identical to `6da6b79`. Keep the accepted
required-crosses runtime and its seventeen repeated timing breaches; no new RSS or overall
completion claim. An independent source audit supports replacing unarmed retained/Account inners
with complete mandatory payload/lease fields, preserving last-owner header extraction and actual
admission/rollback. That common ownership change is separate and requires its own verification
and measurement. The actual public extraction/Assimp contract read is also independent.

### Reject the complete-inner retained-owner rewrite (2026-11-13)

The [complete-inner ownership experiment](../reviews/2026-11-13-mandatory-inner-owner.md) passes
the full semantic, two-toolchain, consumer and package qualification, but its two reversed complete
110-path comparisons show zero repeated gains and twelve repeated prepare regressions across small
OBJ, glTF, STL and PLY cases. RSS remains below3x, while candidate binary size falls by181,776 bytes;
that does not compensate for the measured latency loss. Those preserve-only lanes return through
read-only discovery and unchanged completion; they do not construct a retained header or Account.
The actual caller/layout/residency cause remains unresolved; changed owner-body sizes do not locate it.
Reject the whole five-file RAII cut and keep the accepted two-phase implementation. Preserve the
machine-local reports and exact paired rows; do not add a compatibility carrier or a second owner
type to recover an unqualified experiment.

### Reject the unreachable F32 face-cross error-chain deletion (2026-11-13)

The [numeric reachability candidate](../reviews/2026-11-13-unreachable-face-cross.md) is
mathematically supported and passes Postprocess tests, strict Clippy on both toolchains and fmt,
but two complete 110-path rounds show zero repeated gains and one repeated import/file regression
of +248.021/+184.647 us on `obj-repeated-16384`. Four additional missing-normal-grid paths are
neutral. The regression is outside normal preparation; changed public/private error layout is an
unisolated possible explanation. Retaining a dead compatibility variant would overfit the binary. Restore the accepted
source and defer this deletion to a broader error-vocabulary/layout change. Keep the finite-input
proof and its exact paired rows as evidence; preserve all real F64, Smooth and output checks.

### Reuse the consumer's actual Position binding (2026-11-14)

The [single-consumer cleanup](../reviews/2026-11-14-extract-position-projection.md) removes a
verified second Position payload projection between width metadata and output copying. The actual
copy helper takes the already borrowed data; Normal/UV retain their independent selected bindings.
Every source-width, dense/sparse/default/domain, field policy, output lifetime and clock stays.
All145 assets tests/one existing skip, strict assets1.95Clippy, stable1.100 library lint and consumer
fmt pass. Two complete110 pairs show zero repeated gains and regressions; all analytic/precision
checks pass. Keep the direct API-use simplification without claiming a parser or library speedup.
Five whole-child RSS medians pass3;17 original timing breaches repeat and the1.2 aspiration is open.

The next isolated draft uses the existing immutable Scene topology summary to avoid traversing
every primitive when the complete requested operation cannot change TriangleList/point/line Scenes.
It must preserve initial/final control, exact unsupported-complex-topology behavior and explicit-target
lookup/duplicate obligations. No draft source, new work count or benefit is in this measured consumer.

### Attribute the current small-import gap before more candidates (2026-11-14)

Pause the isolated topology-summary draft and all owner/error-layout searches. The
[current-source attribution](../reviews/2026-11-14-current-small-import-causes.md) validates1,536
diagnostic observations across real import boundaries, factory regions, allocations/faults,
same-binary executable/stack interventions and the pinned Assimp wrapper. STL1 first/third imports
are93.374/18.230us; common materialization is42.020us, remaining relations2.812us and report
finish2.729us. Factory admission/finalization totals5.898us in its separate worker. Its9.416us
builder-callback total excludes geometry directory writes in preparation and must not be described
as all Scene writing. The actual33 construction allocation requests persist on subsequent imports.
Reading executable pages removes most first-import minor faults; variable diagnostic clocks are
not removable-time estimates or a production warming strategy. Residual construction causes remain
open, and no ordinary qualification is replaced.

Next remove only common detector work that cannot alter selection: `Certain` in the preferred
candidate, or `Certain` in the sole registered extension candidate under Automatic selection,
settles the existing ranking. Retain content confirmation, fallback comparison in every unresolved
case, actual executed work/progress/failure evidence, cancellation and original terminal rules.
This addresses a measured11.937us region without a format-specific route or new cache/proof layer.
Then revisit fixed construction representations with their actual obligations and measured costs.

### Reject isolated decisive detection and locate persistent writer cost (2026-11-14)

The [selection candidate](../reviews/2026-11-14-decisive-detection-experiment.md) passes472Import,
2,875workspace/six skips,17Importdocs,145assets/one skip, strict workspace/assetsClippy,
all fuzz-bin checks and fmt. It deletes a candidate Vec and irrelevant detector invocations while
preserving the existing selected result and actual cancellation/evidence. Two complete110 pairs
nevertheless have zero repeated gains and one repeated OBJ16384prepare/memory regression,
931.958/931.000→989.125/986.750us. That interval executes no detection; its layout mechanism is
unisolated. Reverse only the three owned source/test/ADR files and verify exact e3a2b84 bytes.
No ordinary accepted source or qualification changes, and no RSS rerun for the rejected candidate.

Next sample the accepted real writer. Current append_finite performs one control action per scalar
on an already reserved producer row; do not call it a ledger lock/admission per scalar. Separate its
persistent cost from finite predicates, copying and actual source decode before selecting a broader
construction change. The former32scalar rewrite is an explicitly rejected experiment, not missing
code; revisiting it requires new causal evidence. The topology-summary draft remains isolated.

### Keep bounded finite writes after locating the persistent hotspot (2026-11-14)

The [new accepted-source sample](../reviews/2026-11-14-current-float-writer-cpu.md) assigns
64.31%/63.47% of warmSTL1024 sampled execution to append_finite. The actual success loop performs
per-scalar control, remaining-work, pending-state, row-completion and debt operations beside finite
checking/copying. These use a preadmitted row, not per-scalar ledger locks. This supplies the missing
causal evidence to revisit numeric writer granularity after the earlier neutral cold-only variant.

Keep the [bounded floating writer](../reviews/2026-11-14-bounded-float-writes.md): at most64F32/F64
scalars per existing finite append, one real returned action, actual scalar-length control cost,
same physical field owners and complete destination validity. Source callbacks retain32-scalar
read frontiers and now count one read plus one finite write per chunk. Complete projected-source
checks, projected selectors and integer writers stay. Rejections retain exact original coordinates
and only prior completed private blocks. Work counts actual blocks; no removed scalar callbacks
are charged. Only the common geometry builder/tests change runtime; no Operation API/framework.

Core717/4skip, workspace libraries1,452/6skip, Import session/cancellation61, facade scale/typed
geometry5, assets145/1skip, strict Core library Clippy on1.95/1.100 and fmt pass. Preserve the initial
nonexistent facade test-target command and its successful correction as separate receipts. Do not
relabel the earlier fullworkspace integration campaign as validation of this candidate.

Same-driver public warm imports improve STL1024 from35.927/36.354→16.625/16.6145us,53.73%/54.30%,
with repeated separation across20child medians per variant/round and complete first/last Scene
digests. STL1, GLB32 and tiny F64 PLY remain neutral. Two full ordinary110pairs show one repeated
OBJ16384import/file gain and zero repeated regressions; its tiny final Position payload means the
OBJ difference is not assigned to scalar-copy work. All original analytic/precision checks and
five same-method whole-child RSS medians pass. Seventeen original over3paths still repeat; the
1.2aspiration and final U1–U9 acceptance remain open. First-use fixed construction, richer glTF
declarations and remaining format/postprocess costs require their own actual attribution.

### Read final list fields in the existing comparison consumer (2026-11-14)

The [current extraction investigation and consumer cleanup](../reviews/2026-11-14-direct-list-consumer.md)
locates six coarse original boundaries and repeats complete same-Scene extraction in
322 successful diagnostic children. Small warm extraction is125–167ns; first-use
ordinary and diagnostic times remain separate. Public AttributeRef does not replay
central validation. This supplies no basis for another world-query or getter framework.

Only the comparison consumer changes: its already restricted Points/TriangleList task
uses final public AttributeRef fields and original indices directly, removing generic
ListVertices/ListAttribute expansion. Preserve all Vertex/Corner/Face, sparse/default,
native-width, selected-field error, detached-output and world-transform behavior.
Assets145/1skip, strict all-target/all-feature MSRV Clippy and consumer fmt pass.
Two complete110-path pairs show two repeatable gains and zero regressions: GLB8
extraction file5.2705/4.9995→3.625/3.833us and memory4.979/4.8335→3.354/3.604us.
This is consumer-only; do not label it a parser or library improvement. All semantic
and precision checks pass; five same-method whole-child RSS medians remain below3.

Current absolute STL1 memory import88.583/89.3545us versus Assimp14.5005/14.063us,
OBJ1 preparation47.0205/49.333us versus5.375/4.896us, and GLB32 import364.6665/324.6245us
versus161.75/156.896us identify unresolved work. Forty-nine paths exceed1.2 in both
rounds; sixteen exceed3. The overall goal remains open. Inspect actual fixed construction
allocations and obligations next; historical receiver/cell layout proposals require
new current execution evidence before reopening.

### Reject the coalesced format-selection loan (2026-11-14)

The [single-loan experiment](../reviews/2026-11-14-selection-single-loan.md) kept one
existing numeric execution loan around synchronous detector selection, storage admission,
polling, progress and ranking. It preserved all detector, confidence, fallback, cancellation,
budget and error behavior. Current warm stack samples locate selection at15.52%/17.28% of
STL1 import stacks, but the two complete14-case memory rounds show0 repeatable gains and0
repeatable regressions. The candidate has6 paths over1.2 and1 over3 in both rounds, the same
counts as its reference. The source is restored exactly to23fa047; no production change remains.

This rules out a borrow-boundary cleanup as the current cause. Keep the existing detector
execution and investigate actual countable transition work or format-specific costs; do not
label this result as evidence for asynchronous detection or skipped detectors.

### Count current transition work before another common refactor (2026-11-14)

The [count-only transition audit](../reviews/2026-11-14-transition-counts.md) instruments no
production source and repeats nine fresh memory imports five times each. A one-face STL performs
26 root entries,147 polls,106 operation actions,73 builder actions,12 retained factories,20
ordinary reservations and13 semantic-byte charges. STL1024 keeps the fixed counts and grows
builder actions73→266. Large OBJ/Grid128 execute149,835/451,057 parser charge batches, including
34,753/185,582 singleton batches; builder actions reach18,016/234,352. GLB32 reaches138
retained factories and2,340 operation actions. Counts are stable and semantic checks pass.

This separates fixed small-session work from real format/destination scaling and finds no missing
thread or async stage. It does not price a removable call or authorize deletion of budget,
cancellation, physical ownership or terminal evidence. Keep the common account and ledger
obligations. The next bounded experiment is OBJ-specific charge batching at existing numeric
record boundaries, preserving exact admission/error order; do not reopen rejected direct-cursor
or inline/layout experiments.

### Reject deleting the empty parser poll charge (2026-11-14)

The [empty-poll candidate](../reviews/2026-11-14-poll-without-empty-charge.md) retained terminal
preflight, callback reentry, running/work-open, control/deadline and failure-state behavior while
omitting only the empty attempted-work ledger charge. It passed the relevant check and 726/726
Operation+Import tests. Two complete 14-case memory rounds show 0 repeatable gains and 0 repeatable
regressions; 6 paths remain over 1.2 and 1 over 3 in both rounds. Restore the source exactly to
20ecc08.

The poll count is locating evidence, not a removable-time budget. Keep the common ledger and
control boundary; pursue actual format or construction work instead of deleting individual safety
checks. The earlier OBJ charge-batching question remains format-specific and separately scoped.

### Correct transition counts and close the Position-only experiment (2026-11-14)

The [corrected audit](../reviews/2026-11-14-transition-counts.md) supersedes V1's double-counted
action wrapper, incomplete poll site and merged empty/grouped admissions. V2 locates156 total
control calls,53 explicit begin_action entries and4 empty parser admissions on STL1; Grid128
has455,071 total polls with133,364 empty parser admissions. All45 fresh observations pass the
maintained analytic and precision validator. Original V1 artifacts remain explicitly superseded.
These counts establish no removable-time estimate or latency gain.

The separate Position-only consumer shortcut passes145assets/one existing skip and strict lint,
but two14-case extract pairs have0 repeatable gains/regressions. Both sides have6 paths over3;
the earlier1→6 conversational claim compared different endpoints and is withdrawn. Restore the
owned consumer hunk, recover the small overwritten direct-list aggregate files from their original
raw reports and verify all610 accepted source inputs. No production change remains.

### Finish preserved whole-Scene preparation from its existing summary (2026-11-14)

Keep the [whole-Scene summary change](../reviews/2026-11-14-scene-preserve-summary.md)
for its concrete zero-work behavior. When no normal/tangent change is requested and
the actual immutable topology set contains no Strip/Fan/Polygons, the whole-Scene
request finishes unchanged without the former 2N+1 discovery actions. A seven-row
mixed Scene now accepts zero work and storage budgets. Explicit lookup/duplicates,
complex empty rows, original Scene identity and all three real control checkpoints
retain their obligations. The current work contract is v21; there is no new summary,
proof, cache, compatibility alias or synthetic replacement charge.

Postprocess 330/2 skips, assets 145/1 skip, all-format Scene 9 and fuzz 16 pass. Strict
Postprocess Clippy passes on 1.95/1.100. The final 1.95 workspace passes 2,875 tests/6 skips,
29 warnings-denied docs, strict all-target/all-feature lint, fuzz-bin checks, strict
assets lint and formatting. Twelve packaged feature consumers, eight independent
format tests and 8/1 ignore direct glTF conformance cases pass. All 445 Rust source
members in ten actual archives match current crate contents exactly. Preserve the
initial test's mistaken two-poll expectation and the omitted Scene environment as
corrected invocation/test failures; no production check was removed to pass them.

Two complete 110-path ordinary pairs show zero repeatable time gains or regressions.
STL1 memory import is 87.625/89.9995 us against Assimp 15.6665/14.5625 us; Grid128 is
11,217.896/11,187.7705 us against 7,620.333/7,670.646 us; GLB32 is 319.812/331.6875 us
against 143.7085/150.3335 us. Five same-method whole-child RSS medians remain below 3.
The zero-work functional result is real; a speedup is not established. Sixteen
historical over-3 paths repeat. The active investigation concerns their concrete
remaining construction/format causes, not a ratio-only search or reimplementation
of the already accepted bounded float writer.

### Reconcile current residuals with repaired causes (2026-11-14)

The [current six-process capture](../reviews/2026-11-14-current-residual-cpu.md)
reuses the uninstrumented diagnostic whose nine actually linked product crates
still match current import source. Six full first/last Scene digests pass; native
samples and counts are retained separately from ordinary clocks. STL1024 finite
writer self share is now 22.70/22.77%, not the old scalar loop's 64%. Grid128 is
87.54/87.36% in a format path outside Core construction; GLB32 is 58.60/58.33%,
with 37.31/37.70% in construction including real source callbacks. Direct parser
service self names account for 14.96/14.73% in Grid128 and 10.43/10.71% in GLB32;
those duties are not all removable accounting. Current glTF declarations already
consume events; the old repeated-field lookup is retired. Record/token admission
granularity is the next OBJ responsibility question. No new runtime treatment,
claimed speedup, broad ownership rewrite or repeat of a neutral micro experiment
follows from these samples alone. Small-import first-use time remains only partly
explained by the existing causal executable-page intervention.

### Reject the adjacent OBJ record admission merge (2026-11-14)

The [four-file format-local candidate](../reviews/2026-11-14-obj-record-admission.md)
puts Records and the first lexical chunk into one existing ordered charge_batch.
All 198 OBJ tests, strict affected lint and fmt pass, including the added real
two-limit rejection regression. Two original four-path memory comparisons show
zero repeatable gains or regressions; none of the eight differences exceeds both
IQRs. Restore all four owned files and verify all 610 accepted release inputs.
No broader campaign or common API follows. This lowers the priority of deleting
adjacent parser entries; it does not establish that all accounting/control costs
nothing. Continue with current small changed-normal preparation, whose fixed
residual is not explained by the historical large-normal arithmetic profile.

### Separate current small preparation first use from persistent work (2026-11-14)

The [current uninstrumented caller](../reviews/2026-11-14-small-preparation-first-use.md)
performs 24,656 complete maintained comparison calls in 184 fresh children, retaining
the original Prepare clock and creating all import/Scene/operation owners anew each
time. First/last summaries pass 368 original analytic/precision validations, and
every other returned summary field matches across all calls. OBJ1 first preparation
is 29.417/29.0415 us versus subsequent child medians 3.375/3.375 us; OBJ1024 is
92.6665/86.3955 versus 55.1045/55.93725 us. These are same-binary diagnostic times,
not ordinary Assimp ratios. Tiny unchanged-path zero medians reflect timer
quantization. Original ordinary OBJ1 preparation is still 44.0205/48.375 us versus
Assimp 4.792/4.917 us; no product code or full comparison result changes.

This narrows the next question to first-use startup/construction/finalization in
small changed preparation. It does not isolate executable pages from allocator,
data, branch or cache warming, or authorize deleting the persistent duties that
still run. Preserve the corrected optional-lock-entry validation failure; no
child ran before all actually selected dependency identities were verified.

### Locate changed preparation and share unchanged profile state (2026-11-14)

The [nine-boundary diagnostic](../reviews/2026-11-14-small-preparation-phases.md)
places OBJ1 input preparation at 10.1875/8.6875 us and actual Core construction
at 16.729/12.646 us. All 92 analytic/precision checks pass. Diagnostic logging
and code layout prevent ordinary timing or removable-time claims.

The [profile-state cut](../reviews/2026-11-14-unchanged-profile-state.md) removes
descriptor allocation/copy/sort when the real edit leaves all origins, metadata
owners and ranges unchanged. Existing planning detects selected owner changes;
Space preserves these addresses. Actual physical sharing, remapping/deletion,
destination relations, cancellation and source-first release remain. The 58
affected Core, 330 Postprocess and 145 asset tests, strict Core Clippy and fmt pass.
Two original eight-path comparisons show zero repeated gains or regressions.
OBJ1 preparation is nominally 48.6665/46.4165 to 42.2085/43.438 us, within both
endpoint IQRs. Retain the removal of redundant storage without a speedup claim.
The complete 110-path timing/RSS result remains associated with `4e7fa3c`; the
remaining performance goal is open.

### Remove exact-zero expansion from shared normal generation (2026-11-14)

The [paired complete callers](../reviews/2026-11-14-paired-preparation-first-use.md)
and [subsequent intervals](../reviews/2026-11-14-subsequent-preparation-phases.md)
separate persistent small-Scene publication from payload-dependent generation.
The [zero-product cut](../reviews/2026-11-14-zero-product-determinant.md) returns
the original-order zero sum when all six exact F32 determinant products are zero.
Nonzero expansion/order, F64 behavior, precision and actual control/work remain.
Two full 14-case/110-path pairs establish four repeatable gains and zero regressions;
OBJ16384 memory preparation is 796.1045/788.791 us versus 532.125/530.0005 for
Assimp, and its complete pipeline is 3469.375/3454.625 versus 3359.9585/3356.063 us.
Three separate missing-normal-grid paths also improve twice. Five whole-child RSS
cases succeed. Current qualification is 330 Postprocess, 145 assets, nine Scene
and sixteen fuzz-library tests, strict affected Clippy and fmt. The preceding full
workspace/docs/archive receipts retain their exact original source identity.
Remaining first-use, small publication and format-parser differences are explicit;
49 paths exceed 1.2 in both rounds and sixteen exceed the historical 3x ceiling.

### Retain the semantic normal domain and remove its remaining transport (2026-11-14)

The [compact-domain correction](../reviews/2026-11-14-compact-generated-normals.md)
retains actual Vertex normals through Tangents and Core. The
[direct accumulator](../reviews/2026-11-14-direct-vertex-normals.md) then replaces
C temporary normals, F cached crosses, C+V order slots and repeated Corner traversal
with real V arithmetic/provenance state. Original-order F32/F64 arithmetic and complete
F64 source scaling remain. Unused vertices expand completed values after state release;
hard/mixed/general shapes keep their real algorithm. Dead general Vertex publication,
truncation and coverage tracking are deleted, with no fallback or compatibility work.

Final matched comparisons establish four gains on 24 original paths and three on four
supplemental missing-normal-grid paths, with zero repeated regressions. Final complete
OBJ16384 memory preparation is585.8745/591.125us against528.7915/534.208 for Assimp;
its pipeline is3278.7915/3276.7915 against3355.354/3352.1875. Small OBJ preparation,
STL first import and format-native parsing remain separate residuals.

The cleaned runtime passes2892workspace tests/six skips. Only a test's unit binding
changes afterward; runtime source association, its targeted retry and final strict
all-target workspace lint preserve the earlier complete result. Final29docs,
145assets/one skip,9Scene,16fuzz,all fuzz bins,stable1.100libraries,formatting,
ten actual archives/446exactRustmembers,twelve feature consumers and8+8external/glTF
tests pass, with one existing exporter skip. Both final110-path rounds retain all
original semantic/precision checks. All five separate RSS cases pass, without an
RSS-saving claim. Sixteen timing breaches and47over-1.2 identities repeat; the active
overall goal is not complete. Keep the measured responsibility correction and continue
from actual remaining causes rather than repeating the retired numerical transport.

### Reject isolated factory forecasting removal and locate actual numeric replay (2026-11-14)

The [actual-action experiment](../reviews/2026-11-14-actual-factory-actions-experiment.md)
keeps the same original Ledger and borrowed row while admitting actual actions instead
of a whole declared quota. Four focused budget/overflow/panic/preparation checks pass;
254 of260Operation tests pass, with six old forecast expectations intentionally changed.
Core forecasts remain in this bounded prototype. Two reversed32-path ordinary pairs
retain every semantic/precision check but establish zero repeated gains/regressions.
Restore all three owned files and verify all611qualified release inputs against871e8a1.
No ignored argument, row adapter or candidate-only test remains.

The format audit independently confirms48bytes/facet of STL Position/Face Normal
replay and12bytes/vertex of completed OBJ Position replay into final Core fields.
Generated Normal/Tangent retention has the same owned-then-borrowed copy seam.
Projected OBJ fields and current glTF bounded source reads have different obligations.
Investigate real buffer/lease movement and same-operation attribution before choosing
an ownership interface. Existing completed-Scene sharing is insufficient proof for
fresh input fields; no new registry, validation flag or physical-layout treatment is
selected. The factory protocol experiment is closed, while the overall goal remains active.

### Decode binary STL through the existing source interface (2026-11-14)

The [STL cut](../reviews/2026-11-14-binary-stl-sources.md) removes full Position,
Face Normal and optional Face Color transport vectors, the singleton parsed-mesh
vector, copied binary name and obsolete ASCII wrapper/color/fallback fields. It
reuses the same bounded source interface as glTF and the independent format, with
final finite/cardinality checks and exact source bits retained. The deleted parser
color-composition pass has no replacement charge. Actual source-read cancellation,
budget-first failure, zero publication, native bits, color fallback alpha and
nonfinite error order pass their real regressions.

STL82, facade79, assets145/one skip, Scene9 and fuzz16 pass; strict affected
Clippy on1.95/1.100, fmt and diff checks pass. Two matched original eight-path
memory pairs establish zero repeated gains/regressions. Keep the simpler data flow
without claiming a latency win. Two complete110 rounds retain all semantic/precision
checks: OBJ16384 memory pipeline3147.4585/3146.0625us versus3244.3125/3268.5 for
Assimp; STL1 import95.375/89.6665 versus16.6665/16.25. All five same-method RSS
cases complete. Forty paths exceed1.2 in both rounds; the same sixteen exceed3.
Do not infer source-treatment gains from changes in complete-checkpoint counts.

Confirmed shared causes remain the formerly per-scalar finite writer and uniform
normal transport/grouping; first-use execution and fixed construction allocations
remain incompletely priced. Inspect current fixed authoring/profile directories
and actual destination allocation responsibilities next, distinguishing common
construction from format-specific ingress. The overall goal remains active.

### Replace singleton STL directories with their actual fixed rows (2026-11-14)

The [fixed-table implementation](../reviews/2026-11-14-stl-fixed-tables.md) deletes
seven growable authoring directories and three growable profile directories when
the document has one retained mesh. Binary and single-solid ASCII share the same
existing borrowed-batch path; multi-solid ASCII retains metered directories. Actual
input declarations, final field construction, precision, real cancellation and
source-ordinal/dense-owner distinctions remain. No Core/Operation API changes.

A public System allocation counter observes exactly ten fewer requests in every
one of75 singleton complete imports, with unchanged complete digests. Fifteen
multi-solid imports keep the same requests/digests. STL1 first/later counts
62/61→52/51, Scratch peak8088→4536bytes; ASCII single counts68/67→58/57 and peak
10152→6608. Scratch evidence is not process RSS.

STL82, assets145/one skip, Scene9 and strict affected1.95/1.100Clippy pass. The
bounded review finds no P1/P2 and is closed. Two ordinary eight-path pairs retain
all oracles: STL1 import81.771/92.5→69.1045/73.8125us and STL1024
96.4585/98.3335→92.2505/90.729. Both have lower nominal medians but do not separate
the two variants' IQRs;zero repeated gains/regressions. Keep the verified directory
reduction as a design improvement, without a qualified speedup claim.

Two complete110 rounds and five separate RSS cases finish on the same frozen
runtime. Current STL1 import84.271/85.7285us versus15.146/16.8955 for Assimp;
OBJ16384 pipeline3289.042/3262.625 versus3353.271/3363.6875. Fifty paths remain
above1.2 and the same sixteen above3 in both rounds. Historical workspace/archive
checks are not relabeled as new runs. The overall goal remains active.

### Emit independent faces without smoothing transport (2026-11-14)

The [shared kernel cut](../reviews/2026-11-14-independent-face-normals.md) recognizes
nonindexed and single indexed faces as having no multiple-contribution buckets.
It computes and normalizes each face once and emits its existing three Corner
rows, deleting order/cross workspace, sorting and singleton candidate traversal.
General indexed sharing remains even whenV=C. Original source-width arithmetic,
full F64 scale, error coordinates, actual bounded work and atomic publication stay.
No duplicate preflight, new output domain, validation flag or format branch is added.
Current work contract isv24; maintained consumers and onboarding migrate.

The original six OBJ1 endpoints have zero repeated gains/regressions. Two distinct
supplemental nonindexed GLBs establish the real scaling defect:1024Prepare
625.354/616.4585→94.875/95.0415us, contemporary Assimp40.896/41.2705;
Pipeline936.2495/890.4995→392.9165/435.1245, Assimp225.375/231.896.
Two repeated gains, zero regressions; the32-face nominal change is unseparated.
The original fourteen-case corpus is unchanged.

The full serial runner29877 exits0 with2902workspace tests/six skips,29docs,
350Postprocess/two skips,145assets/one skip,9Scene,16fuzz-library, all fuzz bins,
strict workspace/assets lint, stable1.100library lint and formatting. Ten actual
archives match446Rust members; twelve feature consumers, independent8 and
glTF8/one skip execute. Both complete110 rounds pass every oracle; current OBJ1
memoryPrepare40.167/44.333us versus4.916/5.167 and OBJ16384Pipeline
3300.7915/3276.7915 versus3361.1245/3360.604. Each round has17over3, with16repeated;
46paths exceed1.2 in both rounds. All five whole-child RSS cases pass.
No original-source speedup follows from a change in absolute checkpoint counts.

The [cause synthesis](../reviews/2026-11-14-performance-causes.md) records confirmed
per-scalar management, compulsory hashes, generic JSON replay and independent-face
grouping separately from unresolved first-use execution. A new bounded Assimp
comparison finds one unpriced current redundancy: normal-only edits reconstruct
unchanged logical-mesh/instance/name directories because they share a storage
boundary with changed primitives/attributes. Non-geometry domains, numeric fields,
topology and unchanged profile state already share. Any directory split must price
new import owner costs as well as edit savings, preserve names/indices and release
obsolete fields without retaining ancestor geometry. The
[identical-source1.95/1.100comparison](../reviews/2026-11-14-rust-1.100.md) completes
twelve original memory endpoints in two reversed rounds. All oracles pass; zero
repeated gains and two short preserve-only preparation regressions. The qualified
1.95baseline remains, with no MSRV/source API or allocator change. This compiler
treatment is separate from the unpriced geometry-directory hypothesis.
All agents are closed; the broader goal remains active.

### Share the unchanged geometry directory and locate residual preparation (2026-11-14)

The [directory implementation](../reviews/2026-11-14-geometry-directory-sharing.md)
uses two existing retained owners for unchanged mesh/instance/text rows and current
primitive/attribute fields. Selected and Space edits share the unchanged directory.
Removing an actual named declaration compacts text and rebases every surviving
reference. Fresh construction admits both actual headers and disjoint backings
before numerical source reads. There is no ancestor root, compatibility Deref,
public API or new ownership mechanism. Current preparation action contract isv25.

The final System-counter caller agrees on all120 imported/prepared complete Scene
snapshot pairs. Every import adds one request; changed OBJ/PLY Prepare removes three,
nonindexed GLB removes two, and authored-normal unchanged Prepare remains0.
OBJ1 actual actions61→50 and operation peak2044→1916bytes are ledger observations,
not process RSS. Two ordinary reversed-order comparisons cover20 original memory
lanes and four supplementary named-mesh lanes. All maintained oracles pass; no
lane has a repeated gain or regression exceeding both variants' IQRs in both rounds.
Keep the concrete responsibility reduction without a latency-win claim.

The complete workspace passes2902/six skips after six fixture compile migrations
and two obsolete physical/identity expectations are corrected. Strict Core
all-target/all-feature lint, assets145/one skip, independent Scene9 and fuzz16 pass.
Serial qualification completes strict workspace/assets lint,29docs, all fuzz bins
and formatting, stable1.100library lint, twelve package feature consumers,
independent8 and glTF8/one skip. Ten actual archives match446Rust members.
Both complete110 rounds pass every oracle. Current OBJ16384 memory Import is
2446.7915/2413.8545us versus2417.333/2383.938; OBJ1 Prepare remains41.938/42.771
versus4.9165/4.5835. Exactly the same16historical identities exceed3x in both
rounds;41repeat above1.2. All five whole-child RSS cases pass3x. These complete
results are separate from the paired affected-lane comparisons.

The [six-child native capture](../reviews/2026-11-14-preparation-residual-cpu.md)
locates distinct residuals: small OBJ1 fixed/construction work, one1024-face
primitive's normal generation77.56/81.19%, and many-mesh profile editing
30.00/29.76% plus geometry editing23.70/22.07%. Heap-sift self samples alone are
12.47/11.35% of many-mesh Prepare. A separate bounded source audit proves current
successful edits preserve strict surviving owner order and metadata's second key.
After this qualified unit and its precise commit, remove only the two redundant
edited-profile sorts and their unused import. Keep fresh producer sorting,
actual remapping/compaction and destination references; do not replace sorting
with a prepass or proof framework. The CPU shares locate work, not removable cold
latency. A separate read-only source comparison examines the remaining bound
normal-reader arithmetic against Assimp without changing this frozen unit.

### Remove ordered-edit profile normalization (2026-11-14)

The [closed-edit cut](../reviews/2026-11-14-edited-profile-order.md) removes exactly
two `sort_rows` calls from the source-order remap builder and narrows the remaining
helper to fresh construction/tests. No prepass, skip/proof protocol, new plan or
runtime guard replaces them. Current action labels migrate tov26. The source-bound
mapping preserves strict owner order/injectivity and the original or compacted
metadata second key; fresh unordered authoring still sorts and checks duplicates.

Existing1075Core/Postprocess tests/six skips, strict affected all-target lint and
fmt pass. Two ordinary reversed-order comparisons retain every oracle across
four original OBJ Prepare/Pipeline lanes and four supplementary named-mesh lanes.
GLB256 Prepare339.271/336.3955→258.8125/267.208us is a23.715/20.567% repeated
separated gain; contemporary Assimp44.0415/44.3755. Other nominal changes do not
separate both IQRs in both rounds. There is one repeated gain and no repeated
regression. Assets145/one skip, independent Scene9, fuzz16 and strict
stable1.100 affected-library checks pass.
Previous full110/RSS/package results retain their original source identity.

The next independent experiment follows the linked-reader audit: bind a borrowed
concrete dense-F32 triplet source once for nonindexed normal generation, retaining
safe bounds, both output widths, unchanged arithmetic/control and current
indexed/sparse/F64 fallbacks. That experiment is not implemented or measured here.
The overall goal remains active.

### Bind nonindexed F32 Position triplets once (2026-11-14)

The [concrete reader cut](../reviews/2026-11-14-dense-normal-triplets.md) reuses
the existing borrowed F32 triplet `PositionSource` in production. It removes
layout, width, lane and scalar-triplet reconstruction from the actual eligible
row loads. Safe logical/row bounds, canonical identity ordering, determinants,
both output widths, rounded checks, control, ownership and real fallback remain.
No new public API, owner or numerical/work policy is introduced; contract staysv26.

Primary GLB1024 Prepare95.417/98.9375→81.042/77.229us has a borderline
unseparated first round and separated second round. Strict repeated-win count
is0. Twelve independent original/many-mesh control lanes have no repeated
regression. Keep the bounded representation cut, disclose the528-byte binary
increase and do not retry the primary measurement until green.

The complete source passes2902workspace tests/six skips,29docs, strict
workspace/assets/stable1.100library lint, actual consumers145/9/16, twelve package
feature configurations, independent8 and glTF8/one skip. Ten actual archives
match446Rust members. Both original110 rounds pass every oracle; the same16
historical identities exceed3x and40repeat above1.2. Current OBJ16384 memory
Import2488.542/2506.271us versus2406.8335/2409.3125; OBJ1 Prepare41.2705/41.5835
versus4.6245/4.854. All five whole-child RSS cases pass3x. The goal remains active.

A separate read-only mathematical audit proves a possible zero/one/two-nonzero
product guard bit-equivalent under the existing narrow-source contract, including
signed zeros and midpoint rounding. Any later guard-only experiment must keep
the general expansion and price an analytic all-six-nonzero oblique fallback;
no such algorithm change is implemented in this qualified reader checkpoint.

### Close the two-term determinant experiment (2026-11-14)

The [guard-only trial](../reviews/2026-11-14-two-term-determinant.md) passes
all351 Postprocess tests and strict affected lint after an independent literal
bit test first passes on the original algorithm. Two ordinary four-lane hit
rounds and four-lane all-six-nonzero fallback rounds have zero repeated qualified
gains or regressions. The intended1024-face Prepare80.187/82.375→72.8535/77.2295us
differences are below the respective maximum IQRs. Remove the production guard;
all611 accepted runtime inputs match75eab09 exactly. Keep the independent
midpoint/cancellation/zero-sign regression. No broadened campaign or unchanged
case retry follows this rejected numerical treatment. The goal remains active.

### Reduce sparse F64 magnitude work through its stored values (2026-11-14)

The [shared normal query](../reviews/2026-11-14-sparse-f64-magnitude.md) replaces
logical sparse binary lookups with physical explicit-tuple traversal and one
default only when the logical Position domain uses it. The complete logical
maximum, F64 scale, output bits, actual source representation, bounded control
and publication remain identical. Both normal routes use the same private
query; tangent magnitude collection already has the correct physical traversal.
The current action contract advances to v27 without retaining deleted work.

Two matched public-caller rounds with 100003 logical rows/two explicit tuples
reduce complete operation 399.271/423.396→24.5205/23.708 us, beyond both IQRs.
Consumed actions 14319→33 and staging 960→960 bytes agree with the algorithmic
change. The seven-logical-row control still consumes 33 actions and has no
qualified gain or regression. All 184 fresh child operations agree on full
imported/prepared snapshot digests for their logical size. This is a supplemental
public sparse caller, not a new Assimp corpus or a claimed ordinary timing gain.

Four focused tests and 353 all-feature Postprocess tests/two skips pass, alongside
strict affected all-target lint/fmt. The old test requiring `ceil(N/7)` magnitude
actions is replaced by actual output/representation/work/staging obligations.
Twelve original/supplemental ordinary control paths have zero repeated qualified
gains or regressions, with all existing precision/semantic oracles intact.
Actual consumers pass 145 assets/one skip, 9 independent Scene and 16 fuzz-library
tests. A missed live fuzz v26 assertion causes seven initial failures; migrating
that assertion closes all failures without changing the priced runtime.
All fuzz bins and root/assets/Scene/fuzz formatting pass. Previous
complete 110/RSS/archive receipts retain their actual source identity.
The overall goal remains active.

### Refresh preparation attribution after the accepted repairs (2026-11-14)

The [current native capture](../reviews/2026-11-14-preparation-action-residual.md)
uses committed `ccafc13`, six complete public-call children and all 611 unchanged
runtime inputs. The previous profile sort is absent. Many-mesh profile work is
14.43/14.10%; action Begin/Complete self samples across actual preparation total
204/679 and 210/688. The single-large-primitive case remains dominated by normal
generation 69.95/73.12%, with only 31/1105 and 43/1075 action-management self samples.
Do not transfer one shape's candidate to another as a universal cause.

Nearest visible many-mesh management callers include retained profile building
40/42 self samples and final profile relation closure 31/29. The next bounded
source question is row-sized protocol granularity: keep real owner mapping,
destination membership/order, capacity and error/control obligations, and
evaluate existing bounded Copy/row actions. This observation selects source
analysis; it does not establish a new timing gain or authorize skipped closure.
Sparse Corner/Face projection candidates remain outside these observed slow
callers. No current runtime code changes in this attribution checkpoint.

The follow-up real-count probe confirms 1281 input/kept origin rows and 2562
state-write actions for the actual 256-mesh request, 161/161 and 322 for
32 meshes, and no profile rewrite for OBJ1. Metadata descriptor count is zero.
Its three fresh children execute five complete new import/prepare calls; a
zero first elapsed reading can permit a later call even with a tiny positive
loop interval. Raw records retain actual call counts. Both temporary source
additions are removed and all 611 ordinary inputs match the accepted source.

Select the origin writer as the next narrow implementation experiment. Batch
the same ordered map/check/capacity/write operations through existing bounded
execution, with an honest bound for owner-partition comparisons. Keep the
metadata loop, shared/no-rewrite route, final relation closure and physical
owners unchanged. Price the actual complete public request and retain zero-work
OBJ1 as a control. Metadata and selection-scratch batching remain separate,
unimplemented candidates; no origin-row timing benefit has been measured yet.

### Reject the isolated origin-row batch (2026-11-14)

The [one-writer treatment](../reviews/2026-11-14-origin-row-batch-experiment.md)
uses existing bounded actions for identical ordered origin mapping, membership,
capacity and writes, with a mapping-count-aware comparison bound. Candidate
Core/Postprocess1079 tests/six skips, strict affected lint and fmt pass.
Two four-lane named-mesh rounds and two eight-lane original control rounds keep
every oracle but establish zero repeated qualified gains or regressions.
GLB256 Prepare257.917/262.9585→248.3335/245.896 us separates both IQRs only in
round two. Do not retry this treatment until green or call its reduced action
granularity a proved speedup.

Remove the production/helper/candidate-only test and v28 labels. All 17 owned
paths are reviewed before removal, and all 611 ordinary runtime inputs match
accepted `ccafc13` afterward. Current work contract stays v27. No actual source
or metadata responsibility is weakened, and no new full qualification is
inferred from the rejected candidate's1079 tests.

Do not automatically move to the adjacent metadata/scratch/relation micro-batch
list. Metadata is absent from the actual named-mesh case, and the source-count
diagnostic already distinguishes this path from no-rewrite OBJ1. The next
architectural question is whether generated attribute insertion should force
rewriting all canonical source-origin records, given the actual unchanged
identities. Price the actual representation and reference duties before adding
an alternative owner mapping or sharing mechanism. The active goal remains open.

### Carry Attribute direct sources with their declarations (2026-11-14)

The [complete domain migration](../reviews/2026-11-14-attribute-direct-origins.md)
retains one optional source reference in each actual Attribute descriptor and
removes its flat-origin attachment/remap route. glTF carries the original
accessor ordinal at declaration creation. Source/projected descriptors preserve
the reference, generated Normal/Tangent fields have none, and Space preserves
it through existing correspondence. Source inventories and other origin domains
remain shared; actual metadata-owner changes retain their output closure.

All150 matched complete import/prepared snapshot pairs agree. Named256 Prepare
254.458/261.000→198.3545/200.1875us is a repeated22.05/23.30% gain beyond both
IQRs, while contemporary Assimp43.604/44.854us leaves4.549/4.463x. Actual work
12815→6918, allocations782→780 and peak394596→383216B. Three other named paths
and twelve original Import/Prepare/Pipeline controls have no repeated gain or
regression. Actual descriptor stride144→152B raises small originless peaks
16–32B; complete Import costs are included. Work contract is nowv28.

Associated Core/glTF/Postprocess behavior, public source lookup and exact narrowed
work rejection pass. Final frozen-source qualification completes on2026-11-15:
workspace2909PASS/six skips,29 docs, strict workspace/assets lint, stable1.100
library lint, assets145/one skip, independent Scene9, fuzz16/all bins, all fmts,
12 feature consumers/eight independent-format consumers/eight glTF tests,
and ten archives with446 exact Rust members. Both original110-path rounds pass
all oracles but retain sixteen historical3x breaches;45/47 paths exceed1.2x.
The report exports all220 rows and five actual Darwin process-RSS medians.
The original complete goal remains open.

The user requests renewed whole-chain root analysis before another speculative
implementation. Two complementary read-only reviews confirm that STL already
decodes into final checked fields and selected normal insertion already shares
unchanged data. A repeated source-resolution/dependency/mapping seam remains,
but its current first-use cost is unknown. Next run the same-source complete
first/subsequent caller control and coarse responsibility split before selecting
that refactor. Do not reopen closed micro-experiments. The separately audited
fresh/Space Profile relation deletion remains an unapplied draft; it contributes
no timing claim and is not automatically the next treatment.

### Reassess complete first-use responsibilities before another treatment (2026-11-15)

The [current complete-caller diagnostic](../reviews/2026-11-15-current-first-use.md)
executes the two reviews' distinguishing measurement, using current production
source122cb2b with plain and coarse-phase executables. All368 fresh children
complete;736 first/last analytic/precision summaries agree, as do all subsequent
non-time observations. Original endpoint clocks and destruction locations stay
unchanged. The plain current OBJ1 Prepare first/subsequent values are
23.5415/24.792 versus2.667/2.667us; those different driver executables do not
replace ordinary42.4585/43.396us observations.

Per-child instrumented first-use differences are distributed: destination
construction/sharing5.833/5.9375us, source plan3.7915/3.791us, input binding
3.356/3.188us and Normal production3.4585/3.3965us. Evidence and direct
completion are smaller. STL actual materialization is the leading boundary,
26.29175/25.146us of the57.89575/57.3125us complete difference, without
distinguishing individual domain owners or code-page/allocation/cache effects.
The report retains246 summary rows and all limitations. No production treatment
is selected solely from these inclusive clocks. Keep source-selection authority
consolidation as a common interface question; do not present it as the measured
main residual or reopen closed micro-experiments. The overall goal remains active.

### Qualify Profile references at their actual writer (2026-11-15)

The [complete Profile cut](../reviews/2026-11-15-profile-checked-writes.md)
deletes final source/resource, origin owner/source/order and metadata-owner
replay for Fresh and Space. Fresh construction already checks the complete
actual layout; Space shares those same owners and preserves addresses.
Keep Selected actual rewritten-metadata closure, the real Validate/DraftBuilt
boundary, all remaining deferred domain relations, cumulative limits and
physical lifetime. Delete the complete algorithm/work quote and unreachable
error/adapter, with its dedicated traversal test. Literal action contract is v29.

All 2087 affected tests/six skips, strict affected lint, independent Scene9,
assets145/one skip, all fuzz-target checks and fmt pass. Two reversed-order
24-path ordinary rounds pass every analytic/precision oracle, with zero
repeated gains and zero repeated regressions. STL1 Import80.667/82.9165 to
79.708/81.3545us does not exceed dispersion. Retain the responsibility cleanup
without claiming a latency repair or rerunning an adjacent micro-experiment.
The report exports all48 rows and actual reduced Import action evidence.

One separate read-only Space audit finds that six-domain actual/source
correspondence is followed by the entire Fresh relation scan. Its complete
reference-preservation argument and private-constructor boundaries justify
preparing one Space consumer/adapter deletion draft. No draft is applied while
this Profile source is frozen. Also challenge whether functional correspondence
requires runtime recalculation by the same conversion helpers: keep all checks
that uniquely own new numerical predicates, source qualification or external
values, rather than preserving a second full traversal by assumption. No new
Space timing benefit or implementation is claimed at this checkpoint.

### Let Space actual writes own their conversion (2026-11-15)

The follow-up audit finds no external destination/value callback between the
private source-bound Space writer and publication. The complete
[checked-write cut](../reviews/2026-11-15-space-checked-writes.md) therefore
removes six-domain post-write same-helper recomputation/comparison and its work
quotes/helpers, followed by the redundant Fresh relation replay and edit-only
adapter. Keep complete source preflight and share/rebuild decisions, all actual
writer predicates, preserved reference columns, exact binding, cumulative limits,
physical lifetime and failure-original behavior. Fresh deferred references remain
independent. Delete comparison-only forged-output/count tests; preserve actual
literal conversions, rounding, precision, sparse/winding and lifecycle cases.

Initial Core/Postprocess1066 tests have one new fixture assertion failure:
negative-zero spot-cone input was already canonicalized by its original
constructor. Compare unchanged source bits against the captured original value;
do not change production. Corrected1066 tests/six skips, strict affected lint,
Scene9, assets145/one skip, all fuzz-target checks and fmt pass. Independent
adversarial review has zero new P1/P2. Action contract is v30.

Eighteen complete public-caller input/output snapshots match. Two reversed
six-case first-conversion rounds establish five repeated gains/zero regressions:
Grid1285705.750/5732.6875→2698.896/2683.6875us, STL1024
193.6665/206.229→131.0005/129.6255us. Actual work drops and operation peaks
stay equal; these are not RSS. Twenty-four original Import/Prepare/Pipeline
controls have zero repeated gains/regressions and all oracles pass. This does
not repair original small first-use Import/Prepare.

Final frozen-source qualification completes at 2026-11-15 02:39 +08:00:
workspace2895PASS/six skips,29 docs, strict workspace/assets lint, stable1.100
library lint, all fuzz binaries/workflows, all fmts, twelve feature consumers,
eight independent-format consumers, eight glTF conformance tests/one skip and
ten actual archives/446 exact Rust members. Both original110-path rounds pass
all oracles; each has47 paths above1.2x and the same sixteen above3x. The report
exports all220 rows and five actual same-method process-RSS medians. Current
OBJ1 Prepare42.8545/42.771us versus5.2505/5.1255us and STL1 Import
76.1665/84.333us versus15.042/16.8545us remain unresolved. No subsequent
preflight treatment is automatically selected from the Space result. The
overall goal remains active.

### Bound the remaining source-binding and descriptor hypotheses (2026-11-15)

The [current-source diagnosis](../reviews/2026-11-15-remaining-edit-responsibilities.md)
follows the completed `a76a07f` resource contract. Three bounded source reviews compare OBJ
preparation, STL import and mutable-source edit feasibility against Assimp. One four-case
Import diagnostic observes 276 complete calls; the nested preparation diagnostic observes
552 complete calls in two reversed rounds. All maintained analytic/precision checks pass;
all current shipping source hashes remain unchanged.

OBJ1 first Core preflight is 1.000/1.0415 us; geometry plan 0.708/0.729 us; actual geometry
destination including new numerical writes 3.000/3.1665 us. The ordinary 41-us residual cannot
be assigned wholesale to a repeated source scan, and the differently linked diagnostic's
27–28-us endpoint is not an ordinary win. A post-finish in-place large suffix/range update
cannot simply discard bounded cancellation or fabricate completed work. The source-owned
changed-domain alternative remains an unpriced candidate. No production implementation,
empty-domain retry or new general proof/overlay is accepted at this checkpoint. Current
two full110 rounds still have four repeated timing failures; the overall goal remains active.

The [same-program cross-format state control](../reviews/2026-11-15-cross-format-first-use.md)
then completes 460 children and 1,748 valid outputs. A preceding OBJ/PLY/glTF import reduces
the next new STL1 Import from 66.9795/70.979 us to approximately 30–32 us in that diagnostic;
common head/tail fall from about 12–13 us each to 3–4 us. Actual common code is already shared.
This narrows the current residual toward shared first-use execution state, while allocator,
code residency, cache and prediction remain combined. No shipping prewarming or source win
is inferred; ordinary timing and active-goal status stay unchanged.
