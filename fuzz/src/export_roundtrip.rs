//! Round-trip bounded imported scenes and their sidecars through the built-in writers.

mod bounded;

use std::sync::OnceLock;

use baozi::{
    AssetPath, ExportError, ExportErrorKind, ExportMode, ExportOptions, ExportReport,
    ExportedAssets, Exporter, ImportError, ImportErrorKind, ImportLimits, ImportMode, ImportReport,
    Importer, MemoryAssetIo, Scene,
    export::formats::{GltfBufferLayout, GltfCompression, PlyEncoding, StlEncoding},
    formats::gltf::GltfStrictPreset,
    scene::{AnimationTarget, TopologyKind},
};

use crate::support::{
    PARSER_LIMITS, assert_scene_reads, read_3mf, read_collada, read_fbx, read_gltf, read_obj,
    read_ply, read_stl, read_usd,
};

use bounded::{BoundedSink, limit_exceeded};

const READBACK_LIMITS: ImportLimits = ImportLimits::new()
    .with_max_file_bytes(1024 * 1024)
    .with_max_total_bytes(2 * 1024 * 1024)
    .with_max_image_bytes(1024 * 1024)
    .with_max_vertices(4 * PARSER_LIMITS.max_vertices)
    .with_max_indices(4 * PARSER_LIMITS.max_indices)
    .with_max_meshes(4 * PARSER_LIMITS.max_meshes)
    .with_max_nodes(4 * PARSER_LIMITS.max_nodes)
    .with_max_depth(PARSER_LIMITS.max_depth + 4)
    .with_max_files(64)
    .with_max_asset_observation_bytes(128 * 1024)
    .with_max_custom_properties(PARSER_LIMITS.max_custom_properties)
    .with_max_custom_property_bytes(PARSER_LIMITS.max_custom_property_bytes)
    .with_max_diagnostics(PARSER_LIMITS.max_diagnostics);

pub fn run(data: &[u8]) -> bool {
    roundtrip(data).is_some()
}

fn roundtrip(data: &[u8]) -> Option<(ExportReport, ImportReport)> {
    let input = Input::decode(data)?;
    let report = input.read_source().ok()?;
    assert_scene_reads(&report.scene);
    if !within_export_budget(&report.scene, input.writer) {
        return None;
    }

    let (assets, export) = match input.write(&report.scene) {
        Ok(output) => output,
        Err(error) => match error.kind() {
            ExportErrorKind::UnsupportedFeature { .. } | ExportErrorKind::InvalidData(_) => {
                return None;
            }
            kind if limit_exceeded(kind) => return None,
            _ => panic!(
                "unexpected export error for {}: {error}",
                input.writer.name()
            ),
        },
    };
    assert_eq!(assets.primary_name, input.writer.name());
    assert_eq!(export.format.id, input.writer.format());
    assert!(input.export_mode() != ExportMode::Strict || export.diagnostics.is_empty());
    assert!(
        export
            .written_sidecars
            .iter()
            .map(String::as_str)
            .eq(assets.sidecars.iter().map(|(name, _)| name.as_str()))
    );

    let (path, io) = readback_assets(assets)?;
    static READBACK: OnceLock<Importer> = OnceLock::new();
    let reader = READBACK.get_or_init(|| {
        Importer::default()
            .with_limits(READBACK_LIMITS)
            .with_mode(ImportMode::Strict)
    });
    let readback = match reader.read_asset(&io, &path) {
        Err(error)
            if matches!(input.writer, Writer::Stl(_))
                && input.export_mode() == ExportMode::Lenient
                && export
                    .diagnostics
                    .iter()
                    .any(|warning| warning.code == "stl.empty")
                && matches!(error.kind(), ImportErrorKind::InvalidData { message, .. }
                    if message == "STL contains no facets") =>
        {
            let options = reader.options().clone().with_mode(ImportMode::Lenient);
            let empty = reader
                .read_asset_with(&io, &path, &options)
                .expect("Lenient STL reader should accept a complete empty solid");
            assert!(empty.scene.meshes.is_empty());
            assert!(
                empty
                    .diagnostics
                    .iter()
                    .any(|warning| warning.code == "stl-empty-solid")
            );
            empty
        }
        Err(error) if matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }) => {
            return None;
        }
        Err(error) => panic!("could not read exported {path}: {error}"),
        Ok(report) => report,
    };
    assert_eq!(readback.format.id, export.format.id);
    assert_eq!(readback.loaded_assets().next(), Some(&path));
    assert_scene_reads(&readback.scene);
    if export.format.id == "gltf" {
        let options = reader
            .options()
            .clone()
            .with_option(GltfStrictPreset::Exact);
        let exact = match reader.read_asset_with(&io, &path, &options) {
            Ok(report) => report,
            Err(error) if matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }) => {
                return None;
            }
            Err(error) => panic!("could not read exported {path} with Exact: {error}"),
        };
        assert_eq!(exact.format.id, export.format.id);
        assert_eq!(exact.loaded_assets().next(), Some(&path));
        assert_scene_reads(&exact.scene);
    }
    Some((export, readback))
}

