use std::error::Error;

use baozi::formats::obj::{ObjImporter, ObjMaterialOptions, ObjOptions};
use baozi::import::{
    AssetHandle, FormatImporter, ImportErrorKind, IoError, MatchConfidence, ProbeInput,
};
use baozi::scene::{
    AttributeDomain, Axis, CustomAttributeData, MaterialId, MeshId, MetadataValue, NodeId,
    TexcoordValues, TopologyKind, UvOrigin,
};
use baozi::{AssetIo, AssetPath, ImportLimits, ImportMode, Importer, MemoryAssetIo, SceneSpace};

const POSITIONS: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";

#[test]
fn obj_mixed_geometry_resolves_independent_indices_and_channels() {
    let bytes = b"\xef\xbb\xbfo mixed\r\n\
        v 4 6 8 2\r\n\
        v 1 0 0 1 0 0\r\n\
        v 0 1 0 0 1 0 0.5\r\n\
        vt 0.25\r\n\
        vt 0.5 0.75\r\n\
        vt 1 0 0\r\n\
        vn 0 0 1\r\n\
        vn 0 0 -1\r\n\
        p -1\r\n\
        l -3/-3 -2/-2 -1/-1\r\n\
        l 2/1 1/3\r\n\
        f 1/1/1 2/2/1 3/3/1\r\n\
        s 7\r\n\
        f -3/-1/-1 -1/-2/-1 \\\r\n -2/-3/-1 # continued\r\n\
        s off\r\n\
        f 2/2/1 1/1/1 3/3/1\r\n\
        f 1 2 3 1\r\n";
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("mesh.data", bytes)
        .unwrap();
    assert_eq!(report.format.id, "obj");
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.scene.space.uv_origin, Some(UvOrigin::BottomLeft));
    assert_eq!(report.scene.space.up_axis, None);
    assert_eq!(report.scene.space.unit_scale_to_meters, None);
    let mesh = &report.scene.meshes[0];
    assert_eq!(mesh.name.as_deref(), Some("mixed"));
    let [point, lines, triangles, polygon] = mesh.primitives.as_slice() else {
        panic!("expected points, lines, triangles and polygons");
    };
    assert_eq!(point.topology, TopologyKind::Points);
    assert_eq!(point.positions.as_f32().unwrap(), [[0.0, 1.0, 0.0]]);
    assert_eq!(lines.topology, TopologyKind::Lines);
    assert_eq!(lines.indices.as_deref(), Some(&[0, 1, 1, 2, 1, 0][..]));
    assert_eq!(
        lines.texcoords[0].values,
        TexcoordValues::Vec3(vec![
            [0.25, 0.0, 0.0],
            [0.5, 0.75, 0.0],
            [0.5, 0.75, 0.0],
            [1.0, 0.0, 0.0],
            [0.25, 0.0, 0.0],
            [1.0, 0.0, 0.0],
        ]),
    );
    assert_eq!(triangles.topology, TopologyKind::Triangles);
    assert_eq!(triangles.positions.len(), 3);
    assert_eq!(triangles.positions.get_f32(0), [2.0, 3.0, 4.0]);
    assert_eq!(
        triangles.indices.as_deref(),
        Some(&[0, 1, 2, 0, 2, 1, 1, 0, 2][..])
    );
    let normals = triangles.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Corner);
    assert_eq!(&normals.values[3..6], &[[0.0, 0.0, -1.0]; 3]);
    assert_eq!(triangles.texcoords[0].domain, AttributeDomain::Corner);
    assert_eq!(triangles.colors[0].domain, AttributeDomain::Vertex);
    assert_eq!(
        triangles.colors[0].values,
        [[1.0; 4], [1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.5]],
    );
    assert_eq!(
        triangles.custom_attributes[0].data,
        CustomAttributeData::U32(vec![0, 3, 4])
    );
    assert_eq!(triangles.smoothing_groups.as_deref(), Some(&[0, 7, 0][..]));
    assert_eq!(polygon.topology, TopologyKind::Polygons);
    assert_eq!(polygon.polygon_face_sizes.as_deref(), Some(&[4][..]));
}

