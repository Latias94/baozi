# PLY Format Support

## Summary

- Format: PLY
- Crate: `baozi-format-ply`
- Declaration evidence: Unverified
- Baozi maturity: None (no current `BaoziVerified` evidence record)
- Default feature: not enabled by `default-formats`
- Parser backend: Baozi-owned parser
- Supported extensions: `.ply`
- Supported media types: `model/ply`
- Encoding: ASCII, binary little-endian, binary big-endian
- Sidecar policy: none

## Current Status

`baozi-format-ply` imports common vertex and face geometry into Baozi's owned IR. It is marked
`publish = false` while fixture coverage, fuzzing, and managed format evidence are still growing.

## Supported Import Profile

- ASCII, binary little-endian, and binary big-endian PLY.
- Vertex positions from `x`, `y`, `z`.
- Optional Vertex and Face normals from complete `nx`, `ny`, `nz` groups. Authored normals are
  retained without normalization or generated replacements.
- Optional Vertex and Face colors from `red/green/blue/alpha` or `r/g/b/a`, under the color profile
  below. The two domains remain separate even when both declare the same semantic and set.
- Optional Vertex texture coordinates from `s/t`, `u/v`, or `texture_u/texture_v`.
- Optional Corner texture coordinates from the Face `texcoord` list profile below.
- Point clouds when no face element is present.
- Triangle faces and polygon faces from `vertex_indices` or `vertex_index` list properties.
- Other scalar properties on Vertex or Face elements are retained as custom attributes in their
  source domain. The controlled namespace is `ply`; the source-local name retains its exact case
  and punctuation. `ply:Temperature`, `ply:temperature`, and `ply:sample.ID` are distinct keys;
  there is no lowercasing or sanitization.
- Comments and `obj_info` lines preserved as mesh metadata. Header records dispatch on their first
  ASCII token; a space or horizontal tab may separate a comment keyword from its text. After that
  first separator the text is retained unchanged, including internal and trailing whitespace, and
  is governed by string limits rather than tokenized as header arguments.
- Resource-limit checks for primary and decoded UTF-8 bytes, header line/token/string sizes, numeric
  literals, vertex count, attribute stream/cell counts, face count, list lengths, mesh count,
  diagnostics, loss evidence, and cooperative cancellation checkpoints. The historically named
  `max_vertex_attribute_streams_per_mesh` and `max_total_vertex_attribute_cells` also cover retained
  Face and Corner attributes.

Vertex Texcoord set 0 uses the first complete pair in the order `s/t`, `u/v`,
`texture_u/texture_v`. If no pair is complete, each component uses its highest-priority
available alias. Header column order has no effect on that choice.
Additional aliases remain Vertex custom attributes with their exact `ply:` names and
declared scalar types. Repeating the same Vertex texture-coordinate property name is
a schema error.

Custom scalar storage preserves the declared floating width and all admitted integer values:

| Declared custom scalar type | Retained storage |
| --- | --- |
| `float` / `float32` | F32, one lane |
| `double` / `float64` | F64, one lane |
| `char` / `int8`, `short` / `int16`, `int` / `int32` | I32, one lane |
| `uchar` / `uint8`, `ushort` / `uint16`, `uint` / `uint32` | U32, one lane |

Finite custom floating-point values preserve their parsed bits, including signed zero and F64
values outside the finite F32 range. NaN and infinity are rejected. Integer custom fields are
neither normalized nor projected through floating point. An integer `material_id`, including
value 7, is an ordinary custom Face attribute; it does not resolve a material table or create a
material assignment. Imported PLY primitives retain `MaterialAssignment::Unspecified`.

## Face Topology and Corner UV Lists

A declared Face element must have exactly one topology list named `vertex_indices` or
`vertex_index`. Both its count and its vertex indices must use integer scalar types. Every face
record has at least three indices, all referring to retained vertices. Triangle-only input uses
TriangleList topology; input containing a polygon retains polygon boundaries for the explicit
triangulation operation. Import does not triangulate, weld vertices, or generate normals.

Baozi admits one list named `texcoord` on a nonempty Face element, with an integer count type and
`float`/`float32` or `double`/`float64` items. For a face with N vertex indices, the list must contain
exactly 2 * N scalars, ordered `u0 v0 u1 v1 ...` in that face's vertex-index order. Its declaration
may precede or follow the topology list. Duplicate `texcoord` lists and nonfloating item types
are schema errors. A mismatched scalar count fails with `ply.invalid_texcoord_cardinality` and
`face.texcoord` context; no partial Scene is published.