#[derive(Clone, Copy, Default)]
struct ExportWork {
    primitives: usize,
    vertices: usize,
    corners: usize,
    triangles: usize,
}

impl ExportWork {
    fn add(&mut self, rhs: Self) {
        self.primitives = self.primitives.saturating_add(rhs.primitives);
        self.vertices = self.vertices.saturating_add(rhs.vertices);
        self.corners = self.corners.saturating_add(rhs.corners);
        self.triangles = self.triangles.saturating_add(rhs.triangles);
    }

    fn admit(&mut self, additional: Self) -> bool {
        const MAX_TRIANGLES: usize = 8_192;
        self.add(additional);
        self.primitives <= MAX_TRIANGLES
            && self.vertices <= 16_384
            && self.corners <= 3 * MAX_TRIANGLES
            && self.triangles <= MAX_TRIANGLES
    }
}

fn within_export_budget(scene: &Scene, writer: Writer) -> bool {
    if writer.is_usd() && !within_usd_deform_budget(scene) {
        return false;
    }
    let mut per_mesh = scene.meshes.iter().map(|mesh| {
        let mut work = ExportWork::default();
        for primitive in &mesh.primitives {
            let corners = primitive.corner_count();
            let triangles = match primitive.topology {
                TopologyKind::Triangles
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan => primitive.face_count(),
                TopologyKind::Polygons => {
                    corners.saturating_sub(primitive.face_count().saturating_mul(2))
                }
                _ => 0,
            };
            work.add(ExportWork {
                primitives: 1,
                vertices: primitive.positions.len(),
                corners,
                triangles,
            });
        }
        work
    });
    let mut total = ExportWork::default();
    if writer.is_usd() || matches!(writer, Writer::Stl(_) | Writer::Obj | Writer::Ply(_)) {
        let work: Vec<_> = per_mesh.collect();
        let name_copies = match writer {
            Writer::Obj => 1,
            Writer::Stl(StlEncoding::Ascii) => 2,
            _ if writer.is_usd() => 2,
            _ => 0,
        };
        let name_limit = READBACK_LIMITS.max_file_bytes as usize;
        let mut name_bytes = if writer.is_usd() {
            scene
                .nodes
                .iter()
                .flat_map(|node| node.name.as_ref())
                .chain(scene.name.as_ref())
                .fold(0usize, |sum, name| sum.saturating_add(name.len()))
                .saturating_mul(name_copies)
        } else {
            0
        };
        let worlds = scene.compute_world_transforms();
        scene.placements_with_unplaced(&worlds).all(|placement| {
            if name_copies != 0 {
                let mesh_name = scene[placement.mesh].name.as_deref();
                let name = if writer.is_usd() {
                    mesh_name
                } else {
                    placement
                        .node
                        .and_then(|node| scene[node].name.as_deref())
                        .filter(|name| !name.is_empty())
                        .or(mesh_name)
                };
                name_bytes =
                    name_bytes.saturating_add(name.map_or(0, str::len).saturating_mul(name_copies));
            }
            name_bytes <= name_limit && total.admit(work[placement.mesh.index()])
        })
    } else {
        per_mesh.all(|work| total.admit(work))
    }
}

