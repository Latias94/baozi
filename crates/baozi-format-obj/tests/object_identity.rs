mod common;

use baozi_core::{
    AttributeData, AttributeDomain, AttributeSemanticRef, MetadataOwnerRef, MetadataValueRef,
    SourceObjectKind, SourceObjectLocatorRef,
};
use baozi_import::ResourceLimits;
use baozi_postprocess::{
    NormalOptions, PostProcessControl, TrianglePreparationOptions, prepare_scene_triangles,
};
use common::{TestResult, import_assets, import_bytes};
use std::fmt::Write as _;

#[test]
fn repeated_object_names_remain_distinct_source_objects() -> TestResult<()> {
    let report = import_bytes(
        "objects.obj",
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\no same\nf 1 2 3\no same\nf 3 2 1\n",
    )?;
    assert_eq!(report.scene().mesh_count(), 2);
    assert_eq!(report.scene().mesh_instance_count(), 2);
    assert_eq!(
        report
            .scene()
            .meshes()
            .map(|mesh| mesh.name())
            .collect::<Vec<_>>(),
        [Some("same"), Some("same")]
    );
    Ok(())
}

#[test]
fn red_blue_red_stays_ordered_under_one_logical_mesh() -> TestResult<()> {
    let obj = b"mtllib palette.mtl\no shape\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl unused\nusemtl blue\nusemtl red\np 1\nusemtl blue\nl 1 2\nusemtl red\nf 1 2 3\n";
    let report = import_assets(
        "materials.obj",
        [
            ("materials.obj", obj.as_slice()),
            (
                "palette.mtl",
                b"newmtl red\nKd 1 0 0\nnewmtl blue\nKd 0 0 1\n".as_slice(),
            ),
        ],
        ResourceLimits::default(),
    )?;
    assert_eq!(report.scene().mesh_count(), 1);
    assert_eq!(report.scene().material_count(), 2);
    assert!(report.diagnostics().is_empty());
    assert_eq!(
        report
            .scene()
            .materials()
            .map(|material| material.name())
            .collect::<Vec<_>>(),
        [Some("red"), Some("blue")]
    );
    let mesh = report.scene().meshes().next().unwrap();
    assert_eq!(
        mesh.primitives()
            .map(|primitive| primitive.authored_material().unwrap().name().unwrap())
            .collect::<Vec<_>>(),
        ["red", "blue", "red"]
    );
    Ok(())
}

#[test]
fn an_empty_material_directive_clears_the_active_binding() -> TestResult<()> {
    for clear in ["usemtl", "usemtl # comment"] {
        let obj = format!(
            "v 0 0 0\nv 1 0 0\nv 0 1 0\n\
             usemtl red\nf 1 2 3\n{clear}\nf 1 2 3\nusemtl red\nf 1 2 3\nmtllib palette.mtl\n"
        );
        let report = import_assets(
            "cleared.obj",
            [
                ("cleared.obj", obj.as_bytes()),
                ("palette.mtl", b"newmtl red\nKd 1 0 0\n".as_slice()),
            ],
            ResourceLimits::default(),
        )?;
        assert!(report.diagnostics().is_empty());
        assert_eq!(report.scene().material_count(), 1);
        let material = report.scene().materials().next().unwrap();
        assert_eq!(material.name(), Some("red"));
        let mesh = report.scene().meshes().next().unwrap();
        assert_eq!(
            mesh.primitives()
                .map(|primitive| primitive.authored_material().map(|material| material.id()))
                .collect::<Vec<_>>(),
            [Some(material.id()), None, Some(material.id())]
        );
    }
    Ok(())
}

#[test]
fn group_memberships_are_metadata_and_do_not_split_geometry() -> TestResult<()> {
    let report = import_bytes("groups.obj", b"o shape\nv 0 0 0\nv 1 0 0\nv 0 1 0\ng front shared\nf 1 2 3\ng back shared\nf 3 2 1\ng\nf 2 1 3\n")?;
    assert_eq!(report.scene().mesh_count(), 1);
    assert_eq!(report.scene().primitive_count(), 1);
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    let metadata = report
        .scene()
        .metadata_entries()
        .filter(|entry| entry.owner() == MetadataOwnerRef::Entity(primitive.metadata_owner()))
        .map(|entry| (entry.key(), entry.value()))
        .collect::<Vec<_>>();
    assert!(metadata.contains(&("obj:group0_names", MetadataValueRef::String("front shared"))));
    assert!(metadata.contains(&("obj:group1_names", MetadataValueRef::String("back shared"))));
    assert!(metadata.contains(&("obj:group2_names", MetadataValueRef::String(""))));
    assert!(metadata.contains(&("obj:group2_start", MetadataValueRef::U64(2))));
    Ok(())
}

