use std::sync::mpsc;

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, CustomAttribute, CustomAttributeData,
    LogicalMesh, MaterialId, Primitive, TexcoordChannel, TexcoordValues, TopologyKind,
    TypedAttribute,
};

use baozi_export::{ExportError, ExportErrorKind, ExportMode, ExportOptions};

use super::{GeometryMap, write};
use crate::layer::{Field, Layer, Prim, Property, PropertyValue, Value};
use crate::tests::with_context;

fn triangle() -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )
}

pub(super) fn project(
    layer: &mut Layer,
    prim: usize,
    parts: Vec<Primitive>,
    material_paths: &[String],
    mode: ExportMode,
) -> (Result<GeometryMap, ExportError>, Vec<&'static str>) {
    let options = ExportOptions::new().with_mode(mode);
    let (send, receive) = mpsc::channel();
    let mut output = std::mem::take(layer);
    let mesh = LogicalMesh::new(parts);
    let material_paths = material_paths.to_vec();
    let report = with_context(&options, move |ctx| {
        let result = write(&mut output, prim, &mesh, &material_paths, false, false, ctx);
        assert!(send.send((output, result)).is_ok());
        Ok(())
    })
    .unwrap();
    let (output, result) = receive.try_recv().unwrap();
    *layer = output;
    (
        result,
        report
            .diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.code)
            .collect(),
    )
}

fn property<'a>(prim: &'a Prim, name: &str) -> &'a Property {
    prim.properties
        .iter()
        .find(|property| property.name == name)
        .unwrap_or_else(|| panic!("missing USD property {name}"))
}

fn attribute<'a>(prim: &'a Prim, name: &str, expected_type: &str) -> &'a Value {
    let PropertyValue::Attribute {
        type_name,
        default: Some(value),
        ..
    } = &property(prim, name).value
    else {
        panic!("{name} does not have a default value");
    };
    assert_eq!(*type_name, expected_type);
    value
}

fn token(fields: &[Field], key: &str, expected: &str) {
    assert!(fields.iter().any(|field| field.name == key
        && matches!(&field.value, Value::Token(value) if value == expected)));
}

fn assert_loss(result: Result<GeometryMap, ExportError>, code: &'static str) {
    assert!(matches!(
        result.err().expect("strict loss").kind(),
        ExportErrorKind::UnsupportedFeature { code: actual, .. } if *actual == code
    ));
}

#[test]
fn merges_triangle_and_polygon_faces_without_deduplicating_points() {
    let mut triangles = triangle();
    triangles.positions = vec![
        [0.0_f32, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [9.0, 0.0, 0.0],
    ]
    .into();
    triangles.indices = Some(vec![2, 0, 1, 2, 3, 0]);
    let mut polygon = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [0.0_f64, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]
        .into(),
    );
    polygon.indices = Some(vec![0, 1, 2, 3]);
    polygon.polygon_face_sizes = Some(vec![4]);
    let mut isolated = Primitive::new(TopologyKind::Triangles, vec![[11.0_f32, 0.0, 0.0]].into());
    isolated.indices = Some(Vec::new());
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    let (result, diagnostics) = project(
        &mut layer,
        mesh,
        vec![triangles, polygon, isolated],
        &[],
        ExportMode::Strict,
    );
    assert!(diagnostics.is_empty());
    assert_eq!(
        result.unwrap().sources,
        [
            (0, 0),
            (0, 1),
            (0, 2),
            (0, 3),
            (0, 4),
            (1, 0),
            (1, 1),
            (1, 2),
            (1, 3),
            (2, 0)
        ]
    );
    let prim = &layer.prims[mesh];
    assert!(
        matches!(attribute(prim, "points", "point3f[]"), Value::Vec3s(points)
        if points.len() == 10 && points[0] == points[5] && points[4][0] == 9.0 && points[9][0] == 11.0)
    );
    assert!(
        matches!(attribute(prim, "faceVertexCounts", "int[]"), Value::Ints(counts) if counts == &[3, 3, 4])
    );
    assert!(
        matches!(attribute(prim, "faceVertexIndices", "int[]"), Value::Ints(indices)
        if indices == &[2, 0, 1, 2, 3, 0, 5, 6, 7, 8])
    );
    assert!(matches!(&property(prim, "subdivisionScheme").value,
        PropertyValue::Attribute { uniform: true, default: Some(Value::Token(value)), .. } if value == "none"));
}