fn within_usd_deform_budget(scene: &Scene) -> bool {
    const MAX_CELLS: usize = 128 * 1024;
    let (mut node_samples, mut morph_samples) = (0_usize, 0_usize);
    if let Some(clip) = scene.animations.first() {
        for channel in &clip.channels {
            let count = channel.timestamps.len();
            match channel.target {
                AnimationTarget::NodeTranslation(_)
                | AnimationTarget::NodeScale(_)
                | AnimationTarget::NodeRotation(_) => {
                    node_samples = node_samples.saturating_add(count);
                }
                AnimationTarget::MeshInstanceMorphWeights(_)
                | AnimationTarget::SparseMorphWeight { .. } => {
                    morph_samples = morph_samples.saturating_add(count);
                }
                _ => {}
            }
        }
    }
    let mut cells = 0_usize;
    for instance in &scene.mesh_instances {
        let placements = instance.instance_transforms.as_ref().map_or(1, Vec::len);
        let mesh = &scene[instance.mesh];
        let points = mesh
            .primitives
            .iter()
            .map(|part| part.positions.len())
            .sum::<usize>();
        let shapes = mesh.morph_targets.len();
        let morphs = shapes.saturating_mul(points.saturating_add(morph_samples));
        let skin = if instance.skin.is_some() && instance.instance_transforms.is_none() {
            let width = mesh
                .primitives
                .iter()
                .filter_map(|part| part.influences.as_ref())
                .flat_map(|rows| rows.offsets.windows(2).map(|pair| pair[1] - pair[0]))
                .max()
                .unwrap_or_default() as usize;
            points
                .saturating_mul(width)
                .saturating_add(scene.nodes.len().saturating_mul(node_samples))
        } else {
            0
        };
        cells = cells.saturating_add(placements.saturating_mul(morphs.saturating_add(skin)));
        if cells > MAX_CELLS {
            return false;
        }
    }
    true
}

fn readback_assets(assets: ExportedAssets) -> Option<(AssetPath, MemoryAssetIo)> {
    if assets.sidecars.len() >= READBACK_LIMITS.max_files {
        return None;
    }
    let mut total = 0;
    for bytes in
        std::iter::once(&assets.primary).chain(assets.sidecars.iter().map(|(_, bytes)| bytes))
    {
        let size = bytes.len() as u64;
        total += size;
        if size > READBACK_LIMITS.max_file_bytes || total > READBACK_LIMITS.max_total_bytes {
            return None;
        }
    }

    let path = AssetPath::new(&assets.primary_name).expect("valid round-trip primary name");
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), assets.primary);
    for (name, bytes) in assets.sidecars {
        assert!(!name.contains(['/', '\\', ':']));
        let sidecar = AssetPath::new(&name).expect("valid exported sidecar name");
        assert!(
            io.get(&sidecar).is_none(),
            "duplicate output asset {sidecar}"
        );
        io.insert(sidecar, bytes);
    }
    Some((path, io))
}

struct Input<'a> {
    control: u8,
    writer: Writer,
    source: &'a [u8],
}

impl<'a> Input<'a> {
    fn decode(data: &'a [u8]) -> Option<Self> {
        if let Some(frame) = data.strip_prefix(b"\xffBZ") {
            let (&[control, writer], source) = frame.split_first_chunk::<2>()?;
            return Some(Self {
                control,
                writer: Writer::decode(writer),
                source,
            });
        }
        let (&control, source) = data.split_first()?;
        let writer = match (control >> 6, control & 8) {
            (3, _) => Writer::ThreeMf,
            (_, 0) => Writer::Glb,
            _ => Writer::Gltf(GltfBufferLayout::Embedded),
        };
        Some(Self {
            control,
            writer,
            source,
        })
    }

    fn read_source(&self) -> Result<ImportReport, ImportError> {
        let mode = if self.control & 0x10 == 0 {
            ImportMode::Lenient
        } else {
            ImportMode::Strict
        };
        match self.control & 7 {
            0 => read_gltf(self.source, mode),
            1 => read_obj(self.source, mode),
            2 => read_ply(self.source, mode),
            3 => read_stl(self.source, mode),
            4 => read_3mf(self.source, mode),
            5 => read_fbx(self.source, mode),
            6 => read_collada(self.source, mode),
            _ => read_usd(self.source, mode),
        }
    }

    fn export_mode(&self) -> ExportMode {
        if self.control & 0x20 == 0 {
            ExportMode::Lenient
        } else {
            ExportMode::Strict
        }
    }

