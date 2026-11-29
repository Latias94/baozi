#![cfg(any(feature = "format-gltf", feature = "format-obj"))]

use baozi::{AssetPath, DependencyKind, Importer, MemoryAssetIo};

#[cfg(feature = "format-gltf")]
#[test]
fn gltf_lists_url_references_without_loading_buffers_or_geometry() {
    let importer = Importer::default();
    let name = "https://cdn.example.org/models/example.gltf";
    let bytes = br#"{
      "asset":{"version":"2.0"}, "scene":0,
      "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
      "buffers":[{"uri":"mesh.bin","byteLength":16},{"uri":"data:,A","byteLength":1}],
      "images":[{"uri":"../textures/a%20b.png?v=1"},{"uri":"data:,A"}],
      "meshes":[{"primitives":[{"attributes":{"POSITION":90}}]}]
    }"#;
    let path = AssetPath::new(name).unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), bytes.as_slice());
    let dependencies = importer.list_dependencies_asset(&io, &path).unwrap();
    let [buffer, image] = dependencies.as_slice() else {
        panic!("{dependencies:?}");
    };
    assert_eq!(buffer.kind, DependencyKind::Buffer);
    assert_eq!(buffer.reference, "mesh.bin");
    assert_eq!(
        buffer.resolved.as_ref().unwrap().as_str(),
        "https://cdn.example.org/models/mesh.bin"
    );
    assert_eq!(image.kind, DependencyKind::Image);
    assert_eq!(
        image.resolved.as_ref().unwrap().as_str(),
        "https://cdn.example.org/textures/a%20b.png?v=1"
    );
    assert_eq!(
        importer.list_dependencies_bytes(name, bytes).unwrap(),
        dependencies
    );
    assert!(importer.read_asset(&io, &path).is_err());
}

#[cfg(feature = "format-obj")]
#[test]
fn obj_discovery_follows_material_libraries_when_they_become_available() {
    let importer = Importer::default();
    let path = AssetPath::new("model/car.obj").unwrap();
    let object = b"mtllib red.mtl blue.mtl\nmtllib \"paint/a # coat.mtl\"\nf invalid/geometry\n";
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), object.as_slice());
    let first = importer.list_dependencies_asset(&io, &path).unwrap();
    assert_eq!(
        first
            .iter()
            .map(|entry| entry.reference.as_str())
            .collect::<Vec<_>>(),
        ["red.mtl", "blue.mtl", "paint/a # coat.mtl"]
    );
    assert!(
        first
            .iter()
            .all(|entry| entry.kind == DependencyKind::MaterialLibrary)
    );
    assert_eq!(
        first,
        importer
            .list_dependencies_bytes(path.as_str(), object)
            .unwrap()
    );

    io.insert(
        AssetPath::new("model/paint/a # coat.mtl").unwrap(),
        b"newmtl coating\nmap_Kd -s 1 1 1 \\\n\"../photos/coating #1.png\"\n".as_slice(),
    );
    let second = importer.list_dependencies_asset(&io, &path).unwrap();
    let image = second
        .iter()
        .find(|entry| entry.kind == DependencyKind::Image)
        .unwrap();
    assert_eq!(image.reference, "../photos/coating #1.png");
    assert_eq!(
        image.resolved.as_ref().unwrap().as_str(),
        "model/photos/coating #1.png"
    );
}

#[cfg(feature = "format-obj")]
#[test]
fn obj_url_discovers_and_imports_multiple_material_libraries() {
    let importer = Importer::default().with_mode(baozi::ImportMode::Strict);
    let path = AssetPath::new("https://cdn.example.org/models/car.obj?v=1#preview").unwrap();
    let red_path = AssetPath::new("https://cdn.example.org/models/red.mtl").unwrap();
    let blue_path = AssetPath::new("https://cdn.example.org/models/blue.mtl").unwrap();
    let image_path =
        AssetPath::new("https://cdn.example.org/textures/blue%20coat.png?v=2").unwrap();
    let object = b"mtllib red.mtl blue.mtl\n\
                   v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\n\
                   usemtl red\nf 1/1 2/1 3/1\nusemtl blue\nf 1/1 3/1 2/1\n";
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), object.as_slice());

    let first = importer.list_dependencies_asset(&io, &path).unwrap();
    let [red, blue] = first.as_slice() else {
        panic!("{first:?}");
    };
    for (entry, reference, resolved) in
        [(red, "red.mtl", &red_path), (blue, "blue.mtl", &blue_path)]
    {
        assert_eq!(entry.reference, reference);
        assert_eq!(entry.resolved.as_ref(), Some(resolved));
        assert_eq!(entry.kind, DependencyKind::MaterialLibrary);
    }
    assert_eq!(
        importer
            .list_dependencies_bytes(path.as_str(), object)
            .unwrap(),
        first
    );

    io.insert(red_path.clone(), b"newmtl red\nKd 1 0 0\n".as_slice());
    io.insert(
        blue_path.clone(),
        b"newmtl blue\nKd 0 0 1\nmap_Kd ../textures/blue%20coat.png?v=2\n".as_slice(),
    );
    let second = importer.list_dependencies_asset(&io, &path).unwrap();
    let [libraries @ .., image] = second.as_slice() else {
        panic!("{second:?}");
    };
    assert_eq!(libraries, first.as_slice());
    assert_eq!(image.kind, DependencyKind::Image);
    assert_eq!(image.reference, "../textures/blue%20coat.png?v=2");
    assert_eq!(image.resolved.as_ref(), Some(&image_path));

    io.insert(image_path.clone(), b"encoded image bytes".as_slice());
    let report = importer.read_asset(&io, &path).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        report.loaded_assets().cloned().collect::<Vec<_>>(),
        [path, red_path, blue_path, image_path]
    );
    let [red, blue] = report.scene.materials.as_slice() else {
        panic!("expected two imported materials");
    };
    assert_eq!(red.legacy.unwrap().diffuse, [1., 0., 0.]);
    assert_eq!(blue.legacy.unwrap().diffuse, [0., 0., 1.]);
}

#[cfg(feature = "format-obj")]
#[test]
fn obj_url_material_library_spaces_follow_uri_escaping() {
    use baozi::{ImportErrorKind, IoError, PathError};

    let importer = Importer::default();
    let path = AssetPath::new("https://cdn.example.org/models/car.obj").unwrap();
    let library_path = AssetPath::new("https://cdn.example.org/models/red.mtl%20blue.mtl").unwrap();
    let mut io = MemoryAssetIo::new();
    for object in [
        b"mtllib red.mtl%20blue.mtl\n".as_slice(),
        b"mtllib \"red.mtl%20blue.mtl\"\n".as_slice(),
    ] {
        io.insert(path.clone(), object);
        let dependencies = importer.list_dependencies_asset(&io, &path).unwrap();
        let [library] = dependencies.as_slice() else {
            panic!("{dependencies:?}");
        };
        assert_eq!(library.reference, "red.mtl%20blue.mtl");
        assert_eq!(library.resolved.as_ref(), Some(&library_path));
    }

    io.insert(path.clone(), b"mtllib \"red.mtl blue.mtl\"\n".as_slice());
    let error = importer.list_dependencies_asset(&io, &path).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::Reference {
            reference,
            source: IoError::Path(PathError::InvalidUri),
            ..
        } if reference == "red.mtl blue.mtl"
    ));
}