#[test]
fn alternating_materials_do_not_merge_nonadjacent_surface_partitions() -> TestResult<()> {
    let report = import_assets(
        "ordered.obj",
        [
            ("ordered.obj", b"mtllib palette.mtl\no shape\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl red\nf 1 2 3\nusemtl blue\nf 2 3 1\nusemtl red\nf 3 1 2\n".as_slice()),
            ("palette.mtl", b"newmtl red\nKd 1 0 0\nnewmtl blue\nKd 0 0 1\n".as_slice()),
        ],
        ResourceLimits::default(),
    )?;
    let mesh = report.scene().meshes().next().unwrap();
    assert_eq!(report.scene().mesh_count(), 1);
    assert_eq!(
        mesh.primitives()
            .map(|primitive| primitive.authored_material().unwrap().name().unwrap())
            .collect::<Vec<_>>(),
        ["red", "blue", "red"]
    );
    assert!(
        mesh.primitives()
            .all(|primitive| primitive.face_count() == 1)
    );
    let materials = mesh
        .primitives()
        .map(|primitive| primitive.authored_material().unwrap().id())
        .collect::<Vec<_>>();
    assert_eq!(materials[0], materials[2]);
    assert_ne!(materials[0], materials[1]);
    Ok(())
}

fn tetrahedron_corner_normals(
    unused_material_changes: bool,
    position_stride: usize,
) -> TestResult<Vec<[f32; 3]>> {
    let mut obj = String::from("mtllib palette.mtl\no tetrahedron\n");
    for (index, position) in ["0 0 0", "1 0 0", "0 1 0", "0 0 1"].iter().enumerate() {
        if index != 0 {
            for _ in 1..position_stride {
                obj.push_str("v 7 7 7\n");
            }
        }
        writeln!(obj, "v {position}")?;
    }
    obj.push_str("s 1\nusemtl red\n");
    for (face, vertices) in [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]]
        .into_iter()
        .enumerate()
    {
        if face != 0 && unused_material_changes {
            obj.push_str("usemtl blue\nusemtl red\n");
        }
        let [a, b, c] = vertices.map(|index| index * position_stride + 1);
        writeln!(obj, "f {a} {b} {c}")?;
    }
    let report = import_assets(
        "tetrahedron.obj",
        [
            ("tetrahedron.obj", obj.as_bytes()),
            (
                "palette.mtl",
                b"newmtl red\nKd 1 0 0\nnewmtl blue\nKd 0 0 1\n".as_slice(),
            ),
        ],
        ResourceLimits::default(),
    )?;
    assert!(report.diagnostics().is_empty());
    assert_eq!(report.scene().mesh_count(), 1);
    assert_eq!(report.scene().primitive_count(), 1);
    assert_eq!(report.scene().material_count(), 1);
    let (mut scene, _) = report.into_parts();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.vertex_count(), 4);
    assert_eq!(primitive.face_count(), 4);
    assert_eq!(primitive.corner_count(), 12);
    assert_eq!(primitive.authored_material().unwrap().name(), Some("red"));
    assert_eq!(
        primitive
            .attribute(AttributeSemanticRef::SmoothingGroup, AttributeDomain::Face)
            .unwrap()
            .data(),
        AttributeData::DenseU32 {
            lanes: 1,
            values: &[1, 1, 1, 1],
        }
    );
    prepare_scene_triangles(
        &mut scene,
        TrianglePreparationOptions {
            normals: Some(NormalOptions::default()),
            ..Default::default()
        },
        PostProcessControl::default(),
    )?;
    assert_eq!(scene.primitive_count(), 1);
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let AttributeData::DenseF32 { lanes: 3, values } = primitive
        .normals(AttributeDomain::Vertex)
        .expect("smooth normals retain shared vertex identities")
        .data()
    else {
        panic!("generated smooth normals must contain F32 triples");
    };
    Ok(primitive
        .indices()
        .unwrap()
        .iter()
        .map(|&vertex| {
            let start = vertex as usize * 3;
            [values[start], values[start + 1], values[start + 2]]
        })
        .collect())
}

