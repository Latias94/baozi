# Own a single-node world query without heap tables

The current complete STL1 memory Extract has 3,721 native instructions versus
Assimp's 2,122, with no endpoint code-page fault events in either recording.
Baozi's general `base_pose_world_transforms` envelope accounts for 1,518 of its
instructions. That envelope includes real matrix/output work and two Vec capacities;
it is not a removable-time estimate. These observations belong to committed
runtime `a62cb7bd` / ordinary binary SHA-256
`ce790359c774c715b626d8017fa45bf5b251150a3e74ae28ea2b3b9afedeedeb`.

STL's retained Scene has one source attachment node. A validated one-node forest
has one root and no source children. Its world query needs one actual local matrix
and no input-sized traversal queue. The current result nevertheless allocates a
one-matrix Vec and a one-index queue, initializes an identity slot and overwrites
it. This is a concrete general query ownership opportunity, not an STL parser
branch or a changed comparison caller.

## Representation and scope

Use a private concrete representation for one matrix versus the existing Vec of
matrices. Keep generation, node count, O(1) checked lookup, F64 result bits, all
bounds methods and post-Scene lifetime. The single matrix is owned inline and
`allocated_bytes()` truthfully reports zero backing bytes. Zero-node and multi-node
queries retain their current numerical and traversal behavior. Do not add a general
small-vector abstraction, cache, option, unsafe initialization or a second public
query method.

For one source node, derive the same `local_columns` value and store it once.
Keep two real work steps for evaluation and result initialization, complete work
admission before effects, cancellation before work and before return, and actual
byte admission. Inline owners are already excluded from this query's byte metric;
do not charge a fictional heap matrix or traversal queue. Remove only the queue
work that has no traversal consumer in a one-node validated forest. Do not infer
identity from approximate floating-point equality, source format or authoredness.
Any matrix/TRS representation, including signed-zero and nontrivial transforms,
must produce the same result bits as the existing root path.

Production changes are limited to `crates/baozi-core/src/base_pose.rs`. Reuse and
strengthen the actual public base-pose tests under
`canonical_scene/store/construction/node_scene/tests/public_base_pose.rs` for a
single-node result, actual zero backing, zero-byte quota, exact work failure,
generation/range checks and lifetime. Preserve multi-root/reordered, numeric,
deep traversal, cancellation and selected/Space behavior assertions. Update the
query documentation in `docs/model/reading-scenes.md` to describe actual backing
and single-node traversal. No format, consumer/comparator, Operation, Scene node
schema or synthetic-root migration belongs to this unit.

## Verification and keep decision

The parent exclusively runs Rust1.95 toolchains and sampling, sequentially with
the root target. First observe the new actual-zero-backing requirement fail on
the accepted implementation while semantic single-node matrix assertions pass.
Then implement the representation, run focused public-query/Core/PostProcess tests,
strict checks, doctests and the real Assets/Scene consumers. Existing generation,
range, bit-precision, cancelled/failed query and lifetime checks remain real proof.
The private `base_pose/tests.rs` result literal migrates to the concrete storage
representation without changing its lookup assertions.

An inline matrix makes the owning result and Result carrier larger. This is an
explicit regression risk; smaller allocation count alone does not select the
change. Build from the established absolute ordinary source, inspect actual return
transport and original native extraction, and compare the unchanged original32
memory paths in two reversed orders after all agents/builds/tests stop. Require
correct behavior and an assessed ordinary regression profile. Do not use hints,
layout tuning or a benchmark-only path to rescue a neutral or regressing trial.
Expected ordinary benefit is unknown; the measured 1,518-instruction inclusive
envelope is only a bound on relevant executed responsibility, not saved time.

The parent goal remains all original format-depth/extension/cleanup and final-source
110/RSS requirements. The current four repeated timing breaches remain unfinished;
this single-node query unit does not redefine that objective.

## Completed implementation and bounded acceptance

The private single/many representation and its existing public tests now establish
actual zero heap backing and zero-byte quota success for one node. The initial
strengthened assertion failed with two allocations on the accepted reference.
Thirty focused queries and the 1,109-test Core/PostProcess suite then pass, with
six existing skips. Workspace strict all-target/all-feature lint, 29 doctests,
Assets 145/one skip, Scene ten, fuzz library 16/all bins and formatting pass on
the unchanged 1,070-input freeze. Scoped simplification and formal lite review
complete with zero findings.

The ordinary executable retains the original caller and compilation policy. Its
STL1 Extract native capture passes the original oracle and reduces the complete
endpoint from 3,721 to 1,988 instructions. Both reversed original 32-memory-path
comparisons pass all oracles and establish zero stable gains or regressions.
Retain the verified public allocation capability with its measured return-carrier
risk; claim no stable latency gain. The [result report](../reviews/2026-11-18-single-node-world-query.md)
and 64-row CSV preserve the values and qualification boundaries. Complete
110/RSS/archive evidence still belongs to reference `a62cb7bd`; the final parent
qualification and remaining performance work are not repeated or closed by this
bounded unit. The later [complete current-source qualification](../reviews/2026-11-18-single-node-world-query.md#complete-current-source-qualification)
now supplies workspace2,930/six skips, ten archives with616 exact Rust members
and ten README files, twelve executed feature configurations, independent-format8
and glTF8/one skip. Two complete original110 rounds pass all oracles but retain
the same three major timing breaches; all five RSS ratios pass3. This supersedes
the reference for current qualification, without changing the paired neutral
conclusion or completing the original parent timing goal.
