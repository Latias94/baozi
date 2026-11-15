# Remove the unused aggregate transform sequence domain

Node construction no longer accumulates a detached transform-scalar count or rejects that
count above `u32::MAX`. Each stored node already owns its closed `AuthoredTransform` inline;
there is no aggregate transform scalar pool, scalar offset, allocation or format rule using
that sequence domain. The four-file deletion removes 29 lines, including its private error,
public mapping, public enum variant and string-code arm. No replacement protocol is introduced.

This is a correction to the accepted input domain, not a measured performance treatment.
It does not explain or claim to repair the remaining small-model latency gap.

## Actual representation and limits

`NodeAuthoringNode` carries a closed Matrix/TRS value. `StoredTransform` keeps that same value,
and `NodeStorage` allocates node rows, child indices and names. Its byte plan accounts for each
transform through `size_of::<StoredNode>()`; public readers and snapshots read the per-node
value directly. Assimp's `aiNode` likewise holds its `mTransformation` matrix in the node.

The removed count never left the private compilation context. Its only consumers were its
own checked increment and u32 rejection. An independent source review follows all named
references and verifies that no numerical index, output, animation target or producer uses it.

Real node IDs still require `N + 1` canonical rows to fit their u32 domain, including the
synthetic root. Actual storage capacity/bytes, graph/root/depth/reference/work limits and
bounded cancellation remain. Matrix/TRS representation, original finite component bits,
signed zero, shear, accepted quaternion policy and source coordinates are unchanged.

The independent u64 semantic-cell budget remains authoritative. For `N` authored nodes,
transform-component sum `T` and present camera/light attachments `A`, it is `T + 2N + A`.
Checked accumulation, exact per-node enforcement and Scene-wide remaining-budget subtraction
are retained. Removing the detached scalar domain does not waive this logical budget.

The additional old restriction matters only when callers enlarge the independent limits:
`2^28` Matrix nodes have `2^32` components while their node IDs still fit. This is a cardinality
example, not an allocation experiment or a claim that such input passes physical/resource
budgets. No enormous fixture or artificial private-counter mutation is needed to establish
that an unaddressed aggregate scalar sequence is not a storage requirement.

## Source compatibility and verification

**Breaking change:** `SceneValidationError::TransformDomainTooLarge` and string code
`node.transform-domain-too-large` are removed. Explicit downstream references must be deleted;
`#[non_exhaustive]` does not make removal of a named variant source-compatible. Other Node
validation errors, generic Node-authoring terminal classification and runtime cause ownership
remain unchanged. No compatibility variant or deprecated alias is retained.

Rust 1.95 all-target/all-feature workspace check passes. All 710 Core library tests pass,
with four existing manual skips; strict all-target/all-feature Core Clippy and workspace fmt
also pass. Existing real-input tests cover exact Matrix/TRS/attachment cell budgets, Scene
remainders, source coordinates, component bits, original buffer cleanup and interruption.
No test source changes or implementation-mirroring tests are added.

Verification is proportional to this deletion. The last complete timing/RSS/archive checkpoint
is [the sole-invocation-owner source at `1348c17`](2026-11-15-sole-invocation-owner.md), before
this cut. Its binary is not relabeled as this source, and no new timing, RSS, full-workspace
test or package campaign is claimed here. The parent acceptance goal remains open.

The bounded necessity memo is
`.git/baozi-review/format-depth-execution/node-transform-domain-necessity.md`; executed commands
and logs are recorded in `target/review/format-depth-execution/node-transform-domain-verification.json`.
