# Third-Party Notices

Baozi-owned clean-room code is licensed as `MIT OR Apache-2.0`. The complete terms are in
`LICENSE-MIT` and `LICENSE-APACHE`.

Add notices here when Baozi includes:

- translated or copied source from another project
- third-party fixtures
- vendored assets
- code with attribution requirements
- crates or native libraries whose license requires bundled notices

## Assimp

Baozi currently uses `repo-ref/assimp` as local reference material only. Do not add Assimp-derived source or copied Assimp test assets without preserving the applicable notice and license text here.

## gltf-rs

The former gltf-rs `gltf` and `gltf-json` 1.4.1 decoder used release revision
`0f1e94f5e2307de7336be6d3a65c38c4d34aea08`, originally authored by
David Harvey-Macaulay and the gltf-rs contributors.
Upstream: <https://github.com/gltf-rs/gltf>.

That source is licensed `MIT OR Apache-2.0`; its original
[MIT license](https://github.com/gltf-rs/gltf/blob/0f1e94f5e2307de7336be6d3a65c38c4d34aea08/LICENSE-MIT) and
[Apache-2.0 license](https://github.com/gltf-rs/gltf/blob/0f1e94f5e2307de7336be6d3a65c38c4d34aea08/LICENSE-APACHE)
remain available at the exact upstream source revision. The complete vendor trees and both
maintained package identities were removed when Baozi's owned selected-profile document replaced
them. The gltf-rs 1.4.1 decoder is used by the development-only glTF differential consumer. Historical source
and its original notices remain in repository history; the archived qualification for that older
decoder is not qualification of its replacement.

## Khronos glTF Sample Assets

`tools/consumers/assets/fixtures/upstream` contains unchanged selected models and notices from
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets), commit
`8f492390ddc7a2ae221a1369ef560589cf8c70fb`. Model content uses CC-BY-4.0 or CC0-1.0 as specified in
each original per-model `LICENSE.md`; metadocumentation and the Cesium logo have their separately
retained notices. The [fixture inventory](tools/consumers/assets/fixtures/README.md) identifies the
authors, exact models, scope, and checksums. Complete applicable license texts and upstream notices
are retained under that fixture directory. These assets are independent of Baozi's source license.
