use std::io::{self, Write};

use baozi_export::{CancellationToken, ExportErrorKind, ExportOptions};

use super::super::layer::{Field, Layer, PropertyValue, Value};
use super::write;
use crate::tests::with_context;

#[test]
fn write_only_sink_gets_deterministic_crate_sections() {
    with_context(&ExportOptions::new(), |ctx| {
        let layer = fixture();
        let mut first = Vec::new();
        write(&layer, ctx, &mut first)?;
        let mut second = ShortSink(Vec::new());
        write(&layer, ctx, &mut second)?;
        assert_eq!(first, second.0);

        assert_eq!(&first[..16], b"PXR-USDC\0\x08\0\0\0\0\0\0");
        let toc = word(&first[16..]) as usize;
        assert_eq!(word(&first[toc..]), 6);
        assert_eq!(first.len(), toc + 8 + 6 * 32);
        let mut prior_end = None;
        for (entry, name) in first[toc + 8..].as_chunks::<32>().0.iter().zip([
            "TOKENS",
            "STRINGS",
            "FIELDS",
            "FIELDSETS",
            "PATHS",
            "SPECS",
        ]) {
            assert_eq!(&entry[..name.len()], name.as_bytes());
            assert!(entry[name.len()..16].iter().all(|&byte| byte == 0));
            let start = word(&entry[16..]) as usize;
            let length = word(&entry[24..]) as usize;
            assert!(start > 88 && length >= 8);
            if let Some(previous) = prior_end {
                assert_eq!(start, previous);
            }
            prior_end = Some(start + length);
        }
        assert_eq!(prior_end, Some(toc));
        Ok(())
    })
    .unwrap();
}

#[test]
fn malformed_time_codes_or_tokens_are_rejected_before_output() {
    for (name, samples) in [
        ("inputs:roughness", vec![(1.0, 0.25), (1.0, 0.75)]),
        ("inputs:roughness", vec![(f64::NAN, 0.25)]),
        ("inputs:\0roughness", vec![(1.0, 0.25)]),
    ] {
        let mut layer = Layer::default();
        let prim = layer.add_prim(None, "Test", "Shader");
        layer.prims[prim].property(
            name,
            PropertyValue::Attribute {
                type_name: "float",
                uniform: false,
                default: None,
                samples: samples
                    .into_iter()
                    .map(|(time, value)| (time, Value::Float(value)))
                    .collect(),
                connection: None,
            },
        );
        assert_rejected(layer);
    }
}

#[test]
fn dangling_path_can_be_referenced_without_creating_a_spec() {
    with_context(&ExportOptions::new(), |ctx| {
        let mut layer = Layer::default();
        let prim = layer.add_prim(None, "Root", "Xform");
        layer.prims[prim].relationship("binding", vec!["/Unwritten/Leaf".into()]);
        let mut bytes = Vec::new();
        write(&layer, ctx, &mut bytes)?;
        let toc = word(&bytes[16..]) as usize;
        let paths = word(&bytes[toc + 8 + 4 * 32 + 16..]) as usize;
        let specs = word(&bytes[toc + 8 + 5 * 32 + 16..]) as usize;
        assert_eq!(word(&bytes[paths..]), 5);
        assert_eq!(word(&bytes[specs..]), 3);
        Ok(())
    })
    .unwrap();
}

#[test]
fn cancellation_during_large_body_stops_before_the_tables() {
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    layer.prims[mesh].attribute(
        "points",
        "point3f[]",
        Value::Vec3s(vec![[1.0, 2.0, 3.0]; 100_000]),
    );
    let token = CancellationToken::new();
    let options = ExportOptions::new().with_cancellation(token.clone());
    let error = with_context(&options, move |ctx| {
        let mut sink = CancellingSink { token, bytes: 0 };
        let error = write(&layer, ctx, &mut sink).unwrap_err();
        assert!(sink.bytes > 0 && sink.bytes < 100_000 * 12);
        Err(error)
    })
    .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
}

fn assert_rejected(layer: Layer) {
    let error = with_context(&ExportOptions::new(), move |ctx| {
        let mut bytes = Vec::new();
        let error = write(&layer, ctx, &mut bytes).unwrap_err();
        assert!(bytes.is_empty());
        Err(error)
    })
    .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
}

fn word(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes[..8].try_into().unwrap())
}

struct ShortSink(Vec<u8>);

impl Write for ShortSink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(&bytes[..bytes.len().min(31)])
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct CancellingSink {
    bytes: usize,
    token: CancellationToken,
}

