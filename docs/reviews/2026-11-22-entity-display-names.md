# Preserve source display names under the existing string budget

Three glTF documents use the same point geometry and differ only in the node
display name. Khronos glTF Validator `2.0.0-dev.3.10` gives all three zero
errors and zero warnings. The pinned Assimp 6.0.6 loads all three. Baozi
`65bb01e3` loads the short-name control and rejects the other two in Core.

| Name | Validator errors / warnings | Assimp 6.0.6 | Baozi `65bb01e3` |
| --- | ---: | --- | --- |
| Short ASCII | 0 / 0 | Loads | Loads |
| 1,025 UTF-8 bytes | 0 / 0 | Loads | Rejects at 1,024 bytes |
| Embedded newline | 0 / 0 | Loads | Rejects at byte 5 |

The glTF schemas declare these names as strings. Assimp reads the JSON value
in its asset layer. Baozi retains the decoded UTF-8 under its existing
canonical string, storage and work limits. Source identity and resource
authority continue to use their own types and rules. The borrowed Scene
reader and snapshot digest see the original bytes. The bounded text preview
escapes name characters when displaying them.
[Khronos name schema](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#reference-node-name)
· [Assimp name reader](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Asset.inl#L509)
· [glTF profile](../formats/gltf.md)

The common writer also removes the OBJ fallback that omitted the display name
of a long source object. ASCII STL keeps the complete trimmed solid name,
including internal tabs, with exact opening and closing name matching. Core
no longer exposes `EntityName`, its arbitrary size constant or the six
construction errors arising from that check.
[OBJ name regression](../../crates/baozi-format-obj/tests/text_recovery.rs)
· [STL name regression](../../crates/baozi-format-stl/tests/ascii.rs)

The glTF and GLB regression checks complete node and mesh names and a typed
rejection under a tight canonical string limit. The snapshot regression
checks escaping with a newline, tab, escape character, quotes and UTF-8 text.
The original three-engine observations and file hashes are retained locally
under `target/review/format-depth-execution/gltf-entity-display-names-20261122`.
[glTF and GLB regression](../../crates/baozi-format-gltf/tests/document_semantics.rs)

Rust 1.95.0 passes all 2,272 affected tests with four existing skips and
strict affected Clippy after the name migration. The subsequent preview
change passes the 97 selected snapshot, format and name tests, strict Core
library Clippy and workspace formatting. The three former OBJ tests that
expected omission now check the original text and retain the source-location
and UTF-8 boundaries. An initial preview-test compile failed because its
fixture owns internal Scene storage. The corrected test captures its snapshot
directly. The public format regressions read the names through the facade.