The result is Texcoord set 0 in the Corner domain, with one pair per source corner. Float items
retain F32; double items retain F64, including signed zero and finite values outside the F32
range. UVs are not restricted to `[0,1]`. A Vertex Texcoord set 0 remains an independent attribute.
Adjacent faces may share a vertex while keeping different Corner UVs; neither the Vertex field nor
the neighboring face's UV is overwritten. Other list names do not acquire this interpretation.

Explicit `triangulate_primitive` preserves Vertex values and order. Each output Face receives the
normal, color, and custom scalars of its source Face, while Corner attributes follow the reported
source-corner origins. F32/F64 widths, integer values, exact custom keys, and signed-zero bits
survive this copying. A rejected polygon edit returns the original Scene and generation, including
when an earlier face in the same request was valid.

Explicit coordinate and unit conversion changes known spatial fields while preserving custom
Vertex/Face scalar values, types and exact keys. A custom name does not imply a length or direction.
The joined public-facade regression performs reflection plus unit scaling and checks F64/F32 bits,
signed zero and integer values after the Scene's generation changes.

The joined public-facade cases in `crates/baozi/tests/format_domain_postprocess.rs` exercise a real
PLY quad with an adjacent triangle, distinct Face fields, a shared-vertex UV seam, Vertex fields,
draw sampling, and rejection on a second invalid polygon. The format-level Face and Corner tests
cover equivalent declarations across ASCII and both binary byte orders; these finite cases do
not establish full PLY conformance or managed format maturity.

## Retained Geometry Scalar Precision

Position, Vertex/Face Normal, Vertex Texcoord, and Corner Texcoord streams select their scalar storage
independently from their declared component types. The choice is made from the header before
allocating the stream, in every encoding:

| Declared component type | Required stream storage |
| --- | --- |
| `float` / `float32` | F32 |
| `char` / `int8`, `uchar` / `uint8`, `short` / `int16`, `ushort` / `uint16` | F32 |
| `double` / `float64` | F64 |
| `int` / `int32`, `uint` / `uint32` | F64 |

A mixed-component stream uses F64 if any component requires it. The choice depends on declarations,
including when every actual I32/U32 value would fit F32 exactly. Smaller components widen exactly
when they share an F64 stream; an unrelated F32 stream keeps F32 storage. Integer geometry projects
exactly to the selected floating representation without changing the meaning of its source declaration.
PLY publishes these streams as dense attributes through the existing typed attribute API.

Finite decoded F64 values retain their bits, including adjacent values such as 16777216 and 16777217,
subnormals, values outside the finite F32 range, and the sign of zero. Retaining these values requires
no precision-loss permission and emits no precision-loss evidence. NaN and infinity are rejected.
ASCII decimals first round to their declared source scalar type; this contract does not promise exact
decimal arithmetic. Stream reservations account for the selected scalar width through the existing
metered storage and retain the existing resource-limit and cancellation controls.

`crates/baozi-format-ply/tests/precision.rs` covers these declarations and retained values across ASCII,
binary little-endian, and binary big-endian inputs. This section describes import and retained scalar
precision. Derived numerical operations and application output conversions have separate contracts.
The color profile and custom scalar mappings remain independent of geometry width selection.

## Accepted Color Profile

The header binds Color set 0 independently for Vertex and Face. A complete `red/green/blue`
group has priority over a complete `r/g/b` group. If neither group is complete, each RGB lane
uses its long spelling when present and its short spelling otherwise. Alpha uses the preferred
group's spelling when present and falls back to the other spelling, with `alpha` preferred for
mixed RGB. If both alpha names are absent, alpha defaults to one. An incomplete RGB selection
follows the partial-color loss rule below. Column order has no effect on these choices.

Unselected scalar aliases are retained in their source domain as ordinary custom attributes
with their exact `ply:` names and storage based on the declared scalar types. They count toward
the same attribute stream and cell limits as other custom scalars. Repeating the same scalar
color property name within a domain is a schema error.

Baozi's PLY color profile interprets selected unsigned `uchar`/`uint8`, `ushort`/`uint16`, and
`uint`/`uint32` channels as full-range normalized values. It divides by 255, 65535, or 4294967295
in F64, then rounds once to canonical F32. This numeric mapping applies to RGB and alpha. The
profile leaves the transfer function unspecified.

