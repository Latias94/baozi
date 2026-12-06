import type { ExportConfig, LoadConfig, PipelineConfig } from "../types.ts";
import { exportDefaults, isGltfExport, isUsdExport } from "../export-settings.ts";

export function generateRustSnippet(
  primaryName: string,
  load: LoadConfig,
  pipe: PipelineConfig,
  exp: ExportConfig,
  formatId?: string,
): string {
  const lines: string[] = [];
  const imports = ["Importer", "ImportLimits", "ImportMode", "Exporter", "ExportMode", "ExportOptions"];
  if (load.capture_custom_properties) imports.push("CustomPropertiesOptions");

  const web = exp.preset === "web";
  const gltf = isGltfExport(exp.format);
  const usd = isUsdExport(exp.format);
  const defaults = exportDefaults(exp);
  const useDefaultSpace = pipe.target_space === "preserve" || (gltf && pipe.target_space === "gltf");
  const targetSpace = useDefaultSpace ? defaults.targetSpace : pipe.target_space;
  const textureTarget = pipe.texture_target === "auto" ? defaults.textureTarget : pipe.texture_target;
  const maxTextureSize = pipe.max_texture_size ?? defaults.maxTextureSize;
  const hasTexturePass = textureTarget !== "preserve" || maxTextureSize !== null;
  const isKtx2 = textureTarget === "ktx2_uastc";
  const simplify = pipe.simplify_ratio < 0.999;

  const flags: string[] = [];
  const triangulate = pipe.triangulate || pipe.generate_tangents || pipe.optimize_gpu || simplify;
  if (!web && triangulate) flags.push("TRIANGULATE");
  if (pipe.generate_normals) flags.push("GENERATE_NORMALS");
  if (pipe.generate_tangents) flags.push("GENERATE_TANGENTS");
  if (pipe.limit_bone_weights) flags.push("LIMIT_BONE_WEIGHTS");
  if (pipe.pretransform_vertices) flags.push("PRE_TRANSFORM_VERTICES");
  if (simplify) flags.push("REMOVE_DEGENERATES");
  if (web) flags.push("REMOVE_REDUNDANT_MATERIALS", "OPTIMIZE_GRAPH", "OPTIMIZE_MESHES");
  if (web || pipe.optimize_gpu) {
    flags.push("OPTIMIZE_VERTEX_CACHE", "OPTIMIZE_OVERDRAW", "OPTIMIZE_VERTEX_FETCH");
  }

  const hasPipe = web || targetSpace !== "preserve" || flags.length > 0 || hasTexturePass;
  if (hasPipe) imports.push("Pipeline");
  if (flags.length > 0) imports.push("PostProcessFlags");
  if (web) imports.push("SceneSpace");

  lines.push(`use baozi::{${imports.join(", ")}};`);
  if (simplify) {
    lines.push("use baozi::postprocess::SimplifyMesh;");
  }
  if (hasTexturePass) {
    lines.push(`use baozi::image_codec::{DecodeLimits, ${isKtx2 ? "Ktx2Supercompression, " : ""}TextureTranscoder};`);
  }
  if (exp.format === "gltf") {
    lines.push("use baozi::export::formats::{GltfBufferLayout, GltfCompression};");
  } else if (gltf) {
    lines.push("use baozi::export::formats::GltfCompression;");
  } else if (usd) {
    lines.push("use baozi::export::formats::{UsdEncoding, UsdExportOptions};");
  }
  lines.push("");
  lines.push("let limits = ImportLimits::default()");
  lines.push("    .with_max_files(512)");
  lines.push(`    .with_max_file_bytes(${load.max_file_mb} * 1024 * 1024)`);
  lines.push(`    .with_max_total_bytes(${load.max_total_mb} * 1024 * 1024)`);
  lines.push(`    .with_max_image_bytes(${load.max_image_mb} * 1024 * 1024)`);
  lines.push("    .with_max_vertices(8_000_000)");
  lines.push("    .with_max_indices(24_000_000);");
  lines.push("");
  const model = formatId === "bzi";
  if (model) lines.push("// First export the built BZI model as model.glb with the default pipeline settings.");
  lines.push(`let ${hasPipe ? "mut " : ""}report = Importer::default()`);
  lines.push(`    .with_mode(ImportMode::${load.strict ? "Strict" : "Lenient"})`);
  lines.push("    .with_limits(limits)");
  if (load.capture_custom_properties) {
    lines.push("    .with_option(CustomPropertiesOptions::CaptureAll)");
  }
  lines.push(`    .read_file(${JSON.stringify(model ? "model.glb" : primaryName)})?;`);

  if (hasTexturePass) {
    const maxDimension = maxTextureSize === null ? "None" : `Some(${maxTextureSize})`;
    const factory = textureTarget === "png" ? "png().with_native_passthrough(false)" : `${textureTarget}()`;
    lines.push("");
    lines.push("let decode_limits = DecodeLimits::default()");
    lines.push("    .with_max_dimension(4096)");
    lines.push("    .with_max_pixel_bytes(64 * 1024 * 1024)");
    lines.push("    .with_max_input_bytes(64 * 1024 * 1024);");
    lines.push("");
    lines.push(`let texture_pass = TextureTranscoder::${factory}`);
    lines.push("    .with_limits(decode_limits)");
    lines.push(`    .with_max_dimension(${maxDimension})`);
    if (isKtx2) {
      const supercompression = pipe.ktx2_supercompression === "zstd" ? "zstd()" : "None";
      lines.push(`    .with_ktx2_supercompression(Ktx2Supercompression::${supercompression})`);
      lines.push(`    .with_mipmaps(${pipe.ktx2_mipmaps ?? defaults.ktx2Mipmaps})`);
    }
    lines.push("    .into_pass()");
    lines.push("    .with_max_output_bytes(64 * 1024 * 1024);");
  }

  if (hasPipe) {
    lines.push("");
    lines.push(web ? "Pipeline::realtime_quality()" : "Pipeline::new()");
    if (web) {
      lines.push(`    .with_target_space(SceneSpace::${targetSpace.toUpperCase()})`);
    } else if (targetSpace !== "preserve") {
      lines.push(`    .for_${targetSpace}()`);
    }
    if (flags.length > 0) {
      lines.push(`    .with_flags(${flags.map((flag) => `PostProcessFlags::${flag}`).join("\n        | ")})`);
    }
    if (simplify) {
      lines.push(
        `    .with_simplify(SimplifyMesh::new(${pipe.simplify_ratio.toFixed(2)}).with_lock_borders(${pipe.lock_borders}).with_preserve_seams(${pipe.preserve_seams}))`,
      );
    }
    if (hasTexturePass) lines.push("    .with(texture_pass)");
    lines.push("    .run(&mut report.scene)?;");
  }

  lines.push("");
  const outName = `output.${exp.format}`;
  lines.push("let options = ExportOptions::default()");
  lines.push(`    .with_mode(ExportMode::${exp.strict ? "Strict" : "Lenient"})`);
  if (exp.format === "gltf") lines.push("    .with_option(GltfBufferLayout::Embedded)");
  if (gltf) {
    const compression = exp.gltf_compression === "auto" ? defaults.compression : exp.gltf_compression;
    const comp = { meshopt: "Meshopt", quantized: "Quantized", none: "None" }[compression];
    lines.push(`    .with_option(GltfCompression::${comp})`);
  } else if (usd) {
    const enc = exp.format === "usdz" ? "Usdz" : exp.format === "usdc" ? "Usdc" : "Usda";
    lines.push(`    .with_option(UsdExportOptions::new(UsdEncoding::${enc}))`);
  }
  lines[lines.length - 1] += ";";
  lines.push(
    `let (assets, export_report) = Exporter::default().export_to_memory_with(${JSON.stringify(outName)}, &report.scene, &options)?;`,
  );

  return lines.join("\n");
}