#[test]
fn writes_concrete_schema_and_interpolation_for_matching_domains() {
    let mut first = triangle();
    first.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    ));
    first.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Face,
        TexcoordValues::Vec2(vec![[0.25, 0.75]]),
    ));
    let mut volume_uv = TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec3(vec![[0.125, 0.25, 0.875]; 3]),
    );
    volume_uv.name = Some("Volume UV".into());
    first.texcoords.push(volume_uv);
    first.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::SrgbColor,
        vec![[0.75, 0.25, 0.5, 0.125]; 3],
    ));
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    let (result, _) = project(
        &mut layer,
        mesh,
        vec![first.clone(), first],
        &[],
        ExportMode::Strict,
    );
    result.unwrap();
    let prim = &layer.prims[mesh];
    token(
        &property(prim, "normals").metadata,
        "interpolation",
        "faceVarying",
    );
    token(
        &property(prim, "primvars:st").metadata,
        "interpolation",
        "uniform",
    );
    token(
        &property(prim, "primvars:st1").metadata,
        "interpolation",
        "vertex",
    );
    token(
        &property(prim, "primvars:displayColor").metadata,
        "colorSpace",
        "srgb_rec709",
    );
    token(
        &property(prim, "primvars:displayOpacity").metadata,
        "interpolation",
        "vertex",
    );
    assert!(
        property(prim, "primvars:st1")
            .metadata
            .iter()
            .any(|field| field.name == "displayName"
                && matches!(&field.value, Value::String(text) if text == "Volume UV"))
    );
    assert!(
        matches!(attribute(prim, "normals", "normal3f[]"), Value::Vec3s(values)
        if values == &[[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].repeat(2))
    );
    assert!(
        matches!(attribute(prim, "primvars:st", "texCoord2f[]"), Value::Vec2s(values)
        if values == &[[0.25, 0.75]; 2])
    );
    assert!(
        matches!(attribute(prim, "primvars:st1", "texCoord3f[]"), Value::Vec3s(values)
        if values == &[[0.125, 0.25, 0.875]; 6])
    );
    assert!(
        matches!(attribute(prim, "primvars:displayColor", "color3f[]"), Value::Vec3s(values)
        if values == &[[0.75, 0.25, 0.5]; 6])
    );
    assert!(
        matches!(attribute(prim, "primvars:displayOpacity", "float[]"), Value::Floats(values)
        if values == &[0.125; 6])
    );
}

#[test]
fn binds_all_faces_directly_and_mixed_faces_as_material_subsets() {
    for (assignments, family) in [
        ([Some(1), Some(1), Some(1)], None),
        ([Some(1), Some(0), Some(1)], Some("partition")),
        ([Some(1), None, Some(1)], Some("nonOverlapping")),
        ([None, None, None], None),
    ] {
        let mut layer = Layer::default();
        let mesh = layer.add_prim(None, "Mesh", "Mesh");
        layer.prims[mesh].metadata.push(Field::new(
            "apiSchemas",
            Value::PrependedTokens(vec!["SkelBindingAPI".into()]),
        ));
        let parts = assignments
            .into_iter()
            .map(|id| {
                let mut part = triangle();
                part.material = id.map(MaterialId);
                part
            })
            .collect();
        let paths = ["/Looks/Red".into(), "/Looks/Blue".into()];
        project(&mut layer, mesh, parts, &paths, ExportMode::Strict)
            .0
            .unwrap();
        let prim = &layer.prims[mesh];
        let has_binding = assignments[0].is_some();
        assert_eq!(
            prim.metadata
                .iter()
                .filter(|field| field.name == "apiSchemas")
                .count(),
            1
        );
        assert!(
            matches!(&prim.metadata[0].value, Value::PrependedTokens(schemas)
            if schemas.iter().any(|schema| schema == "SkelBindingAPI")
            && schemas.iter().any(|schema| schema == "MaterialBindingAPI") == has_binding)
        );
        if let Some(family) = family {
            assert!(
                matches!(attribute(prim, "subsetFamily:materialBind:familyType", "token"),
                Value::Token(value) if value == family)
            );
            let blue = layer.prims.iter().find(|subset| subset.properties.iter().any(
                |property| matches!(&property.value, PropertyValue::Relationship(targets) if targets == &["/Looks/Blue"])
            )).unwrap();
            assert_eq!(blue.parent, Some(mesh));
            assert_eq!(blue.schema, "GeomSubset");
            assert!(
                matches!(attribute(blue, "familyName", "token"), Value::Token(name) if name == "materialBind")
            );
            assert!(
                matches!(attribute(blue, "elementType", "token"), Value::Token(name) if name == "face")
            );
            assert!(
                matches!(attribute(blue, "indices", "int[]"), Value::Ints(indices) if indices == &[0, 2])
            );
            assert_eq!(layer.prims.len(), if family == "partition" { 3 } else { 2 });
        } else {
            assert_eq!(layer.prims.len(), 1);
            if has_binding {
                assert!(matches!(&property(prim, "material:binding").value,
                    PropertyValue::Relationship(targets) if targets == &["/Looks/Blue"]));
            } else {
                assert!(
                    prim.properties
                        .iter()
                        .all(|property| property.name != "material:binding")
                );
            }
        }
    }
}