Selected `float`/`float32` and `double`/`float64` channels must be finite and within `[0,1]` in
their declared source type. Values outside that interval are rejected. Signed integer colors are
rejected because this profile defines no signed-color dialect.

Vertex and Face RGBA streams each select their storage from the bound color columns:

- Any double component, including alpha, selects F64 RGBA. Double values retain their parsed bits;
  F32 components widen exactly. Values such as 0.1, adjacent doubles, subnormals, and signed zero
  require no precision-loss permission and emit no precision-loss evidence.
- Without a double component, the stream uses F32 RGBA and preserves the declared F32 values.
- Integer components always follow the F64-division, single-F32-rounding normalization above.
  When sharing an F64 stream, those evaluated F32 results widen exactly to F64. The documented
  rounding remains part of the integer profile rather than a source-semantic-loss event.

ASCII decimal parsing first rounds to the declared source type. Custom scalar fields retain their
independent width and integer contracts. `crates/baozi-format-ply/tests/colors.rs` covers both color
domains, alias priority and fallback, RGB/RGBA, mixed component declarations, integer normalization,
and literal scalar bits across all three encodings. The joined facade case also checks F64 color
retention through explicit triangulation and draw sampling.

## Unsupported Fields and Loss Authority

For elements containing records, omissions require explicit `SourceSemanticLoss` authority:

| Omitted source field | Loss code |
| --- | --- |
| Partial Vertex or Face `nx/ny/nz` group | `ply.partial_normals_ignored` |
| Partial Vertex UV pair | `ply.partial_texcoords_ignored` |
| Partial Vertex or Face RGB group, including alpha without RGB | `ply.partial_colors_ignored` |
| Other Vertex list property | `ply.vertex_list_property_ignored` |
| Other Face list property | `ply.face_list_property_ignored` |
| Nongeometry element | `ply.element_ignored` |

The default preserve-or-fail policy rejects each omission; allowing `FormatRecovery` alone does
not authorize it. With permission, each omitted group or list records loss evidence and a diagnostic
once per schema declaration, rather than once per record. A nongeometry element records one loss
for the element. Evidence includes the element/property path and the declaration's raw byte and
line/column location. Elements with zero records have no field values to omit.

Loss authority is separate from malformed-input recovery, so authorized omission can succeed under
`ConformancePolicy::Strict`. It does not repair an invalid supported field: malformed topology,
invalid color values, or an invalid Face UV list still fail. Supported Face scalars and `texcoord`
lists no longer use their former omission paths. Arbitrary lists are not imported as custom
attributes, and no material interpretation is inferred from a custom scalar name.

## Text Surface, Tokenization, and Failure Offsets

- ASCII PLY counts the complete input against `max_decoded_utf8_bytes`. Binary little-endian and
  big-endian PLY count only the textual header through `end_header`; the binary body is neither
  UTF-8-profiled nor charged as decoded text.
- Primary bytes remain borrowed. The import-owned `TextInputRecordCursor` discovers one exact
  source-bound physical record at a time. Reject-invalid ASCII framing stops at the first byte over
  `max_line_bytes`; `ConformedTextInput` qualifies the selected record and lends its unchanged source
  through the shared fallible line cursor. LF, CRLF, and horizontal tab are admitted; BOM, bare CR, non-ASCII, invalid UTF-8,
  and other forbidden controls fail at their first raw input byte.
- `end_header` admits trailing spaces or horizontal tabs, with no additional token. Header parsing
  stops immediately after that physical record, including only its LF or CRLF terminator. Its
  exclusive raw end becomes `data_start`, so a binary payload beginning with horizontal tab, LF, CR,
  space, NUL, or a high byte remains byte-for-byte owned by the binary cursor. This boundary applies
  to both binary byte orders. ASCII parsing continues the same text cursor only for the declared
  records; trailing bytes retain the format's existing ignored-tail policy.
- Accepted ASCII records borrow the original source without decoded-record storage or line indexes.
  Logical decoded length remains bounded even when `DecodedTextBytes` and `LineIndexBytes` have
  zero peak storage. Boundary scanning polls in4096-byte blocks; the final safe checked line conversion
  has before/after checkpoints and the configured maximum line length.
