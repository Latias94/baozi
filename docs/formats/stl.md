# STL Format Support

## Summary

- Format: STL
- Crate: `baozi-format-stl`
- Declaration evidence: Unverified
- Baozi maturity: None (no current `BaoziVerified` evidence record)
- Default feature: `format-stl`
- Parser backend: Baozi-owned hand-written parser
- Supported extensions: `.stl`
- Supported media types: `model/stl`, `application/sla`
- Primary references: STL de facto ASCII and binary encodings; Assimp STL behavior as a clean-room behavior reference only

## Capability Matrix

| Capability | Status | Notes | Tests |
| --- | --- | --- | --- |
| Geometry | Supported | Imports `TriangleList` primitives with three source vertices per facet, one Face normal per facet, and implicit sequential indices. | `crates/baozi-format-stl/tests/ascii.rs`, `crates/baozi-format-stl/tests/binary.rs`, `crates/baozi-format-stl/tests/facet_domains.rs` |
| Hierarchy and transforms | Partial | Emits one root node per non-empty ASCII solid and one root node for binary STL. STL has no transforms. | `ascii.rs`, `binary.rs` |
| Materials | Partial | Uses `ImplicitDefault` assignment to one material. Binary header and facet colors follow the composition policy below. | `binary.rs`, `color_composition.rs`, `facet_domains.rs` |
| Textures and sidecars | Unsupported | STL import does not resolve sidecars or textures. | facade and parser tests |
| Cameras and lights | Unsupported | STL has no camera or light data. | not applicable |
| Animation | Unsupported | STL has no animation data. | not applicable |
| Skinning | Unsupported | STL has no skinning data. | not applicable |
| Morph targets | Unsupported | STL has no morph target data. | not applicable |
| Metadata | Partial | Logical-mesh and primitive direct origins retain the original solid ordinal. | `facet_domains.rs` |
| Compression or containers | Unsupported | Raw `.stl` bytes only; archive/container handling is outside this crate. | not applicable |
| Coordinate and unit metadata | ParsedLossy | STL is unitless and has no reliable up/front axis. Baozi preserves coordinates as-authored. | docs/model tests by convention |
| Malformed input diagnostics | Supported | Parse errors include line/column or byte offsets where available; empty ASCII solids emit diagnostics. | malformed, ASCII, binary tests |
| Resource limits | Supported | Enforces primary and decoded UTF-8 bytes, line/token/name bytes, solids, meshes, faces, vertices, diagnostics, and bounded cancellation checkpoints. | `crates/baozi-format-stl/tests/limits.rs` |

Status values: `Supported`, `Partial`, `ParsedLossy`, `IgnoredWithDiagnostic`, `Unsupported`, `Unknown`.

## Import Behavior

- Raw import behavior: binary STL is detected by exact `84 + 50 * facet_count` length; the detector
  recognizes an ASCII candidate only when its probe conforms to the STL text profile and has a
  leading `solid` token after ASCII whitespace. The profile forbids a UTF-8 BOM. Binary detection
  wins when a binary header starts with `solid`. A trailing CR in an incomplete probe is deferred
  because it may start a CRLF pair; the complete parser still rejects a bare CR. Probes ending on
  either byte of CRLF retain the same ASCII candidate and geometry as forced STL selection when
  the leading `solid` token is already available.
- Default coordinate behavior: coordinates are imported unchanged.
- Unit handling: STL is unitless; Baozi does not infer meters, millimeters, or inches.
- UV origin handling: STL has no UV data.
- Winding handling: Baozi preserves facet vertex order as-authored.
- Material mapping: primitives use `MaterialAssignment::ImplicitDefault` to reference one default
  material. `authored_material()` is absent; `effective_material()` returns the material. Binary
  header and facet RGBA determine its PBR base-color factor and optional Face color channel as
  described below.
- Texture color-space rules: not applicable.
- Sidecar resolution: STL does not open sidecars; bytes imports remain self-contained.

## Resource and Source Ownership

Both STL authoring paths borrow the selected registered format identity from a local
`ParseContext::selected_format_id()` value. They retain format-owned Mesh locators, source IDs,
and direct LogicalMesh/Primitive origins, all associated with primary resource zero. No Document
source or unrelated owner origin is synthesized.

