---
status: superseded
date: 2026-07-09
updated: 2026-11-15
authors:
  - Codex
decision_type: architecture
superseded_by:
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
depends_on:
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
  - docs/adr/0030-logical-mesh-primitive-and-attribute-domain.md
related:
  - docs/adr/0006-public-api-versioning-and-crate-stability-policy.md
  - docs/adr/0008-math-coordinate-units-and-numeric-policy.md
  - docs/adr/0032-postprocess-remap-and-derived-data-contract.md
  - docs/adr/0037-archive-and-container-security.md
---

# ADR 0009: Data Ownership, Zero-Copy, Lifetimes, and Memory Layout

## Context

Asset importers often parse large binary buffers, sidecar files, embedded images, and mesh attribute
arrays. It is tempting to expose borrowed slices into the original input for speed. However,
borrowed public scenes would push lifetimes through the entire API, complicate dependency lifetimes
and post-processing, and constrain any future container adapter. ADR 0037 remains Proposed and this
ADR does not authorize archive/container support.

Baozi needs a memory model that allows parser-level optimization without making users manage input
buffer lifetimes.

## Decision

Baozi's public `ValidatedScene` will be fully owned. Parser implementations may use borrowed views and
zero-copy decoding internally during one import operation, but the returned scene must not borrow
from user input, session resource snapshots, parser ASTs, or third-party backend objects.

The public API will not expose lifetime-parameterized scene types such as `Scene<'a>` in the main
facade.

Core policy:

- returned scenes own their nodes, mesh instances, logical meshes, materials, images, samplers,
  textures, animations, and metadata
- mesh attribute buffers are contiguous owned buffers
- every admitted image owns its immutable encoded bytes; large payloads may use a hidden immutable
  shared backing without exposing its concrete container
- dense IDs provide stable references inside one validated scene generation
- public memory layout is not an ABI promise
- zero-copy is an internal optimization boundary, not a public contract
- parsers reserve through the import-domain ledger, backed by `baozi-operation`'s runtime-neutral
  reservation/state-machine mechanism, and use fallible `try_reserve*` paths only after checked
  source-count and byte/cell bounds
- typed byte casting is allowed only behind explicit endian, alignment, length, and plain-data checks

## Architecture

```mermaid
flowchart LR
    Input[Primary and dependency snapshots] --> Parser[Format-owned parser]
    Parser --> Fields[Owned fields, borrowed slices and numerical sources]
    Fields --> Submit[ParseContext synchronous submit]
    Submit --> Storage[Checked retained table writes]
    Storage --> Relations[Actual destination relations]
    Relations --> Pending[Session-owned private candidate]
    Pending --> Finish[Final control and generation]
    Finish --> Scene[Owned ValidatedScene]
    Scene --> User[Read views or explicit edits]
```

```mermaid
sequenceDiagram
    participant User
    participant Session as Import session
    participant Parser
    participant Context as ParseContext
    participant Core as Checked Scene construction

    User->>Session: read_memory(bytes)
    Session->>Parser: parse(options, context)
    Parser->>Context: submit exclusive attribute rows and borrowed domains
    Context->>Core: build under the original operation
    Core-->>Context: private candidate after actual relations
    Context-->>Parser: ParseResult of unit
    Parser-->>Session: ParseResult of unit
    Session->>Session: release parser scratch and finish original operation
    Session-->>User: ValidatedScene with no input lifetime
```

## Public Ownership Rules

### Scene

`ValidatedScene` owns its canonical `Scene` storage, including:

- node storage
- logical meshes, which own primitive storage, plus scene-owned mesh instances
- material storage
- image payloads, samplers, textures, and material bindings
- animation data
- camera and light data
- metadata

`ValidatedScene` is not `Clone`. Its domain headers are ordinary inline values owning their Vec
backing. Attribute, topology, name and primitive fields use fallible immutable
`SharedOutputStorage<T>` where source and prepared descriptors need the same backing.
Each pending Scene or edit candidate keeps one incrementally admitted output reservation through
construction, validation and original consuming completion. Published fields have no per-field
ledger attribution. Sharing their physical backing requires neither a shared domain header nor a
second Scene root. Independent IO, evidence and scratch leases keep their actual reservation-bound
lifetimes; [ADR 0044](0044-retained-physical-storage-ownership-and-account-lineage.md) defines the
admission and cleanup boundary.

