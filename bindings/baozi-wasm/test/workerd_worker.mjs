import init, { BaoziError, loadBytes } from "./workerd.js";
import baozi from "./baozi.wasm";
import startupOnly from "./startup-only.wasm";

export default {
  test() {
    let fetches = 0;
    globalThis.fetch = () => { fetches++; throw new Error("unexpected fetch"); };
    let failure;
    try {
      init(startupOnly);
    } catch (error) {
      failure = error;
    }
    if (!(failure instanceof BaoziError) || failure.kind !== "internal" || failure.code !== "wasm.initialization") {
      throw new Error("Expected incompatible WASM module rejection");
    }
    init(baozi);
    const obj = new TextEncoder().encode("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
    const { scene } = loadBytes("triangle.obj", obj);
    try {
      const { bytes } = scene.exportBytes("triangle.glb");
      if (new TextDecoder().decode(bytes.subarray(0, 4)) !== "glTF" || bytes.length <= 128) {
        throw new Error("Expected a real GLB artifact");
      }
    } finally {
      scene.free();
    }
    if (fetches !== 0) throw new Error("WASM conversion attempted fetch");
    console.log("Same-realm incompatible module rejection, clean retry, and zero-fetch OBJ to GLB passed.");
  },
};
