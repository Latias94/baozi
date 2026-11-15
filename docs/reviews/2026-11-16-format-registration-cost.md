# Format declaration construction is an observed setup responsibility

The [same-call Pipeline observation](2026-11-16-pipeline-call-boundaries.md) narrows the small
STL Pipeline gap to setup and Import. Two further locating observations divide Baozi setup
using its existing public builder, then observe its four real descriptor/schema callbacks.
The descriptor hooks together occupy about 16.3 us in the latter diagnostic. This selects a
specific declaration-storage experiment; it establishes neither an ordinary improvement nor
the cause of the separate Import residual.

## Split registration, publication and request planning

The original `Importer::new()` body calls
`ImporterBuilder::with_builtin_formats()?.build()`. Use those same public methods explicitly
in the isolated comparison caller, with boundary clocks after registration and publication.
The original common limits overlay still goes through `Importer::plan`; no serialized format
override is submitted. Neither library implementation nor configuration changes. All original
Pipeline work and destruction remain inside the same outer clock. The observation also retains
the same-call Import/Prepare/Extract/cleanup intervals established by the preceding diagnostic.

Two rounds reverse STL1/STL1024 order, excluding three fresh children and retaining twenty per
case/round. All **92 complete diagnostic calls and two plain controls pass** the original
analytical/precision checks. Every non-time output equals its plain control, and registration
+ publication + plan exactly equals setup in each child. Their disjoint Pipeline intervals
also sum exactly to the outer duration. No agent, build, test or other sampler overlaps collection.

| Setup interval | STL1 R1/R2, us | STL1024 R1/R2, us |
| --- | ---: | ---: |
| Register four formats | 20.9790 / 21.7710 | 22.2705 / 22.1870 |
| Freeze and compile defaults | 5.8540 / 6.1460 | 6.2085 / 6.1665 |
| Compile actual request | 1.5415 / 1.6465 | 1.7705 / 1.6460 |

The [36-row export](2026-11-16-format-registration-setup.csv) retains every interval's median
and IQR, including the outer Pipeline and remaining work. This caller's whole Pipeline and
Import intervals differ from the preceding diagnostic program. Added clocks, explicit method
boundaries and compilation/layout effects prevent subtracting measurements across those
executables or treating this decomposition as an ordinary setup price.

## Observe the actual registration callbacks

On the same production source, make a separate private diagnostic around
`RegistryBuilder::register_inner` in `crates/baozi-import/src/registry.rs`. Keep every callback,
check, owner and insertion. Record four adjacent intervals per successful registration:

1. The actual `Format::descriptor` call and its containment boundary.
2. Captured ID projection, qualification and duplicate admission.
3. The actual `Format::option_schema` call and its containment boundary.
4. Creation of pending registration/descriptor/health owners, captured schema-owner check and
   insertion into the proposal map.

Accumulate four fixed atomic duration totals and a successful-registration count; read them
only after the outer Pipeline clock. Each successful child records exactly four registrations.
No allocator interception, callback replacement, format hint, source skip, cache or repeated
invocation is used. Clock and bookkeeping costs remain; the four spans do not account for
their own final atomic updates or every outer loop instruction. Their summed medians are not
presented as exact registration time or removable time.

The four builtins are glTF, OBJ, PLY and STL. Their typed schema/default compilation and
metadata hooks still execute normally. After adding only the diagnostic dependency/reexport,
all original outputs remain equal to the same plain controls. All **92 complete children plus
two plain controls pass**, in two reversed case-order rounds, with no concurrent worker or
measurement. All original and copied source hashes match at collection end.

| Registration responsibility, sum across four calls | STL1 R1/R2, us | STL1024 R1/R2, us |
| --- | ---: | ---: |
| Descriptor construction | 16.3330 / 16.3760 | 16.5200 / 16.2070 |
| Identity and duplicate admission | 1.6465 / 1.5630 | 1.5420 / 1.5410 |
| Option-schema construction | 0.1675 / 0.1880 | 0.1670 / 0.1665 |
| Pending owners and insertion | 1.0410 / 0.9995 | 0.9375 / 0.9790 |

The [52-row callback export](2026-11-16-format-registration-callbacks.csv) includes those spans,
their IQRs and the outer same-call intervals. This is another diagnostic executable; its
registration median, about 23–24 us, cannot be subtracted from the prior program's 21–22 us
to price the added observer. The descriptor result identifies an executed responsibility,
not a 16-us predicted saving or an exclusive allocator/validation cost.

## Concrete source difference and decision

Each first-party `format_descriptor()` currently builds the same known immutable claims from
owned strings, temporary vectors and tree maps. The generic builder validates bounded strings,
canonical labels/media types, duplicates, text-profile presence, capability rows, dependency
roles and documentation paths, then transfers normalized data into the final descriptor.
Its dynamic owned construction remains useful for an extension with runtime-owned metadata.

The comparable Assimp 6.0.6 loaders define `static constexpr aiImporterDesc` and return its
address from `GetInfo`: STLLoader.cpp:60/150, ObjFileImporter.cpp:57/96,
PlyLoader.cpp:65/184, and glTF2Importer.cpp:87/105 under `repo-ref/assimp/code/AssetLib`.
That source comparison suggests retaining immutable declarations in their original static
storage, rather than rebuilding them for each new importer. The declaration contents and
validation obligations still matter. A process cache would only move the first construction;
it would not remove this first-call responsibility.

The [selected plan](../plans/2026-11-16-static-format-declarations-plan.md) adds one checked const
declaration input to the existing descriptor readers and retains owned dynamic descriptors.
All first-party claims, stable order and public equality must remain identical. This is a
common format-declaration/API experiment, not an STL parsing optimization, a new builtin
registry, a trusted unchecked constructor or a separate validation mode. Ordinary full calls
must decide its actual effect, including extraction regressions; implementation was not yet
measured when this report was written.

A separate ownership audit proposed consuming `RegistryBuilder::freeze(self)`. The main thread
does not select it here: repeated-publication/retry capabilities are real, and the setup spans
do not establish clone work as a dominant cost. Default compilation, runtime health/poisoning,
captured external metadata and request layering remain unchanged by the declaration experiment.

Production runtime authority stays at `3d9b6139` and its original complete/RSS qualification.
The locating builds start from documentation commit `bfefbc2d` with identical production source.
Setup diagnostic SHA-256 is `68c77fe7f3b4ba816d9fcb9c79678b1f6d6a6b1bb4181bfce9e03124e086eb42`;
callback diagnostic is `df7f509026131ac36f4818245116ae41aba6b691b44f69756dbb3044e139045c`.
Machine-local `registry-setup-spans-20261116-*` and `registration-callback-spans-20261116-*`
retain commands, source/binary identities, every child, plain outputs, checked sums and receipts.
The callback manifest's method wording was corrected before collection to acknowledge its
actual registry instrumentation; its original binary and source hashes are unchanged.
