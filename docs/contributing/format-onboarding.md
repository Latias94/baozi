# Format Onboarding Checklist

Use this checklist before adding or promoting a `baozi-format-*` crate.

## Start from a complete adapter

The [independent binary format](../../tools/consumers/scene/fixtures/external-format/src/lib.rs)
uses only public Core and Import APIs. It reads dynamic F64 geometry, Corner UVs, a typed scalar
option and nested material/texture dependencies, then submits borrowed authoring data through the
same host that produces owned Scenes for built-ins. The [scene consumer](../../tools/consumers/scene)
exercises this crate against both local dependencies and extracted package archives.

A format implements `Format`, reads through `ParseContext`, and submits `StaticSceneBuilder` or
`SceneAuthoringBatch`. Start with the data your source actually contains; omitted domains receive
their final defaults from Core. Scratch vectors collect parse results without exposing a ledger,
raw storage authority, validation proof or publication token to the format. Keep normal generation,
triangulation and application buffer layout as explicit consumer operations.

| Responsibility | Owner |
| --- | --- |
| Grammar, encoding, source widths, schema references and facts lost by projection | Format |
| Source-specific conversions, such as glTF normalized Accessors or PLY property interpretation | Format |
| Declaring origins and meaningful source locators | Format supplies them; host resolves and records actual resources |
| Invocation-wide configured budgets, cancellation, dependency authority/cache and terminal error capture | Import host and its original operation |
| Final storage admission, finite values, indices, cardinality and cross-domain relations | Core construction and actual destination checks |
| Owned Scene lifetime and atomic edit/publication behavior | Host/Core |

Each import enforces its input, entity, work and simultaneous storage limits. Edits use their own
work and new-storage limits without inheriting the import quota. Completed Scenes and reports may
together exceed any one invocation's budget; Baozi no longer governs aggregate retained memory
across operations. Built-in and independent formats use this same host path without account
configuration, an optional fast mode or a replacement ownership registry.

Implement a shared helper when real adapters need the same capability. A format's private binding
or conversion does not need a public abstraction merely because it is expensive. Conversely, do
not duplicate a common storage or ownership fix inside each format. Use Assimp's actual loader and
destination ownership as a comparison, while preserving Baozi's source domains and declared
precision. Performance measurements help find duplicate work; a benchmark ratio does not define
the public parser interface.

## Before Coding

- Read [ADR 0004](../adr/0004-parser-backend-and-format-coverage-policy.md).
- Read [ADR 0011](../adr/0011-format-support-tiers-and-compatibility-charter.md).
- Read [ADR 0014](../adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md).
- Read [ADR 0018](../adr/0018-parser-tooling-and-format-owned-parser-policy.md) and
  [ADR 0019](../adr/0019-parser-diagnostic-streaming-and-generated-code-contract.md).
- Read [ADR 0046](../adr/0046-import-session-lifecycle-and-outcome-ownership.md).
- Follow [ADR 0029](../adr/0029-format-detection-stable-input-and-failure-contract.md): a detector
  may be skipped after a preferred/extension confirmation. Use `Likely` or `Certain` for actual
  content evidence, `Maybe` for weak hints, and keep parsing responsible for full qualification.
- Before adding a parser helper, generator, decoder library, or optional backend, complete the
  [Parser Tool Audit Checklist](../architecture/parser-tool-audit-checklist.md).
- Read [CI Policy](ci.md) before adding parser jobs, fuzz targets, or workflow tooling.
- Copy `docs/formats/_template.md` to `docs/formats/<format>.md`.
- Decide whether the first backend is Baozi-owned, wrapped, or temporary.

## Parser Contract

- For literal format claims, define a checked constant with `StaticFormatDescriptor` and
  `FormatDescriptor::from_static`, then return its clone from `Format::descriptor`. Author static
  lists in canonical sorted order; const construction rejects malformed or duplicate claims.
  `FormatId::from_static`, `DependencyRoleId::from_static` and `TextProfile::from_static` keep
  the same identity/text rules without rebuilding declarations at registration. Use the existing
  dynamic descriptor builder when an extension actually owns metadata created at runtime.
