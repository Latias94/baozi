export interface DiagnosticDto {
  severity: "info" | "warning" | "error";
  code: string;
  message: string;
  asset: string | null;
  location: string | null;
}

export interface ObservationDto {
  path: string;
  status: "loaded" | "missing" | "failed" | "unknown";
  bytes: number | null;
}

export interface SceneCountsDto {
  nodes: number;
  meshes: number;
  primitives: number;
  mesh_instances: number;
  vertices: number;
  triangles: number;
  materials: number;
  textures: number;
  images: number;
  skins: number;
  animations: number;
  cameras: number;
  lights: number;
  morph_targets: number;
}

export interface BoundsDto {
  min: [number, number, number];
  max: [number, number, number];
  size: [number, number, number];
}

export interface MetadataEntryDto {
  key: string;
  value: string;
}

export interface NodeDto {
  id: number;
  name: string;
  canonical_path: string;
  depth: number;
  transform_kind: string;
  visible: boolean;
  effectiveVisible: boolean;
  mesh_count: number;
  camera_count: number;
  light_count: number;
  metadata: MetadataEntryDto[];
}

export interface MaterialDto {
  id: number;
  name: string;
  shading_model: string;
  alpha_mode: string;
  double_sided: boolean;
  base_color: [number, number, number, number] | null;
  metallic: number | null;
  roughness: number | null;
  texture_roles: string[];
  lobes: string[];
}

export interface ImageDto {
  id: number;
  name: string;
  storage: string;
  media_type: string | null;
  bytes: number;
  dimensions: [number, number] | null;
  uri: string | null;
}

export interface AnimationDto {
  id: number;
  name: string;
  duration_seconds: number;
  channels: number;
}

export interface QualityDto {
  is_watertight: boolean;
  vertex_count: number;
  triangle_count: number;
  boundary_edges: number;
  non_manifold_edges: number;
  non_manifold_vertices: number;
  inconsistent_winding_edges: number;
  degenerate_triangles: number;
  duplicate_triangles: number;
  surface_area: number;
  signed_volume: number;
}

export interface FeatureEntryDto {
  feature: string;
  entities: string[];
}

export interface CapabilityProfileAuditDto {
  profile: string;
  label: string;
  compatible: boolean;
  unsupported: FeatureEntryDto[];
}

export interface BudgetDto {
  input_bytes: number;
  loaded_files: number;
  missing_files: number;
  failed_files: number;
  total_image_bytes: number;
  max_file_bytes: number;
  max_total_bytes: number;
  max_image_bytes: number;
}

export interface SceneInspectionDto {
  format_id: string;
  format_name: string;
  primary_name: string;
  scene_name: string | null;
  space: string;
  counts: SceneCountsDto;
  bounds: BoundsDto | null;
  geometry_hash: string | null;
  quality: QualityDto | null;
  features: FeatureEntryDto[];
  capability_audits: CapabilityProfileAuditDto[];
  nodes: NodeDto[];
  materials: MaterialDto[];
  images: ImageDto[];
  animations: AnimationDto[];
  scene_metadata: MetadataEntryDto[];
  morph_target_names: string[];
  diagnostics: DiagnosticDto[];
  observations: ObservationDto[];
  budget: BudgetDto;
}

export interface MeshletStatsDto {
  meshlet_count: number;
  total_triangles: number;
  total_vertices: number;
  avg_triangles_per_meshlet: number;
  avg_vertices_per_meshlet: number;
  max_vertices: number;
  max_triangles: number;
}

export interface PipelineSummaryDto {
  before_triangles: number;
  after_triangles: number;
  before_vertices: number;
  after_vertices: number;
  before_image_bytes: number;
  after_image_bytes: number;
  diagnostics: DiagnosticDto[];
}

export interface ExportResultMetaDto {
  filename: string;
  mime_type: string;
  byte_len: number;
  sidecar_count: number;
  packaged_as_zip: boolean;
  format_id: string;
  diagnostics: DiagnosticDto[];
  pipeline: PipelineSummaryDto;
}

export interface DiffEntryDto {
  path: string;
  left: string;
  right: string;
}

export interface SceneDiffDto {
  left_name: string;
  right_name: string;
  identical_geometry_hash: boolean;
  left_hash: string | null;
  right_hash: string | null;
  difference_count: number;
  differences: DiffEntryDto[];
  added_features: string[];
  removed_features: string[];
}

