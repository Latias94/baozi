# Retained string budgets for external glTF images

A glTF file with a 513-byte logical path declares two selected images as
`image.png` and `./image.png`. Both resolve to the same acquired backing.
The earlier appearance preflight added the complete resolved path length
to its canonical string estimate for each declaration. With a 1,024 B
canonical string limit, it rejected the model before publishing source
scope or opening dependencies.

The glTF adapter checks its URI grammar before dependency I/O. The import
session resolves each logical path and retains the actual acquired path
in its resource report. The Scene receives the session's bounded label.
Core charges the actual label bytes. The 513-byte control now completes
at 1,024 B, keeps three acquired resources and three Scene resource labels,
and provides both image declarations through the shared encoded backing.
An image path that escapes the logical root retains a typed `PathError`
and the dependency failure context. A separate short-path fixture still
exercises the final retained string limit.

| Check | Observation |
| --- | --- |
| Khronos Validator `2.0.0-dev.3.10` | Zero errors and warnings, one triangle, two unused-object notices |
| Assimp 6.0.6 | Accepts one mesh with positions `(0,0,0)`, `(1,0,0)` and `(0,1,0)`. Retains three texture file properties. |
| Baozi public import | Accepts the shared image bytes and both image origins under the original budget. |

The fixed geometry timing worker reports that texture tasks require a
matched capability case. The existing three-way Assimp observer supplies
the material and position observations here. Assimp stores external texture
URIs as material properties, while Baozi acquires those dependencies through
the host's `AssetIo` and exposes the bytes through its Scene.
[Assimp texture binding](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/glTF2/glTF2Importer.cpp#L157-L170)

The original implementation fails the new budget control. The fixed source
passes 68 focused glTF tests and strict library Clippy. Machine-local
`gltf-actual-image-strings-20261123` receipts contain the rejected boundary,
complete test results, unchanged inputs and both reference observations.
