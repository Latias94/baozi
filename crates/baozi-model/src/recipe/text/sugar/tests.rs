use crate::recipe::metadata::{
    BareNameRule, DefaultHint, FieldShape, MarkerPermission, ScalarWidth,
};
use crate::recipe::metadata::{SlotPathSegment, ValueDimension, field_for_path};

use super::positional::PositionalArg;
use super::*;

#[test]
fn canonical_slots_distinguish_nested_materials_and_legacy_markers() {
    use SlotPathSegment::{Element, Field};

    let node = Rule::for_collection("defs");
    let material = node.field_with_sibling("material", Some("paint_material"), |_| None);
    assert_eq!(node.tag(), Some("op"));
    assert_eq!(material.width(), Some(ScalarWidth::String));
    assert_eq!(material.bare_name(), BareNameRule::MaterialRef);
    assert_eq!(material.marker(), MarkerPermission::ScalarValue);
    assert!(material.required());

    let selector = node.field_with_sibling("selector", Some("paint_material"), |_| None);
    assert!(selector.external_tag());
    assert_eq!(selector.bare_name(), BareNameRule::EnumToken);
    assert_eq!(selector.marker(), MarkerPermission::WholeValueStringOnly);
    let nested_material = selector
        .field_with_sibling("and", None, |_| None)
        .element_at(4)
        .unwrap()
        .field_with_sibling("material", None, |_| None);
    let path = [
        Field {
            name: "selector",
            variant: Some("paint_material"),
        },
        Field {
            name: "and",
            variant: None,
        },
        Element(4),
        Field {
            name: "material",
            variant: None,
        },
    ];
    assert_eq!(
        nested_material.slot(),
        field_for_path(Record::Node, &path).map(|slot| *slot.slot())
    );
    assert_eq!(nested_material.width(), Some(ScalarWidth::U32));
    assert_eq!(nested_material.bare_name(), BareNameRule::ValueExpr);

    let parameter = Rule::Parameter(crate::recipe::text::types::Dim::LENGTH);
    assert_eq!(parameter.tag(), Some("type"));
    let description = parameter.field_with_sibling("description", Some("float"), |_| None);
    assert_eq!(description.bare_name(), BareNameRule::TextLiteral);
    assert_eq!(description.marker(), MarkerPermission::Disallowed);
    assert!(!description.required());
    let default = parameter.field_with_sibling("default", Some("float"), |_| None);
    assert_eq!(default.dimension(), Dimension::Length);
    assert_eq!(default.width(), Some(ScalarWidth::F64));
    assert_eq!(default.marker(), MarkerPermission::Disallowed);
    assert_eq!(
        parameter
            .field_with_sibling("default", Some("uint"), |_| None)
            .value_dimension(),
        ValueDimension::Count
    );
}

#[test]
fn sibling_dispatch_and_positional_paths_use_metadata() {
    let motion = Rule::for_collection("motions");
    for (channel, dimension) in [
        ("rotate", ValueDimension::AngleDegrees),
        ("translate", ValueDimension::LengthMeters),
        ("scale", ValueDimension::Unitless),
    ] {
        let amplitude = motion.field_with_sibling("amplitude", Some("oscillate"), |path| {
            assert_eq!(path, ["channel", "kind"]);
            Some(channel)
        });
        assert_eq!(amplitude.value_dimension(), dimension);
        assert_eq!(amplitude.width(), Some(ScalarWidth::F64));
    }
    assert!(
        motion
            .field_with_sibling("amplitude", Some("spin"), |_| {
                panic!("a field in the wrong variant must not read siblings")
            })
            .slot()
            .is_none()
    );

    let paint = node_layouts("paint").unwrap();
    let pipe = pipe_input(paint.variant).unwrap();
    let (_, args) = paint.layout(2, Some(pipe.name)).unwrap();
    assert_eq!(
        args,
        [
            PositionalArg::Field("selector"),
            PositionalArg::Field("material")
        ]
    );
    assert_eq!(
        args[1].rule(paint.record, Some(paint.variant)).bare_name(),
        BareNameRule::MaterialRef
    );

    let box_call = node_layouts("box").unwrap();
    assert!(
        box_call.layouts[0].arguments(None).unwrap()[0]
            .rule(box_call.record, Some(box_call.variant))
            .element_at(3)
            .is_none()
    );
    let box_arg = box_call.layouts[1].arguments(None).unwrap()[2];
    assert_eq!(
        box_arg
            .rule(box_call.record, Some(box_call.variant))
            .dimension(),
        Dimension::Length
    );
    assert_eq!(
        node_layouts("cylinder").unwrap().layouts[0].copy_first_to,
        Some("radius_top")
    );

    let socket = value_layouts(Record::Attach, "socket").unwrap();
    let parent = socket.layouts[0].arguments(None).unwrap()[0];
    assert_eq!(
        parent
            .implicit_named_rule(socket.record, Some(socket.variant))
            .unwrap()
            .bare_name(),
        BareNameRule::TextLiteral
    );
}