#[test]
fn obj_diagnostic_byte_spans_refer_to_the_original_utf8() {
    let statement = b"vp 0.5";
    for (prefix, original_utf8) in [
        (&b"# caf\xc3\xa9\r\n \t"[..], true),
        (&b"\xef\xbb\xbf# caf\xc3\xa9\r\n \t"[..], true),
        (&b"# caf\xe9\r\n \t"[..], false),
        (&b"\xef\xbb\xbf# caf\xe9\r\n \t"[..], false),
    ] {
        let bytes = [prefix, statement, b"\r", POSITIONS.as_bytes(), b"f 1 2 3\n"].concat();
        let report = Importer::default()
            .with_mode(ImportMode::Lenient)
            .read_bytes("offsets.obj", &bytes)
            .unwrap();
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == "obj.unsupported_statement")
            .unwrap();
        let location = diagnostic.location.as_ref().unwrap();
        assert_eq!(location.path.as_ref().unwrap().as_str(), "offsets.obj");
        assert_eq!((location.line, location.column), (Some(2), Some(3)));
        assert_eq!(
            location.byte_span,
            original_utf8.then_some(prefix.len()..prefix.len() + statement.len())
        );
    }
}

#[test]
fn obj_preserves_group_ranges_and_repeated_object_names() {
    let input = format!(
        "{POSITIONS}o repeated\ng front shared\nf 1 2 3\ng back shared\nf 3 2 1\ng\nf 2 1 3\no empty\no repeated\nf 3 1 2\n"
    );
    let limits = ImportLimits {
        max_vertices: 6,
        ..Default::default()
    };
    let importer = Importer::default().with_limits(limits);
    let report = importer.read_bytes("groups.obj", input.as_bytes()).unwrap();
    let scene = report.scene;
    let [first, second] = scene.meshes.as_slice() else {
        panic!("expected two populated objects");
    };
    assert_eq!(first.name, second.name);
    assert_eq!(second.metadata["obj:ordinal"], MetadataValue::Uint(2));
    assert_eq!(scene.roots, [NodeId(0), NodeId(1)]);
    assert_eq!(scene.mesh_instances[1].mesh, MeshId(1));
    assert_eq!(first.primitives.len(), 1);
    let primitive = &first.primitives[0];
    assert_eq!(primitive.positions.len(), 3);
    assert_eq!(primitive.face_count(), 3);
    assert_eq!(
        primitive.metadata["obj:group0_names"],
        MetadataValue::String("front shared".into())
    );
    assert_eq!(
        primitive.metadata["obj:group1_names"],
        MetadataValue::String("back shared".into())
    );
    assert_eq!(
        primitive.metadata["obj:group2_names"],
        MetadataValue::String(String::new())
    );
    assert_eq!(
        primitive.metadata["obj:group2_start"],
        MetadataValue::Uint(2)
    );
    let error = importer
        .with_limits(ImportLimits {
            max_vertices: 5,
            ..limits
        })
        .read_bytes("groups.obj", input.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "vertices",
            actual: 6,
            maximum: 5
        }
    ));
}

#[test]
fn obj_group_names_spend_the_input_byte_budget() {
    let input = format!("{POSITIONS}g front\nf 1 2 3\n");
    let limits = ImportLimits {
        max_total_bytes: input.len() as u64 + 4,
        ..ImportLimits::default()
    };
    let error = Importer::default()
        .with_limits(limits)
        .read_bytes("group.obj", input.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "OBJ group name bytes",
            actual,
            maximum,
        } if (*actual, *maximum) == (input.len() as u64 + 5, limits.max_total_bytes)
    ));
}

#[test]
fn obj_partial_channels_are_filled_only_in_lenient_mode() {
    let input = format!("{POSITIONS}vt 0.5\nvn 0 0 1\nf 1/1/1 2//1 3/1\n");
    let report = baozi::load_bytes("partial.obj", input.as_bytes()).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.texcoords[0].values,
        TexcoordValues::Vec2(vec![[0.5, 0.0], [0.0; 2], [0.5, 0.0]])
    );
    assert_eq!(
        primitive.normals.as_ref().unwrap().values,
        [[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0; 3]]
    );
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect::<Vec<_>>(),
        ["obj.partial_texcoord_channel", "obj.partial_normal_channel"]
    );
    let error = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("partial.obj", input.as_bytes())
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::InvalidData { location: Some(location), .. } if location.line == Some(6))
    );
}

#[test]
fn obj_rejects_malformed_references_and_checks_expanded_lines() {
    for statement in [
        "p 1/1",
        "l 1/ 2",
        "l 1//1 2",
        "f 1 2",
        "f 0 2 3",
        "f -4 2 3",
        "f 1 2 4",
        "f 1/1/1/1 2 3",
        "f 1 2 3 \\",
        "s -1\nf 1 2 3",
    ] {
        let input = format!("{POSITIONS}{statement}\n");
        let error = baozi::load_bytes("broken.obj", input.as_bytes()).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::InvalidData { location: Some(location), .. } if location.line == Some(4)),
            "{statement}: {error}"
        );
    }
    let source = format!("{POSITIONS}l 1 2 3\n");
    let error = Importer::default()
        .with_limits(ImportLimits {
            max_indices: 3,
            ..Default::default()
        })
        .read_bytes("line.obj", source.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "indices",
            actual: 4,
            maximum: 3
        }
    ));
}