- Implement `Format` with one concrete associated `Options` type. Compile bounded defaults once at
  registry freeze; use `NoFormatOptions` for formats without options. A format with serialized
  options declares its `FormatOptionSchema` and compiles the submitted layers against typed defaults
  before any import session or IO begins.
- Execute a frozen `ImportPlan` directly. The plan retains its registry and compiled invocations;
  each read starts an independently limited session. Plan clones share configuration without a
  retained-result slot cap. Callers do not pair a prepared request with another importer.
- Use `ParseContext::dependency` and the snapshot's origin for every sidecar. Format crates
  receive no raw `AssetIo` or unrestricted path authority. Resolve nested references from the
  resource that declared them, and reuse the host's immutable dependency snapshots.
- A direct `read_bytes` source has no backend and denies external dependencies after ordinary
  reference/path admission. Optional omission still needs the descriptor's Optional role and
  explicit loss permission. Required failure origins distinguish Asset from Borrowed through
  `DependencySourceIdentity`; authority access is optional for that origin, while actual
  dependency targets and acquired snapshots retain their real backend identities.
- The host records acquired resources and each original dependency request in `ImportResources`.
  Formats supply real origins, references and source locators; they construct no resource transcript,
  replay proof or aggregate graph digest. `primary()` borrows the primary row. `acquired()`
  iterates this row first and then the acquired dependencies. `requests()` iterates owner-borrowed
  views. Request origins and
  available targets resolve through that actual owner without detachable observation IDs or a
  caller-selected lookup. These views grant no parsing authority and do not replace session-issued
  dependency origins or authoring `ResourceIdentityLocalId` values. Optional unavailability retains
  its original typed class, code, identity evidence and declared requirement; `target()` returns
  `None` while `outcome()` borrows that evidence. Split the report before borrowing detached
  evidence; its observations remain usable after the Scene is dropped.
- Parse through the same mutable `ParseContext` used for submission. Read stable input through
  `primary_bytes`, create typed scratch with `vec`, `string` or `ordered_map`, and grow it with
  the context's fallible `reserve`, `push`, `extend`, `append` and `insert` services.
  The host owns allocation admission and actual capacity reconciliation.
- Call `charge` or `charge_batch` before processing a bounded source/semantic batch; these are
  attempted parser-work admissions, not a claim that an unobserved callback completed.
  Use `ImportWorkClass::WorkUnits` for actual decoding and traversal work; it shares the
  application's allowance with detector callbacks, host cache/resource traversal and Core.
  Semantic quantity declarations keep their separate limits and are not execution-work estimates.
  Use fixed byte/element chunks and `poll` at bounded frontiers. Actual host IO and canonical work
  retain their own completed-work evidence. Parsers do not compose execution lanes, guards,
  parent/child roles, completion arrays or raw storage accounting.
- Core admits actual retained text against `max_canonical_string_bytes` when writing final
  names, binding keys, source labels and metadata. Formats do not debit this quota for
  predictions, temporary copies or repeated references. Bound each complete source string
  before copying it, charge actual copying/scanning to `WorkUnits`, and let scratch services
  admit its physical capacity. Keep necessary selected-string lower bounds before dependency
  I/O as explicit source checks; they do not consume the final writer's cumulative quota.
- Scratch containers and text/source cursors may retain session input, values and storage
  reservations. Pass the current context when they grow or advance. Their session identity is
  checked even when capacity already fits or a cursor is exhausted; they retain no mutable host.
- For line grammars, use `with_conformed_text_input` and advance `input.lines()` with
  `next(context)?`. Valid UTF-8 borrows the original source; actual replacements acquire decoded
  storage. The input has independent session/source lifetimes and exposes line views without a
  full line directory or whole-text string. Logical decoded/line limits still apply. Record boundary
  scans poll in4096-byte blocks; safe checked conversion of one returned line has before/after
  checkpoints and the configured line-length bound. Use `text_input_record_cursor` for mixed
  text/binary formats that must stop at an exact physical-record boundary.
- Convert backend errors into crate-private synchronous evidence producers admitted through the
  selected context, or bounded diagnostics/loss facts. It must copy every code, detail
  key, string value, and scalar into Baozi-owned evidence and destroy the producer before returning.