STL leaves profile resource rows empty in `StaticSceneBuilder` and calls
`ParseContext::submit`. The host validates and borrows the label of primary
resource zero until the Scene writer retains it.
The builder defaults to unknown space and absent spatial,
deformation, and animation input. STL still owns its numerical sources, mesh tables, material
factors, and optional Face color channel.

Suitable logical labels retain their spelling with `CallerLabel` stability. Unsuitable or
oversized labels use `session/resource/0` with `Generated` stability. The host reserves the
`session/resource/` prefix, so caller labels in that namespace also use the generated primary
ordinal. Identity allocation and live-byte admission failures remain terminal; fallback does
not mask them. Admission can fail before an unsuitable label reaches fallback. This replaces
STL's former `session/stl-primary` / `SessionFallback` policy. Explicit profile
authoring may still supply `SessionFallback` rows under the existing contract;
the shared reason enum and explicit-profile behavior are unchanged.

`facet_domains.rs` covers ordinary, rejected, oversized, and reserved-prefix labels across
single-solid ASCII, multiple-solid ASCII, and binary imports, preserving source IDs, resource
zero, Mesh ordinals, exact facet scalars, and direct origins.

## Geometry and Normal Policy

For `F` facets, the imported primitive has `3 * F` Vertex positions, `3 * F` Corners, and `F` Faces.
Coincident positions remain separate source vertices. `PrimitiveRef::indices()` returns `None`:
the `TriangleList` uses implicit sequential source vertices rather than an authored index array.

Each authored facet normal is stored once as dense F32 XYZ in `AttributeDomain::Face`. Its finite
components retain their source magnitude and signed-zero bits; import does not normalize or
recompute them. The optional composed binary RGBA channel is also stored once per Face.
`triangle_vertices` and `list_vertices` sample these Face fields for each draw corner while
preserving the source Vertex, Corner, and Face identities.

Completed ASCII position and normal arrays move through `ParseContext::geometry_f32x3` into
session-bound authoring fields, respectively in the Vertex and Face domains. The original
allocation and its reservation remain coupled until Scene construction adopts the storage;
the adapter does not expose an intermediate storage value without the session lifetime.

Normal generation is an explicit postprocess operation. `NormalOptions::default()` uses
`ExistingNormals::Preserve` and keeps the imported Face normals. Requesting normal generation with
that policy alone leaves the STL Scene unchanged. Choosing
`ExistingNormals::Replace` authorizes replacement: `NormalMode::Flat` produces generated Face
normals from the stored triangle order. `NormalMode::Smooth` uses shared source vertex identities;
it does not weld STL's coincident facet vertices. Independent Smooth also retains one Face row
per triangle. The import path performs neither operation.

Source-domain storage, exact scalar bits, draw tuples, implicit assignment, and explicit normal
preservation/replacement are covered by `crates/baozi-format-stl/tests/facet_domains.rs`.

## Binary STL

Binary STL is parsed as:

- 80-byte header
- 4-byte little-endian `u32` facet count
- one 50-byte record per facet

Each facet record contains a normal, three vertices, and a 16-bit attribute field. Baozi retains
three source vertices and one Face normal per record, with implicit sequential indices. The binary
mesh has source mesh ordinal `0`.

Color handling is experimental:

- a complete `COLOR=` token in the 80-byte header supplies the four following bytes as object RGBA
- facet attribute bit `0x8000` marks an explicit 15-bit RGB value, retained through a dense F32
  `Color(0)` channel in the Face domain with the fallback composition below
- with `COLOR=` present, low/middle/high 5-bit components map to RGB
- without `COLOR=`, low/middle/high components map to BGR

## ASCII STL

ASCII STL is the text encoding of the same triangle-facet model. Baozi parses this shape:

```stl
solid part one
  facet normal 0 0 1
    outer loop
      vertex 0 0 0
      vertex 1 0 0
      vertex 0 1 0
    endloop
  endfacet
endsolid part one
```

Baozi supports multiple top-level `solid ... endsolid` blocks. Each non-empty solid becomes one mesh
and one root node, both carrying the solid name. Empty solids emit a warning diagnostic; if every
solid is empty, import fails because there is no renderable STL geometry.

Source solid ordinals are zero-based and include empty solids. Omitting an empty solid from the
geometry does not renumber later solids. Retained logical-mesh and primitive direct origins
refer to `SourceObjectKind::Mesh` with the original solid ordinal, independently of their dense
Scene indices or names. Generated nodes, mesh instances and the default material have no
invented declaration origin. `facet_domains.rs` checks that two same-named non-empty solids
separated by empty solids retain source ordinals `1` and `3`.

