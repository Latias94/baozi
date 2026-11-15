# Separate demonstrated performance causes from removable design debt

The latest qualified runtime is `f793f56`. The complete source-depth, independent-consumer,
archive, control, budget and precision checks pass, but the parent performance goal is unfinished.
The current results establish a format-local cause for part of Grid128's gap. They do not establish
a language-wide limit, a missing thread pool, or a single common check that explains small models.

## What the latest sequence establishes

| Responsibility examined | Actual decision | Measured result |
| --- | --- | --- |
| Private fixed-table capacity qualification | Qualify allocation capacity once; retain exact final length and actual backing bytes | No repeated timing gain or regression in 24 paired paths |
| Shared Scene-domain roots and immutable-source edit forks | Own eleven domain headers inline; stage only changed domains and commit the actual mutable Scene after terminal success | No repeated timing gain or regression in 24 paired paths; Scene value grows 96 to 1,928 bytes, existing debug/release stack cases pass |
| OBJ projected transport alone | Use existing bounded source over the same compact values/selectors, retaining normalization | Not integrated: no repeated gain or regression; nominal Grid reductions remain within dispersion |
| OBJ optional-channel normalization | Read final Corner values from actual parsed pools through native references; delete local values, sorting, remapping and renumbering | Integrated: Grid Import improves 8.03% / 9.76%, Pipeline also improves; two repeated gains and zero repeated regressions across 24 paired paths |

These treatments answer different questions. Fewer allocations and calls are real design changes,
but their existence does not prove the main elapsed cause. The neutral transport-only contrast
followed by the separated representation gain gives stronger evidence than a count of deleted
actions. It supports removing the actual intermediate normalization; it does not price each
individual loop, callback or allocation separately.

## The demonstrated format-local design problem

OBJ was optimized to compact UV/Normal source values and assign local selectors, while the
canonical consumer immediately expanded those selectors into dense Corner fields. The intermediate
representation added real ordering, mapping and copying without representing an observable final
identity. Native source coordinates, F32 bits, UV width, partial-channel policy and Position identity
are useful facts; the superseded local numbering was not one of them.

Assimp's OBJ importer directly fills its final per-corner arrays. Baozi can borrow that construction
principle while retaining compact Position identity and independent Corner domains. It need not
adopt Assimp's acceptance of nonfinite UVs, numerical parsing behavior, or loss of original Scene
ownership after some postprocess failures. Shared source APIs are justified by actual adapters;
format-specific normalization remains in the format owner.

The cost is explicit. Native `usize` references are wider than the old local `u32` selectors.
The same-method Grid whole-child RSS median rises 0.531250 MiB to 24.500000 MiB, versus Assimp's
36.281250 MiB. Deleting the old 919,572 initialized intermediate bytes did not imply a lower process
peak. The [complete result](2026-11-15-obj-direct-corner-sources.md) retains both the time gain and
the memory tradeoff, with original per-path IQRs.

## What still needs attribution

Grid Import is now 10.326646 / 10.459667 ms versus Assimp's 7.775875 / 7.898146 ms,
or 1.3280 / 1.3243. Pipeline is 10.639896 / 10.663417 ms versus 8.852084 / 8.773375 ms,
or 1.2020 / 1.2154. Repeated16384 Import is 2.466854 / 2.642958 ms versus
2.552584 / 2.614980 ms. Repeated and Grid differ substantially in text/numeric input and final
channels; parity on one is not evidence that the other's work is equivalent.

Small OBJ Prepare remains 39.0420 / 40.6250 us versus 5.2290 / 5.5840 us. It starts after its
own complete import, so cross-format pre-import effects on first STL cannot simply be assigned
to this endpoint. The real Selected path still plans and writes a flat primitive/attribute
descriptor domain and generates checked numerical output. Existing locating spans bound some
of that work, without explaining the entire ordinary difference.

Small STL memory Import remains 79.7500 / 90.0830 us versus 14.9785 / 16.5000 us. Historical
same-binary text and prior-import interventions locate substantial first-use state across code,
allocator, cache and prediction. They neither isolate the current shares nor justify product
prewarming outside the endpoint. Repeated calls perform the same duties much faster, so the
entire first-call duration cannot be declared intrinsic budget or validation cost.

A separate bounded product/consumer audit finds no duplicate work-permit responsibility in the
inspected direct path. Parser admission has no parser completion frame; Core source reads and
checked writes are different actual actions. Factory admission and completion operate on the same
work row, and resolving its unused quota does not admit it twice. Assets consumers configure and
report cumulative work; the Scene consumer checks the versioned contract. The inspected business
consumers do not require fixed per-byte/per-scalar totals or an old exact cancellation prefix.
Those granularity choices may change explicitly without removing admission before side effects,
sticky trusted failure, caught-panic publication ineligibility or the final output gate. This is a
static necessity result, not a price for accounting or proof of an optimal implementation.

The subsequent [matched-endpoint CPU/fault observation](2026-11-15-endpoint-cpu-faults.md)
passes 276 fresh children, 10,488 complete calls and 552 first/final analytical checks.
Small OBJ Prepare records Baozi 36.1250 / 36.5625 us, system CPU 11 / 11 us and
23 / 23 minor faults, versus Assimp 4.5000 / 4.7080 us, 1 / 1 us and 1 / 1 fault.
Subsequent complete calls retain a 2.3750 / 2.4375 us versus 0.4590 / 0.5000 us
wall difference, with zero median faults. This separates first-use contribution from
persistent work without pricing removable code or replacing ordinary qualification.
A fresh source review rejects dynamic key registration as a current Prepare cause;
that protocol is already absent. A failed native page locator yields no further partition.

Continue only from an actual responsibility or a distinguishing locating question. Keep real
admission before allocation, bounded cancellation, source facts, precision, original-Scene failure
behavior and first trusted error ownership. Private old loop counts, duplicated source certificates
and deleted intermediate layouts are not reasons to rebuild a compatibility protocol. Likewise,
their removal is not by itself a performance result.
