//! A shared 3MF solid placed through positive and negative build transforms.

use std::{fmt::Write as _, io::Write as _};

use arbitrary::{Arbitrary, Unstructured};
use baozi::{ExportMode, Exporter, ImportMode, Importer, Scene};
use baozi_core::{AlphaMode, BlendMode, Mat4, SceneSpace};
use rawzip::{CompressionMethod, ZipArchiveWriter};

use crate::{
    CornerTruth, Coverage, FaceMaterialTruth, InstanceGroundTruth, OrientedFaceTruth,
    SemanticGroundTruth, StructuredCase, assert_export_losses, verify_glb_roundtrip,
};

const UNITS: [(&str, f64); 4] = [
    ("millimeter", 0.001),
    ("centimeter", 0.01),
    ("meter", 1.0),
    ("inch", 0.0254),
];
const PALETTES: [[[u8; 4]; 2]; 2] = [
    [[0x0a, 0x80, 0xdc, 0xb3], [0xc6, 0x40, 0x70, 0xff]],
    [[0x78, 0x24, 0x04, 0x96], [0x21, 0xc0, 0x53, 0xff]],
];
const FACES: [([usize; 3], usize); 4] = [
    ([0, 2, 1], 0),
    ([0, 1, 3], 0),
    ([0, 3, 2], 1),
    ([1, 2, 3], 1),
];
const COMPONENT: Transform = Transform([
    [0.0, 2.0, 0.0],
    [-3.0, 0.0, 0.0],
    [0.0, 0.0, 1.5],
    [2.0, -3.0, 4.0],
]);
const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>"#;
const RELATIONSHIPS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Target="/3D/3dmodel.model" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Id="model"/>
</Relationships>"#;

#[derive(Clone, Copy)]
struct Transform([[f32; 3]; 4]);

impl Transform {
    fn point(self, [point_x, point_y, point_z]: [f64; 3]) -> [f64; 3] {
        let [row_x, row_y, row_z, translation] = self.0.map(|row| row.map(f64::from));
        std::array::from_fn(|lane| {
            point_x * row_x[lane]
                + point_y * row_y[lane]
                + point_z * row_z[lane]
                + translation[lane]
        })
    }

    fn xml_values(self) -> String {
        self.0
            .into_iter()
            .flatten()
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn assert_exact(self, actual: Mat4) {
        let [row_x, row_y, row_z, translation] = self.0;
        let [xx, xy, xz] = row_x;
        let [yx, yy, yz] = row_y;
        let [zx, zy, zz] = row_z;
        let [tx, ty, tz] = translation;
        assert_eq!(
            actual.to_cols_array_2d(),
            [
                [xx, xy, xz, 0.0],
                [yx, yy, yz, 0.0],
                [zx, zy, zz, 0.0],
                [tx, ty, tz, 1.0]
            ],
            "12-number 3MF row-vector transform"
        );
    }
}

/// A single-byte 3MF case varying units, dimensions, translation, and material colors.
#[derive(Debug)]
pub struct Structured3mf {
    unit_index: usize,
    dimensions: [f64; 3],
    offset: f32,
    palette: [[u8; 4]; 2],
}

impl<'a> Arbitrary<'a> for Structured3mf {
    fn arbitrary(input: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        Ok(Self::from_byte(input.bytes(1)?[0]))
    }

    fn size_hint(_: usize) -> (usize, Option<usize>) {
        (1, Some(1))
    }
}

impl StructuredCase for Structured3mf {
    fn verify(&self) -> Coverage {
        let scene = import(&self.source());
        let truth = self.truth(false);
        let effective = self.truth(true);
        self.verify_native(&scene);
        self.verify_paint(&scene);
        truth.verify(&scene).expect("authored 3MF semantics");
        effective
            .verify_3mf_orientation(&scene)
            .expect("authored effective 3MF solid");

        let (bytes, report) = Exporter::default()
            .with_mode(ExportMode::Strict)
            .export_to_bytes("restored.3mf", &scene)
            .expect("lossless 3MF export");
        assert_export_losses(&report, &[]);
        let restored = import(&bytes);
        self.verify_native(&restored);
        self.verify_paint(&restored);
        truth.verify(&restored).expect("3MF roundtrip semantics");
        effective
            .verify_3mf_orientation(&restored)
            .expect("roundtrip effective 3MF solid");

        let glb = verify_glb_roundtrip(&scene, &truth);
        self.verify_paint(&glb);
        Coverage {
            mirrored: 1,
            ..Coverage::default()
        }
    }
}

impl Structured3mf {
    fn from_byte(bits: u8) -> Self {
        Self {
            unit_index: usize::from(bits & 3),
            dimensions: [
                f64::from(5 + ((bits >> 2) & 3)),
                f64::from(3 + ((bits >> 4) & 1)),
                f64::from(7 + ((bits >> 5) & 1)),
            ],
            offset: f32::from((bits >> 6) & 1) * 9.0,
            palette: PALETTES[usize::from(bits >> 7)],
        }
    }

