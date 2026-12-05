//! Bounded three-layout glTF differential and roundtrip oracle.

mod cohort;
mod differential;
mod document;

use std::sync::{Arc, OnceLock};

use arbitrary::{Arbitrary, Unstructured};
use baozi::{
    ExportMode, Exporter, ImportMode, ImportReport, Importer, Scene, ThreadPool, ThreadPoolBuilder,
};
use baozi_core::{AlphaMode, PbrMetallicRoughness};
use serde_json::{Value, json};

use crate::{
    AnimationProbeTruth, CornerTruth, Coverage, InstanceGroundTruth, OrientedFaceTruth,
    SemanticGroundTruth, StructuredCase, assert_export_losses, read_asset,
};
use document::{Asset, BUFFER_URI, BufferBuilder, Layout, U8, U16, U32, Vertex, translation_clip};

pub(crate) use cohort::{skinned_cohort_scene, textured_cohort_scene};

const SCENE_NAME: &str = "Active solid pair";
const SENTINEL_NAME: &str = "Inactive sentinel";
const MIRRORED_CHILD: &str = "Mirrored child";
const RIGID_CHILD: &str = "Unmirrored child";
const PARENT_SCALE: [f32; 3] = [-2.0, 1.5, 0.5];
const PLAIN_PARENT_TRANSLATION: [f32; 3] = [0.75, -0.25, 0.5];
const BASIS_POINTS: [[f64; 3]; 4] = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const TRIANGLES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];

/// One asset authored in binary, embedded JSON, and separate-buffer JSON layouts.
#[derive(Clone, Debug)]
pub struct StructuredGltf {
    bytes: [u8; 8],
}

impl<'a> Arbitrary<'a> for StructuredGltf {
    fn arbitrary(input: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        let bytes = input.bytes(8)?.try_into().unwrap();
        Ok(Self { bytes })
    }

    fn size_hint(_: usize) -> (usize, Option<usize>) {
        (8, Some(8))
    }
}

impl StructuredCase for StructuredGltf {
    fn verify(&self) -> Coverage {
        let authored = Authored::new(self.bytes);
        let asset = authored.asset();
        let truth = authored.ground_truth();
        let mut roundtrip_truth = truth.clone();
        roundtrip_truth.active_scene_index = 0;
        let mut canonical_export = None;
        let serial = Importer::default().with_mode(ImportMode::Strict);
        let lenient = Importer::default().with_mode(ImportMode::Lenient);
        let parallel = Importer::default()
            .with_mode(ImportMode::Strict)
            .with_thread_pool(Arc::clone(parallel_pool()));
        for layout in [Layout::Glb, Layout::Embedded, Layout::Separate] {
            let encoded = asset.encode(layout);
            let sidecars = [(BUFFER_URI, asset.binary.as_slice())];
            let sidecars = if matches!(layout, Layout::Separate) {
                sidecars.as_slice()
            } else {
                &[]
            };
            let load = |importer| {
                read_asset(importer, layout.filename(), &encoded, sidecars)
                    .unwrap_or_else(|error| panic!("{layout:?} import: {error:?}"))
            };
            let strict = load(&serial);
            assert!(
                strict.diagnostics.is_empty(),
                "{layout:?}: {:?}",
                strict.diagnostics
            );
            let sidecar = sidecars.first().map(|&(_, bytes)| bytes);
            let index = differential::compare(layout, &encoded, sidecar, &strict.scene);
            assert_eq!(strict.scene.name.as_deref(), Some(SCENE_NAME), "{layout:?}");
            assert!(
                !strict
                    .scene
                    .nodes
                    .iter()
                    .any(|node| node.name.as_deref() == Some(SENTINEL_NAME))
            );
            check_truth(&truth, &strict, index, layout);

            let lenient_report = load(&lenient);
            assert_eq!(strict, lenient_report, "{layout:?}: strict versus lenient");
            check_truth(&truth, &lenient_report, index, layout);

            let parallel_report = load(&parallel);
            assert_eq!(
                strict, parallel_report,
                "{layout:?}: serial versus parallel"
            );
            check_truth(&truth, &parallel_report, index, layout);

            let exporter = Exporter::default().with_mode(ExportMode::Strict);
            let export = || {
                let (bytes, report) = exporter
                    .export_to_bytes("structured-roundtrip.glb", &strict.scene)
                    .unwrap_or_else(|error| panic!("{layout:?} export: {error:?}"));
                assert_export_losses(&report, &roundtrip_truth.expected_loss_codes);
                bytes
            };
            let first = export();
            assert_eq!(
                first,
                export(),
                "{layout:?}: repeat GLB export changed bytes"
            );
            if let Some(previous) = &canonical_export {
                assert_eq!(
                    &first, previous,
                    "{layout:?}: source layout changed exported GLB"
                );
            }
            let roundtrip = serial
                .read_bytes("structured-roundtrip.glb", &first)
                .unwrap_or_else(|error| panic!("{layout:?} GLB reimport: {error:?}"));
            assert!(
                roundtrip.diagnostics.is_empty(),
                "{:?}",
                roundtrip.diagnostics
            );
            roundtrip_truth
                .verify(&roundtrip.scene)
                .unwrap_or_else(|error| panic!("{layout:?} GLB roundtrip: {error}"));
            check_materials(&roundtrip.scene, &authored.materials);
            canonical_export = Some(first);
        }
        Coverage {
            sparse: u32::from(authored.sparse),
            mirrored: 1,
            ..Coverage::default()
        }
    }
}