#[test]
fn missing_normals_are_diagnosed_and_filled_with_geometric_normals() {
    let mut authored = triangle();
    authored.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 1.0, 0.0]; 3],
    ));
    let parts = vec![authored, triangle()];
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    assert_loss(
        project(&mut layer, mesh, parts.clone(), &[], ExportMode::Strict).0,
        "usd.missing_attribute",
    );
    let mesh = layer.add_prim(None, "Lenient", "Mesh");
    let (result, diagnostics) = project(&mut layer, mesh, parts, &[], ExportMode::Lenient);
    result.unwrap();
    assert_eq!(
        diagnostics,
        ["usd.missing_attribute", "usd.attribute_domain"]
    );
    let prim = &layer.prims[mesh];
    token(
        &property(prim, "normals").metadata,
        "interpolation",
        "faceVarying",
    );
    assert!(
        matches!(attribute(prim, "normals", "normal3f[]"), Value::Vec3s(values)
        if values == &[[0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]])
    );
}

#[test]
fn mixed_uv_domains_do_not_silently_change_in_strict_mode() {
    let mut first = triangle();
    first.indices = Some(vec![2, 0, 1]);
    first.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    ));
    let mut second = triangle();
    second.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Face,
        TexcoordValues::Vec2(vec![[0.5, 0.5]]),
    ));
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    assert_loss(
        project(
            &mut layer,
            mesh,
            vec![first.clone(), second.clone()],
            &[],
            ExportMode::Strict,
        )
        .0,
        "usd.attribute_domain",
    );
    let mesh = layer.add_prim(None, "Lenient", "Mesh");
    let (result, diagnostics) = project(
        &mut layer,
        mesh,
        vec![first, second, triangle()],
        &[],
        ExportMode::Lenient,
    );
    result.unwrap();
    assert!(diagnostics.contains(&"usd.missing_attribute"));
    assert!(diagnostics.contains(&"usd.attribute_domain"));
    let prim = &layer.prims[mesh];
    token(
        &property(prim, "primvars:st").metadata,
        "interpolation",
        "faceVarying",
    );
    assert!(
        matches!(attribute(prim, "primvars:st", "texCoord2f[]"), Value::Vec2s(values)
        if values == &[[0.0, 1.0], [0.0, 0.0], [1.0, 0.0], [0.5, 0.5], [0.5, 0.5], [0.5, 0.5],
            [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]])
    );
}

#[test]
fn narrowing_f64_is_reported_only_when_it_changes_coordinates() {
    let mut triangle = triangle();
    triangle.positions = vec![[f64::MAX, 1.0_f64.next_up(), -f64::MAX], [0.0; 3], [1.0; 3]].into();
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    assert_loss(
        project(
            &mut layer,
            mesh,
            vec![triangle.clone()],
            &[],
            ExportMode::Strict,
        )
        .0,
        "usd.position_precision",
    );
    let mesh = layer.add_prim(None, "Lenient", "Mesh");
    let (result, diagnostics) = project(&mut layer, mesh, vec![triangle], &[], ExportMode::Lenient);
    result.unwrap();
    assert_eq!(diagnostics, ["usd.position_precision"]);
    assert!(
        matches!(attribute(&layer.prims[mesh], "points", "point3f[]"), Value::Vec3s(points)
        if points[0] == [f32::MAX, 1.0, -f32::MAX])
    );
}