### Mesh Buffers

Dense mesh attributes use owned contiguous storage, while sparse attributes use owned checked index
and value buffers:

```text
AttributePayload::Dense(OwnedBuffer<T>)
AttributePayload::Sparse { indices: OwnedBuffer<u32>, values: OwnedBuffer<T>, logical_count }
IndexStream: OwnedBuffer<u32>
```

The concrete storage type may evolve, but each validated payload has one owner or immutable shared
owner, deterministic cardinality, and typed read views suitable for validation and processing.
Attribute source byte order is decoded at import. Ordinary canonical scalar buffers expose logical
typed values and have no per-stream endian flag. If a future named packed encoding stores bytes, its
registered schema fixes byte width and byte order; opaque source-endian payloads cannot masquerade as
canonical attributes. ADR 0030 owns the complete format and payload contract.

Use `u32` indices in the accepted canonical model and reject input that exceeds the representable or
configured limit. Importers must not hide overflow by splitting geometry. Any future wider index or
explicit split operation requires its own accepted contract, loss policy, provenance, and remaps.

### Byte Payloads

Embedded image payloads, compressed buffers, and retained raw sidecar data may use a private
immutable shared backing. Its concrete container is not part of the public or canonical contract.

Rationale:

- avoids lifetime propagation
- allows cheap sharing between image/resource records and internal decode caches
- makes memory ownership explicit
- works across sync and async import paths

Every canonical `Image` produced by import contains an immutable owned encoded payload. External
images are authorized, opened, bounded, and snapshotted by the import session; publication transfers
the snapshot bytes into scene ownership. Embedded and data-URI images materialize the same owned
payload shape. A sanitized logical locator may remain as a provenance/reload hint, but it conveys no
authority, does not promise byte equality, and is never required to inspect or decode the returned
scene. Missing, denied, or intentionally unretained image bytes therefore produce explicit
unsupported/loss evidence or no `Image`; they never produce a nominally usable dangling image.

### Names and Strings

Names and metadata strings should be owned `String` values in the public scene. String interning may
be added internally later, but it must not change public semantics.

### Canonical Construction Boundary

Producer slices and numerical sources may remain borrowed through synchronous submission.
Core copies or converts their values into its actual checked retained tables. The direct import
session privately retains the resulting candidate after destination relations succeed; the parser
receives only `ParseResult<()>`. There is no public draft descriptor or later descriptor/owner pair.

Parser acceptance is separate from submission. Failure or panic after submit still prevents
publication. The session releases parser scratch, observes final control, admits generation and
finishes the original operation before returning a `ValidatedScene`. The published Scene may use
immutable shared backing through Baozi's hidden retained-storage mechanism and never borrows
parser input, resource snapshots, parser ASTs or backend objects. No concrete backing type is part
of the public contract. ADRs 0045 and 0046 own the complete construction and lifecycle rules.

The bounded authoring surface may perform representation-preserving canonicalization. Source repair
requires diagnostics and preserves actual source facts; semantic normalization belongs to ADR 0013
postprocess. Source identity, optional direct origins and metadata follow ADR 0048 rather than
overloading dense IDs or names. Producer code cannot extract or replace retained owners, private
tables, candidate origins, the operation ledger or generation authority. No detachable validation
proof grants those capabilities.

## Zero-Copy Policy

Allowed:

- parser borrows from an input buffer during parsing
- binary parser creates temporary typed views after validating alignment and length
- session-owned immutable resource snapshots may share bytes through a hidden immutable backing
- image payloads may retain the same admitted immutable backing without decoding
- format backend AST borrows internally before conversion

Typed byte casting helpers such as `bytemuck` may be introduced behind parser-private modules or
optional backends when all checks are true:

- source byte order matches the target representation, or conversion is performed explicitly
- buffer length is an exact multiple of the target element size
- alignment is valid, or the helper safely handles unaligned input without undefined behavior
- target type has a reviewed plain-data contract
- the cast does not create public ABI or serialization promises
- malformed input cannot trigger panic or unchecked slicing