fn parallel_pool() -> &'static Arc<ThreadPool> {
    static POOL: OnceLock<Arc<ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let pool = ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .expect("two-thread oracle pool");
        assert_eq!(pool.current_num_threads(), 2);
        Arc::new(pool)
    })
}

fn check_truth(truth: &SemanticGroundTruth, report: &ImportReport, index: usize, layout: Layout) {
    truth
        .verify_in_scene(&report.scene, index)
        .unwrap_or_else(|error| panic!("{layout:?} source scene: {error}"));
}

struct Authored {
    vertices: [Vertex; 4],
    materials: [MaterialSpec; 3],
    children: [Child; 2],
    parent_translation: [f32; 3],
    times: [f32; 3],
    sparse: bool,
    scene_index: usize,
}

impl Authored {
    fn new([width, height, depth, flags, uv, color, motion, appearance]: [u8; 8]) -> Self {
        let extent = |byte| f32::from(byte % 16 + 1) * 0.125;
        let positions = [
            [0.0; 3],
            [extent(width), 0.0, 0.0],
            [0.0, extent(height), 0.0],
            [0.0, 0.0, extent(depth)],
        ];
        let vertices = std::array::from_fn(|index| {
            let seed = index as u8;
            let varied = |value: u8, stride: u8| value.wrapping_add(seed.wrapping_mul(stride));
            let expand =
                |value, stride| u16::from_le_bytes([varied(value ^ 71, 11), varied(value, stride)]);
            Vertex {
                position: positions[index],
                uv0: [
                    varied(uv, 53),
                    varied(29_u8.wrapping_add(uv.rotate_left(3)), 73),
                ],
                uv1: [expand(uv ^ 141, 59), expand(uv / 2, 47)],
                color8: [
                    varied(color, 47),
                    varied(127, 27),
                    varied(color ^ 153, 37),
                    varied(77, 31),
                ],
                color16: [
                    expand(color / 2, 17),
                    expand(color.rotate_left(1) / 2, 33),
                    expand(35, 47),
                    expand(45, 31),
                ],
            }
        });
        let shade = f32::from(appearance % 15 + 1) / 16.0;
        let double_sided = flags & 0x10 != 0;
        let materials = [
            MaterialSpec::new(
                "Jade",
                [0.25, shade, 0.5, 1.0],
                0.125,
                0.75,
                AlphaMode::Opaque,
                double_sided,
            ),
            MaterialSpec::new(
                "Cutout",
                [0.75, 0.25, shade, 0.75],
                0.625,
                0.375,
                AlphaMode::Mask { cutoff: 0.375 },
                !double_sided,
            ),
            MaterialSpec::new(
                "Amber",
                [shade, 0.625, 0.125, 0.5],
                0.25,
                0.875,
                AlphaMode::Blend(baozi_core::BlendMode::Alpha),
                double_sided,
            ),
        ];
        let offset = f32::from(motion % 8) * 0.25;
        let children = [
            Child {
                name: MIRRORED_CHILD,
                rotation: Rotation::from_bits(flags >> 2),
                scale: [0.5, 1.25, 2.0],
                translations: [
                    [offset, 0.5, -0.75],
                    [offset + 1.0, -1.5, 0.25],
                    [offset + 3.0, 1.5, -1.25],
                ],
                linear: flags & 0x20 == 0,
            },
            Child {
                name: RIGID_CHILD,
                rotation: Rotation::from_bits(appearance >> 4),
                scale: [1.0, 0.75, 1.5],
                translations: [
                    [-8.0, offset, 0.5],
                    [-7.0, offset + 1.0, 1.5],
                    [-9.0, offset - 2.0, 2.5],
                ],
                linear: flags & 0x20 != 0,
            },
        ];
        let interval = f32::from(motion >> 5) * 0.25;
        let middle = 0.75 + interval;
        Self {
            vertices,
            materials,
            children,
            parent_translation: [12.0 + offset, -3.0, 5.0],
            times: [0.0, middle, middle + 1.5],
            sparse: flags & 1 != 0,
            scene_index: usize::from((flags >> 1) & 1),
        }
    }