Names are the complete remainder of the `solid` or `endsolid` line after trimming surrounding ASCII
whitespace. Internal spacing is preserved. The opening and closing names must match exactly,
including case and internal whitespace; an unnamed `solid` requires an unnamed `endsolid`. This
matching rule also applies to empty solids before their warning is emitted. Keywords remain
case-insensitive. Canonical scene name validation still rejects embedded control characters
(including tabs within a name) and names longer than 1024 bytes; tabs around a name are accepted.

Blank lines and surrounding spaces or horizontal tabs are accepted. Comments are not recognized:
`#` and `//` in a name are literal name content, and standalone comment lines fail the grammar.
The text profile remains ASCII-only with LF or CRLF newlines; BOMs, bare CR, NUL, and other
forbidden control bytes are rejected before parsing, as are malformed UTF-8 and non-ASCII text.
Facet records retain their strict structure. An open solid or incomplete facet at EOF fails;
the final `endsolid` line does not need a newline. After a complete solid, only whitespace or
another complete solid block is accepted, so trailing garbage fails.

## Resource Accounting and Cancellation

- The complete ASCII STL input is the decoded text surface. Its exact logical byte length is bounded
  by `max_decoded_utf8_bytes`, while its unchanged source bytes remain borrowed. No decoded `String`
  or full line directory is acquired. Line limits count content bytes only, so neither LF nor the
  CRLF terminator reduces the admitted content budget.
- Each ASCII line admits its content-byte work through `LineBytes` before tokenization and parsing.
  Words on both opening and closing solid-name lines remain individually tokenized. Each word must
  fit `max_token_bytes` before its token span is stored or its value is parsed. There is no aggregate
  token or record quota, and words do not add a second byte-work charge. The complete trimmed
  opening name is admitted against the string-byte limit before copying; closing-name comparison
  borrows the decoded text.
- Binary STL has no decoded text surface or line index and consumes zero corresponding attempted,
  consumed, or live evidence, including when the binary header begins with `solid`.
- A document with exactly one non-empty mesh submits fixed local authoring and source-profile
  arrays through the existing static Scene builder. This includes binary STL and single-solid
  ASCII; multiple retained ASCII solids use metered growable directories. The original solid
  ordinal remains independent of dense Scene owner indices. Primary-only host completion uses
  fixed resource/snapshot descriptors and meters the temporary canonical identity through the
  existing admission path. Its reported live-byte peak can include identity storage that STL
  previously left unmetered; final retained fields and input declarations keep their existing
  budgets.
- ASCII qualification and forward boundary scanning poll control for every at-most4-KiB block.
  Checked UTF-8 conversion of an individual returned line has before/after checkpoints and the
  configured line-length bound. Owned solid-name copies use UTF-8-boundary-safe4-KiB chunks.
  The existing token-span directory is reused across lines, and token boundary discovery retains
  independent 4-KiB control checkpoints. Matching solid names are compared in at-most4-KiB chunks
  with control checks.
- Binary record metadata admits batches of at most 256 facets before scanning color flags, with
  50 bytes of work per facet and the actual Face, Vertex, and attribute-cell quantities. Control
  checks remain between batches. Position, Face normal and optional Face color values are decoded
  from the original records through the shared bounded geometry-source interface directly into
  retained fields. There are no decoded binary numeric transport arrays. Optional colors declare
  their complete logical field before reading values; composition runs within the bounded source
  callbacks rather than a separate parser pass.
- Parser `ParseContext::charge` admissions increase `attempted` work and enforce source-work and
  output limits; individual token lengths use a direct byte-length predicate.
  They do not report an unobserved parser body as physically `consumed`; host IO and canonical
  operations retain their own observed consumption. Cancellation bounds are checked against actual
  writes in `crates/baozi-format-stl/src/control_tests.rs`.

Exact logical decoded-length admission without duplicate storage, one-byte-under rejection,
binary-zero accounting, CRLF content limits, multiword name string and per-word length limits,
distant profile failure cancellation, long solid-name copying and comparison, facet admission,
and Face color-field declaration are covered by `crates/baozi-format-stl/tests/limits.rs`.
Name preservation in node/mesh snapshots, mismatches,
unnamed solids, comments, trailing garbage, and EOF behavior are covered by
`crates/baozi-format-stl/tests/ascii.rs`.

