import { init, loadBundle, loadBytes, type BundleFiles, type InitInput, type SceneSpace, type Topology } from "@baozi/wasm";
import { loadBundle as loadBundlerBundle } from "@baozi/wasm/bundler";
import { init as initNode, loadBundle as loadNodeBundle, loadBytes as loadNode } from "@baozi/wasm/node";
import { init as initWeb, loadBundle as loadWebBundle } from "@baozi/wasm/web";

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

export function inspectBundle(bytes: Uint8Array): number {
  const entries: BundleFiles = [["mesh.obj", bytes]] as const;
  const files: BundleFiles = { "mesh.obj": bytes };
  using scene = loadBundle("mesh.obj", entries, { mode: "strict" }).scene;
  using node = loadNodeBundle("mesh.obj", files).scene;
  using bundler = loadBundlerBundle("mesh.obj", new Map(entries)).scene;
  using web = loadWebBundle("mesh.obj", files).scene;
  return scene.summary().meshes + node.summary().meshes + bundler.summary().meshes + web.summary().meshes;
}
