# Baozi GitHub Pages & Interactive WASM Demo

This directory houses the static site deployed to GitHub Pages, intentionally split into two paths:

- `/` (`web/site/`): Lightweight landing page that can be replaced with a full official website later without breaking demo URLs.
- `/demo/` (`web/demo/`): Self-contained interactive WebAssembly 3D Asset Inspector, Meshlet/LOD Previewer, and Transcoder powered by pure-Rust `baozi`.

## Workspace Isolation

`web/demo/wasm` is excluded from the root Cargo workspace (`Cargo.toml` `exclude`) so `wasm-bindgen`, `js-sys`, and frontend tooling never affect the lockstep workspace or root `Cargo.lock`.

## Workbench

Open a local file, a multi-file bundle, or a ZIP. The curated samples include BVH motion for
joint and clip inspection, a URDF hinge, and an MJCF scene with geometry, a camera, and a light.

The Web export preset enables scene conditioning. For glTF or GLB, Auto uses Meshopt geometry
and selects JPEG for opaque color textures and lossless WebP for other textures. Set an explicit
format or size limit to override the preset's texture defaults. KTX2 UASTC export offers a full
mip chain and Zstandard supercompression. The 3D preview displays raster textures.

## Local Development

```bash
# 1. Build the release WASM package
wasm-pack build web/demo/wasm --target web --release --out-dir pkg

# 2. Run the Vite dev server for /demo/
cd web/demo/app && npm install && npm run dev
```

To assemble the full production artifact (`web/dist/` containing `/` and `/demo/`):

```bash
python3 web/build_pages.py
python3 -m http.server 4173 --directory web/dist
```

## Regenerating Curated Samples

Generate the seven procedural showcase files under `web/demo/app/public/samples/` with the
following command. The BVH, URDF, and MJCF samples are small checked-in fixtures from the
import corpus.

```bash
cargo run --manifest-path web/demo/wasm/Cargo.toml --features sample-gen --bin gen_samples
cargo test --manifest-path web/demo/wasm/Cargo.toml
```