- Never retain or publicly expose a backend error, source chain, concrete downcast target, callback,
  vtable, native handle, or plugin-owned destructor in an import outcome.
- Evidence-producer code, detail, and destructor callbacks must not reenter execution or a derived
  metered-storage capability. Reentry is a terminal descriptor-contract failure.
- Propagate session-terminal capability-produced `ScopeAbort` unchanged; never catch it to continue
  or reclassify it as a format failure.
- Continue after optional dependency unavailability only through the resolver's explicit non-abort
  outcome, after it records bounded diagnostic/loss evidence under descriptor and caller policy.
- Stage owned authoring payloads and borrowed descriptor tables, then call `ParseContext::submit`
  with a `StaticSceneBuilder`, or `submit_complete` with a `SceneAuthoringBatch`. Both use one
  completion path. The host supplies default deformation input and resolves
  automatically registered resources. Supply metadata, animation and optional
  direct declaration origins when present.
  Reuse `selected_format_id()` for declarations belonging to this registered parser. Source-only
  profiles can leave the resource rows empty and refer to primary resource zero.
  Completion supplies its sanitized session label and lends the actual bytes if
  an image needs to resolve the primary resource.
  No producer or host constructs all-owner provenance or a derivation graph. Return
  `ParseResult<()>`. The session retains the candidate and owns central validation, final control
  reconciliation and publication of `ValidatedScene` by consuming its original direct operation.
  The real cancellable Validate phase closes actual destination relations. A rejection after all
  tables exist retains `DraftBuilt`; an incomplete write cannot claim that boundary.
  Formats construct no Store publication assembly, fallback, or terminal numerical product.
  A submission followed by error or panic is
  still a failed import; catching a terminal capability failure cannot restore success.
- Construct materials and texture bindings through their `try_from_parts` methods. They
  return the original typed `AppearanceBuildError` for incompatible factor groups or
  role/color/channel/strength declarations. Those immutable semantic values need no
  second check during initial storage writes. Material names, reference ranges and
  cross-binding authority remain checked by their actual writer or destination relations.
- For fixed byte blocks or bound Accessors, use `GeometryValueSource` with the attribute
  `f32_source`/`f64_source`/`u32_source`/`i32_source` constructors and
  `with_indices_source`. Core reads bounded scalar chunks synchronously during submission and
  owns the final allocation and value/index checks. Keep the bytes and readers alive until that
  call returns; they do not enter the Scene. Return the actual requested scalar count. A reader
  implements the source with a closure or a private type and receives no host or final vector.
  Its conversion runs under the original operation's bounded work; do not recursively borrow
  `ParseContext` or charge removed staging copies. Use `Infallible` for prevalidated byte views,
  or a `Copy + FormatFailureEvidenceProducer` error to preserve format-specific details through
  the existing bounded error capture. Slice inputs remain appropriate when parsing actually
  collects rows, as in PLY. `StaticSceneBuilder::new` supports empty and slice-only submissions
  without a type annotation; `with_geometry` infers a numerical source's error type.
- When multiple descriptors intentionally use the same final numeric values, author the first
  normally and use `GeometryAttributeAuthoring::shared` with its `GeometryAttributeLocalId`
  for later uses in the same batch. The ID is an absolute row in the flat attribute slice and
  must point backward to a direct definition. Shape, scalar width and dense/sparse form come
  from that definition; semantic, domain, origin and tangent conventions remain per use.
  Each use still passes its own schema and cardinality checks. Match the source's actual
  decoding interpretation and declared shape before requesting sharing: an accessor used
  as a Normal may need stronger source checks than the same accessor used as custom data.
  Core drains a defining source once and shares its immutable final owner. Reference-free
  batches need no sharing scratch; a sharing batch admits one temporary table of owner
  handles. Equal pointers or equal bytes alone do not request sharing.
- Preserve checks against original source coordinates and widths before projection discards data.
  Core's closed writers qualify local values and actual destination relations; parsers construct no
  retained validation proof or encoded record directory. The original operation owns bounded work,
  cancellation, live-byte admission and cleanup. Host-owned `CapacityPlan` envelopes admit actual
  headers and backing before allocation and reconcile returned capacities. Temporary authoring
  storage ends before consuming completion. One attribution follows each shared allocation through
  its last real alias. Final shared release frees the header, destroys payload/backing, then releases
  attribution; inline owners destroy payload first. Published owners retain no strong ledger or
  control edge. The private evidence-storage byte limit and quiescence checks remain mandatory.
