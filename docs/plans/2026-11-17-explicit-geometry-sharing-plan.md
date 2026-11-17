# Explicit final geometry payload sharing

The current glTF producer reuses accessor readers but retains a separate final numeric
payload for every attribute descriptor. Core already owns immutable, shareable final
payloads, yet fresh authoring cannot request that sharing. Close that ownership gap
through the existing authoring and construction path.

The accepted baseline is runtime `9db5d290`, with complete qualification in
[the current runtime report](../reviews/2026-11-17-current-runtime-qualification.md).
Its original GLB32 workload has 96 attribute descriptors backed by 96 separately
retained payloads, although they use only three distinct accessor interpretations.
The earlier approximately 21-microsecond retention span includes necessary work;
it is neither the price of duplication nor a promised speedup.

## Input and ownership decision

Add `GeometryAttributeLocalId` and
`GeometryAttributeAuthoring::shared(semantic, domain, target)`. The ID addresses an
earlier attribute row in the same flat authoring slice. Its target must be a direct
definition, rather than another reference. Shape and representation come from that
definition; each consumer keeps its own semantic, domain, origin and conventions.

Use one new arm in the existing private payload input enum. Final Scene storage
keeps its existing owners and descriptor representation. Resolve references before
publication; published Scenes keep no construction IDs or lookup table.

Only a batch containing an explicit reference allocates a temporary completion
prefix of shared owner handles. Admit its actual capacity as scratch through the
original operation, enforce the Scene scratch limit, and destroy its handles and
backing before refunding the reservation. Reference-free batches acquire no such
allocation. Keep logical entities, references and semantic cells per descriptor;
physical numeric backing is admitted once per actual owner. Work follows actual
construction and bounded source reads.

The glTF producer records the first real attribute ID on its existing admitted
binding row. Only the same `(accessor, BindingRole)` interpretation and equal
declared lanes/count may request sharing. Otherwise preserve the current source
path and its declaration. Keep role-specific numeric qualification, index domains,
source origins, repeated submission and primitive preflight unchanged.

## Implementation scope

- Core public authoring input and typed semantic failure translation.
- Core geometry measurement, conditional scratch, owner reuse and focused tests.
- glTF binding/submit integration and real repeated-accessor tests.
- Direct construction and edit lifetime tests, plus current authoring/accounting
  documentation.

No separate payload pool, parser-buffer adoption, implicit byte deduplication,
cross-role sharing, global cache or new operation service belongs to this change.
All Baozi-owned contracts remain the current unpublished v1.

## Verification

Inspect and reuse existing geometry, source-error, control and edit assertions.
Add actual once-only bounded source reads, payload identity, native sparse bits,
consumer schema/cardinality/projection errors, invalid direct references, logical
cell and scratch limits, and owner lifetime after an edit replaces one use.
Verify glTF repeated binding identity, independently declared shape mismatches,
direction roles, source origins and source-reader restart on actual submission.
Keep the existing one-Scene-per-ParseContext contract.

The parent runs all Cargo commands serially with Rust 1.95 and the shared target.
Start with Core/glTF affected tests, then integrated workspace, public consumers,
doctests, strict Clippy and fmt as justified by the interface change. Workers do
not run toolchains. New tests are executed on the integrated candidate; a missing
method compile error is not treated as useful proof of the sharing behavior.

Build an ordinary candidate from frozen inputs with the established settings.
After all agents and verification processes end, compare the original 32 memory paths in both orders,
including GLB1 and GLB32, against the accepted saved binary and Assimp. Report
absolute medians and spread, actual alias counts and memory consequences. Retain
the public ownership capability only with correct behavior and an assessed
regression profile; never claim that an inclusive span was fully eliminated.
Any final acceptance campaign belongs to its exact new source and binary.