    fn vertices(&self) -> [[f64; 3]; 4] {
        let [width, depth, height] = self.dimensions;
        [
            [0.0; 3],
            [width, 0.0, 0.0],
            [0.0, depth, 0.0],
            [0.0, 0.0, height],
        ]
    }

    fn build_transforms(&self) -> [Transform; 2] {
        [
            Transform([
                [0.0, 0.0, -1.0],
                [0.0, 2.0, 0.0],
                [3.0, 0.0, 0.0],
                [5.0, 7.0, 11.0],
            ]),
            Transform([
                [0.0, 0.0, 1.0],
                [0.0, 2.0, 0.0],
                [3.0, 0.0, 0.0],
                [59.0 + self.offset, 19.0, 13.0],
            ]),
        ]
    }

    fn source(&self) -> Vec<u8> {
        let mut vertices = String::new();
        for [point_x, point_y, point_z] in self.vertices() {
            write!(
                vertices,
                r#"<vertex x="{point_x}" y="{point_y}" z="{point_z}"/>"#
            )
            .unwrap();
        }
        let mut triangles = String::new();
        for ([first, second, third], material) in FACES {
            write!(
                triangles,
                r#"<triangle v1="{first}" v2="{second}" v3="{third}" pid="1" p1="{material}"/>"#
            )
            .unwrap();
        }
        let [first, second] = self.palette.map(display_color);
        let [regular, reflected] = self.build_transforms().map(Transform::xml_values);
        let component = COMPONENT.xml_values();
        let (unit, _) = UNITS[self.unit_index];
        let model = format!(
            r#"<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" unit="{unit}">
  <resources>
    <basematerials id="1">
      <base name="Iris" displaycolor="{first}"/>
      <base name="Garnet" displaycolor="{second}"/>
    </basematerials>
    <object id="2" type="model" name="Solid" pid="1" pindex="0">
      <mesh><vertices>{vertices}</vertices><triangles>{triangles}</triangles></mesh>
    </object>
    <object id="3" type="model" name="Assembly">
      <components><component objectid="2" transform="{component}"/></components>
    </object>
  </resources>
  <build>
    <item objectid="3" transform="{regular}"/>
    <item objectid="3" transform="{reflected}"/>
  </build>
</model>"#
        );
        zip(&model)
    }

    fn truth(&self, effective_winding: bool) -> SemanticGroundTruth {
        let (_, units) = UNITS[self.unit_index];
        let materials = self.palette.map(|color| FaceMaterialTruth {
            base_color: linear_color(color),
            metallic_roughness: [0.0, 1.0],
            alpha_mode: paint_alpha(color[3]),
            texture_slots: Vec::new(),
        });
        let vertices = self.vertices();
        let builds = self.build_transforms();
        let instances = std::array::from_fn::<_, 2, _>(|index| {
            let corners = vertices.map(|vertex| {
                let [world_x, world_y, world_z] = builds[index].point(COMPONENT.point(vertex));
                CornerTruth {
                    position_m: [world_x * units, world_z * units, -world_y * units],
                    ..CornerTruth::default()
                }
            });
            InstanceGroundTruth::from_faces(
                FACES
                    .into_iter()
                    .map(|(mut face, material)| {
                        if effective_winding && index == 1 {
                            face.swap(1, 2);
                        }
                        OrientedFaceTruth {
                            corners: face.map(|corner| corners[corner].clone()).into(),
                            material: Some(materials[material].clone()),
                        }
                    })
                    .collect(),
            )
        });
        let volume = self.dimensions.into_iter().product::<f64>() * 9.0 * units.powi(3);
        let signs = [1.0, if effective_winding { 1.0 } else { -1.0 }];
        for (instance, sign) in instances.iter().zip(signs) {
            let actual = instance
                .signed_volume_m3
                .expect("closed, oriented tetrahedron");
            assert!((actual - sign * volume).abs() <= volume * 1e-12);
        }
        let mut truth = SemanticGroundTruth::new(Vec::from(instances));
        truth.expected_loss_codes.push("gltf.position_precision");
        if units != 1.0 {
            truth.expected_loss_codes.push("gltf.unit_scale");
        }
        truth
    }