export interface LoadConfig {
  strict: boolean;
  capture_custom_properties: boolean;
  max_file_mb: number;
  max_total_mb: number;
  max_image_mb: number;
}

export interface PipelineConfig {
  target_space: "preserve" | "gltf" | "wgpu" | "vulkan" | "opengl" | "directx" | "unity" | "unreal" | "blender";
  triangulate: boolean;
  generate_normals: boolean;
  generate_tangents: boolean;
  limit_bone_weights: boolean;
  optimize_gpu: boolean;
  pretransform_vertices: boolean;
  simplify_ratio: number;
  lock_borders: boolean;
  preserve_seams: boolean;
  max_texture_size: number | null;
  texture_target: "auto" | "preserve" | "png" | "jpeg" | "webp" | "web" | "ktx2_uastc";
  ktx2_supercompression: "zstd" | "none";
  ktx2_mipmaps: boolean | null;
}

export interface ExportConfig {
  format: "glb" | "gltf" | "usdz" | "usda" | "usdc" | "obj" | "stl" | "ply" | "3mf";
  preset: "none" | "web";
  gltf_compression: "auto" | "none" | "quantized" | "meshopt";
  strict: boolean;
}

export type LightingPreset = "dramatic" | "studio" | "warm" | "bright";

export interface CuratedSample {
  id: string;
  label: string;
  file: string;
  tag: string;
  summary: string;
  credit?: string;
  license?: string;
  lighting?: LightingPreset;
  defaultStrict?: boolean;
}

export const FALLBACK_SAMPLES: CuratedSample[] = [
  {
    id: "baozi-steamer",
    label: "Baozi Steamer Mascot (GLB / Morph + Anim)",
    file: "baozi-steamer.glb",
    tag: "MORPH",
    summary: "Pleated Baozi in a bamboo steamer with PNG textures, orbit animation, and SteamPuff morph target.",
    credit: "Baozi Project",
    license: "MIT OR Apache-2.0",
    lighting: "warm",
  },
  {
    id: "precision-gear",
    label: "16T Spur Gear (3MF / Watertight CAD)",
    file: "precision-gear.3mf",
    tag: "3MF",
    summary: "Manifold watertight mechanical spur gear showcasing CAD quality inspection and exact f64 volume.",
    credit: "Baozi Project",
    license: "MIT OR Apache-2.0",
    lighting: "bright",
  },
  {
    id: "diagnostic-stress",
    label: "Canopy Stress Test (OBJ / Strict vs Lenient)",
    file: "diagnostic-stress.obj",
    tag: "DIAG",
    summary: "Intentional missing MTL, open shell boundary, and degenerate/duplicate faces to test Strict vs Lenient.",
    credit: "Baozi Project",
    license: "MIT OR Apache-2.0",
    lighting: "studio",
    defaultStrict: false,
  },
  {
    id: "motion",
    label: "Hips and Wrist (BVH / Motion-Only Rig)",
    file: "motion.bvh",
    tag: "BVH",
    summary: "Inspect the Hips and Wrist joint hierarchy and three frames of skeletal animation.",
    credit: "Baozi Project",
    license: "MIT OR Apache-2.0",
    lighting: "studio",
  },
  {
    id: "hinge",
    label: "Two-Link Hinge (URDF / Robot)",
    file: "hinge.urdf",
    tag: "URDF",
    summary: "A box base and cylinder arm joined by a revolute hinge, with joint limits and arm inertia.",
    credit: "Baozi Project",
    license: "MIT OR Apache-2.0",
    lighting: "studio",
  },
  {
    id: "arm",
    label: "Capsule Arm (MJCF / MuJoCo)",
    file: "arm.mjcf",
    tag: "MJCF",
    summary: "A hinged capsule arm above a ground plane, with a side camera and directional light.",
    credit: "Baozi Project",
    license: "MIT OR Apache-2.0",
    lighting: "studio",
  },
];

export type ShadingMode = "pbr" | "wireframe" | "normals" | "uv" | "meshlets";
export type InspectorTab = "overview" | "scene" | "quality" | "audit" | "pipeline" | "diff" | "model";

export interface InputFileEntry {
  name: string;
  bytes: Uint8Array;
}
