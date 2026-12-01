import type { ExportConfig, LoadConfig, PipelineConfig } from "../types";

export function generateRustSnippet(
  primaryName: string,
  load: LoadConfig,
  pipe: PipelineConfig,
  exp: ExportConfig,
): string {
  const lines: string[] = [];
  const imports = new Set<string>(["Importer", "ImportLimits", "ImportMode"]);
  if (load.capture_custom_properties) imports.add("CustomPropertiesOptions");

  const hasPipe =
    pipe.target_space !== "preserve" ||
    pipe.triangulate ||
    pipe.generate_normals ||
    pipe.generate_tangents ||
    pipe.limit_bone_weights ||
    pipe.optimize_gpu ||
    pipe.pretransform_vertices ||
    pipe.simplify_ratio < 0.999 ||
    pipe.texture_target !== "preserve";

  if (hasPipe) {
    imports.add("Pipeline");
    imports.add("PostProcessFlags");
  }
  imports.add("Exporter");
  imports.add("ExportMode");
  imports.add("ExportOptions");

  lines.push(`use baozi::{${Array.from(imports).join(", ")}};`);
  if (pipe.simplify_ratio < 0.999) {
    lines.push("use baozi::postprocess::SimplifyMesh;");
  }
  if (pipe.texture_target !== "preserve") {
    lines.push("use baozi::image_codec::TextureTranscoder;");
  }
  if (exp.format === "glb" || exp.format === "gltf") {
    lines.push("use baozi::export::formats::GltfCompression;");
  } else if (exp.format === "usdz" || exp.format === "usda" || exp.format === "usdc") {
    lines.push("use baozi::export::formats::{UsdEncoding, UsdExportOptions};");
  }
  lines.push("");
  lines.push(`let limits = ImportLimits::default()`);
  lines.push(`    .with_max_file_bytes(${load.max_file_mb} * 1024 * 1024)`);
  lines.push(`    .with_max_total_bytes(${load.max_total_mb} * 1024 * 1024);`);
  lines.push("");
  lines.push("let mut report = Importer::default()");
  lines.push(`    .with_mode(ImportMode::${load.strict ? "Strict" : "Lenient"})`);
  lines.push("    .with_limits(limits)");
  if (load.capture_custom_properties) {
    lines.push("    .with_option(CustomPropertiesOptions::CaptureAll)");
  }
  lines.push(`    .read_file(${JSON.stringify(primaryName)})?;`);

  if (hasPipe) {
    lines.push("");
    lines.push("Pipeline::new()");
    if (pipe.target_space !== "preserve") {
      lines.push(`    .for_${pipe.target_space}()`);
    }
    const flags: string[] = [];
    if (pipe.triangulate || pipe.generate_tangents || pipe.optimize_gpu || pipe.simplify_ratio < 0.999) {
      flags.push("PostProcessFlags::TRIANGULATE");
    }
    if (pipe.generate_normals) flags.push("PostProcessFlags::GENERATE_NORMALS");
    if (pipe.generate_tangents) flags.push("PostProcessFlags::GENERATE_TANGENTS");
    if (pipe.limit_bone_weights) flags.push("PostProcessFlags::LIMIT_BONE_WEIGHTS");
    if (pipe.pretransform_vertices) flags.push("PostProcessFlags::PRE_TRANSFORM_VERTICES");
    if (pipe.optimize_gpu) {
      flags.push("PostProcessFlags::OPTIMIZE_VERTEX_CACHE");
      flags.push("PostProcessFlags::OPTIMIZE_OVERDRAW");
      flags.push("PostProcessFlags::OPTIMIZE_VERTEX_FETCH");
    }
    if (flags.length > 0) {
      lines.push(`    .with_flags(${flags.join(" | ")})`);
    }
    if (pipe.simplify_ratio < 0.999) {
      lines.push(
        `    .with_simplify(SimplifyMesh::new(${pipe.simplify_ratio.toFixed(2)}).with_lock_borders(${pipe.lock_borders}).with_preserve_seams(${pipe.preserve_seams}))`,
      );
    }
    if (pipe.texture_target === "png") {
      lines.push("    .with(TextureTranscoder::png().with_native_passthrough(false).into_pass())");
    } else if (pipe.texture_target === "webp") {
      lines.push("    .with(TextureTranscoder::webp().into_pass())");
    } else if (pipe.texture_target === "ktx2_uastc") {
      lines.push(
        `    .with(TextureTranscoder::ktx2_uastc().with_mipmaps(${pipe.ktx2_mipmaps}).into_pass())`,
      );
    }
    lines.push("    .run(&mut report.scene)?;");
  }

  lines.push("");
  const outName = `output.${exp.format}`;
  lines.push("let options = ExportOptions::default()");
  lines.push(`    .with_mode(ExportMode::${exp.strict ? "Strict" : "Lenient"})`);
  if ((exp.format === "glb" || exp.format === "gltf") && exp.gltf_compression !== "none") {
    const comp = exp.gltf_compression === "meshopt" ? "Meshopt" : "Quantized";
    lines.push(`    .with_option(GltfCompression::${comp})`);
  } else if (exp.format === "usdz" || exp.format === "usda" || exp.format === "usdc") {
    const enc = exp.format === "usdz" ? "Usdz" : exp.format === "usdc" ? "Usdc" : "Usda";
    lines.push(`    .with_option(UsdExportOptions::new(UsdEncoding::${enc}))`);
  }
  lines.push(";");
  lines.push(
    `let (assets, export_report) = Exporter::default().export_to_memory_with(${JSON.stringify(outName)}, &report.scene, &options)?;`,
  );

  return lines.join("\n");
}