#[test]
fn unsupported_topology_leaves_the_existing_prim_and_no_source_points() {
    let line = Primitive::new(TopologyKind::Lines, vec![[0.0_f32; 3], [1.0; 3]].into());
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    let (result, diagnostics) = project(
        &mut layer,
        mesh,
        vec![line.clone()],
        &[],
        ExportMode::Lenient,
    );
    assert!(result.unwrap().sources.is_empty());
    assert!(diagnostics.is_empty());
    assert_eq!(layer.prims.len(), 1);
    assert_eq!(layer.prims[0].name, "Mesh");
    assert!(layer.prims[mesh].properties.is_empty());

    let mesh = layer.add_prim(None, "Mixed", "Mesh");
    let (result, diagnostics) = project(
        &mut layer,
        mesh,
        vec![line, triangle()],
        &[],
        ExportMode::Lenient,
    );
    assert_eq!(result.unwrap().sources, [(1, 0), (1, 1), (1, 2)]);
    assert!(diagnostics.is_empty());

    let empty = Primitive::new(TopologyKind::Triangles, Default::default());
    for parts in [Vec::new(), vec![empty]] {
        let prim = layer.add_prim(None, "Empty", "Mesh");
        let (result, diagnostics) = project(&mut layer, prim, parts, &[], ExportMode::Strict);
        assert!(result.unwrap().sources.is_empty());
        assert!(diagnostics.is_empty());
        assert!(layer.prims[prim].properties.is_empty());
    }
}

#[test]
fn lenient_reconciles_uv_dimensions_and_color_spaces() {
    let mut first = triangle();
    let mut second = triangle();
    first.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Face,
        TexcoordValues::Vec2(vec![[0.25, 0.5]]),
    ));
    second.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Face,
        TexcoordValues::Vec3(vec![[0.5, 0.25, 0.75]]),
    ));
    first.colors.push(ColorChannel::new(
        AttributeDomain::Face,
        ColorInterpretation::SrgbColor,
        vec![[0.5, 0.5, 0.5, 0.25]],
    ));
    second.colors.push(ColorChannel::new(
        AttributeDomain::Face,
        ColorInterpretation::LinearColor,
        vec![[0.5, 0.5, 0.5, 0.75]],
    ));
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    let (result, diagnostics) = project(
        &mut layer,
        mesh,
        vec![first, second],
        &[],
        ExportMode::Lenient,
    );
    result.unwrap();
    assert_eq!(diagnostics, ["usd.texcoord_width", "usd.color_space"]);
    let prim = &layer.prims[mesh];
    token(
        &property(prim, "primvars:displayColor").metadata,
        "colorSpace",
        "lin_rec709",
    );
    assert!(
        matches!(attribute(prim, "primvars:st", "texCoord3f[]"), Value::Vec3s(values)
        if values == &[[0.25, 0.5, 0.0], [0.5, 0.25, 0.75]])
    );
    assert!(
        matches!(attribute(prim, "primvars:displayColor", "color3f[]"), Value::Vec3s(values)
        if values == &[[0.214_041_14; 3], [0.5; 3]])
    );
    assert!(
        matches!(attribute(prim, "primvars:displayOpacity", "float[]"), Value::Floats(values)
        if values == &[0.25, 0.75])
    );
}

#[test]
fn reports_unmapped_custom_attributes_and_missing_material_paths() {
    let mut triangle = triangle();
    triangle.material = Some(MaterialId(1));
    triangle.custom_attributes.push(CustomAttribute::new(
        "customData",
        AttributeDomain::Face,
        1,
        CustomAttributeData::I32(vec![7]),
    ));
    let mut layer = Layer::default();
    let mesh = layer.add_prim(None, "Mesh", "Mesh");
    let (result, diagnostics) = project(
        &mut layer,
        mesh,
        vec![triangle],
        &["/Looks/Other".into(), String::new()],
        ExportMode::Lenient,
    );
    assert_eq!(result.unwrap().sources, [(0, 0), (0, 1), (0, 2)]);
    assert!(diagnostics.contains(&"usd.custom_attribute"));
    assert!(diagnostics.contains(&"usd.material_binding"));
    assert!(
        !layer.prims[mesh]
            .properties
            .iter()
            .any(|property| property.name == "material:binding")
    );
}
