# Attribute OBJ record service costs before another parser change

The accepted production source remains `bd392e9`; `a420044` only adds reports. This experiment
intentionally disables real budget and cancellation services within OBJ record parsing. It is
an attribution control and cannot be retained as a production implementation. Core construction,
physical storage admission, source checks and the original geometry/precision observations remain.
It establishes no ordinary release speedup or new Baozi/Assimp comparison.

Use one Rust 1.95.0 O3/ThinLTO/one-codegen-unit/System/unwind binary with three runtime modes:
`off` leaves every call intact, `counts` skips nonempty `ParseContext::charge_batch` calls inside
OBJ records, and `all` also skips empty poll calls in that region. Reverse mode order in round two.
For each of OBJ16384, grid128 and an unaffected STL1 control, each mode/round runs three excluded
and 20 retained fresh children. All 414 original full-output and precision validations pass.
No Cargo, test or other sampler overlaps collection. The isolated source is restored afterward.

The [54-row export](2026-11-12-obj-record-services-attribution.csv) includes medians, IQRs and
extremes in microseconds. The following inclusive medians are also microseconds; the three modes
are separate children, so these are not causal stage sums:

| Round | Case | Record off / counts / all | Import off / counts / all |
| --- | --- | ---: | ---: |
| 1 | obj-repeated-16384 | 1736.500 / 1543.271 / 1412.875 | 2788.000 / 2602.374 / 2471.812 |
| 1 | obj-grid-128 | 9451.041 / 8463.312 / 7924.292 | 14663.584 / 13809.959 / 13127.021 |
| 1 | stl-repeated-1 | 0.000 / 0.000 / 0.000 | 116.438 / 92.667 / 92.770 |
| 2 | obj-repeated-16384 | 1754.500 / 1510.125 / 1435.396 | 2862.354 / 2551.209 / 2489.771 |
| 2 | obj-grid-128 | 9330.937 / 8403.896 / 8040.855 | 14572.438 / 13630.396 / 13146.938 |
| 2 | stl-repeated-1 | 0.000 / 0.000 / 0.000 | 88.333 / 86.854 / 110.750 |

Even skipping all these calls leaves grid128 import near 13.1 ms, while the last qualified ordinary
Assimp comparison is about 7.6–7.7 ms. The service calls explain only part of the gap. They are not
sufficient grounds to remove source-shaped work limits or bounded cancellation. STL control
fluctuations change direction between rounds and are not an improvement.

Continue with current-source native CPU sampling of record parsing, then compare actual Assimp
6.0.6 scanning, numeric conversion, index parsing and destination writes. Do not choose another
small allocation or account-protocol change without evidence that it occupies the remaining cost.
Native hot-loop sampling will locate CPU shares; it will not replace fresh-child qualification.

Local receipts: `ordinary-account-record-services-*` under
`target/review/format-depth-execution/`. Diagnostic binary SHA-256:
`0b001ef5ca5145bdfeadb47b6e32cc6d56f2e99f9573a31fcf5b62b26d23bbf5`.