#[test]
fn bevel_edges_layouts_use_source_as_the_pipe_input() {
    use PositionalArg::Field;

    let call = node_layouts("bevel_edges").expect("bevel_edges positional call");
    let pipe_key = pipe_input(call.variant).unwrap().name;
    assert_eq!(pipe_key, "source");
    let fields = [
        Field("source"),
        Field("selector"),
        Field("width"),
        Field("segments"),
    ];
    for arity in [3, 4] {
        assert_eq!(call.layout(arity, None).unwrap().1, &fields[..arity]);
        assert_eq!(
            call.layout(arity - 1, Some(pipe_key)).unwrap().1,
            &fields[1..arity]
        );
    }
}

#[test]
fn all_positional_layouts_land_on_canonical_slots() {
    let nodes = metadata::node_ops()
        .iter()
        .filter_map(|node| node_layouts(node.name));
    let values = [Record::Attach, Record::SocketRef]
        .into_iter()
        .flat_map(|record| {
            metadata::record(record)
                .variants
                .iter()
                .filter_map(move |variant| value_layouts(record, variant.name))
        });
    let selectors = [
        (Record::FaceSelector, "from"),
        (Record::EdgeSelector, "on_seam"),
    ]
    .into_iter()
    .map(|(record, name)| value_layouts(record, name).expect("selector shortcut layout"));
    for call in nodes.chain(values).chain(selectors) {
        let pipe_key = (call.record == Record::Node)
            .then(|| pipe_input(call.variant).map(|field| field.name))
            .flatten();
        for layout in call.layouts {
            let args = layout
                .arguments(None)
                .or_else(|| layout.arguments(pipe_key))
                .unwrap();
            for arg in args {
                assert!(
                    arg.rule(call.record, Some(call.variant)).slot().is_some(),
                    "{} {arg:?}",
                    call.variant
                );
            }
            if let Some(key) = layout.copy_first_to {
                let target =
                    Rule::Record(call.record).field_with_sibling(key, Some(call.variant), |_| None);
                assert!(target.required());
                assert_eq!(
                    args[0]
                        .rule(call.record, Some(call.variant))
                        .value_dimension(),
                    target.value_dimension()
                );
            }
        }
    }
}

#[test]
fn deform_metadata_exposes_the_centered_kind_and_bzi_anchor() {
    let json = metadata::record(Record::Deform);
    let bzi = bzi_record(Record::Deform);
    assert!(json.variant("bend_centered").is_some());
    for kind in ["bend", "bend_centered"] {
        assert!(json.field(Some(kind), "anchor").is_none());
        let anchor = bzi.field(Some(kind), "anchor").unwrap();
        assert_eq!(anchor.slot.shape, FieldShape::Enum(&["start", "center"]));
        assert!(!anchor.required);
    }
    let published_field = metadata::record(Record::Node)
        .field(Some("deform"), "deform")
        .unwrap();
    let description = published_field.slot.description.unwrap();
    assert!(description.contains("anchor: start | center"));
    assert!(description.contains("kind: bend_centered"));
}

