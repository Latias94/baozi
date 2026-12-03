import {
  hasErrors, hasWarnings, init, loadBundle, loadBytes, loadFileList,
  type BundleFiles, type Diagnostic, type FileLike, type InitInput, type LoadFileListOptions,
  type LoadResult, type SceneSpace, type Topology,
} from "@baozi3d/wasm";
import { loadBundle as loadBundlerBundle, loadFileList as loadBundlerFiles } from "@baozi3d/wasm/bundler";
import { init as initNode, loadBundle as loadNodeBundle, loadBytes as loadNode, loadFileList as loadNodeFiles } from "@baozi3d/wasm/node";
import { init as initWeb, loadBundle as loadWebBundle, loadFileList as loadWebFiles } from "@baozi3d/wasm/web";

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

export async function inspectFileList(bytes: ArrayBuffer): Promise<boolean> {
  const file: FileLike = { name: "mesh.obj", size: undefined, arrayBuffer: async () => bytes };
  const files: ArrayLike<FileLike> = { 0: file, length: 1 };
  const options: LoadFileListOptions = { primary: "mesh.obj", limits: { maxFiles: 1 } };
  const result: LoadResult = await loadFileList(files, options);
  using scene = result.scene;
  using node = (await loadNodeFiles([file], { primary: undefined })).scene;
  using bundler = (await loadBundlerFiles(new Set([file]))).scene;
  using web = (await loadWebFiles(files)).scene;
  const diagnostics: readonly Diagnostic[] = result.diagnostics;
  return hasWarnings(diagnostics) || hasErrors(diagnostics);
}
