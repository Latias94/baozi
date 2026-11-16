# Smaller whole-image text does not repair the remaining first call

One identical-source compiler-policy diagnostic reduces `__TEXT,__text` by
602,720 bytes (14.91%), but produces zero qualifying repeated gains and
fourteen qualifying repeated regressions across the original 32 memory paths.
Neither tiny OBJ Prepare nor tiny STL Import gains repeatably. Retire the
diagnostic without changing the production profile. Whole-image text size is
not a sufficient explanation or treatment for the remaining cold-call gap.

## Single treatment and source authority

Current runtime is `89ff7ea98b62e004aba65b5bc2bcb3dc705368b3`, documentation
HEAD `648088a9`. The current normal O3 executable `defaeee1...` was built from
the same absolute isolated source path. Use exactly those 1,013 frozen inputs
and the same root target directory for one additional build. Change only
`CARGO_PROFILE_RELEASE_OPT_LEVEL=s`; keep Rust 1.95.0, ThinLTO, one codegen
unit, System allocator, unwinding and the original caller. Cargo's actual
executable artifact reports opt level `s`. No source, production manifest,
dependency or unsafe code changes. The isolated overlay is restored exactly
before measurements; all original isolated and current source inputs match.

The chosen question follows existing causal first-use image observations and
successful Processor Trace evidence of distributed construction/edit code
pages. Prior factory, layout and local-ledger trials did not identify a
principal removable responsibility. This is a single direct price of the
compiler-policy axis, not a new search sweep, prewarming strategy or product
architecture proposal. Its performance opportunity was explicitly unknown.

| Diagnostic control | SHA-256 | File bytes | `__TEXT,__text` bytes |
| --- | --- | ---: | ---: |
| Current O3 | `defaeee1522a2d946cd1a1f9649fa12a3dff21183f909392152513abf578ce7b` | 5,544,544 | 4,042,888 |
| Identical-source Os | `8b1fdcc1aed412e5083103cab3dd5c64feaafdf962b9430a79402e7c0cb2b487` | 5,975,600 | 3,440,168 |

The executable file grows even as its code section shrinks. Neither measure
counts executed bytes or newly resident pages. No new native capture is made;
no instruction, page-fault or latency reduction is inferred from these sizes.

## Original calls and observations

Use eight original cases × Import/Prepare/Extract/Pipeline × memory input.
Collect O3 then Os, followed by Os then O3, serially after ending all agents,
builds, tests and recorders. Each path retains twenty fresh children per engine
after three excluded warmups, original engine alternation, public endpoint
clocks, fields, normal policy, precision/model oracles and billion-unit work
allowance. Assimp stays 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with the same F32/F64 controls.
All four collections complete and every original oracle passes.

The [64-row export](2026-11-16-size-policy-attribution.csv) includes all medians,
IQRs and same-collection Assimp values. Selected memory medians, microseconds:

| Endpoint | O3 R1 / R2 | Os R1 / R2 | Os collection's Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 30.8545 / 36.2080 | 37.0625 / 36.8960 | 5.4585 / 4.8955 |
| STL1 Import | 59.1875 / 76.8960 | 74.8125 / 73.6875 | 16.5210 / 15.9160 |
| GLB32 Import | 297.8745 / 286.6875 | 378.6250 / 385.7085 | 154.9375 / 151.2920 |
| Grid128 Pipeline | 10,510.4375 / 10,360.4380 | 21,308.4160 / 21,238.5835 | 8,776.6255 / 8,786.3545 |
| OBJ16384 Import | 2,283.4375 / 2,368.6040 | 5,331.1665 / 5,311.2500 | 2,533.2290 / 2,474.8545 |

The predeclared practical screen requires repeat direction, at least one
microsecond, and a difference beyond both source IQRs in both rounds. Fourteen
paths qualify as regressions; none qualify as gains. OBJ16384 Import/Prepare/
Extract/Pipeline, Grid128's four stages, both glTF unchanged Prepare paths,
GLB32 Import, STL1/STL1024 Extract and PLY F64 Extract are the repeated
regressions. A smaller-than-one-microsecond difference is not equivalent
performance; IQR is spread, not median uncertainty or a confidence interval.

Os changes generated code and optimization choices together. These observations
do not isolate inlining, vectorization, fault placement or any specific compiler
transformation. They do show that globally reducing the code section using this
policy fails to repair the target and harms actual supported workloads. Do not
keep Os, expand to an Oz/inline/layout sweep, or infer that removing genuine
source duplication can never help. The next source design still needs an actual
redundant responsibility or a complete cheaper representation and an executable
measurement relevant to that change.

This diagnostic has original-oracle evidence only; it has no independent full
test, public-trait, package, complete 110-path or RSS qualification. Current
production remains the ordinary 89ff7ea9 executable and its
[complete qualification](2026-11-16-sparse-selected-qualification.md). The parent
goal stays active with three repeated paths above 3x. No push, PR or publication
occurs. Machine-local `size-policy-attribution-20261116-*` retains the single
protocol, exact input hashes, actual artifact profile, binary/section receipts,
restoration, raw children and decision. The root target release executable may
be diagnostic; use the saved qualified normal executable for production-source
comparisons.