#[test]
fn obj_lenient_smoothing_aliases_and_bare_directive_set_face_groups() {
    let input = format!(
        "{POSITIONS}s 7\nf 1 2 3\ns OFF\nf 1 2 3\ns on\nf 1 2 3\ns Off\nf 1 2 3\ns ON\nf 1 2 3\ns # reset\nf 1 2 3\n"
    );
    let report = baozi::load_bytes("smoothing.obj", input.as_bytes()).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.smoothing_groups.as_deref(),
        Some(&[7, 0, 1, 0, 1, 0][..])
    );

    for alias in ["OFF", "Off", "on", "ON", ""] {
        let input = format!("{POSITIONS}s {alias}\nf 1 2 3\n");
        let error = Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("smoothing.obj", input.as_bytes())
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::InvalidData { location: Some(location), .. } if location.line == Some(4)
        ));
    }
}

#[test]
fn obj_material_library_prefers_the_full_unquoted_path() {
    let input =
        format!("mtllib  red.mtl blue.mtl  # whole filename\n{POSITIONS}usemtl paint\nf 1 2 3\n");
    let source = AssetPath::new("models/model.obj").unwrap();
    let library = AssetPath::new("models/red.mtl blue.mtl").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), input.as_bytes());
    io.insert(library.clone(), &b"newmtl paint\nKd 0 1 0\n"[..]);
    for name in ["models/red.mtl", "models/blue.mtl"] {
        io.insert(
            AssetPath::new(name).unwrap(),
            &b"newmtl paint\nKd 1 0 0\n"[..],
        );
    }
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &source)
        .unwrap();
    assert_eq!(
        report.loaded_assets().collect::<Vec<_>>(),
        [&source, &library]
    );
    assert_eq!(
        report.scene.materials[0].legacy.unwrap().diffuse,
        [0., 1., 0.]
    );
}

#[test]
fn obj_tokenized_libraries_open_each_kit_directly() {
    use std::sync::Mutex;

    struct RecordedIo {
        files: MemoryAssetIo,
        opened: Mutex<Vec<AssetPath>>,
    }

    impl AssetIo for RecordedIo {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            self.opened.lock().unwrap().push(path.clone());
            self.files.open(path)
        }
    }

    let source = AssetPath::new("models/model.obj").unwrap();
    let red = AssetPath::new("models/KitA/red.mtl").unwrap();
    let importer = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(ObjMaterialOptions {
            tokenize_mtllib: true,
            ..Default::default()
        });
    for (args, blue_reference, blue_first) in [
        ("KitA/red.mtl KitB/blue.mtl", "KitB/blue.mtl", false),
        (
            "\"KitB/Blue #2 \\\n Coat.mtl\" KitA/red.mtl # comment",
            "KitB/Blue #2 Coat.mtl",
            true,
        ),
    ] {
        let blue = source.resolve_from_file(blue_reference).unwrap();
        let input =
            format!("mtllib {args}\n{POSITIONS}usemtl red\nf 1 2 3\nusemtl blue\nf 1 3 2\n");
        let mut files = MemoryAssetIo::new();
        files.insert(source.clone(), input.as_bytes());
        files.insert(red.clone(), &b"newmtl red\nKd 1 0 0\n"[..]);
        files.insert(blue.clone(), &b"newmtl blue\nKd 0 0 1\n"[..]);
        let io = RecordedIo {
            files,
            opened: Mutex::default(),
        };
        let expected = if blue_first {
            [&source, &blue, &red]
        } else {
            [&source, &red, &blue]
        };

        let report = importer.read_asset(&io, &source).unwrap();
        assert!(report.missing_assets().next().is_none());
        assert_eq!(
            report
                .scene
                .materials
                .iter()
                .map(|material| material.legacy.unwrap().diffuse)
                .collect::<Vec<_>>(),
            [[1., 0., 0.], [0., 0., 1.]],
        );
        let opened = std::mem::take(&mut *io.opened.lock().unwrap());
        assert_eq!(opened.iter().collect::<Vec<_>>(), expected);

        let dependencies = importer.list_dependencies_asset(&io, &source).unwrap();
        assert_eq!(
            dependencies
                .iter()
                .map(|dependency| dependency.resolved.as_ref().unwrap())
                .collect::<Vec<_>>(),
            expected[1..],
        );
        let opened = io.opened.into_inner().unwrap();
        assert_eq!(opened.iter().collect::<Vec<_>>(), expected);
    }
}