    fn verify_native(&self, scene: &Scene) {
        assert_eq!(
            scene.space,
            SceneSpace {
                unit_scale_to_meters: Some(UNITS[self.unit_index].1),
                ..SceneSpace::BLENDER
            }
        );
        assert_eq!(
            scene.meshes.len(),
            1,
            "both build items must share the geometry"
        );
        assert_eq!(scene.mesh_instances.len(), 2);
        let [regular, reflected] = scene.roots.as_slice() else {
            panic!("expected two build items");
        };
        let worlds = scene.compute_world_transforms();
        for ((&root, build), sign) in [regular, reflected]
            .into_iter()
            .zip(self.build_transforms())
            .zip([1.0, -1.0])
        {
            build.assert_exact(scene[root].transform.to_matrix());
            let [leaf] = scene[root].children.as_slice() else {
                panic!("expected one component below each build item");
            };
            COMPONENT.assert_exact(scene[*leaf].transform.to_matrix());
            let [instance] = scene[*leaf].mesh_instances.as_slice() else {
                panic!("expected one solid at each component leaf");
            };
            assert_eq!(scene[*instance].mesh.index(), 0);
            assert_eq!(worlds[*leaf].determinant3x3_f64(), sign * 54.0);
        }
    }

    fn verify_paint(&self, scene: &Scene) {
        assert_eq!(scene.materials.len(), 2);
        for color in self.palette {
            let expected = linear_color(color);
            let (material, pbr) = scene
                .materials
                .iter()
                .filter_map(|material| Some((material, material.pbr_metallic_roughness?)))
                .find(|(_, pbr)| {
                    pbr.base_color
                        .into_iter()
                        .zip(expected)
                        .all(|(actual, expected)| (f64::from(actual) - expected).abs() < 1e-6)
                })
                .unwrap_or_else(|| panic!("missing base material {expected:?}"));
            assert_eq!((pbr.metallic, pbr.roughness), (0.0, 1.0));
            assert_eq!(material.alpha_mode, paint_alpha(color[3]));
        }
    }
}

fn paint_alpha(alpha: u8) -> AlphaMode {
    if alpha == u8::MAX {
        AlphaMode::Opaque
    } else {
        AlphaMode::Blend(BlendMode::Alpha)
    }
}

fn import(bytes: &[u8]) -> Scene {
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("structured.3mf", bytes)
        .expect("strict structured 3MF import");
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene
}

fn display_color([red, green, blue, alpha]: [u8; 4]) -> String {
    format!("#{red:02X}{green:02X}{blue:02X}{alpha:02X}")
}

fn linear_color([red, green, blue, alpha]: [u8; 4]) -> [f64; 4] {
    let rgb = [red, green, blue].map(|code| {
        let srgb = f64::from(code) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    });
    [rgb[0], rgb[1], rgb[2], f64::from(alpha) / 255.0]
}

fn zip(model: &str) -> Vec<u8> {
    let mut writer = ZipArchiveWriter::new(Vec::new());
    for (name, text) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", RELATIONSHIPS),
        ("3D/3dmodel.model", model),
    ] {
        let (mut entry, config) = writer
            .new_file(name)
            .compression_method(CompressionMethod::STORE)
            .start()
            .expect("OPC entry");
        let mut data = config.wrap(&mut entry);
        data.write_all(text.as_bytes()).expect("OPC part");
        let (_, descriptor) = data.finish().expect("OPC descriptor");
        entry.finish(descriptor).expect("finalize OPC entry");
    }
    writer.finish().expect("finalize OPC package")
}

pub(crate) fn cohort_scene() -> Scene {
    import(&Structured3mf::from_byte(0).source())
}

#[cfg(test)]
mod tests {
    use super::*;
    use baozi_core::Positions;

    fn bake_reflection(scene: &mut Scene, case: &Structured3mf, flip_winding: bool) {
        let root = scene.roots[1];
        let leaf = scene[root].children[0];
        let instance = scene[leaf].mesh_instances[0];
        let mut baked = scene[scene[instance].mesh].clone();
        let reflection = case.build_transforms()[1];
        for primitive in &mut baked.primitives {
            let positions = &primitive.positions;
            primitive.positions = Positions::F64(
                (0..positions.len())
                    .map(|index| reflection.point(COMPONENT.point(positions.get_f64(index))))
                    .collect(),
            );
            if flip_winding {
                for face in primitive.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
                    face.swap(1, 2);
                }
            }
        }
        scene[instance].mesh = scene.add_mesh(baked);
        scene[root].transform = Default::default();
        scene[leaf].transform = Default::default();
    }

    #[test]
    fn preserved_reflection_and_baked_reversed_winding_have_the_same_effective_volume() {
        let case = Structured3mf::from_byte(0);
        let mut scene = import(&case.source());
        let effective = case.truth(true);
        case.verify_native(&scene);
        effective.verify_3mf_orientation(&scene).unwrap();
        bake_reflection(&mut scene, &case, true);
        effective.verify_3mf_orientation(&scene).unwrap();
    }

    #[test]
    fn baked_reflection_without_winding_flip_fails_positive_solid_volume() {
        let case = Structured3mf::from_byte(0);
        let mut scene = import(&case.source());
        bake_reflection(&mut scene, &case, false);
        assert_eq!(
            case.truth(true)
                .verify_3mf_orientation(&scene)
                .unwrap_err()
                .check,
            crate::OracleCheck::Volume
        );
    }
}
