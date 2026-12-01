import type { ExportConfig, PipelineConfig } from "./types";

export function isGltfExport(format: ExportConfig["format"]): boolean {
  return format === "glb" || format === "gltf";
}

export function isUsdExport(format: ExportConfig["format"]): boolean {
  return format === "usdz" || format === "usda" || format === "usdc";
}

export function exportSpaceError(
  space: PipelineConfig["target_space"],
  format: ExportConfig["format"],
): string | null {
  if (isGltfExport(format) && space !== "preserve" && space !== "gltf") {
    return "glTF and GLB outputs use glTF conventions. Choose Auto or glTF as the Target Space.";
  }
  return null;
}

export function exportDefaults(config: ExportConfig) {
  const web = config.preset === "web";
  const gltf = isGltfExport(config.format);
  let targetSpace: PipelineConfig["target_space"] = "preserve";
  if (web) {
    if (gltf || isUsdExport(config.format)) targetSpace = "gltf";
    else if (config.format === "3mf") targetSpace = "blender";
    else targetSpace = "wgpu";
  }

  return {
    targetSpace,
    maxTextureSize: web ? 2048 : null,
    textureTarget: web && gltf ? "web" : "preserve",
    compression: web && gltf ? "meshopt" : "none",
    ktx2Mipmaps: web,
  } as const;
}