When these checks are not true, parsers must use explicit decoding such as `from_le_bytes`.

Not allowed in the main public API:

- `Scene<'a>` borrowing from input
- mesh attributes referencing parser buffers
- material strings borrowing from a temporary file buffer
- image bytes borrowing from a released session resource snapshot
- third-party parser AST nodes reachable from `Scene`

## Memory Layout and ABI Policy

Baozi does not promise stable memory layout for scene structs before an explicit FFI ADR.

Rules:

- avoid `repr(C)` unless there is a concrete FFI or bytemuck-style reason
- do not expose raw struct layout as serialization format
- keep binary cache design separate from in-memory layout
- use typed accessors or documented fields based on invariants, not layout concerns

SIMD backends may use internal aligned buffers or structure-of-arrays transformations. These must not
change public `Scene` semantics.

## Allocation Policy

Parsers must avoid unbounded growth patterns on large assets:

- validate declared counts and checked `count * element_size`/cell totals before reservation
- use ADR 0047's owning-domain protocol: admit attempted work before processing, record completion
  only for host-observed returned actions, and obtain live capacity before `try_reserve` or
  `try_reserve_exact`; work and storage remain separate facts
- consume the original `CapacityPlan` envelope and reconcile actual returned capacities; headers,
  backing and replacement overlap remain admitted before allocation
- propagate allocation failure as a typed resource error; input-derived `Vec::with_capacity` is
  forbidden because capacity allocation may panic or abort outside the failure contract
- destroy temporary payloads before releasing their invocation reservations, without refunding work
- record benchmark and peak-live evidence before adding pooling or custom allocators

Each import or edit enforces its own work, live-byte and private evidence-storage limits. Sharing
existing source backing is not a new allocation. One attribution follows a new shared allocation
through its last actual alias: final release frees the header, destroys payload/backing, then releases
attribution. Inline storage destroys payload first. Published owners retain only weak ledger edges
and no control owner. Completed Scenes and reports inherit no quota, and Baozi no longer governs
aggregate retained memory across operations. ADRs 0044 and 0047 own these lifetime and admission rules.

## Mutation Policy

Canonical public flow:

```text
authoring submission -> core-owned typed tables -> central validation -> private candidate
private candidate -> originating operation acceptance and final publication -> ValidatedScene
&mut ValidatedScene -> private edit transaction -> checked changed domains and relations
changed-domain candidate -> original operation completion -> replace changed owners and generation
```

The parser returns `ParseResult<()>`; the session retains the actual validated candidate and its
originating operation identity. No public draft descriptor or detachable validation proof crosses
the format boundary. Final publication retains the original operation's control, actual-output
ownership and generation obligations.

The Core edit transaction is the only canonical mutation boundary. It owns the actual
`&mut ValidatedScene` and one original `DirectStoreOperation` through consuming completion.
Preparation and construction use short read borrows of that stored source; no such borrow escapes
in a candidate or completion. Generation-qualified targets, actual source-domain relationships and
the candidate's private original-ledger identity remain mandatory. Private plans derive from the
stored source without duplicate pointer certificates or independently pairable Scene/operation inputs.
Space resolution occurs inside that transaction and exports no detached resolved request.

Candidates own only actually changed domain storage and complete independent evidence. Unchanged
domain owners stay in the Scene. Construction, destination closure, bounded cancellation, real
budget checks, terminal control and owner disposal, generation reservation, ledger completion and
snapshot extraction all precede publication. Core then replaces the fixed set of changed owners,
updates the generation and only afterward destroys retired owners. Typed geometry/space completion
returns evidence for the already updated Scene, without a replacement Scene. Postprocess constructs
its report from those facts and performs no root swap or fallible evidence-kind conversion.
Unchanged results, returned failures and pre-commit unwind preserve the original contents and
generation. Postprocess and user-authored changes use this same boundary. This ADR supplies the
lower-level ownership and representation boundary consumed by ADR 0032;
exact remap, rollback, and derived-data rules remain authoritative there. The reference is not a
reverse normative dependency from storage policy to postprocess policy.