- Animation submission uses the same checked writer for built-in and independent formats. It
  retains f64 times, f32 samples, exact names and declared time/interpolation/extrapolation values.
  Core checks local values while writing, then actual target, width and uniqueness relations after
  tables exist. Formats still qualify source facts that projection would discard, such as invalid
  references or duration-only keys from omitted channels; destination checks cannot recover them.
- Do not expose backend parser types in public Baozi APIs.
- Do not silently normalize coordinates, UVs, winding, materials, normals, or tangents.
- Keep facade examples public-API-only. Examples must import from `baozi`, not from private format
  crates or internal workspace crates.
- Keep sanitizer fuzz claims truthful. A target with a third-party backend that can abort under
  `cargo fuzz run` may stay as check-only, but must not be listed as stable sanitizer evidence.
- Treat in-process parsers and callbacks as trusted extension code. Hostile plugins require process
  isolation with host-enforced time and memory limits.

## Required Evidence by Stable Promotion

Attach an Attribute's optional directly declared source with
`GeometryAttributeAuthoring::with_source_origin(SourceIdentityLocalId)`. The ID
addresses the same submitted profile's source inventory. Other entity origins
use `ProfileAuthoringBatch::with_source_origins`; an Attribute in that array is
rejected. Leave generated/default attributes without a direct origin. Source
objects and exact source-owned metadata can remain in the inventory even when
no canonical entity points to them.

Attribute metadata owners use `ProfileOwner::Attribute { primitive, local }`: the input
primitive row and its local attribute position. Do not use an offset into the complete attribute
input array. Published readers expose `AttributeId`, qualified by the owning PrimitiveId and
Scene generation; Normal/Tangent reports return that same address. Resolve it through
`ValidatedScene::attribute` or compare it with the actual `AttributeRef::id()`.

- Valid fixtures for declared supported capabilities.
- Malformed fixtures for expected failure modes.
- Golden scene snapshots.
- Resource-limit tests.
- Fuzz target.
- Support matrix row.
- Dependency and license notes.
- Passing GitHub Actions CI gates for workflow lint, docs, WASM, dependency policy, and fuzz smoke.
- A facade example or README snippet showing the supported public import path.
- A Criterion baseline or an explicit note explaining why this format is excluded from import
  benchmarks.
- Oracle comparison or documented reason it is not useful yet.
- Successful sanitizer smoke run on Linux CI for stable promotion.

## Security Review

- No unchecked count-to-allocation paths.
- No unbounded recursion or includes.
- No path traversal through sidecars.
- No `unsafe` without a local safety comment and tests.
- No FFI dependency in default features.
- Windows sanitizer failures are recorded as toolchain evidence, not parser evidence.

## Facade and Benchmark Checklist

- `cargo check -p baozi --examples --all-features`
- `cargo bench -p baozi --bench import_baseline --no-run --all-features`
- If the format needs sidecars, add an in-memory capability/resolver example or test.
- If the format participates in post-processing, exercise the supported direct operations on its
  imported Scene. Core's transaction holds the actual source borrow and original operation together;
  real source/table checks and private candidate identity reject substitution. Changed completion
  reserves one generation, commits changed owners, then returns the owning report;
  unchanged and returned errors preserve the original root and generation. Selected remaps use
  admitted typed target/Corner/Face buffers, while Space facts are inline. Resource evidence projects
  attempted/completed work, invocation peak and scratch peak from the qualified original completion,
  without an intermediate dimension snapshot. Public terminal live/reservation and administrative audits, Scene-publication
  counts and evidence-member mirrors are removed; dispositions, generations and remap lengths retain
  their own semantic facts. Use the current `typed-scene-preparation-actions/v1` contract.
  Invocation errors retain their typed vocabulary/limits/runtime/finalization source chain, original
  domain when created, available detailed control and any real preparation prefix.
  Record executed qualification and measurements separately;
  current source descriptions alone establish neither build acceptance nor a performance gain.