    fn export_options(&self) -> ExportOptions {
        let compression = [
            GltfCompression::None,
            GltfCompression::Quantized,
            GltfCompression::Meshopt,
            GltfCompression::None,
        ][usize::from(self.control >> 6)];
        let options = ExportOptions::new().with_mode(self.export_mode());
        match self.writer {
            Writer::Glb => options.with_option(compression),
            Writer::Gltf(buffer) => options.with_option(buffer).with_option(compression),
            Writer::Ply(encoding) => options.with_option(encoding),
            Writer::Stl(encoding) => options.with_option(encoding),
            Writer::Obj | Writer::ThreeMf | Writer::Usda | Writer::Usdc | Writer::Usdz => options,
        }
    }

    fn write(&self, scene: &Scene) -> Result<(ExportedAssets, ExportReport), ExportError> {
        static EXPORTER: OnceLock<Exporter> = OnceLock::new();
        let name = self.writer.name();
        let sink = BoundedSink::new(
            READBACK_LIMITS.max_file_bytes as usize,
            READBACK_LIMITS.max_total_bytes as usize,
        );
        let report = EXPORTER
            .get_or_init(Exporter::default)
            .export_to_sink_with(name, scene, &sink, &self.export_options())?;
        Ok((sink.into_assets(name), report))
    }
}

#[derive(Clone, Copy)]
enum Writer {
    Glb,
    Gltf(GltfBufferLayout),
    Obj,
    Ply(PlyEncoding),
    Stl(StlEncoding),
    ThreeMf,
    Usda,
    Usdc,
    Usdz,
}

impl Writer {
    fn decode(control: u8) -> Self {
        match control {
            0x10 => return Self::Usda,
            0x11 => return Self::Usdc,
            0x12 => return Self::Usdz,
            _ => {}
        }
        let ascii = control & 8 != 0;
        match control & 7 {
            0 => Self::Glb,
            1 => Self::Gltf(GltfBufferLayout::Embedded),
            2 => Self::Gltf(GltfBufferLayout::Separate),
            3 => Self::Obj,
            4 => Self::Ply(if ascii {
                PlyEncoding::Ascii
            } else {
                PlyEncoding::BinaryLittleEndian
            }),
            5 => Self::Stl(if ascii {
                StlEncoding::Ascii
            } else {
                StlEncoding::Binary
            }),
            _ => Self::ThreeMf,
        }
    }

    fn is_usd(self) -> bool {
        matches!(self, Self::Usda | Self::Usdc | Self::Usdz)
    }

    fn format(self) -> &'static str {
        match self {
            Self::Glb | Self::Gltf(_) => "gltf",
            Self::Obj => "obj",
            Self::Ply(_) => "ply",
            Self::Stl(_) => "stl",
            Self::ThreeMf => "3mf",
            Self::Usda | Self::Usdc | Self::Usdz => "usd",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Glb => "roundtrip.glb",
            Self::Gltf(_) => "roundtrip.gltf",
            Self::Obj => "roundtrip.obj",
            Self::Ply(_) => "roundtrip.ply",
            Self::Stl(_) => "roundtrip.stl",
            Self::ThreeMf => "roundtrip.3mf",
            Self::Usda => "roundtrip.usda",
            Self::Usdc => "roundtrip.usdc",
            Self::Usdz => "roundtrip.usdz",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_sanitized_names_are_bounded_before_export() {
        use baozi::scene::{AuthoredTransform, LogicalMesh, Node, Primitive};

        let case = Input {
            control: 0,
            writer: Writer::Stl(StlEncoding::Ascii),
            source: &[],
        };
        let mut scene = Scene::default();
        let part = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
        );
        let mut mesh = LogicalMesh::new(vec![part]);
        mesh.name = Some(format!("é\n{}", "x".repeat(16 * 1024)));
        let mesh = scene.add_mesh(mesh);
        let node = scene.add_root_node(Node::new());
        let instance = scene.add_mesh_instance(node, mesh).unwrap();
        scene[instance].instance_transforms = Some(vec![AuthoredTransform::default(); 100]);
        assert!(!within_export_budget(&scene, case.writer));
        assert!(!within_export_budget(&scene, Writer::Obj));
        assert!(!within_export_budget(&scene, Writer::Usdz));
        assert!(within_export_budget(
            &scene,
            Writer::Stl(StlEncoding::Binary)
        ));
        scene[mesh].name = Some("é\ntriangle".into());
        assert!(within_export_budget(&scene, case.writer));
        let (assets, _) = case.write(&scene).unwrap();
        let output = std::str::from_utf8(&assets.primary).unwrap();
        assert_eq!(
            output
                .lines()
                .filter(|&line| line == "solid __triangle")
                .count(),
            100
        );
        assert_eq!(
            output
                .lines()
                .filter(|&line| line == "endsolid __triangle")
                .count(),
            100
        );
    }

