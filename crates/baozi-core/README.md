# baozi-core

Baozi's canonical scene model and domain vocabulary: validated immutable Scenes,
borrowed typed readers, entity IDs, geometry and attributes, appearance,
deformation and animation data, math, coordinate conventions, and validation.
Bounded snapshots support test and debug evidence.
Explicit base-pose world-transform tables and instance/Scene bounds queries provide read-only
spatial results with generation checks, work/allocation limits, and cancellation.
`scene.topologies()` returns the actual topology kinds, including empty primitives, in constant
time. Its `contains` and `has_surfaces` queries need no traversal or allocation.

Provenance retains two kinds: `Source` declarations and `Operation` nodes. Sources may depend
on earlier, strictly ordered, distinct Sources; their identity and metadata describe only that
source object. A node's depth is one plus its maximum parent depth, or one without parents.
Owner provenance attachments and `ProvenanceRef::parents()` expose immediate relationships as
borrowed, exact-size iterators without allocation. To collect effective sources, follow each
node's real parents, including Source parents, and choose an application-specific traversal and
shared-ancestor deduplication budget. Do not stop at the first Source:

```rust
fn visit(node: baozi_core::ProvenanceRef<'_>, remaining: &mut usize) {
    if *remaining == 0 {
        return;
    }
    *remaining -= 1;
    if let baozi_core::ProvenanceKindRef::Source(source) = node.kind() {
        // Inspect this declaration's identity or metadata here.
        let _ = source.locator();
    }
    for parent in node.parents() {
        if *remaining == 0 {
            break;
        }
        visit(parent, remaining);
    }
}
```

This example budgets node visits and may revisit shared ancestors. Callers that need unique
results can deduplicate visited nodes by `ProvenanceId` and collected source identities separately.
Dependency topology uses the existing retained parent pool and snapshot Source/Operation tags;
unchanged leaf-only inputs keep their existing snapshot encoding.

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
