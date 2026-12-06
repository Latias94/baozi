import {
  hasErrors, hasWarnings, init, loadBundle, loadBytes, loadFileList,
  type BundleFiles, type Diagnostic, type ExportBytesResult, type ExportResult,
  type FileLike, type InitInput, type LoadFileListOptions, type LoadResult,
  type MeshQualityReport, type ProgressEvent, type SceneFeatureReport, type SceneSpace, type Topology,
} from "@baozi3d/wasm";
import { loadBundle as loadBundlerBundle, loadFileList as loadBundlerFiles } from "@baozi3d/wasm/bundler";
import { init as initNode, loadBundle as loadNodeBundle, loadBytes as loadNode, loadFileList as loadNodeFiles } from "@baozi3d/wasm/node";
import { init as initWeb, loadBundle as loadWebBundle, loadFileList as loadWebFiles } from "@baozi3d/wasm/web";
import initWorker, { initSync, loadBytes as loadWorkerBytes, type WasmModule } from "@baozi3d/wasm/workerd";
import wasmModule from "@baozi3d/wasm/web/baozi_wasm_bg.wasm";
import wasmAlias from "@baozi3d/wasm/wasm";

type Assert<T extends true> = T;
export type CompiledModuleIsInhabited = Assert<[WasmModule] extends [never] ? false : true>;

export function inspectWorker(bytes: Uint8Array): number {
  initWorker(wasmAlias);
  initSync(wasmModule);
  using scene = loadWorkerBytes("mesh.obj", bytes).scene;
  return scene.summary().meshes;
}

export function rejectRawWorkerBytes(bytes: Uint8Array): void {
  // @ts-expect-error Compiled modules and raw bytes are distinct inputs.
  initSync(bytes);
}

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

export function convertBundle(files: BundleFiles, onProgress: (event: ProgressEvent) => void): {
  quality: MeshQualityReport;
  features: SceneFeatureReport;
  result: ExportResult;
  lossOccurred: boolean;
  diagnosticsTruncated: boolean;
} {
  using scene = loadBundle("mesh.obj", files, { onProgress }).scene;
  const result: ExportBytesResult = scene.exportBytes("mesh.glb", {
    compression: "meshopt",
    onProgress(event) {
      const typed: ProgressEvent = event;
      onProgress(typed);
    },
  });
  return {
    quality: scene.quality(), features: scene.inspectFeatures(), result,
    lossOccurred: result.lossOccurred, diagnosticsTruncated: result.diagnosticsTruncated,
  };
}

export async function inspectFileList(
  bytes: ArrayBuffer,
  signal?: { readonly aborted: boolean },
): Promise<boolean> {
  const file: FileLike = { name: "mesh.obj", size: undefined, arrayBuffer: async () => bytes };
  const files: ArrayLike<FileLike> = { 0: file, length: 1 };
  const options: LoadFileListOptions = { primary: "mesh.obj", limits: { maxFiles: 1 }, signal };
  const result: LoadResult = await loadFileList(files, options);
  using scene = result.scene;
  using node = (await loadNodeFiles([file], { primary: undefined })).scene;
  using bundler = (await loadBundlerFiles(new Set([file]))).scene;
  using web = (await loadWebFiles(files)).scene;
  const diagnostics: readonly Diagnostic[] = result.diagnostics;
  return hasWarnings(diagnostics) || hasErrors(diagnostics);
}