#[test]
fn obj_tokenized_libraries_require_complete_quoted_operands() {
    let importer = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(ObjMaterialOptions {
            tokenize_mtllib: true,
            ..Default::default()
        });
    for args in ["\"\"", "\"unclosed.mtl", "\"a.mtl\"b.mtl", "a\"b.mtl"] {
        let input = format!("mtllib {args}\n{POSITIONS}f 1 2 3\n");
        let error = importer
            .read_bytes("model.obj", input.as_bytes())
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        assert_eq!(error.location().unwrap().line, Some(1));
    }
}

#[test]
fn obj_material_library_quotes_protect_spaces_and_comment_markers() {
    let input = format!(
        "mtllib \"My \\\nModel #1.mtl\" # trailing comment\n{POSITIONS}usemtl paint\nf 1 2 3\n"
    );
    let source = AssetPath::new("models/model.obj").unwrap();
    let library = AssetPath::new("models/My Model #1.mtl").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), input.as_bytes());
    io.insert(library.clone(), &b"newmtl paint\n"[..]);
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let report = importer.read_asset(&io, &source).unwrap();
    assert_eq!(
        report.loaded_assets().collect::<Vec<_>>(),
        [&source, &library]
    );
    io.remove(&library).unwrap();
    let error = importer.read_asset(&io, &source).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::Asset { path, source: IoError::Io(io) }
            if *path == library && io.kind() == std::io::ErrorKind::NotFound
    ));
    let io_error = error.source().unwrap().downcast_ref::<IoError>().unwrap();
    assert!(std::ptr::eq(error.io_error().unwrap(), io_error));
    let cause = io_error
        .source()
        .unwrap()
        .downcast_ref::<std::io::Error>()
        .unwrap();
    assert!(matches!(io_error, IoError::Io(io) if std::ptr::eq(io, cause)));

    let location = error.location().unwrap();
    assert_eq!(location.path.as_ref(), Some(&source));
    assert_eq!((location.line, location.column), (Some(1), Some(1)));
    assert_eq!(location.byte_span, Some(0..input.find('\n').unwrap()));
    assert_eq!(error.to_string(), format!("{} at {location}", error.kind()));

    let no_backend = importer
        .read_bytes(source.as_str(), input.as_bytes())
        .unwrap_err();
    assert!(matches!(
        no_backend.kind(),
        ImportErrorKind::Reference {
            source: IoError::NoBackend,
            ..
        }
    ));
    assert_eq!(no_backend.location(), Some(location));
}

#[test]
fn obj_material_library_falls_back_only_on_unquoted_not_found() {
    struct CombinedPathError<'a> {
        io: &'a MemoryAssetIo,
        error: fn() -> IoError,
    }

    impl AssetIo for CombinedPathError<'_> {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            if path.as_str() == "models/red.mtl blue.mtl" {
                return Err((self.error)());
            }
            self.io.open(path)
        }
    }

    let input = format!(
        "mtllib red.mtl blue.mtl\n{POSITIONS}usemtl red\nf 1 2 3\nusemtl blue\nf 1 3 2\n\
         mtllib red.mtl blue.mtl\n"
    );
    let source = AssetPath::new("models/model.obj").unwrap();
    let red = AssetPath::new("models/red.mtl").unwrap();
    let blue = AssetPath::new("models/blue.mtl").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), input.as_bytes());
    io.insert(red.clone(), &b"newmtl red\nKd 1 0 0\n"[..]);
    io.insert(blue.clone(), &b"newmtl blue\nKd 0 0 1\n"[..]);

    let limits = ImportLimits {
        max_files: 3,
        ..Default::default()
    };
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = Importer::default()
            .with_mode(mode)
            .with_limits(limits)
            .read_asset(&io, &source)
            .unwrap();
        assert_eq!(
            report.loaded_assets().collect::<Vec<_>>(),
            [&source, &red, &blue]
        );
        assert!(report.diagnostics.is_empty());
        assert_eq!(
            report.scene.materials[1].legacy.unwrap().diffuse,
            [0., 0., 1.]
        );
    }
    let error = Importer::default()
        .with_limits(ImportLimits {
            max_files: 2,
            ..limits
        })
        .read_asset(&io, &source)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "files",
            maximum: 2,
            ..
        }
    ));

    let lenient = Importer::default().with_limits(limits);
    let denied = CombinedPathError {
        io: &io,
        error: || IoError::ExternalDenied,
    };
    let error = lenient.read_asset(&denied, &source).unwrap_err();
    assert!(matches!(error.io_error(), Some(IoError::ExternalDenied)));
    let no_backend = CombinedPathError {
        io: &io,
        error: || IoError::NoBackend,
    };
    let report = lenient.read_asset(&no_backend, &source).unwrap();
    assert_eq!(report.loaded_assets().collect::<Vec<_>>(), [&source]);
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|item| item.code == "obj.mtl_unavailable")
            .count(),
        2
    );
}

