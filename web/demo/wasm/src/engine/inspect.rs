use baozi::eval::quality::analyze_scene_quality;
use baozi::postprocess::canonical_geometry_hash;
use baozi::scene::{
    AuthoredTransform, ImageData, MetadataMap, MetadataValue, NodeId, Scene, SceneCapabilities,
    SceneFeature, TopologyKind,
};
use baozi::{AssetObservation, DiagnosticView, ObservedAsset, Severity};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticDto {
    pub severity: &'static str,
    pub code: String,
    pub message: String,
    pub asset: Option<String>,
    pub location: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObservationDto {
    pub path: String,
    pub status: &'static str,
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneCountsDto {
    pub nodes: usize,
    pub meshes: usize,
    pub primitives: usize,
    pub mesh_instances: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub materials: usize,
    pub textures: usize,
    pub images: usize,
    pub skins: usize,
    pub animations: usize,
    pub cameras: usize,
    pub lights: usize,
    pub morph_targets: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoundsDto {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub size: [f32; 3],
}

#[derive(Debug, Clone, Serialize)]
pub struct MetadataEntryDto {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NodeDto {
    pub id: usize,
    pub name: String,
    pub canonical_path: String,
    pub depth: usize,
    pub transform_kind: &'static str,
    pub visible: bool,
    #[serde(rename = "effectiveVisible")]
    pub effective_visible: bool,
    pub mesh_count: usize,
    pub camera_count: usize,
    pub light_count: usize,
    pub metadata: Vec<MetadataEntryDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MaterialDto {
    pub id: usize,
    pub name: String,
    pub shading_model: String,
    pub alpha_mode: String,
    pub double_sided: bool,
    pub base_color: Option<[f32; 4]>,
    pub metallic: Option<f32>,
    pub roughness: Option<f32>,
    pub texture_roles: Vec<String>,
    pub lobes: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImageDto {
    pub id: usize,
    pub name: String,
    pub storage: &'static str,
    pub media_type: Option<String>,
    pub bytes: usize,
    pub dimensions: Option<[u32; 2]>,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnimationDto {
    pub id: usize,
    pub name: String,
    pub duration_seconds: f64,
    pub channels: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct QualityDto {
    pub is_watertight: bool,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub boundary_edges: usize,
    pub non_manifold_edges: usize,
    pub non_manifold_vertices: usize,
    pub inconsistent_winding_edges: usize,
    pub degenerate_triangles: usize,
    pub duplicate_triangles: usize,
    pub surface_area: f64,
    pub signed_volume: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FeatureEntryDto {
    pub feature: String,
    pub entities: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CapabilityProfileAuditDto {
    pub profile: &'static str,
    pub label: &'static str,
    pub compatible: bool,
    pub unsupported: Vec<FeatureEntryDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BudgetDto {
    pub input_bytes: u64,
    pub loaded_files: usize,
    pub missing_files: usize,
    pub failed_files: usize,
    pub total_image_bytes: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_image_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneInspectionDto {
    pub format_id: String,
    pub format_name: String,
    pub primary_name: String,
    pub scene_name: Option<String>,
    pub space: String,
    pub counts: SceneCountsDto,
    pub bounds: Option<BoundsDto>,
    pub geometry_hash: Option<String>,
    pub quality: Option<QualityDto>,
    pub features: Vec<FeatureEntryDto>,
    pub capability_audits: Vec<CapabilityProfileAuditDto>,
    pub nodes: Vec<NodeDto>,
    pub materials: Vec<MaterialDto>,
    pub images: Vec<ImageDto>,
    pub animations: Vec<AnimationDto>,
    pub scene_metadata: Vec<MetadataEntryDto>,
    pub morph_target_names: Vec<String>,
    pub diagnostics: Vec<DiagnosticDto>,
    pub observations: Vec<ObservationDto>,
    pub budget: BudgetDto,
}

pub fn diagnostic_dto(diag: &dyn DiagnosticView) -> DiagnosticDto {
    let severity = match diag.severity() {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Error => "error",
    };
    let (asset, location) = match diag.location() {
        Some(loc) => {
            let asset = loc.path.as_ref().map(|p| p.as_str().to_owned());
            let mut parts = Vec::new();
            if let Some(line) = loc.line {
                parts.push(format!("line {line}"));
            }
            if let Some(col) = loc.column {
                parts.push(format!("col {col}"));
            }
            if let Some(span) = &loc.byte_span {
                parts.push(format!("bytes {}..{}", span.start, span.end));
            }
            let detail = if parts.is_empty() {
                None
            } else {
                Some(parts.join(", "))
            };
            (asset, detail)
        }
        None => (None, None),
    };
    DiagnosticDto {
        severity,
        code: diag.code().to_owned(),
        message: diag.message().to_owned(),
        asset,
        location,
    }
}

pub fn observation_dto(obs: &ObservedAsset) -> ObservationDto {
    let (status, bytes) = match obs.status {
        AssetObservation::Loaded { byte_len, .. } => ("loaded", Some(byte_len)),
        AssetObservation::Missing => ("missing", None),
        AssetObservation::Failed => ("failed", None),
        _ => ("unknown", None),
    };
    ObservationDto {
        path: obs.path.as_str().to_owned(),
        status,
        bytes,
    }
}

pub fn scene_counts(scene: &Scene) -> SceneCountsDto {
    let (mut primitives, mut vertices, mut triangles, mut morph_targets) = (0, 0, 0, 0);
    for mesh in &scene.meshes {
        morph_targets += mesh.morph_targets.len();
        for primitive in &mesh.primitives {
            primitives += 1;
            vertices += primitive.positions.len();
            triangles += match primitive.topology {
                TopologyKind::Triangles
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan => primitive.face_count(),
                TopologyKind::Polygons => primitive
                    .polygon_face_sizes
                    .iter()
                    .flatten()
                    .map(|&corners| (corners as usize).saturating_sub(2))
                    .sum(),
                _ => 0,
            };
        }
    }
    SceneCountsDto {
        nodes: scene.nodes.len(),
        meshes: scene.meshes.len(),
        primitives,
        mesh_instances: scene.mesh_instances.len(),
        vertices,
        triangles,
        materials: scene.materials.len(),
        textures: scene.textures.len(),
        images: scene.images.len(),
        skins: scene.skins.len(),
        animations: scene.animations.len(),
        cameras: scene.cameras.len(),
        lights: scene.lights.len(),
        morph_targets,
    }
}

pub fn total_image_bytes(scene: &Scene) -> usize {
    scene
        .images
        .iter()
        .map(|img| match &img.data {
            ImageData::Encoded { bytes, .. } | ImageData::Pixels { bytes, .. } => bytes.len(),
            ImageData::External { .. } => 0,
            _ => 0,
        })
        .sum()
}

pub fn bevy_0_20_capabilities() -> SceneCapabilities {
    use SceneFeature::*;
    SceneCapabilities::realtime_skinned_pbr().with_all([
        VertexColors,
        MultipleTexcoordSets,
        MorphTargets,
        MorphAnimations,
        CubicSplineAnimations,
        Cameras,
        Lights,
        NodeVisibility,
        Unlit,
        Ior,
        Clearcoat,
        Specular,
        TextureTransforms,
        Metadata,
    ])
}

#[derive(Debug, Clone, Serialize)]
pub struct QualityAndHashDto {
    pub quality: Option<QualityDto>,
    pub geometry_hash: Option<String>,
}

pub fn compute_quality_and_hash(scene: &Scene) -> QualityAndHashDto {
    let geometry_hash = canonical_geometry_hash(scene, 1e-4).ok().map(encode_hex_32);
    let quality = analyze_scene_quality(scene).ok().map(|q| QualityDto {
        is_watertight: q.is_watertight,
        vertex_count: q.vertex_count,
        triangle_count: q.triangle_count,
        boundary_edges: q.boundary_edges,
        non_manifold_edges: q.non_manifold_edges,
        non_manifold_vertices: q.non_manifold_vertices,
        inconsistent_winding_edges: q.inconsistent_winding_edges,
        degenerate_triangles: q.degenerate_triangles,
        duplicate_triangles: q.duplicate_triangles,
        surface_area: q.surface_area,
        signed_volume: q.signed_volume,
    });
    QualityAndHashDto {
        quality,
        geometry_hash,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_inspection(
    scene: &Scene,
    format_id: &str,
    format_name: &str,
    primary_name: &str,
    diagnostics: Vec<DiagnosticDto>,
    observations: Vec<ObservationDto>,
    budget: BudgetDto,
    include_heavy_metrics: bool,
) -> SceneInspectionDto {
    let counts = scene_counts(scene);
    let bounds = scene.compute_bounds().map(|b| BoundsDto {
        min: b.min.to_array(),
        max: b.max.to_array(),
        size: [b.max.x - b.min.x, b.max.y - b.min.y, b.max.z - b.min.z],
    });
    let (geometry_hash, quality) = if include_heavy_metrics {
        let computed = compute_quality_and_hash(scene);
        (computed.geometry_hash, computed.quality)
    } else {
        (None, None)
    };

    let feature_report = scene.inspect_features();
    let features = feature_report
        .iter()
        .map(|(feature, entities)| FeatureEntryDto {
            feature: format!("{feature:?}"),
            entities: entities.iter().map(ToString::to_string).collect(),
        })
        .collect();

    let profiles: [(&'static str, &'static str, SceneCapabilities); 3] = [
        (
            "basic_pbr_static",
            "Basic Static PBR",
            SceneCapabilities::basic_pbr_static(),
        ),
        (
            "realtime_skinned_pbr",
            "Realtime Skinned PBR",
            SceneCapabilities::realtime_skinned_pbr(),
        ),
        (
            "bevy_0_20",
            "Bevy 0.20 Standard PBR",
            bevy_0_20_capabilities(),
        ),
    ];
    let capability_audits = profiles
        .into_iter()
        .map(|(profile, label, caps)| {
            let unsupported: Vec<FeatureEntryDto> = scene
                .check_capabilities(&caps)
                .into_iter()
                .map(|item| FeatureEntryDto {
                    feature: format!("{:?}", item.feature),
                    entities: item.entities.iter().map(ToString::to_string).collect(),
                })
                .collect();
            CapabilityProfileAuditDto {
                profile,
                label,
                compatible: unsupported.is_empty(),
                unsupported,
            }
        })
        .collect();

    let canonical_paths = scene.canonical_node_paths();
    let effective_visibility = scene.compute_effective_visibility();
    let mut nodes = Vec::with_capacity(scene.nodes.len());
    let mut stack: Vec<(NodeId, usize)> = scene.roots.iter().rev().map(|&id| (id, 0)).collect();
    let mut visited = vec![false; scene.nodes.len()];
    while let Some((id, depth)) = stack.pop() {
        let index = id.index();
        if index >= scene.nodes.len() || visited[index] {
            continue;
        }
        visited[index] = true;
        let node = &scene.nodes[index];
        let effective_visible = effective_visibility[index];
        let mut metadata = format_metadata(&node.metadata);
        if !effective_visible {
            metadata.push(MetadataEntryDto {
                key: "Node visibility".into(),
                value: if node.visible {
                    "Hidden by ancestor".into()
                } else {
                    "Hidden".into()
                },
            });
        }
        nodes.push(NodeDto {
            id: index,
            name: node
                .name
                .clone()
                .unwrap_or_else(|| format!("Node #{index}")),
            canonical_path: canonical_paths
                .get(index)
                .cloned()
                .unwrap_or_else(|| format!("/#node-{index}")),
            depth,
            transform_kind: match node.transform {
                AuthoredTransform::Trs { .. } => "TRS",
                AuthoredTransform::Matrix(_) => "Matrix",
                _ => "Other",
            },
            visible: node.visible,
            effective_visible,
            mesh_count: node.mesh_instances.len(),
            camera_count: node.cameras.len(),
            light_count: node.lights.len(),
            metadata,
        });
        for &child in node.children.iter().rev() {
            stack.push((child, depth + 1));
        }
    }

    let materials = scene
        .materials
        .iter()
        .enumerate()
        .map(|(id, mat)| {
            let mut lobes = Vec::new();
            if mat.clearcoat.is_some() {
                lobes.push("Clearcoat");
            }
            if mat.transmission.is_some() {
                lobes.push("Transmission");
            }
            if mat.volume.is_some() {
                lobes.push("Volume");
            }
            if mat.sheen.is_some() {
                lobes.push("Sheen");
            }
            if mat.specular.is_some() {
                lobes.push("Specular");
            }
            if mat.anisotropy.is_some() {
                lobes.push("Anisotropy");
            }
            if mat.iridescence.is_some() {
                lobes.push("Iridescence");
            }
            if mat.toon.is_some() {
                lobes.push("Toon");
            }
            if mat.emissive.iter().any(|&c| c > 0.0) {
                lobes.push("Emissive");
            }
            MaterialDto {
                id,
                name: mat
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("Material #{id}")),
                shading_model: format!("{:?}", mat.shading_model),
                alpha_mode: format!("{:?}", mat.alpha_mode),
                double_sided: mat.double_sided,
                base_color: mat.pbr_metallic_roughness.as_ref().map(|p| p.base_color),
                metallic: mat.pbr_metallic_roughness.as_ref().map(|p| p.metallic),
                roughness: mat.pbr_metallic_roughness.as_ref().map(|p| p.roughness),
                texture_roles: mat
                    .bindings
                    .iter()
                    .map(|b| format!("{:?}", b.role))
                    .collect(),
                lobes,
            }
        })
        .collect();

    let images = scene
        .images
        .iter()
        .enumerate()
        .map(|(id, img)| {
            let (storage, media_type, bytes, dimensions, uri) = match &img.data {
                ImageData::Encoded {
                    bytes,
                    media_type,
                    uri,
                } => (
                    "Encoded",
                    media_type.clone(),
                    bytes.len(),
                    None,
                    uri.clone(),
                ),
                ImageData::Pixels {
                    width,
                    height,
                    bytes,
                    ..
                } => (
                    "RawPixels",
                    None,
                    bytes.len(),
                    Some([*width, *height]),
                    None,
                ),
                ImageData::External { uri, media_type } => (
                    "ExternalRef",
                    media_type.clone(),
                    0,
                    None,
                    Some(uri.clone()),
                ),
                _ => ("Other", None, 0, None, None),
            };
            ImageDto {
                id,
                name: img
                    .name
                    .clone()
                    .or_else(|| uri.clone())
                    .unwrap_or_else(|| format!("Image #{id}")),
                storage,
                media_type,
                bytes,
                dimensions,
                uri,
            }
        })
        .collect();

    let animations = scene
        .animations
        .iter()
        .enumerate()
        .map(|(id, clip)| AnimationDto {
            id,
            name: clip.name.clone().unwrap_or_else(|| format!("Clip #{id}")),
            duration_seconds: clip.duration,
            channels: clip.channels.len(),
        })
        .collect();

    let mut morph_target_names = Vec::new();
    for mesh in &scene.meshes {
        for (idx, target) in mesh.morph_targets.iter().enumerate() {
            morph_target_names.push(
                target
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("Morph #{idx}")),
            );
        }
    }

    SceneInspectionDto {
        format_id: format_id.to_owned(),
        format_name: format_name.to_owned(),
        primary_name: primary_name.to_owned(),
        scene_name: scene.name.clone(),
        space: format_scene_space(scene.space),
        counts,
        bounds,
        geometry_hash,
        quality,
        features,
        capability_audits,
        nodes,
        materials,
        images,
        animations,
        scene_metadata: format_metadata(&scene.metadata),
        morph_target_names,
        diagnostics,
        observations,
        budget,
    }
}

fn format_metadata(map: &MetadataMap) -> Vec<MetadataEntryDto> {
    map.iter()
        .take(64)
        .map(|(k, v)| MetadataEntryDto {
            key: k.clone(),
            value: format_metadata_value(v),
        })
        .collect()
}

fn format_metadata_value(value: &MetadataValue) -> String {
    match value {
        MetadataValue::Null => "null".into(),
        MetadataValue::Bool(b) => b.to_string(),
        MetadataValue::Int(i) => i.to_string(),
        MetadataValue::Uint(u) => u.to_string(),
        MetadataValue::Float(f) => format!("{f:.4}"),
        MetadataValue::String(s) => {
            if s.len() > 96 {
                format!("{}...", &s[..96])
            } else {
                s.clone()
            }
        }
        MetadataValue::Bytes(b) => format!("<{} bytes>", b.len()),
        MetadataValue::Vec2(v) => format!("[{:.3}, {:.3}]", v[0], v[1]),
        MetadataValue::Vec3(v) => format!("[{:.3}, {:.3}, {:.3}]", v[0], v[1], v[2]),
        MetadataValue::Vec4(v) => format!("[{:.3}, {:.3}, {:.3}, {:.3}]", v[0], v[1], v[2], v[3]),
        MetadataValue::Mat4(_) => "<Mat4>".into(),
        MetadataValue::Array(items) => format!("[{} items]", items.len()),
        MetadataValue::Map(entries) => format!("{{{} keys}}", entries.len()),
        _ => "<value>".into(),
    }
}

pub fn encode_hex_32(bytes: [u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn format_scene_space(space: baozi::SceneSpace) -> String {
    let up = space
        .up_axis
        .map_or_else(|| "UnknownUp".to_owned(), |a| format!("{a:?}"));
    let hand = space
        .handedness
        .map_or_else(|| "UnknownHand".to_owned(), |h| format!("{h:?}"));
    let wind = space
        .front_face_winding
        .map_or_else(|| "UnknownWind".to_owned(), |w| format!("{w:?}"));
    let scale = space.unit_scale_to_meters.unwrap_or(1.0);
    format!("{up} / {hand} / {wind} / {scale} m")
}
