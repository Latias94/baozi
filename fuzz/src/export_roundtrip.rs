//! Round-trip bounded imported scenes through the glTF, GLB, and 3MF exporters.

use std::sync::OnceLock;

use baozi::{
    ImportLimits, ImportMode, Importer,
    export::{ExportErrorKind, ExportMode, Exporter, formats::GltfCompression},
    formats::{gltf::GltfImporter, threemf::ThreeMfImporter},
    import::ImportErrorKind,
};

use crate::support::{
    PARSER_LIMITS, assert_scene_reads, importer, read_3mf, read_collada, read_fbx, read_gltf,
    read_obj, read_ply, read_stl, read_usd,
};

const READBACK_LIMITS: ImportLimits = ImportLimits {
    max_file_bytes: 1024 * 1024,
    max_total_bytes: 2 * 1024 * 1024,
    max_image_bytes: 1024 * 1024,
    max_vertices: 4 * PARSER_LIMITS.max_vertices,
    max_indices: 4 * PARSER_LIMITS.max_indices,
    max_meshes: 4 * PARSER_LIMITS.max_meshes,
    max_nodes: 4 * PARSER_LIMITS.max_nodes,
    max_depth: PARSER_LIMITS.max_depth + 4,
    max_files: 64,
    max_diagnostics: PARSER_LIMITS.max_diagnostics,
};

pub fn run(data: &[u8]) -> bool {
    let Some((&control, source)) = data.split_first() else {
        return false;
    };
    let import_mode = if control & 0x10 == 0 {
        ImportMode::Lenient
    } else {
        ImportMode::Strict
    };
    let report = match control & 7 {
        0 => read_gltf(source, import_mode),
        1 => read_obj(source, import_mode),
        2 => read_ply(source, import_mode),
        3 => read_stl(source, import_mode),
        4 => read_3mf(source, import_mode),
        5 => read_fbx(source, import_mode),
        6 => read_collada(source, import_mode),
        _ => read_usd(source, import_mode),
    };
    let Ok(report) = report else {
        return false;
    };
    assert_scene_reads(&report.scene);

    let name = match (control >> 6, control & 8) {
        (3, _) => "roundtrip.3mf",
        (_, 0) => "roundtrip.glb",
        _ => "roundtrip.gltf",
    };
    let bytes = match exporter(control).export_to_bytes(name, &report.scene) {
        Ok((bytes, _)) => bytes,
        Err(error) => {
            assert!(
                !matches!(error.kind(), ExportErrorKind::Validation(_)),
                "export violated scene invariants: {error}"
            );
            return false;
        }
    };

    static GLTF_READBACK: OnceLock<Importer> = OnceLock::new();
    static THREE_MF_READBACK: OnceLock<Importer> = OnceLock::new();
    let readback = if control >> 6 == 3 {
        THREE_MF_READBACK.get_or_init(|| {
            importer(ThreeMfImporter, READBACK_LIMITS).with_mode(ImportMode::Strict)
        })
    } else {
        GLTF_READBACK
            .get_or_init(|| importer(GltfImporter, READBACK_LIMITS).with_mode(ImportMode::Strict))
    };
    match readback.read_bytes(name, &bytes) {
        Ok(report) => assert_scene_reads(&report.scene),
        Err(error) if matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }) => {
            return false;
        }
        Err(error) => panic!("could not read exported {name} with control {control:#04x}: {error}"),
    }
    true
}

fn exporter(control: u8) -> &'static Exporter {
    static EXPORTERS: OnceLock<[[Exporter; 2]; 3]> = OnceLock::new();
    let exporters = EXPORTERS.get_or_init(|| {
        [
            GltfCompression::None,
            GltfCompression::Quantized,
            GltfCompression::Meshopt,
        ]
        .map(|compression| {
            [ExportMode::Lenient, ExportMode::Strict]
                .map(|mode| Exporter::default().with_mode(mode).with_option(compression))
        })
    });
    let compression = usize::from((control >> 6) % 3);
    &exporters[compression][usize::from(control & 0x20 != 0)]
}

#[cfg(test)]
#[test]
fn corpus_reaches_each_export_writer_and_strict_readback() {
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

#[cfg(test)]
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
            assert_eq!(exporter(input[0]).option(), Some(&compression));
            assert!(run(&input), "control byte {:#04x}", input[0]);
            input[0] |= 0x20;
            assert_eq!(
                run(&input),
                strict_success,
                "control byte {:#04x}",
                input[0]
            );
        }
    }
}

#[cfg(test)]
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