## Known Limitations

- STL remains experimental and is not yet promoted under ADR 0011.
- ASCII parsing is intentionally strict about facet structure: every facet must contain exactly
  three vertices.
- The parser does not repair degenerate triangles, unify duplicate vertices, infer units, generate
  missing normals, or normalize coordinates.
- Binary color conventions are de facto and conflicting; Baozi documents the supported mappings but
  does not claim universal STL color compatibility.

## Security Notes

- Resource limits: primary asset bytes, decoded UTF-8 bytes, line length, token length, name length,
  solids, meshes, faces, vertices, diagnostics, and cooperative work intervals are bounded by
  `ResourceLimits` and the parser's fixed checkpoint quanta.
- Path and sidecar constraints: STL does not open external resources. `Importer::read_bytes` uses
  memory IO and denies external references by default.
- Archive constraints: raw STL only; archive handling is outside this crate.
- Fuzz targets: `fuzz/fuzz_targets/stl_import.rs`.
- Malformed fixtures: `crates/baozi-format-stl/tests/malformed.rs` and parser integration tests.

## Compatibility Notes

- Aggregate token and record limits have been retired. Source-count acceptance and attempted-work
  totals therefore change; exact historical work totals and per-word poll counts are not preserved.
  Source-byte work, individual lengths, geometry output quantities, storage, and bounded cancellation
  remain enforced.
- Assimp comparison: Baozi follows the important behavior lesson that binary STL can have a header
  beginning with `solid`, so exact binary length detection must win over ASCII-prefix detection.
- Known tolerated differences: Baozi emits Baozi-owned diagnostics and scene IR rather than Assimp
  types, flags, materials, or metadata names.
- Known Baozi deviations: Baozi validates scenes before returning them and fails non-finite floats
  through scene validation.

## Dependencies and Licenses

| Dependency | Role | License | Notes |
| --- | --- | --- | --- |
| none | parser backend | not applicable | STL parser is Baozi-owned and hand-written |

## Fixtures

| Fixture | Purpose | License | Snapshot |
| --- | --- | --- | --- |
| hand-authored in tests | binary/ASCII triangles, colors, malformed input, limits | Baozi project license | `SceneSnapshot` assertions |

## Canonical Binary Color Composition

The experimental binary mappings above use the following explicit canonical composition policy.
`COLOR=` supplies an object fallback RGBA. A facet with attribute bit `0x8000` set overrides that
fallback with its decoded 5-bit RGB and alpha `1`. A facet without that bit uses the object RGBA,
or opaque white when the header has no complete `COLOR=` value. Header bytes are divided by `255`
and facet components by `31`, preserving the existing linear numeric interpretation without a
color-space conversion.

| Input colors | Material base-color factor | Face color channel | Alpha mode |
| --- | --- | --- | --- |
| No explicit facet colors, no object color | Opaque white | Absent | `Opaque` |
| Object color with no explicit facet colors | Object RGBA | Absent | `Blend` if object alpha is below `1`; otherwise `Opaque` |
| Explicit colors on some facets | Opaque white | Facet RGBA for explicit colors; object RGBA or opaque white for other facets | `Blend` if a used object fallback has alpha below `1`; otherwise `Opaque` |
| Explicit colors on every facet | Opaque white | Facet RGBA with alpha `1` | `Opaque`, including when the unused object fallback is transparent |

The final RGBA is the component-wise product of the typed material base-color factor and the Face
color sampled at that draw corner, with an absent Face channel contributing opaque white. An object
fallback appears in exactly one of those factors. For mixed colors, transparent fallback faces
retain their source alpha while explicitly colored faces remain opaque; both share a `Blend`
material. This avoids applying the object tint twice or squaring its alpha, including when an
object component is zero.

The set-bit color-valid convention applies in both channel orders described above. Other
Materialise/Magics validity-bit conventions are outside this supported dialect; no heuristic
switches conventions.

`crates/baozi-format-stl/tests/color_composition.rs` reads actual typed material factors and dense Face
RGBA attributes and evaluates their final product for every imported facet. Fixtures cover uncolored
geometry, object-only colors, mixed colors and fallback, fully colored meshes, nonwhite facet
components in both channel orders, zero components, transparent and opaque object alpha, and
transparent fallbacks overridden on every facet. They use the default strict loss policy and require
no loss evidence.