    #[test]
    fn instanced_triangle_strip_is_bounded_before_flattening() {
        fn input(placements: usize) -> Vec<u8> {
            let document = format!(
                r#"{{
                "asset":{{"version":"2.0"}},
                "extensionsUsed":["EXT_mesh_gpu_instancing"],
                "accessors":[
                    {{"componentType":5126,"count":130,"type":"VEC3","min":[0,0,0],"max":[0,0,0]}},
                    {{"componentType":5126,"count":{placements},"type":"VEC3"}}
                ],
                "meshes":[{{"primitives":[{{"mode":5,"attributes":{{"POSITION":0}}}}]}}],
                "nodes":[{{"mesh":0,"extensions":{{"EXT_mesh_gpu_instancing":{{"attributes":{{"TRANSLATION":1}}}}}}}}],
                "scenes":[{{"nodes":[0]}}],"scene":0
            }}"#
            );
            let mut framed = b"\xffBZ\x00\x04".to_vec();
            framed.extend_from_slice(document.as_bytes());
            framed
        }

        let permitted = input(64);
        let case = Input::decode(&permitted).unwrap();
        let scene = case.read_source().unwrap().scene;
        assert_eq!(scene.meshes[0].primitives[0].face_count(), 128);
        assert!(within_export_budget(&scene, case.writer));

        let amplified = input(65);
        let case = Input::decode(&amplified).unwrap();
        let scene = case.read_source().unwrap().scene;
        assert_eq!(
            scene.mesh_instances[0]
                .instance_transforms
                .as_ref()
                .unwrap()
                .len(),
            65
        );
        assert!(!within_export_budget(&scene, case.writer));
        assert!(within_export_budget(&scene, Writer::Glb));
        assert!(roundtrip(&amplified).is_none());
    }

    #[test]
    fn compact_roundtrip_seeds_reach_strict_readback() {
        for seed in [
            include_bytes!("../corpus/export_roundtrip/skinned_glb.bin").as_slice(),
            include_bytes!("../corpus/export_roundtrip/triangle_obj.bin").as_slice(),
            include_bytes!("../corpus/export_roundtrip/material_variants.bin").as_slice(),
            include_bytes!("../corpus/export_roundtrip/vrm_avatar.bin").as_slice(),
            include_bytes!("../corpus/export_roundtrip/binary_fbx.bin").as_slice(),
            include_bytes!("../corpus/export_roundtrip/triangle_collada.bin").as_slice(),
            include_bytes!("../corpus/export_roundtrip/assembly_threemf.bin").as_slice(),
            include_bytes!("../corpus/export_roundtrip/animated_usdz.bin").as_slice(),
        ] {
            assert!(run(seed));
        }
        for seed in [
            include_bytes!("../corpus/gltf_import/instancing.gltf").as_slice(),
            include_bytes!("../corpus/gltf_import/material_variants.gltf").as_slice(),
            include_bytes!("../corpus/gltf_import/vrm_avatar.gltf").as_slice(),
            include_bytes!("../corpus/gltf_import/meshopt_indices_filters.gltf").as_slice(),
        ] {
            let mut input = vec![0x30];
            input.extend_from_slice(seed);
            assert!(run(&input));
        }
    }

    #[test]
    fn writer_seeds_reach_strict_readback_in_both_export_modes() {
        use crate::support::{assert_loaded_assets, only_primitive};

        for (seed, control_offset, format, paths) in [
            (
                include_bytes!("../corpus/export_roundtrip/gltf_separate_triangle.bin").as_slice(),
                3,
                "gltf",
                &["roundtrip.gltf", "roundtrip.bin"][..],
            ),
            (
                include_bytes!("../corpus/export_roundtrip/obj_mtl_triangle.bin").as_slice(),
                3,
                "obj",
                &["roundtrip.obj", "roundtrip.mtl"][..],
            ),
            (
                include_bytes!("../corpus/export_roundtrip/ply_triangle.bin").as_slice(),
                3,
                "ply",
                &["roundtrip.ply"][..],
            ),
            (
                include_bytes!("../corpus/export_roundtrip/stl_triangle.bin").as_slice(),
                3,
                "stl",
                &["roundtrip.stl"][..],
            ),
            (
                include_bytes!("../corpus/export_roundtrip/assembly_threemf.bin").as_slice(),
                0,
                "3mf",
                &["roundtrip.3mf"][..],
            ),
        ] {
            let mut data = seed.to_vec();
            for export_bit in [0, 0x20] {
                data[control_offset] = (seed[control_offset] & !0x20) | export_bit;
                let has_encoding_bit = matches!(format, "ply" | "stl");
                let encoding_bits: &[u8] = if has_encoding_bit { &[0, 8] } else { &[0] };
                for &encoding_bit in encoding_bits {
                    if has_encoding_bit {
                        data[4] = seed[4] | encoding_bit;
                    }
                    let (export, readback) = roundtrip(&data).unwrap_or_else(|| {
                        panic!("{format} seed rejected for export bit {export_bit:#04x}")
                    });
                    assert_eq!(export.format.id, format);
                    assert!(export.diagnostics.is_empty());
                    assert_eq!(export.written_sidecars, &paths[1..]);
                    assert_loaded_assets(&readback, paths);
                    assert!(readback.diagnostics.is_empty());
                    if format == "3mf" {
                        assert_eq!(readback.scene.meshes.len(), 1);
                        assert_eq!(readback.scene.mesh_instances.len(), 2);
                        continue;
                    }
                    let primitive = only_primitive(&readback.scene);
                    assert_eq!(primitive.face_count(), 1);
                    assert_eq!(primitive.positions.len(), 3);
                    assert_eq!(
                        [0, 1, 2].map(|corner| primitive
                            .positions
                            .get_f64(primitive.vertex_index(corner))),
                        [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                    );
                    if format == "obj" {
                        let material = &readback.scene[primitive.material.unwrap()];
                        assert_eq!(material.name.as_deref(), Some("brick"));
                        assert_eq!(material.legacy.unwrap().diffuse, [0.75, 0.25, 0.125]);
                    }
                }
            }
        }
    }

    #[test]
    fn openusd_writers_roundtrip_a_triangle_in_both_export_modes() {
        let source = &include_bytes!("../corpus/export_roundtrip/gltf_separate_triangle.bin")[5..];
        for (selector, name) in [
            (0x10, "roundtrip.usda"),
            (0x11, "roundtrip.usdc"),
            (0x12, "roundtrip.usdz"),
        ] {
            for mode in [0x10, 0x30] {
                let mut input = vec![0xff, b'B', b'Z', mode, selector];
                input.extend_from_slice(source);
                let (export, readback) =
                    roundtrip(&input).unwrap_or_else(|| panic!("{name} rejected mode {mode:#04x}"));
                assert!(export.diagnostics.is_empty());
                crate::support::assert_loaded_assets(&readback, &[name]);
                let geometry = crate::support::only_primitive(&readback.scene);
                assert_eq!(geometry.face_count(), 1);
                assert_eq!(geometry.positions.len(), 3);
            }
        }
    }

    #[test]
    fn openusd_morph_expansion_is_bounded_before_writing() {
        use baozi::scene::{LogicalMesh, MorphTargetDeltas, MorphTargetInfo, Node, Primitive};

        let mut scene = Scene::new();
        let mut primitive =
            Primitive::new(TopologyKind::Triangles, vec![[0.0_f32; 3]; 1024].into());
        primitive.indices = Some(vec![0, 1, 2]);
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let node = scene.add_root_node(Node::new());
        scene.add_mesh_instance(node, mesh).unwrap();
        for (count, permitted) in [(128, true), (129, false)] {
            let mesh = &mut scene[mesh];
            mesh.morph_targets.resize(count, MorphTargetInfo::default());
            mesh.default_morph_weights.resize(count, 0.0);
            mesh.primitives[0]
                .morph_deltas
                .resize(count, MorphTargetDeltas::default());
            scene.validate().unwrap();
            assert_eq!(within_export_budget(&scene, Writer::Usdz), permitted);
            assert!(within_export_budget(&scene, Writer::Glb));
        }
    }

    #[test]
    fn non_gltf_writers_reject_deformation_in_strict_and_report_it_in_lenient() {
        let source = &include_bytes!("../corpus/export_roundtrip/skinned_glb.bin")[1..];
        for (writer, code) in [
            (3, "export.deformation"),
            (4, "export.deformation"),
            (5, "export.deformation"),
            (6, "3mf.animations"),
        ] {
            let mut data = [b"\xffBZ".as_slice(), &[0x30, writer], source].concat();
            let input = Input::decode(&data).unwrap();
            let report = input.read_source().unwrap();
            let error = input.write(&report.scene).unwrap_err();
            assert!(
                matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code: actual, .. } if *actual == code),
                "{error}"
            );
            assert!(!run(&data));

            data[3] = 0x10;
            let (export, readback) = roundtrip(&data).unwrap();
            assert!(
                export
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.code == code)
            );
            assert!(readback.scene.animations.is_empty());
            assert!(readback.scene.skins.is_empty());
            assert!(!readback.scene.meshes.is_empty());
        }
    }

    #[test]
    fn empty_stl_emits_the_explicit_loss_and_reads_in_lenient() {
        for writer in [5, 13] {
            let mut data = [b"\xffBZ".as_slice(), &[0x11, writer], b"v 0 0 0\np 1\n"].concat();
            let (export, readback) = roundtrip(&data).unwrap();
            assert!(
                export
                    .diagnostics
                    .iter()
                    .any(|warning| warning.code == "stl.empty")
            );
            assert!(readback.scene.meshes.is_empty());
            assert!(
                readback
                    .diagnostics
                    .iter()
                    .any(|warning| warning.code == "stl-empty-solid")
            );
            data[3] |= 0x20;
            assert!(!run(&data));
        }
    }

    #[test]
    fn each_compression_reaches_strict_readback() {
        // A float normal of [0.6, 0.0, 0.8] loses precision in a normalized short.
        let source = br#"{
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}
        ],
        "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":36}],
        "buffers":[{"byteLength":72,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAmpkZPwAAAADNzEw/mpkZPwAAAADNzEw/mpkZPwAAAADNzEw/"}]
    }"#;
        let mut input = vec![0];
        input.extend_from_slice(source);
        for writer in [0, 0x08] {
            for (bits, compression, strict_success) in [
                (0, GltfCompression::None, true),
                (0x40, GltfCompression::Quantized, false),
                (0x80, GltfCompression::Meshopt, false),
            ] {
                input[0] = 0x10 | writer | bits;
                assert_eq!(
                    Input::decode(&input).unwrap().export_options().option(),
                    Some(&compression)
                );
                assert!(run(&input), "control byte {:#04x}", input[0]);
                input[0] |= 0x20;
                if !strict_success {
                    let request = Input::decode(&input).unwrap();
                    let report = request.read_source().unwrap();
                    let error = request.write(&report.scene).unwrap_err();
                    assert!(
                        matches!(
                            error.kind(),
                            ExportErrorKind::UnsupportedFeature {
                                code: "gltf.quantization",
                                ..
                            }
                        ),
                        "{error}"
                    );
                }
                assert_eq!(
                    run(&input),
                    strict_success,
                    "control byte {:#04x}",
                    input[0]
                );
            }
        }
    }

    #[test]
    fn vrm_with_optional_nulls_and_nested_extensions_reaches_strict_readback() {
        let source = r#"{
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"children": [1]}, {"extensions": {"VRMC_node_constraint": {
            "specVersion": "1.0", "constraint": {"roll": null, "rotation": {"source": 0}}
        }}}],
        "extensionsUsed": ["VRMC_vrm", "VRMC_springBone", "VRMC_node_constraint"],
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0", "lookAt": null,
                "meta": {"name": "Avatar", "authors": ["Baozi"], "licenseUrl": "https://vrm.dev/licenses/1.0/"},
                "humanoid": {"humanBones": {"hips": {"node": 0}, "head": {"node": 1}}}
            },
            "VRMC_springBone": {"specVersion": "1.0", "springs": [{"center": null, "joints": [{"node": 1}]}]}
        }
    }"#;
        let with_extension = source.replace(
            r#""rotation": {"source": 0}"#,
            r#""rotation": {"source": 0, "extensions": {"VENDOR_nested": {}}}"#,
        );
        for (document, has_nested_extension) in [(source, false), (with_extension.as_str(), true)] {
            let mut input = vec![0];
            input.extend_from_slice(document.as_bytes());
            for control in [0, 0x08, 0x20, 0x28] {
                input[0] = control;
                let expected = !has_nested_extension || control & 0x20 == 0;
                assert_eq!(run(&input), expected, "control byte {control:#04x}");
            }
        }
    }
}