    fn asset(&self) -> Asset {
        let mut buffer = BufferBuilder::default();
        let indexed = buffer.interleaved_vertices(&self.vertices, self.sparse);
        let last = TRIANGLES[3].map(|vertex| self.vertices[vertex]);
        let nonindexed = buffer.interleaved_vertices(&last, false);
        let primitives: Vec<_> = TRIANGLES.into_iter().enumerate().map(|(face, indices)| {
            let mut primitive = json!({
                "attributes": if face == 3 { nonindexed.attributes(true) } else { indexed.attributes(face % 2 == 1) },
                "material": material_index(face),
            });
            let indices = match face {
                0 => buffer.indices(indices.map(|index| index as u8), U8, 3),
                1 => buffer.indices(indices.into_iter().flat_map(|index| (index as u16).to_le_bytes()), U16, 3),
                2 => buffer.indices(indices.into_iter().flat_map(|index| (index as u32).to_le_bytes()), U32, 3),
                _ => return primitive,
            };
            primitive["indices"] = json!(indices);
            primitive
        }).collect();
        let [sx, sy, sz] = PARENT_SCALE;
        let [tx, ty, tz] = self.parent_translation;
        let nodes = [
            json!({
                "name": "Reflecting matrix", "children": [1],
                "matrix": [sx, 0.0, 0.0, 0.0, 0.0, sy, 0.0, 0.0, 0.0, 0.0, sz, 0.0, tx, ty, tz, 1.0],
            }),
            self.children[0].gltf_node(),
            self.children[1].gltf_node(),
            json!({"name": "Translated parent", "children": [2], "translation": PLAIN_PARENT_TRANSLATION}),
            json!({"name": SENTINEL_NAME, "mesh": 0, "translation": [128.0, 0.0, 0.0]}),
        ];
        let mut scenes = [
            json!({"name": SCENE_NAME, "nodes": [0, 3]}),
            json!({"name": SENTINEL_NAME, "nodes": [4]}),
        ];
        scenes.swap(0, self.scene_index);
        let tracks = self.children.iter().enumerate().map(|(index, child)| {
            (
                index + 1,
                if child.linear { "LINEAR" } else { "STEP" },
                child.translations,
            )
        });
        let clip = translation_clip(&mut buffer, "Uneven key intervals", self.times, tracks);
        buffer.finish(json!({
            "scene": self.scene_index, "scenes": scenes, "nodes": nodes,
            "meshes": [{"name": "Tetrahedron", "primitives": primitives}],
            "materials": self.materials.map(MaterialSpec::gltf_material),
            "animations": [clip],
        }))
    }