impl Write for CancellingSink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes += bytes.len();
        self.token.cancel();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn fixture() -> Layer {
    let mut layer = Layer::default();
    layer.metadata.extend([
        Field::new("defaultPrim", Value::Token("Rig".into())),
        Field::new("upAxis", Value::Token("Y".into())),
        Field::new("metersPerUnit", Value::Double(1.0)),
        Field::new("startTimeCode", Value::Double(1.0)),
        Field::new("endTimeCode", Value::Double(24.0)),
        Field::new("timeCodesPerSecond", Value::Double(24.0)),
    ]);
    let root = layer.add_prim(None, "Rig", "SkelRoot");
    let mesh = layer.add_prim(Some(root), "Panel", "Mesh");
    let skeleton = layer.add_prim(Some(root), "Skeleton", "Skeleton");
    let material = layer.add_prim(Some(root), "Paint", "Material");
    let motion = layer.add_prim(Some(skeleton), "Motion", "SkelAnimation");
    let shader = layer.add_prim(Some(material), "Preview", "Shader");

    let mesh = &mut layer.prims[mesh];
    mesh.metadata.push(Field::new(
        "apiSchemas",
        Value::PrependedTokens(vec!["SkelBindingAPI".into(), "MaterialBindingAPI".into()]),
    ));
    mesh.relationship("skel:skeleton", vec!["/Rig/Skeleton".into()]);
    mesh.relationship("material:binding", vec!["/Rig/Paint".into()]);
    mesh.attribute("subdivisionScheme", "token", Value::Token("none".into()));
    mesh.attribute("faceVertexCounts", "int[]", Value::Ints(vec![3]));
    mesh.attribute("faceVertexIndices", "int[]", Value::Ints(vec![0, 1, 2]));
    mesh.attribute(
        "points",
        "point3f[]",
        Value::Vec3s(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
    );
    for (name, value, type_name) in [
        ("primvars:skel:jointIndices", Value::Ints(vec![1]), "int[]"),
        (
            "primvars:skel:jointWeights",
            Value::Floats(vec![1.0]),
            "float[]",
        ),
    ] {
        mesh.attribute(name, type_name, value).metadata.extend([
            Field::new("elementSize", Value::Int(1)),
            Field::new("interpolation", Value::Token("constant".into())),
        ]);
    }
    mesh.attribute(
        "primvars:skel:geomBindTransform",
        "matrix4d",
        Value::Matrix(translation(2.0)),
    );
    let skeleton = &mut layer.prims[skeleton];
    skeleton.metadata.push(Field::new(
        "apiSchemas",
        Value::PrependedTokens(vec!["SkelBindingAPI".into()]),
    ));
    skeleton.relationship("skel:animationSource", vec!["/Rig/Skeleton/Motion".into()]);
    skeleton.attribute(
        "joints",
        "token[]",
        Value::Tokens(vec!["Root".into(), "Root/Child".into()]),
    );
    for name in ["bindTransforms", "restTransforms"] {
        skeleton.attribute(
            name,
            "matrix4d[]",
            Value::Matrices(vec![translation(0.0), translation(1.0)]),
        );
    }
    let motion = &mut layer.prims[motion];
    motion.attribute(
        "joints",
        "token[]",
        Value::Tokens(vec!["Root/Child".into()]),
    );
    motion.property(
        "translations",
        PropertyValue::Attribute {
            type_name: "float3[]",
            uniform: false,
            default: None,
            samples: vec![
                (1.0, Value::Vec3s(vec![[1.0, 0.0, 0.0]])),
                (24.0, Value::Vec3s(vec![[1.0, 0.75, 0.0]])),
            ],
            connection: None,
        },
    );
    motion.attribute(
        "rotations",
        "quatf[]",
        Value::Quats(vec![[0.923_879_5, 0.0, 0.0, 0.382_683_43]]),
    );
    motion.attribute(
        "scales",
        "half3[]",
        Value::Half3s(vec![[0x3c00, 0x3e00, 0x3c00]]),
    );

    layer.prims[material].property(
        "outputs:surface",
        PropertyValue::Attribute {
            type_name: "token",
            uniform: false,
            default: None,
            samples: Vec::new(),
            connection: Some("/Rig/Paint/Preview.outputs:surface".into()),
        },
    );
    let shader = &mut layer.prims[shader];
    shader.attribute("info:id", "token", Value::Token("UsdPreviewSurface".into()));
    shader.attribute(
        "inputs:diffuseColor",
        "color3f",
        Value::Vec3([0.2, 0.4, 0.7]),
    );
    shader.property(
        "outputs:surface",
        PropertyValue::Attribute {
            type_name: "token",
            uniform: false,
            default: None,
            samples: Vec::new(),
            connection: None,
        },
    );
    layer
}

fn translation(x_offset: f64) -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x_offset, 0.0, 0.0, 1.0,
    ]
}
