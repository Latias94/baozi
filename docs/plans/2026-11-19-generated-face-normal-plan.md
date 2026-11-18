---
title: "Retain independently generated normals in their actual Face domain"
type: refactor
date: 2026-11-19
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 8f2fe3257abfcaad2d293339f11b34e68444479b
---

# One generated normal per independent output face

The current independent normal emitter computes one result per output triangle
then writes it into three Corner rows. Source Face normals, public Face reads,
space conversion and Assets expansion already exist. Close that model path
instead of retaining duplicated values to satisfy the old generated-only domain
restriction. The preceding ownership cut already keeps one allocation through
publication; do not count its scratch/final backing as two new savings here.

Use the existing projected-kernel `needs_grouping` decision. Flat and independent
Smooth (nonindexed input or one indexed triangle) produce F Face rows. General
shared Smooth retains its actual direct Vertex or grouped Corner result. Source
format, V=C and equal-looking values do not establish independence. Do not add
an eligibility scan, new domain option, framework or Corner compatibility mode.

Change the existing emitter's output size, publication destination and actual
control cost; preserve its numerical arithmetic and diagnostics. The adapter
allocates and reports the actual F/Face result. Tangent generation reads generated
Face by the output triangle index, while authored Face still follows the original
polygon/source-face relation. Core checks generated Face cardinality against
output triangles after lowering, rather than the original polygon count. The
existing writer adopts that actual buffer and metadata keeps its real mapping.

Preserve F32 exact-source arithmetic, complete logical F64 scale including unused
and sparse rows, unit/sign constraints, original source-corner/vertex errors,
Smooth group/first-corner diagnostics, orientation, bounds and actual cancellation
frontiers. General Smooth and tangent Corner output keep their real algorithms.
Every returned failure leaves the input Scene unchanged. Generated fields have
no fabricated direct source origin. All unpublished contracts remain v1.

Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426` distributes its face
normal into vertex storage and can split shared vertices. Baozi already has a
Face domain and can retain that semantic result directly. This is a concrete
model difference, not evidence that an Assimp implementation can be copied
unchanged or that fewer rows automatically reduce elapsed time.

Main owns Core cardinality/storage tests, integration, toolchains and measurement.
Disjoint source-only workers may own Postprocess production/internal tests and
external consumer tests. They must not run toolchains, benchmarks or other agents.
Only main runs Cargo/fmt/nextest, serially on the root target. Close all workers
before retained measurements. Keep the user's independent review untouched.

Migrate existing regressions according to their actual route: retain authored
Corner and general Smooth checks. Exercise combined and later tangent calls,
multi-polygon lowering with output F different from source F, F32/F64 exact bits,
metadata/provenance, space reflection, cancellation and original-Scene rollback.
Use actual public storage counters and two reversed original32 controls to assess
the change; no ordinary latency benefit is known. Static affected payload is
36F to 12F bytes for F32 and 72F to 24F for F64. Final retained source still needs
complete workspace/consumers/packages and original110/RSS qualification.

## Checkpoint

The complete Core/Postprocess/consumer implementation is integrated and every
source worker is closed. Core's three targeted cases pass, including a
two-polygon/four-output-triangle check that distinguishes generated Face values
from projected authored Face colors. The initial fixture read its color from
the wrong attribute group; only that fixture was corrected, with its original
failure retained.

The first all-feature Core/Postprocess/STL run passes 1,199 of 1,200 tests with
six existing skips. Its only failure is the old selection-adoption rejection
value still budgeting three normal rows; it now derives the real one-Face-row
capacity. Three exhaustive-domain wildcard branches exposed by compilation
are removed. The subsequent complete workspace passes all 2,972 tests with six
existing skips; docs, strict and actual consumers continue on that frozen source.
All thirty doctests, strict workspace/Assets, Assets 146/one skip, Scene ten,
fuzz sixteen/bins and formatting pass. Two reversed original32 comparisons pass
all model/precision checks with zero stable gains/regressions. The
[executed report](../reviews/2026-11-19-generated-face-normals.md) records actual
workflow operation peaks of 1,049,248 to 459,512 bytes for F32 and 2,097,855 to
656,151 for F64, with work roughly halved. The earlier unchanged fixed F64
budget now succeeds. Separately declared public Flat workflow timing improves
41.9%/41.3% for F32 and 34.1%/32.9% for F64, beyond both IQRs in both rounds.
Those are not original110 or Assimp timing claims. Keep the representation cut.
Current packages/complete110/RSS are complete: ten actual archives match 615
Rust members/ten READMEs; twelve feature configurations and both external suites
pass. Both110 rounds pass original model/precision checks and retain 11/10
above-3x paths, eight repeating; all five RSS ratios pass 3x. The small-call
gap and parent goal stay explicit and active.