    fn ground_truth(&self) -> SemanticGroundTruth {
        let instances: Vec<_> = self
            .children
            .iter()
            .enumerate()
            .map(|(index, child)| {
                let faces = TRIANGLES
                    .into_iter()
                    .enumerate()
                    .map(|(face, triangle)| {
                        let corners = triangle.map(|vertex| {
                            let vertex = self.vertices[vertex];
                            let world = self.world_point(
                                index,
                                vertex.position.map(f64::from),
                                child.translations[0].map(f64::from),
                            );
                            corner(vertex, world, face % 2 == 1)
                        });
                        OrientedFaceTruth {
                            corners: corners.into(),
                            material: Some(self.materials[material_index(face)].truth()),
                        }
                    })
                    .collect();
                InstanceGroundTruth::from_faces(faces)
            })
            .collect();
        assert!(instances[0].signed_volume_m3.unwrap() < 0.0);
        assert!(instances[1].signed_volume_m3.unwrap() > 0.0);
        let mut truth = SemanticGroundTruth::new(instances);
        truth.active_scene_index = self.scene_index;
        let [start, middle, end] = self.times.map(f64::from);
        for (node_index, child) in self.children.iter().enumerate() {
            let keys = child.translations.map(|row| row.map(f64::from));
            let midpoint = |left: usize, right: usize| {
                if child.linear {
                    std::array::from_fn(|axis| f64::midpoint(keys[left][axis], keys[right][axis]))
                } else {
                    keys[left]
                }
            };
            for (time, translation) in [
                (start, keys[0]),
                (start.midpoint(middle), midpoint(0, 1)),
                (middle, keys[1]),
                (middle.midpoint(end), midpoint(1, 2)),
                (end, keys[2]),
            ] {
                truth.animation_probes.push(AnimationProbeTruth {
                    clip_index: 0,
                    time_seconds: time,
                    node_name: child.name.into(),
                    skin_joint: false,
                    world_from_local: BASIS_POINTS
                        .map(|point| self.world_point(node_index, point, translation)),
                    skinned_vertex: None,
                });
            }
        }
        truth
    }

    fn world_point(&self, index: usize, point: [f64; 3], translation: [f64; 3]) -> [f64; 3] {
        let child = &self.children[index];
        let scaled = std::array::from_fn(|axis| point[axis] * f64::from(child.scale[axis]));
        let rotated = child.rotation.rotate(scaled);
        let local: [f64; 3] = std::array::from_fn(|axis| rotated[axis] + translation[axis]);
        if index == 0 {
            std::array::from_fn(|axis| {
                f64::from(PARENT_SCALE[axis]) * local[axis]
                    + f64::from(self.parent_translation[axis])
            })
        } else {
            std::array::from_fn(|axis| local[axis] + f64::from(PLAIN_PARENT_TRANSLATION[axis]))
        }
    }
}

fn material_index(face: usize) -> usize {
    [2, 0, 1, 0][face]
}

fn corner(vertex: Vertex, position_m: [f64; 3], color16: bool) -> CornerTruth {
    let color = if color16 {
        normalized16(vertex.color16)
    } else {
        normalized8(vertex.color8)
    };
    CornerTruth {
        position_m,
        uv0: Some(normalized8(vertex.uv0)),
        uv1: Some(normalized16(vertex.uv1)),
        color_rgba: Some(color),
        normal: None,
    }
}

fn normalized8<const N: usize>(raw: [u8; N]) -> [f64; N] {
    raw.map(|value| f64::from(value) / f64::from(u8::MAX))
}

fn normalized16<const N: usize>(raw: [u16; N]) -> [f64; N] {
    raw.map(|value| f64::from(value) / f64::from(u16::MAX))
}

