# baozi-core

Baozi's canonical scene model and domain vocabulary: validated immutable Scenes,
borrowed typed readers, entity IDs, geometry and attributes, appearance,
deformation and animation data, math, coordinate conventions, and validation.
Bounded snapshots support test and debug evidence.
Explicit base-pose world-transform tables and instance/Scene bounds queries provide read-only
spatial results with generation checks, work/allocation limits, and cancellation.
`scene.topologies()` returns the actual topology kinds, including empty primitives, in constant
time. Its `contains` and `has_surfaces` queries need no traversal or allocation.

Scenes retain real source identities, observed resources, optional direct declarations, and
metadata owned by an entity or source object. `scene.source_identities()` and
`scene.profile_resources()` borrow the retained facts. `scene.source_origin(owner)` resolves
an entity's optional direct declaration using its generation-qualified `metadata_owner()` token:

```rust
fn inspect_origin(scene: &baozi_core::ValidatedScene, node: baozi_core::NodeRef<'_>)
    -> Result<(), baozi_core::SourceOriginLookupError>
{
    if let Some(source) = scene.source_origin(node.metadata_owner())? {
        let _ = (source.resource().identity(), source.locator());
        for entry in source.metadata_entries() {
            let _ = (entry.key(), entry.value());
        }
    }
    Ok(())
}
```

An absent origin is valid. Direct declarations identify current source objects; Scenes retain
no contributor graph or operation history. Resource identities grant no IO authority.
`SamplerRef::is_implicit_default()` distinguishes implicit default samplers from authored
samplers with the same state. Snapshots use draft schema revision 1 and include primitive-local
attribute owners and these direct facts.

Single-primitive edits preserve unrelated primitive storage. Attribute handles identify the
owning primitive and local field in one Scene generation; generated-field reports return the
same handles accepted by `ValidatedScene::attribute`.

Scene construction and edits admit actual storage capacity against one invocation's budget.
Domain values are ordinary inline data. Actual numeric aliases use fallible
`SharedOutputStorage<T>` backed by `Arc<T>`; names, topology and secondary descriptor
blocks use a fallible unique owner. Edits keep unchanged groups in their existing
primitive, and stage only replacement descriptors, compacted names or changed topology.
All changed rows apply through the same reversible field-group guard before final
completion, including one-row and complete-coverage requests. Each candidate keeps one incremental
`StoreBuiltOutput<T>` storage owner through construction, relations, parser acceptance or edit
evidence creation, and final control. Only consuming completion of the original operation unwraps
that value. Rejection or unwind destroys its new fields before releasing the root reservation.
IO, evidence, node compilation and relation scratch retain their separate reservation lifetimes.
Selection evidence keeps its independent reservation in a pending-output carrier until accepted
completion; the public evidence then owns ordinary remap buffers without an inactive ledger edge.

A completed Scene or report carries no persistent quota account or strong invocation ledger.
Several retained results can collectively exceed any one invocation's storage limit.
Logical cardinality and source-projection limits remain separate from actual storage admission.
The former additional initialized-byte quota based on private target-ABI headers is removed.
Each field's actual capacity and work still pass admission before its first source callback;
a later field can reject capacity after earlier admitted fields have completed.
The internal `SceneEditTransaction` attaches the exact mutable source after immutable preparation
on the original operation and owns both through consuming completion. Changed output receives a new generation, while
unchanged and failed edits preserve the caller's source. Shared immutable fields keep their
actual storage alive independently of the source Scene or its report. Sharing existing source
backing adds no new capacity charge; after completion, its last physical owner determines release.

This is the canonical-model layer. Applications normally use its types through
the [baozi facade](https://github.com/Latias94/baozi/blob/main/crates/baozi/README.md). Scene construction, validation proofs, and
storage machinery are internal. Workspace adapters use the hidden `__scene_integration`
namespace; private constructors and linear capabilities enforce ownership independently
of Cargo features. Model vocabulary does not imply that every importer supports that data.
The crate requires the Rust standard library; optional `mint` support currently
provides `Vec3` conversions.

See [reading Scenes](https://github.com/Latias94/baozi/blob/main/docs/model/reading-scenes.md), the
[API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md),
[format support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-core/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-core/LICENSE-APACHE), at your option.
