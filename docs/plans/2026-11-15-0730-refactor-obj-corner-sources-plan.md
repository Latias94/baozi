---
title: "Read OBJ Corner channels from their actual source pools"
type: refactor
date: 2026-11-15
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: a0ec6888e2a1bad316f249b24276ae36a276abb0
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Read OBJ Corner channels from their actual source pools

## Decision and evidence

Replace optional UV/Normal segment-local compact values and local selectors with the actual
native pool references needed to write final Corner attributes. Keep Position's source-identity
compaction, topology, colors, materials, source facts and metadata. Use the existing synchronous
`GeometryValueSource<f32>` and checked Core destination; do not create another parser, backend,
writer, trusted-input route or owned-buffer-transfer protocol.

The [unique-domain qualification](../reviews/2026-11-15-unique-scene-domains.md) has no repeated
paired timing gain, and leaves four repeated complete timing breaches. Grid128 remains about
11.3 ms versus Assimp's 7.7 ms. The separate
[projected transport contrast](../reviews/2026-11-15-obj-projected-transport.md) retains the compact
representation and changes only the authoring transport. It passes actual OBJ tests and all
oracles, but also has no repeated timing gain; that intermediate adapter is not integrated.

The necessity read finds that compact UV/Normal values and selector numbering have no observable
output or metadata identity. Core consumes them into dense final Corner fields. The current
representation has 919,572 initialized intermediate bytes for Grid128, plus remap storage, but
neither that number nor historical CPU percentages are an expected savings budget. The final
491,520 optional-channel scalars still have to be read, checked and stored. Parser/text/float work
remains distinct; this unit does not explain the entire approximately 3.6-ms ordinary difference.

## Actual ownership and behavior

Keep the original source coordinate for every retained corner channel. Do not retain the entire
large `VertexReference` buffer only to recover two optional fields later; actual per-channel
references can survive segment construction independently. Their integer width and byte budget
must describe the real representation, without a new unsupported narrowing of global source IDs.
Borrow the parsed channel pools until synchronous submission finishes. Admit any actual reference
or reader-view Vec before allocation; avoid self-referential owners and speculative shared headers.

Both dense and general segment builders use the same optional-channel representation. Preserve
their Position strategy and final ordering. Remove the optional-channel remap/compaction/sort
helpers and private tests that exist only to freeze superseded local numbering. Keep actual source
index checks, source-wide literal/finite rejection, partial-channel authorization and diagnostics,
whole-channel omission, segment UV width, authored zero W, padding, native F32 bits and signed zero.
Position indices cannot substitute for UV/Normal source coordinates.

Source callbacks perform only the bounded requested scalar reads, including requests crossing a
tuple boundary. They cannot project a whole field, allocate an output buffer, reenter ParseContext
or retain borrowed storage. Core retains returned-count/schema/finite validation and the existing
capacity/work/control protocol. Long format loops remain bounded context work; do not preserve an
obsolete loop transcript through empty accounting actions. No new generic validation framework or
publication certificate is required.

## Execution and qualification

1. Replace the actual optional-channel builders and submission readers together. Keep all unused
   legacy projection/sorting code deleted rather than maintaining a fallback or second mode.
2. Migrate private compact-array tests to actual source coordinates/final reads only where those
   assertions still protect behavior. Exercise the existing public OBJ/MTL precision, mixed/sparse
   channel, 3D-UV, partial-channel, source, budget and cancellation tests. Check bounded tuple splits
   and reader lifetimes with the smallest additional regression justified by a real new boundary.
3. Run Cargo only on the main thread, serially with collection and using the root target. Freeze
   source and verify actual current compilation before timing. Run appropriate workspace/consumer,
   independent-format/package, docs, lint and format checks when integrated source stabilizes.
4. Compare the original ordinary memory controls in two reversed paired rounds, preserving input,
   output, precision and clocks. Report all medians/IQRs and unchanged or worse paths. Measure the
   actual memory tradeoff; deleted intermediate bytes alone do not prove a lower peak. Complete the
   original two 110-path rounds and same-method RSS cases for retained integrated source.

## Status

Implemented and qualified. The [complete result](../reviews/2026-11-15-obj-direct-corner-sources.md)
passes 2,880 workspace tests, consumers, strict checks and ten actual source archives. Two paired
rounds establish repeated Grid Import/Pipeline gains, with zero repeated regressions across 24
paths. Import saves 8.03% / 9.76%, reaching 1.3280 / 1.3243 times Assimp in the complete rounds;
Pipeline reaches 1.2020 / 1.2154. Grid whole-child RSS increases by 0.531250 MiB to 24.500000 MiB
against Assimp's 36.281250 MiB. Retain the actual representation deletion and measured time gain
with this explicit memory tradeoff. Both complete rounds preserve every output/precision oracle
but retain four repeated small-model timing breaches; the parent goal remains active and unfinished.
`6890359` records the separate unselected transport contrast without changing production source.