Geometry uses the independently replaceable field boundary demonstrated by Assimp's separate
Position, Normal, UV and index arrays. One compact directory directly owns immutable handles to
each complete attribute payload and each present primitive topology payload. Adding a Normal
does not copy unchanged Position, UV or indices. Sparse selectors, explicit values and defaults
stay together as one field. A changed directory does not retain its old geometry root; replacing
a field permits that field's allocation to be released after its last actual user drops.
Import, Selected and Space use this same representation. Readers resolve each field once and
retain ordinary contiguous typed slices. No ownership registry, scalar provider or history walk
is required. This storage choice does not adopt Assimp's destructive postprocess failure policy.

Possible future APIs:

- specialized borrowed read-only inspection views
- streaming import for extremely large assets

These possible read/import surfaces do not replace the owned canonical result or `SceneEdit` mutation
contract.

## Alternatives Considered

### Option A: Public borrowed scene model

Pros:

- Avoids copying some input data.
- Can be faster for simple inspection.
- Fits memory-mapped file use cases.

Cons:

- Infects the API with lifetimes.
- Makes sidecar and any future async/container resource lifetimes difficult.
- Makes post-processing and validation harder.
- Third-party parser backends can leak into public model.

Decision: rejected for the main facade.

### Option B: Fully owned validated scene with internal zero-copy parsing and edit transactions

Pros:

- Simple user API.
- Works across primary/dependency snapshots and does not constrain future admitted adapters.
- Keeps parser backends replaceable.
- Allows internal optimization without public lifetime churn.

Cons:

- Some data must be copied.
- Very large assets may need streaming or chunking later.
- Requires careful allocation profiling.

Decision: chosen.

### Option C: Two public scene models: borrowed and owned

Pros:

- Gives advanced users maximum control.
- Supports low-copy inspection paths.
- Can be useful for tooling.

Cons:

- Doubles API and test surface.
- Hard to keep post-process behavior consistent.
- Premature before first stable importers exist.

Decision: deferred. A borrowed inspection API can be reconsidered after the owned model is stable.

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Lifetime simplicity | Public facade returns owned `ValidatedScene`, not `Scene<'a>` | public API review |
| Backend isolation | Scene does not expose parser AST or borrowed backend data | public API review |
| Post-process usability | `SceneEdit` stages affected owners and updates the exclusively borrowed Scene only after successful completion | integration tests |
| Large payload sharing | Embedded bytes can be shared without copies after import without exposing a concrete backing type | tests over embedded images and public API review |
| Session independence | External image bytes remain usable after resolver, session, and input snapshots are dropped | external-image lifetime tests |
| Memory visibility | allocations and peak memory are benchmarked for large fixtures | Criterion benchmarks |
| Fallible growth | Every input-derived capacity uses ledger reservation plus `try_reserve*` | exact/excess/allocation-failure tests |
| Safety | parser temporary views cannot outlive import context | compile-time API shape |

## Risks and Mitigations

| Risk | Severity | Likelihood | Mitigation |
| --- | --- | --- | --- |
| Copying hurts very large assets | Medium | Medium | Benchmark early; use hidden immutable shared backing for payloads and optimize hot conversions |
| Owned model blocks streaming workflows | Medium | Medium | Add streaming reader later as separate API, not main scene facade |
| Mesh buffers need different layouts for SIMD | Medium | Medium | Keep SIMD layout internal and convert at algorithm boundaries |
| Public fields expose layout too early | Medium | Medium | Use accessors where invariants matter and reserve ABI promises |
| `u32` indices are insufficient for huge meshes | Medium | Low | Reject above the admitted limit and revisit through a dedicated index-width decision; never split silently. |
| Internal sharing accidentally requires Scene cloning | Low | High | Keep Scene ownership unique and share only the actual immutable payloads needed by prepared descriptors |

## Consequences

Positive:

- User API is simple and runtime-neutral.
- Format backends remain replaceable.
- Post-processing and validation operate on stable owned generations through one edit transaction.

Negative:

- Some zero-copy opportunities are intentionally not public.
- Huge asset workflows may need specialized future APIs.
- Baozi must measure allocation cost instead of assuming it is fine.

