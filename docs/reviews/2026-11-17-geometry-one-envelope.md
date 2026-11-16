# One inline geometry envelope under the pending Scene

Geometry directory buffers and the primitive-owner vector now enter one
`build_inline_prepared` factory under their existing pending output root. Delete
the nested zero-work factory, `BuiltGeometry`, two temporary Option outputs and
the mutable statistics shuttle. Primitive, attribute, topology and numerical
payload owners keep their real independently shared fields and factories.
This is a shared construction simplification, not a principal latency repair.

The previous [geometry sharing experiment](2026-11-17-geometry-compilation-owner.md)
added a complete input adapter but found no ordinary gain, so that protocol was
retired. This change instead removes an existing protocol without adding an
interface, backend, callback family, registry or generic execution abstraction.
The user explicitly prioritizes necessary design and obsolete-code deletion
over using performance as the sole objective. Before any ordinary collection,
record that this concrete deletion can be retained after correctness checks
without claiming a speedup; a qualifying repeated regression still rejects it.
This clarification does not relax the parent goal's original final timing gate.

## Real admission and cleanup

Previously the directory factory admitted meshes, instances and names, charged
name bytes, then entered a second factory for the primitive-owner vector. All
four actual allocations happened inside the inner `build`; both capacity
admissions had already completed. Both factories declared zero counted work:
their preparation executed the same ordinary controlled row and child-factory
work. Neither inline field has a distinct physical attribution or escape path
after the pending-root ownership refactor.

Admit those four existing capacity plans together. Keep name-byte charging,
the original numerical/source loops and semantic checks, and every actual action
amount. Build the final `GeometryStorage` directly and reconcile the checked sum
of directory and primitive-vector backing bytes against that combined envelope.
Nested shared fields contribute to the same original root exactly as before.
No whole-Scene forecast, additional allocation, copy, retained owner or proof
state is introduced. Partial values still drop inside the original root catch
before its one attribution is released.

The internal order deliberately changes: the primitive-vector capacity ceiling
now precedes name-byte charging. If both fail, the first actual typed limit can
differ from the old sequential admission. One extra factory checkpoint also
disappears; no private poll ordinal is promised. Budget denial remains before
allocation or numerical source entry. Actual bounded source/write control,
Validate/DraftBuilt, original runtime details, global Requested/first-trusted
precedence and failed-edit preservation remain.

## Source and verification

The production change is one file, `typed_storage/geometry/build.rs`, with
31 added and 53 deleted lines after formatting. The initial focused compile catches a removed import that
is still needed for canonical-header accounting; restore that import. The next
focused execution passes all 147 existing geometry, precision, relation,
deformation, animation and direct-completion cases. Full workspace nextest
passes **2,904 tests, with six existing skips**.

Workspace all-target/all-feature strict Clippy, all 29 doctests, independent
Assets 145 tests/one skip and Scene ten tests pass. The final fmt check initially
finds capacity-array and error-pattern line wrapping; apply rustfmt, review that
exact formatting-only diff and pass the next fmt/diff checks. The semantic tests
and ordinary comparison precede only that line wrapping. Preserve the original
timed source manifest; rebuild the formatted normal executable separately for
subsequent comparisons instead of silently reusing its byte identity.

No current-source full-110, RSS or archive qualification is claimed here.
The previous complete authority remains
[89ff7ea9](2026-11-16-sparse-selected-qualification.md), not this new source.

The normal comparison probe is
`25e43ec6f36c1982d52849129dc148bf2704e644c13b9ab807265f772029d8ad`,
5,527,984 bytes. It uses the same absolute isolated source path, Rust 1.95.0 O3,
ThinLTO, one codegen unit, System allocation, unwinding and original caller as
the qualified control `defaeee1...`. Text decreases 8,576 bytes, and the selected
function-start ranges decrease 13,036 bytes. These static ranges include
alignment and inlined work; neither is executed footprint or saved latency.
An initially reused source-erasure analyzer printed an inapplicable one-body
gate. The corrected linked summary explicitly excludes that gate: this cut
does not erase E or target one shared code body.

The separately rebuilt formatted-source baseline is
`93c9033013e358b81a552bd92fdcfad08ee4c2b1dc0e161d85cb7877abf65625`,
also 5,527,984 bytes. Subsequent Appearance comparisons use that actual baseline.
The values below remain associated with the original pre-format `25e43ec6`
executable; no timing samples are reassigned to the formatted binary.

## Original ordinary values

After all agents, toolchains and recorders end, collect the original eight cases
times four memory endpoints, twenty retained fresh children per engine after
three excluded warmups. Run control/candidate then candidate/control. Preserve
original fields, normal policy, endpoint clocks, billion-unit allowance,
Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426` and F32/F64 oracles.
All original checks pass in all four collections. Restore all 1,011 original
isolated inputs before collection and verify the 1,013 control source inputs.

The [64-row export](2026-11-17-geometry-one-envelope.csv) retains medians, IQRs,
same-collection Assimp values and ratios. Selected medians, microseconds:

| Memory endpoint | Control R1 / R2 | Candidate R1 / R2 | Assimp in candidate collections R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 34.5835 / 35.0210 | 33.4580 / 32.0625 | 5.1045 / 5.1460 |
| STL1 Import | 65.5415 / 76.6670 | 75.9170 / 80.1665 | 15.0625 / 14.9585 |
| GLB32 Import | 322.4165 / 291.3955 | 326.2290 / 326.4375 | 169.0415 / 169.3125 |
| Grid128 Pipeline | 10,293.0205 / 10,301.0210 | 10,422.5210 / 10,311.7290 | 8,743.4375 / 8,529.9370 |

The repeated-direction, at-least-one-microsecond, beyond-both-IQR descriptive
screen selects zero gains and zero regressions. This is neither a confidence
interval nor evidence of equivalence. STL1 Import increases nominally in both
rounds; that is preserved, not relabelled as improvement. OBJ Prepare does not
execute this fresh construction and cannot establish a direct benefit.
The parent timing goal remains active and the tiny-call gap unresolved.

Machine-local receipts use `geometry-one-envelope-20261117-*`: original source
hashes, the failed compile, focused success, ordinary build and source restoration,
four original comparison reports, full workspace execution and subsequent
verification. Source and product findings justify only the deleted obsolete
inline factory. No upload, push or PR is performed.