struct Child {
    name: &'static str,
    rotation: Rotation,
    scale: [f32; 3],
    translations: [[f32; 3]; 3],
    linear: bool,
}

impl Child {
    fn gltf_node(&self) -> Value {
        json!({
            "name": self.name, "mesh": 0, "translation": self.translations[0],
            "rotation": self.rotation.quaternion(), "scale": self.scale,
        })
    }
}

enum Rotation {
    Identity,
    Cycle,
    ReverseCycle,
    HalfTurn,
}

impl Rotation {
    fn from_bits(bits: u8) -> Self {
        match bits & 3 {
            0 => Self::Identity,
            1 => Self::Cycle,
            2 => Self::ReverseCycle,
            _ => Self::HalfTurn,
        }
    }

    fn quaternion(&self) -> [f32; 4] {
        match self {
            Self::Identity => [0.0, 0.0, 0.0, 1.0],
            Self::Cycle => [0.5; 4],
            Self::ReverseCycle => [-0.5, -0.5, -0.5, 0.5],
            Self::HalfTurn => [0.0, 0.0, 1.0, 0.0],
        }
    }

    fn rotate(&self, [point_x, point_y, point_z]: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Identity => [point_x, point_y, point_z],
            Self::Cycle => [point_z, point_x, point_y],
            Self::ReverseCycle => [point_y, point_z, point_x],
            Self::HalfTurn => [-point_x, -point_y, point_z],
        }
    }
}

#[derive(Clone, Copy)]
struct MaterialSpec {
    name: &'static str,
    factors: PbrMetallicRoughness,
    alpha: AlphaMode,
    double_sided: bool,
}

impl MaterialSpec {
    const fn new(
        name: &'static str,
        base_color: [f32; 4],
        metallic: f32,
        roughness: f32,
        alpha: AlphaMode,
        double_sided: bool,
    ) -> Self {
        Self {
            name,
            factors: PbrMetallicRoughness {
                base_color,
                metallic,
                roughness,
            },
            alpha,
            double_sided,
        }
    }

    fn truth(self) -> crate::FaceMaterialTruth {
        crate::FaceMaterialTruth::from_pbr(self.factors, self.alpha)
    }

    fn gltf_material(self) -> Value {
        let mut output = json!({
            "name": self.name,
            "pbrMetallicRoughness": {
                "baseColorFactor": self.factors.base_color,
                "metallicFactor": self.factors.metallic,
                "roughnessFactor": self.factors.roughness,
            },
            "doubleSided": self.double_sided,
        });
        let mode = match self.alpha {
            AlphaMode::Opaque => "OPAQUE",
            AlphaMode::Mask { cutoff } => {
                output["alphaCutoff"] = json!(cutoff);
                "MASK"
            }
            AlphaMode::Blend(baozi_core::BlendMode::Alpha) => "BLEND",
            _ => unreachable!("unsupported generator alpha mode"),
        };
        output["alphaMode"] = json!(mode);
        output
    }
}

fn check_materials(scene: &Scene, materials: &[MaterialSpec]) {
    assert_eq!(scene.materials.len(), materials.len());
    for expected in materials {
        let material = scene
            .materials
            .iter()
            .find(|material| material.name.as_deref() == Some(expected.name))
            .unwrap();
        assert_eq!(material.pbr_metallic_roughness, Some(expected.factors));
        assert_eq!(material.alpha_mode, expected.alpha);
        assert_eq!(material.double_sided, expected.double_sided);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_seeds_reach_dense_and_sparse_roundtrips() {
        for length in 0..8 {
            let input = &[0; 8][..length];
            assert!(matches!(
                StructuredGltf::arbitrary(&mut Unstructured::new(input)),
                Err(arbitrary::Error::NotEnoughData)
            ));
        }
        for (bytes, sparse) in [([0; 8], 0), ([u8::MAX; 8], 1)] {
            let coverage = crate::run_case::<StructuredGltf>(&bytes).unwrap();
            assert_eq!(coverage.sparse, sparse);
            assert_eq!(coverage.mirrored, 1);
        }
    }
}
