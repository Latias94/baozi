# Baozi GitHub Pages & Interactive WASM Demo

This directory houses the static site deployed to GitHub Pages, intentionally split into two paths:

- `/` (`web/site/`): Lightweight landing page that can be replaced with a full official website later without breaking demo URLs.
- `/demo/` (`web/demo/`): Self-contained interactive WebAssembly 3D Asset Inspector, Meshlet/LOD Previewer, and Transcoder powered by pure-Rust `baozi`.

## Workspace Isolation

`web/demo/wasm` is excluded from the root Cargo workspace (`Cargo.toml` `exclude`) so `wasm-bindgen`, `js-sys`, and frontend tooling never affect the 16-crate MSRV `1.88` lockstep workspace or root `Cargo.lock`.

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

All 7 built-in showcase files under `web/demo/app/public/samples/` are deterministically generated with MIT / Apache-2.0 procedural geometry:

```bash
cargo run --manifest-path web/demo/wasm/Cargo.toml --features sample-gen --bin gen_samples
cargo test --manifest-path web/demo/wasm/Cargo.toml
```