#[test]
fn obj_lenient_texture_turbulence_accepts_short_tuples_without_changing_mm() {
    let input = format!("mtllib paint.mtl\n{POSITIONS}vt 0 0\nusemtl paint\nf 1/1 2/1 3/1\n");
    let source = AssetPath::new("model.obj").unwrap();
    let library = AssetPath::new("paint.mtl").unwrap();
    let tile = AssetPath::new("tile.png").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), input.as_bytes());
    io.insert(tile.clone(), &b"encoded tile"[..]);
    for (options, keeps_map) in [
        ("-t -0.5", true),
        ("-t -1 0.25 -clamp on", true),
        ("-t", false),
        ("-mm -0.125", false),
    ] {
        let mtl = format!("newmtl paint\nmap_Kd {options} tile.png\n");
        io.insert(library.clone(), mtl.as_bytes());
        let report = Importer::default().read_asset(&io, &source).unwrap();
        let scene = &report.scene;
        let bindings = &scene.materials[0].bindings;
        assert_eq!(bindings.len(), usize::from(keeps_map), "{options}");
        assert_eq!(
            report.diagnostics[0].code,
            "obj.mtl_unsupported_texture_option"
        );
        if keeps_map {
            assert_eq!(
                report.loaded_assets().collect::<Vec<_>>(),
                [&source, &library, &tile]
            );
            assert_eq!(report.diagnostics.len(), 1);
        } else {
            assert_eq!(
                report.loaded_assets().collect::<Vec<_>>(),
                [&source, &library]
            );
            assert_eq!(report.diagnostics[1].code, "obj.mtl_bad_map");
        }
    }
}

#[test]
fn obj_uses_material_order_from_geometry_and_resolves_late_libraries() {
    let input = format!(
        "{POSITIONS}usemtl red\nf 1 2 3\nusemtl unused\nusemtl red\nf 2 3 1\nusemtl blue\nf 1 3 2\nusemtl\nf 3 2 1\nmtllib palette.mtl ./palette.mtl\n"
    );
    let source = AssetPath::new("models/model.obj").unwrap();
    let library = AssetPath::new("models/palette.mtl").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), input.as_bytes());
    io.insert(
        library.clone(),
        &b"newmtl blue\nKd 0 0 1\nnewmtl unused\nKd 0 1 0\nnewmtl red\nKd 1 0 0\n"[..],
    );
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &source)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        report.loaded_assets().collect::<Vec<_>>(),
        [&source, &library]
    );
    let scene = report.scene;
    assert_eq!(scene.materials.len(), 2);
    assert_eq!(scene[MaterialId(0)].name.as_deref(), Some("red"));
    assert_eq!(
        scene[MaterialId(1)].legacy.unwrap().diffuse,
        [0.0, 0.0, 1.0]
    );
    let [red, blue, unassigned] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected three ordered material runs");
    };
    assert_eq!(red.material, Some(MaterialId(0)));
    assert_eq!(red.face_count(), 2);
    assert_eq!(blue.material, Some(MaterialId(1)));
    assert_eq!(unassigned.material, None);
}

#[test]
fn obj_point_probe_and_source_space_override() {
    let importer = ObjImporter;
    assert_eq!(size_of::<ObjImporter>(), 0);
    let probe = ProbeInput::new(b"v 0 0 0\np 1\n", None, None);
    assert_eq!(importer.can_read(&probe), MatchConfidence::High);
    assert_eq!(
        importer.can_read(&ProbeInput::new(b"o part\ng shared\ns 1\n", None, None)),
        MatchConfidence::None
    );
    let space = SceneSpace {
        up_axis: Some(Axis::PosZ),
        unit_scale_to_meters: Some(0.01),
        uv_origin: Some(UvOrigin::TopLeft),
        ..SceneSpace::UNKNOWN
    };
    let report = Importer::default()
        .with_option(ObjOptions {
            source_space: space,
        })
        .read_bytes("point.data", b"v 1 2 3\np 1\n")
        .unwrap();
    assert_eq!(report.scene.space, space);
    assert_eq!(
        report.scene.meshes[0].primitives[0].positions.get_f32(0),
        [1.0, 2.0, 3.0]
    );
}