#[test]
fn flat_records_and_pipe_shortcuts_keep_the_canonical_keys() {
    let placement = flattened_record(Record::Placement, Some("root")).unwrap();
    assert_eq!(placement.outer.name, "transform");
    assert_eq!(placement.inner, Record::Transform);
    assert_eq!(
        placement.uses_flat_fields(["source", "translate"]),
        Ok(true)
    );
    assert_eq!(
        placement.uses_flat_fields(["source", "transform"]),
        Ok(false)
    );
    assert_eq!(
        placement.uses_flat_fields(["transform", "translate"]),
        Err(MixedRecordForms)
    );
    let deform = flattened_record(Record::Node, Some("deform")).unwrap();
    assert_eq!(deform.inner, Record::Deform);
    assert_eq!(deform.uses_flat_fields(["source", "segments"]), Ok(false));
    assert_eq!(deform.uses_flat_fields(["kind", "angle_deg"]), Ok(true));
    assert_eq!(
        deform.uses_flat_fields(["deform", "kind"]),
        Err(MixedRecordForms)
    );

    let rotate = transform_shortcut("rotate_y").unwrap();
    assert_eq!(rotate.field.name, "rotate_deg");
    assert_eq!(rotate.form(1), Some(TransformForm::Axis(1)));
    assert_eq!(rotate.form(3), None);
    assert_eq!(rotate.component_rule().dimension(), Dimension::Angle);
    assert_eq!(
        transform_shortcut("scale").unwrap().form(1),
        Some(TransformForm::VectorOrUniform)
    );
    assert_eq!(pipe_input("rotate_y").unwrap().name, "source");

    let placement_pipe = socket_pipe("place_on_top").unwrap();
    assert_eq!(placement_pipe.target.name, "target");
    assert_eq!(
        placement_pipe.gap.unwrap().default_hint,
        Some(DefaultHint::Float(0.0))
    );
    let call = node_layouts("place_on_top").unwrap();
    assert_eq!(
        call.layout(2, None).unwrap().1,
        [
            PositionalArg::Field("target"),
            PositionalArg::Field("child")
        ]
    );
    assert_eq!(
        call.layout(2, Some(placement_pipe.target.name)).unwrap().1,
        [PositionalArg::Field("child"), PositionalArg::Field("gap")]
    );
    assert_eq!(pipe_input("attach_socket").unwrap().name, "target");
    assert!(socket_pipe("attach_socket").unwrap().gap.is_none());
    assert!(accepts_inline_shape(
        Record::Placement,
        Some("root"),
        "source"
    ));
    assert!(accepts_inline_shape(
        Record::Node,
        Some("attach_socket"),
        "target"
    ));
    assert!(!accepts_inline_shape(
        Record::Motion,
        Some("oscillate"),
        "target"
    ));
    assert!(!accepts_inline_shape(
        Record::Node,
        Some("paint_material"),
        "material"
    ));
}

#[test]
fn boolean_base_is_never_a_splice() {
    use BooleanOperand::{SingleShape, SpliceOrShape};

    let difference = boolean_shortcut("difference").unwrap();
    assert_eq!(difference.operation, "difference");
    assert_eq!(difference.operand(0, false), SingleShape);
    assert_eq!(difference.operand(1, false), SpliceOrShape);
    assert_eq!(difference.operand(0, true), SpliceOrShape);
    assert_eq!(
        difference.engine_rule().bare_name(),
        BareNameRule::EnumToken
    );
    let intersect = boolean_shortcut("intersect").unwrap();
    assert_eq!(intersect.operation, "intersection");
    assert_eq!(intersect.operand(0, false), SpliceOrShape);
    assert!(boolean_shortcut("intersection").is_none());
    assert!(boolean_shortcut("subtract").is_none());
}
