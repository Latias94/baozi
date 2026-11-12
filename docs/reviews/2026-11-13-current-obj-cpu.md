# Current OBJ import CPU location after numeric heap repairs

The current Grid128 residual is mostly visible in format processing: 82.50% / 81.96% of warmed samples have an OBJ format ancestor, while the separately classified Core region is 11.07% / 11.54%. This does not support treating central Scene table construction as the dominant cause of this case's remaining latency. It also does not make the format work dispensable.

The latest complete ordinary memory-import measurement is Grid128 **11693.938 / 11774.958 μs**, against Assimp **7478.542 / 7455.605 μs** (1.5637 / 1.5793). The large repeated OBJ is **2724.667 / 2737.833 μs**, against **2576.376 / 2537.646 μs** (1.0576 / 1.0789). Those are from the accepted [complete ordinary qualification](2026-11-13-source-origin-repairs.md). The samples below are a separate locating diagnostic and do not change those clocks or establish a speedup.

## Current native observations

The existing prebuilt diagnostic public `read_bytes` / import-and-drop caller is reused without a source change or rebuild. All production inputs are rechecked against `source-origin-repairs-source-inputs.json`; ordinary accepted runtime is 217c5a1, with documentation HEAD 1139b80. The diagnostic executable SHA-256 is `00ab84fab596918ac96fbd3fcd8e0990c05e88a7eb238ab2e3ace08abc8a9b6e`. Each child completes one successful import, announces readiness, then loops for seven seconds with normal services. Native sample observes five seconds at 1 ms; the two input orders reverse in round two. All four children and all four samplers complete successfully.

[Four exported observations](2026-11-13-current-obj-cpu.csv) retain the following values. The six leaf columns each use actual exclusive samples. The Core column is a separate visible-ancestry classification that can overlap those leaves; the columns must not be summed. Inlining can hide or mix source work.

| Case / round | Samples | OBJ parse leaf | Line cursor leaf | Text conformance leaf | Index resolution leaf | Token append leaf | SHA256 leaf | Visible Core ancestry |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| grid128 / 1 | 3749 | 18.51% | 8.08% | 5.76% | 6.35% | 3.44% | 5.47% | 11.07% |
| obj16384 / 1 | 3735 | 15.10% | 4.95% | 5.03% | 5.33% | 4.85% | 1.90% | 3.40% |
| obj16384 / 2 | 3750 | 14.83% | 5.20% | 5.97% | 5.07% | 5.44% | 2.27% | 2.48% |
| grid128 / 2 | 3753 | 18.09% | 7.57% | 5.12% | 6.21% | 3.49% | 5.97% | 11.54% |

Primary content identity is a real input fact. The SHA256 samples do not authorize removing the resource digest. Text conformance also protects the accepted text/BOM/UTF-8/NUL profile. Numeric index resolution includes actual OBJ positive/negative reference semantics and range checks. Source-derived obligations need a concrete replacement before deleting any corresponding work.

The next bounded question is whether the transient OBJ record/token path repeats interpretation or representation work before actual numeric/index consumers. Read the current owning code and Assimp 6.0.6 alongside the existing rejected direct-cursor, standard-newline and line-mask receipts before choosing another experiment. No parser change, new timing gain, parallel speedup, or removable-time estimate is established by this CPU capture. Baozi/Assimp <= 1.2 remains open.
