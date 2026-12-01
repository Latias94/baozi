import { init, loadBytes, type InitInput, type SceneSpace, type Topology } from "@baozi/wasm";
import { init as initNode, loadBytes as loadNode } from "@baozi/wasm/node";
import { init as initWeb } from "@baozi/wasm/web";

export async function inspect(bytes: Uint8Array): Promise<{
  name: string | null;
  topology: Topology;
  space: SceneSpace;
  tangents: Float32Array | null;
}> {
  const input: InitInput = bytes;
  await init(Promise.resolve(input));
  await initNode();
  await initWeb({ href: "https://example.com/baozi.wasm" });
  await initWeb({ url: "https://example.com/baozi.wasm", method: "GET" });
  await initWeb({ arrayBuffer: async () => new ArrayBuffer(8) });
  using scene = loadBytes("mesh.obj", bytes, {
    mode: undefined,
    limits: { maxFileBytes: undefined },
    pipeline: { generateTangents: true, targetSpace: "gltf" },
  }).scene;
  using node = loadNode("mesh.obj", bytes).scene;
  node.validate();
  scene.normalize({ anchor: undefined });
  return {
    name: scene.meshInfo(0).name,
    topology: scene.primitiveInfo(0, 0).topology,
    space: scene.summary().space,
    tangents: scene.tangents(0, 0),
  };
}