#[test]
fn unused_material_switches_preserve_partition_and_smooth_normals() -> TestResult<()> {
    let origin = [-1.0 / 3.0_f32.sqrt(); 3];
    let expected = [origin, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    // Four positions exercise dense staging; 25 declarations exercise source-sparse staging.
    for stride in [1, 8] {
        let control = tetrahedron_corner_normals(false, stride)?;
        let variant = tetrahedron_corner_normals(true, stride)?;
        assert_eq!(control, variant);
        assert_eq!(variant.len(), 12);
        for (corner, source) in [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3].into_iter().enumerate() {
            for (actual, expected) in variant[corner].into_iter().zip(expected[source]) {
                assert!(
                    (actual - expected).abs() < 2.0e-6,
                    "stride={stride}, corner={corner}: {actual} != {expected}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn fixed_material_count_adds_no_per_face_name_sorting_work() -> TestResult<()> {
    let measure = |faces: usize, assigned: bool| -> TestResult<u64> {
        let mut obj = String::from("mtllib palette.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\n");
        if assigned {
            obj.push_str("usemtl painted_steel_01\n");
        }
        for _ in 0..faces {
            obj.push_str("f 1 2 3\n");
        }
        let report = import_assets(
            "binding-work.obj",
            [
                ("binding-work.obj", obj.as_bytes()),
                (
                    "palette.mtl",
                    b"newmtl painted_steel_01\nKd 1 0 0\n".as_slice(),
                ),
            ],
            ResourceLimits::default(),
        )?;
        assert!(report.diagnostics().is_empty());
        assert_eq!(report.scene().primitive_count(), 1);
        assert_eq!(report.scene().material_count(), usize::from(assigned));
        assert_eq!(
            report
                .scene()
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .face_count(),
            faces as u32
        );
        Ok(report.resource_usage().attempted_work())
    };
    let overhead = |faces| -> TestResult<u64> {
        Ok(measure(faces, true)?
            .checked_sub(measure(faces, false)?)
            .expect("material construction adds work"))
    };
    let small = overhead(128)?;
    for faces in [512, 2_048] {
        let larger = overhead(faces)?;
        assert!(
            larger <= small + 1_024,
            "material-only work grew with faces: 128={small}, {faces}={larger}"
        );
    }
    Ok(())
}

#[test]
fn repeated_active_material_stays_within_work_budget() -> TestResult<()> {
    const MATERIAL_COUNT: usize = 64;
    const REPEATED_FACES: u32 = 4_096;

    let mut obj = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\nmtllib palette.mtl\n");
    let mut mtl = String::new();
    let prefix = "M".repeat(61);
    for index in 0..MATERIAL_COUNT {
        writeln!(obj, "usemtl {prefix}{index:03}\nf 1 2 3")?;
        writeln!(mtl, "newmtl {prefix}{index:03}\nKd 0.25 0.5 0.75")?;
    }
    let last_index = MATERIAL_COUNT - 1;
    let repeated = format!("usemtl {prefix}{last_index:03}\nf 1 2 3\n");
    for _ in 0..REPEATED_FACES {
        obj.push_str(&repeated);
    }

    let mut limits = ResourceLimits::default();
    limits.max_work_units = 2_000_000;
    let report = import_assets(
        "model.obj",
        [
            ("model.obj", obj.as_bytes()),
            ("palette.mtl", mtl.as_bytes()),
        ],
        limits,
    )?;
    assert!(report.diagnostics().is_empty());
    let scene = report.scene();
    assert_eq!(scene.mesh_count(), 1);
    assert_eq!(scene.material_count(), MATERIAL_COUNT);
    assert_eq!(scene.primitive_count(), MATERIAL_COUNT);
    let mesh = scene.meshes().next().unwrap();
    for (index, (primitive, material)) in mesh.primitives().zip(scene.materials()).enumerate() {
        let name = format!("{prefix}{index:03}");
        assert_eq!(material.name(), Some(name.as_str()));
        assert_eq!(primitive.authored_material().unwrap().id(), material.id());
        let expected_faces = if index == last_index {
            REPEATED_FACES + 1
        } else {
            1
        };
        assert_eq!(primitive.face_count(), expected_faces);
    }
    Ok(())
}

#[test]
fn alternating_long_material_names_stay_within_work_budget() -> TestResult<()> {
    let suffix = "a".repeat(127);
    let names = [format!("A{suffix}"), format!("B{suffix}")];
    let mut obj = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\nmtllib paint.mtl\n");
    for index in 0..512 {
        writeln!(obj, "usemtl {}\nf 1 2 3", names[index % 2])?;
    }
    let mtl = format!(
        "newmtl {}\nKd 1 0 0\nnewmtl {}\nKd 0 0 1\n",
        names[0], names[1]
    );
    let mut limits = ResourceLimits::default();
    limits.max_work_units = 520_000;
    let report = import_assets(
        "model.obj",
        [("model.obj", obj.as_bytes()), ("paint.mtl", mtl.as_bytes())],
        limits,
    )?;
    assert!(report.diagnostics().is_empty());
    let scene = report.scene();
    assert_eq!(scene.mesh_count(), 1);
    assert_eq!(scene.primitive_count(), 512);
    assert_eq!(scene.material_count(), 2);
    let materials: Vec<_> = scene.materials().collect();
    for (material, name) in materials.iter().zip(&names) {
        assert_eq!(material.name(), Some(name.as_str()));
    }
    for (index, primitive) in scene.meshes().next().unwrap().primitives().enumerate() {
        assert_eq!(primitive.face_count(), 1);
        assert_eq!(
            primitive.authored_material().unwrap().id(),
            materials[index % 2].id()
        );
    }
    Ok(())
}

#[test]
fn unused_material_switches_do_not_intern_or_resolve_names() -> TestResult<()> {
    for material_count in [64_usize, 128, 256, 512] {
        let names = (0..material_count / 2)
            .flat_map(|low| [material_count - 1 - low, low])
            .map(|index| format!("material-{index:04}"))
            .collect::<Vec<_>>();
        let mut obj = String::from("mtllib palette.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\n");
        let mut mtl = String::new();
        for name in &names {
            writeln!(obj, "usemtl {name}\nf 1 2 3")?;
            writeln!(mtl, "newmtl {name}\nKd 1 0 0")?;
        }
        let import_tail = |tail: &[&str]| -> TestResult<u64> {
            let mut input = obj.clone();
            for name in tail.iter().cycle().take(material_count) {
                writeln!(input, "usemtl {name}")?;
            }
            let report = import_assets(
                "binding-work.obj",
                [
                    ("binding-work.obj", input.as_bytes()),
                    ("palette.mtl", mtl.as_bytes()),
                ],
                ResourceLimits::default(),
            )?;
            assert!(report.diagnostics().is_empty());
            let scene = report.scene();
            assert_eq!(scene.mesh_count(), 1);
            assert_eq!(scene.material_count(), material_count);
            assert_eq!(scene.primitive_count(), material_count);
            let mesh = scene.meshes().next().unwrap();
            for ((primitive, material), name) in
                mesh.primitives().zip(scene.materials()).zip(&names)
            {
                assert_eq!(material.name(), Some(name.as_str()));
                assert_eq!(primitive.authored_material().unwrap().id(), material.id());
                assert_eq!(primitive.face_count(), 1);
                assert_eq!(primitive.indices(), Some(&[0, 1, 2][..]));
                assert_eq!(
                    primitive.positions().unwrap().data(),
                    AttributeData::DenseF32 {
                        lanes: 3,
                        values: &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                    }
                );
            }
            Ok(report.resource_usage().attempted_work())
        };

        let early_work = import_tail(&[&names[0], &names[1]])?;
        let late_work = import_tail(&[&names[material_count - 2], &names[material_count - 1]])?;
        let unused_names = (0..material_count)
            .map(|index| format!("material-{:04}", 1000 + index))
            .collect::<Vec<_>>();
        let unused_work =
            import_tail(&unused_names.iter().map(String::as_str).collect::<Vec<_>>())?;
        assert_eq!(early_work, late_work, "{material_count} already used names");
        assert_eq!(
            early_work, unused_work,
            "{material_count} new names without geometry"
        );
    }
    Ok(())
}

#[test]
fn unused_object_declarations_do_not_renumber_source_identity() -> TestResult<()> {
    let report = import_bytes(
        "ordinals.obj",
        b"v 0 0 0\no unused\no same\np 1\no same\np -1\n",
    )?;
    let ordinals = report
        .scene()
        .meshes()
        .map(|mesh| {
            report
                .scene()
                .metadata_entries()
                .find(|entry| {
                    entry.owner() == MetadataOwnerRef::Entity(mesh.metadata_owner())
                        && entry.key() == "obj:ordinal"
                })
                .unwrap()
                .value()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        ordinals,
        [MetadataValueRef::U64(1), MetadataValueRef::U64(2)]
    );
    for (mesh, ordinal) in report.scene().meshes().zip([1, 2]) {
        let source = report
            .scene()
            .source_origin(mesh.metadata_owner())?
            .expect("a source object retains its exact source identity");
        assert!(
            matches!(source.locator(), SourceObjectLocatorRef::Indexed { kind: SourceObjectKind::Mesh, index } if index == ordinal)
        );
        assert_eq!(source.format(), baozi_format_obj::FORMAT_ID);
        let primitive = mesh.primitives().next().unwrap();
        let primitive_source = report
            .scene()
            .source_origin(primitive.metadata_owner())?
            .expect("an object's draw partitions retain its source identity");
        assert_eq!(primitive_source.index(), source.index());
        for attribute in primitive.attributes() {
            assert!(
                report
                    .scene()
                    .source_origin(attribute.metadata_owner())?
                    .is_none()
            );
        }
    }
    assert_eq!(report.scene().mesh_instance_count(), 2);
    for owner in report
        .scene()
        .nodes()
        .map(|node| node.metadata_owner())
        .chain(
            report
                .scene()
                .mesh_instances()
                .map(|instance| instance.metadata_owner()),
        )
    {
        assert!(report.scene().source_origin(owner)?.is_none());
    }
    Ok(())
}
