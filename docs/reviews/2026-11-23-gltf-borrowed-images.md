# Borrowed glTF image views and decoded URI limits

`300b6587` applies `max_string_bytes` to the authored URI and
`max_path_length` to the decoded relative reference. The literal image
path uses 27 UTF-8 bytes. Its percent-escaped spelling uses 31 source
bytes and decodes to the same 27 bytes. With a 27-byte path limit both
spellings resolve to the same resource identities. A 26-byte limit rejects
both during selected-resource preflight, before dependency IO. The
decoder retains its checks for malformed escapes and unsupported path
structure. [URI regression](../../crates/baozi-format-gltf/tests/version_uri.rs)

Khronos Validator `2.0.0-dev.3.10` reports zero errors and zero warnings
for both spellings with their sidecars. Assimp 6.0.6 reads the literal
document through `ReadFile`. The geometry probe stops at its texture
observation boundary after import. Assimp tries to open the authored
percent-escaped buffer filename in the other document and rejects it.
Baozi retains support for both spellings. [glTF URI requirements](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#uris)

`15a56b75` borrows an embedded image's selected `bufferView` until the
existing Core writer stores the encoded bytes in the Scene. The decoded
data URI table now holds only the buffers it owns. An external image still
uses its acquired resource identity. A 128 KiB PNG previously requested
416,979 B of live storage under a 327,680 B limit and failed. It now fits,
and the Scene still returns every encoded byte after the input provider and
report have been released. Assimp 6.0.6 likewise creates a single owned
copy of the view and transfers that image allocation to the final texture.
[Baozi regression](../../crates/baozi-format-gltf/tests/resource_closure.rs) ·
[Assimp implementation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.inl)

Khronos Validator reports zero errors and zero warnings for BoxTextured
and both PNG controls. The Rust 1.95.0 and pinned Assimp release probes
check the face counts and every retained encoded byte. Two reversed rounds
use twenty fresh memory Import children per input and build after three
excluded warmups. The table gives elapsed medians in microseconds and
Baozi's peak live bytes recorded by the Import ledger.

| GLB | Previous Baozi, µs | Borrowed view, µs | Assimp, µs | Peak live bytes before → after |
| --- | ---: | ---: | ---: | ---: |
| BoxTextured | 181.313 / 178.542 | 177.688 / 167.272 | 138.542 / 132.292 | 40,568 → 35,992 |
| 128 KiB PNG control | 214.042 / 204.292 | 189.105 / 186.313 | 151.438 / 150.042 | 421,188 → 158,564 |
| 1 MiB PNG control | 355.521 / 357.313 | 294.917 / 293.000 | 225.313 / 222.208 | 3,173,700 → 1,076,068 |

The 1 MiB control saves 2,097,632 B of peak live storage. Its second-round
median improvement of 64.313 µs falls inside the previous build's
66.146 µs IQR. Both measured rounds establish the storage improvement.
The image probes add separate coverage to the original 110-path geometry
comparison.

With the two regression tests in place, the original source fails at the
path and live-byte boundaries. The integrated patch passes all 586 glTF
nextest tests, strict all-target and all-feature glTF Clippy and formatting.
The two commits together match the tested patch byte for byte. The local
verification logs and raw observations use the
`borrowed-gltf-image-view-20261123` prefix under
`target/review/format-depth-execution`.