- Token boundary discovery is one forward byte pass over each conformed line. It polls independently
  every 4096 bytes and collects blocks of at most 64 token references, with a control checkpoint
  before numeric decoding. Each token must fit `max_token_bytes` before its reference is stored.
  The body uses a fixed token-reference array without an unmetered split/count prepass, aggregate
  token quota, or duplicate token-byte work admission.
- ASCII scalar literals and header element counts have a format-owned maximum of 4096 bytes. A
  4096-byte literal reaches the typed numeric parser; a 4097-byte literal is rejected before that
  parser is entered. Numeric syntax is locale-independent and uses a dot decimal separator.
- The format-private `PlyFailure.byte_offset` and packed `byte_offset` detail are source-global raw
  offsets taken from shared line and violation ranges. Format grammar errors remain anchored at the
  physical line start, while text-profile failures use the exact offending byte.
- The direct `ParseContext` failure path copies the stable code plus bounded `reason`, `context`, and
  `byte_offset` details into Baozi-owned `FormatFailureEvidence`, then destroys `PlyFailure` and any
  transient parser error. The public error chain terminates at that host-owned evidence and exposes
  no PLY/backend downcast.

The profile, decoded-surface, numeric-boundary, global-offset, packed-evidence, and teardown contracts
are covered by `crates/baozi-format-ply/tests/text_profile.rs` and the import session contract tests.

## Declared Counts and Payload Bounds

- Element counts have no aggregate record quota or sum-only overflow check. Real Vertex and Face
  quantities, attribute streams/cells, topology, metadata, and storage retain their output limits.
- Binary schemas reject every positive-count element with no properties before body iteration. A
  zero-count element may have no properties and consumes no payload. Checked per-element sizes and
  the combined minimum payload still include each scalar width and every list-count width, so
  impossible byte sizes or short declared payloads fail before decoding or omission diagnostics.
- ASCII parsing consumes one physical source record for every declared row, including rows of
  zero-property elements. Missing rows fail at the actual raw EOF offset. A large unknown-element
  declaration therefore reaches a bounded payload-truncation failure when source records run out.

These bounds and retained loss diagnostics are covered by
`crates/baozi-format-ply/tests/malformed.rs`, including both binary byte orders, checked element-size
overflow, missing binary payload, zero-width schemas, and physical ASCII row progress.

## Cancellation and Collection Checkpoints

- Shared record-boundary discovery polls at an at-most-4096-byte boundary. An ASCII line overrun
  exposes only the bounded prefix through `max_line_bytes + 1`. Tokenization and format-owned string
  copies retain their own at-most-4096-byte checkpoints.
- ASCII rows admit actual Vertex or Face output quantities individually. Binary rows admit those
  quantities in batches bounded by their declared property count. Every existing row-batch control
  checkpoint remains, including unknown-element batches with no output quantity. Header/property
  and scene-construction collections, long topology lists, and Corner UV lists check control in
  blocks of at most 256 items. No per-record work debit replaces the retired record quota.
- Parser source processing and construction use one mutable `ParseContext`. Source text scanning,
  string copies, list processing, and canonical construction retain their existing work admission.
  Ordinary binary scalar decoding relies on bounded input cursor progress, admitted payload bytes,
  output/storage limits, and row/property/list checkpoints; it has no per-scalar WorkUnits debit.
- Work-bearing parser batch charges record attempted work without claiming the unobserved parser
  body completed.
  Host IO, canonical writes, and publication retain their own actual consumption/commit evidence.
  An admitted batch may therefore remain attempted when cancellation, allocation, token, or numeric
  processing fails; it cannot publish a partial Scene.

Long-string copy cancellation is covered by `crates/baozi-format-ply/tests/limits.rs`; collection,
profile, and failed-record accounting are exercised by the format integration suites.

Retiring aggregate lexical quotas changes source-count acceptance and attempted-work totals.
Individual line/token lengths, the 4096-byte numeric boundary, real output quantities, source
progress, storage, and bounded cancellation remain enforced; historical micro work totals and
per-word poll counts are not compatibility guarantees.

## Known Non-Support

- Materials, textures, cameras, lights, skinning, morph targets, and animation.
- Non-scalar custom properties and nongeometry elements require the omission authority above;
  diagnostics alone do not authorize discarding their values.
- Coordinate system and unit metadata are not standardized by the format and remain `Unknown`.
- The parser has no Baozi maturity until managed fuzz and broader fixture evidence are available.