## Resolved Questions

1. Canonical mesh indices and dense Scene-local identities remain `u32`. Inputs above the admitted
   range fail before materialization. A wider index model requires a new Accepted decision covering
   every affected payload, algorithm, limit, snapshot, and postprocess cost.
2. `ValidatedScene` is not `Clone`. Core's source-bound transaction stages changed domain owners,
   shares actual immutable numeric/topology payloads where needed, and commits a fresh generation
   into the same exclusively borrowed Scene. Domain headers remain unique; reports retain their
   own evidence rather than a Scene. No persistent account or publication-lineage receipt remains.
3. Inspection borrows the owning `ValidatedScene` through bounded semantic methods, snapshots, and
   future domain views. Baozi will not introduce a second borrowed Scene model or expose retained
   storage layout to satisfy inspection.

## Amendment History

### 2026-11-13: Describe the direct submission lifetime

- Replace the retired draft-descriptor exchange in the current diagrams and construction rules
  with synchronous submission and the direct session's private candidate.
- Borrowed numerical sources end at submission; actual retained owners remain input-independent.
- The earlier amendment entries below describe their historical interfaces. Current construction
  and completion authority belongs to ADRs 0045 and 0046.

### 2026-08-19: Resolve ownership questions after the canonical cutover

- Affected: `Open Questions`, renamed to `Resolved Questions`.
- Previous: index width, `ValidatedScene` cloning, and borrowed inspection remained deferred.
- New: canonical indices remain `u32`, `ValidatedScene` remains a unique opaque owner, and inspection
  borrows that owner through bounded semantic interfaces without creating a second Scene model.
- Impact: future work cannot silently add wide indices, implicit Scene cloning, or a public borrowed
  storage representation.
- Review: [Post-U4 authority-reset review](../knowledge/engineering/verification/2026-08-19T152712Z-post-u4-authority-reset-review.md), required by the canonical architecture implementation plan
  and checked against the current public Scene interface and retained-lineage contract.
- Rationale: the completed cutover provides enough implementation evidence to close these questions
  without freezing a private container or table layout.

### 2026-08-01: Separate draft descriptors from canonical storage ownership

- Affected headings: core policy, architecture diagrams, byte payloads, canonical construction
  boundary, zero-copy policy, mutation policy, success metrics, risks, and removal of the transient
  implementation plan.
- Previous rule: the document described `SceneBuilder` and an owned `SceneDraft` as the canonical
  storage owners and named `Arc<[u8]>` as the expected payload representation.
- New rule: an opaque core `SceneConstruction` owns unpublished retained storage while producers
  borrow a bounded authoring surface. `SceneDraft` is a non-owning descriptor with no payload or input
  lifetime, and only its matching owner may drive central validation. Published Scenes may use hidden
  immutable shared backing, but no concrete container is a public contract.
- Compatibility impact: pre-release builder, draft, and payload-container APIs may break; public
  lifetime independence and canonical semantics are unchanged.
- Required review: parser-input lifetime compile checks, descriptor/owner API shape, resource/session
  drop tests, hidden-backing public API review, SceneEdit sharing evidence, and direct ADR coherence
  review.
- Rationale: a fully owned published Scene does not require the intermediate descriptor to own
  storage. Separating those concepts prevents producer code from extracting retained authority while
  preserving internal zero-copy and sharing optimizations.

### 2026-07-19: Correct the storage-to-edit dependency direction

- Affected headings: frontmatter dependency metadata and the `SceneEdit` authority paragraph.
- Previous rule: this lower-level storage-representation ADR normatively depended on ADR 0032's
  higher-level postprocess transaction contract, creating a cycle once retained physical ownership
  became a dependency of postprocess.
- New rule: ADR 0009 owns the lower-level ownership, borrowing, sharing, and representation boundary.
  ADR 0032 depends on that boundary for edit semantics; this ADR keeps ADR 0032 only as related
  navigation to its remap and rollback authority.
- Compatibility impact: none; this corrects architectural authority metadata before release.
- Required review: ADR dependency-cycle gate and ownership-boundary review.
- Rationale: representation policy must be reusable below import and postprocess transactions rather
  than depend on either consumer.
