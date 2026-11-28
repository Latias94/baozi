# FBX conformance consumer

The default test converts pinned Assimp FBX geometry to GLB and reads the result in Strict mode.
The optional differential test compiles a small C oracle against ufbx at revision
`5955c5c0b042ac2dc6f32955ab206aaec0620cfc`. The Baozi libraries use the Rust importer.

Set `BAOZI_UFBX_DIR` to that ufbx source checkout, or place it at `repo-ref/ufbx`.
The oracle uses `CC`, which defaults to `cc`.

```sh
cargo nextest run --locked -p baozi-fbx-conformance-consumer --run-ignored all
```
