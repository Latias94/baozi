# Index extension candidates when freezing the registry

The frozen registry stores sorted pairs of registration and suffix ordinals. A read compares its
ASCII-normalized extension with the borrowed descriptor suffixes. It visits only the resulting
range in stable `FormatId` order. If nothing confirms there, it visits the remaining registrations
in the existing content fallback. Detector evidence still reserves its capacity before callbacks.
The selected parser and typed failures keep their existing authority. This follows Assimp's
extension-first dispatch while retaining Baozi's content confirmation and ambiguity rules.
[Assimp 6.0.6 dispatch](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/Common/Importer.cpp#L625-L690)
· [Detection contract](../adr/0029-format-detection-stable-input-and-failure-contract.md)

Two release rounds compare the same 219 B binary PLY and a registry with 0, 256 or 1,024 extra
formats. All extra formats claim `.other`. Both builds use Rust 1.95.0, O3, ThinLTO and one
codegen unit at the same isolated path. Each precompiled plan executes 25 measured blocks of
50 reads after two warmup blocks. Automatic, forced and preferred modes rotate between blocks.
The source has one triangle and the probe checks its F32 positions and ordered indices on every
read. Both versions admit 99 work units, report 5,697 B of peak live bytes, and invoke zero extra
detectors. These are reused-plan timings in a running process.

| Unrelated formats | Previous automatic µs, R1 / R2 | Indexed automatic µs, R1 / R2 | Previous IQR µs, R1 / R2 | Indexed IQR µs, R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| 0 | 7.755 / 7.761 | 7.720 / 7.723 | 0.175 / 0.113 | 0.082 / 0.092 |
| 256 | 8.682 / 8.691 | 7.767 / 7.738 | 0.094 / 0.082 | 0.090 / 0.080 |
| 1,024 | 11.895 / 12.038 | 7.867 / 7.947 | 0.202 / 0.092 | 0.066 / 0.152 |

At 1,024 extra formats the forced medians are 7.753 / 7.824 µs before and 7.669 / 7.728 µs
with the index. The indexed freeze allocates one association array. The two observed freezes
at that size took 78.833 / 72.833 µs before and 123.042 / 121.833 µs with the index. These are two
setup observations. The repeated read gains apply to a registry and plans that readers reuse.

Thirty detection and registry-option tests pass. The extended shared-suffix test covers a
mixed-case query, an alias, stable ties, and exclusion of a different suffix with the same prefix.
Strict Import Clippy and formatting pass. Local builds, raw values and provenance are under
`target/review/format-depth-execution/registry-extension-index-20261121-probe`.
