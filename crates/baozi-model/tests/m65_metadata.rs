use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Included, Unbounded};

use baozi_model::csg::CsgControl;
use baozi_model::external::{NoopAssetResolver, validate_cleanup_steps};
use baozi_model::material::{AlphaModeDef, MaterialDef};
use baozi_model::ops::DeformKind;
use baozi_model::ops::subdivide::CreaseRule;
use baozi_model::profile::Profile2D;
use baozi_model::recipe::metadata::{
    BareNameRule, DefaultHint, Discriminator, FieldShape, MarkerPermission, MutualExclusionGroup,
    PathSlot, RecordKind as R, ScalarWidth, SlotDescriptor, SlotPathSegment, ValueConstraint,
    ValueDimension, VariantDescriptor, field_for_path, node_op, node_op_for_def, node_ops,
    parameter_override, record, record_kinds,
};
use baozi_model::recipe::{
    AnimationTrackDef, AttachToParent, AxisAlign, CavityAoSpec, CollisionProxyKind, DecalGradient,
    DecalPattern, DecalProjection, EdgeWearSpec, FaceFeatureOp, InstanceNode, JointActuatorDef,
    JointAuthoringDef, JointLimitsDef, JointMimicDef, MotionDef, NodeDef, OscillationChannel,
    ParamDecl, PathSpec, RigidBodyDef, RoughnessNoiseSpec, TextureDef, TrackValues, TransformDef,
};
use baozi_model::rig::{JointDef, SkeletonDef, SkinBindDef, WeightStop, WeightStrategy};
use baozi_model::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
use baozi_model::socket::{Socket, SocketRef};
use baozi_model::texture::{HeightSourceDef, TextureSlotDef};
use baozi_model::{
    CompileOptions, ExternalCleanupStep, LoftSection, ModelBudget, ModelError, ModelErrorKind,
    Recipe, SkeletonHullNode, compile_recipe,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

fn resolve(value: &Value) -> Result<Recipe, ModelError> {
    Recipe::from_json_with_params(
        &serde_json::to_vec(value).unwrap(),
        &BTreeMap::new(),
        &ModelBudget::default(),
    )
    .map(|resolved| resolved.recipe)
}

fn assert_invalid(value: &Value, expected: &str) {
    let error = resolve(value).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert_eq!(error.message, expected);
}

#[test]
fn m6_markers_keep_their_concrete_slots() {
    let value = json!({
        "schema_version": 1,
        "params": {
            "axis": {"type": "string", "default": "x"},
            "def": {"type": "string", "default": "body"},
            "face": {"type": "string", "default": "all"},
            "edge": {"type": "string", "default": "convex"},
            "assertion": {"type": "string", "default": "non_empty"},
            "operation": {"type": "string", "default": "union"},
            "material": {"type": "string", "default": "steel"},
            "socket": {"type": "string", "default": "top"},
            "anchor": {"type": "string", "default": "bottom_center"}
        },
        "defs": {
            "mirror": {"op": "mirror", "source": {"$param": "def"}, "axis": {"$param": "axis"}},
            "paint": {"op": "paint_material", "source": "body", "material": {"$param": "material"},
                "selector": {"and": [{"$param": "face"}, {"not": {"material": {"$expr": "2"}}}]},
                "assertion": {"$param": "assertion"}},
            "bevel": {"op": "bevel_edges", "source": "body", "width": 1,
                "selector": {"or": [{"$param": "edge"}, {"not": "concave"}]}},
            "attach": {"op": "attach_socket", "target": "body", "child": "cap",
                "target_socket": {"named": {"$param": "socket"}},
                "child_socket": {"anchor": {"$param": "anchor"}}},
            "bool": {"op": "boolean", "left": "body", "right": "cap", "operation": {"$param": "operation"}}
        }
    });
    let recipe = resolve(&value).unwrap();
    let defs = serde_json::to_value(&recipe.defs).unwrap();
    for (path, expected) in [
        ("/mirror/axis", json!("x")),
        ("/mirror/source", json!("body")),
        ("/paint/material", json!("steel")),
        (
            "/paint/selector",
            json!({"and": ["all", {"not": {"material": 2}}]}),
        ),
        ("/paint/assertion", json!("non_empty")),
        ("/bool/operation", json!("union")),
        (
            "/bevel/selector",
            json!({"or": ["convex", {"not": "concave"}]}),
        ),
        ("/attach/target_socket", json!({"named": "top"})),
        ("/attach/child_socket", json!({"anchor": "bottom_center"})),
    ] {
        assert_eq!(defs.pointer(path), Some(&expected), "{path}");
    }
}

#[test]
fn m6_marker_errors_keep_their_kind_message_and_precedence() {
    let marker = json!({"$param": "missing"});
    for (node, expected) in [
        (
            json!({"op": "shell", "source": "body", "thickness": 1, "direction": marker}),
            "$.defs.a.direction: template marker is forbidden at this literal position",
        ),
        (
            json!({"op": marker, "size": [1, 1, 1]}),
            "$.defs.a.op: template marker is forbidden at this literal position",
        ),
        (
            json!({"op": "attach_socket", "target": "body", "child": "cap",
                "target_socket": marker, "child_socket": {"named": "bottom"}}),
            "unknown variant `$param`, expected `named` or `anchor`",
        ),
        (
            json!({"op": "deform", "source": "body", "deform": {"kind": "twist", "axis": "y",
                "angle_deg": 5, "scale_start": [marker, 1]}}),
            "$.defs.a.deform.scale_start[0]: unknown parameter \"missing\"",
        ),
        (
            json!({"op": "tag_faces", "source": "body", "tag": "cap",
                "selector": {"facing": {"dir": [0, 1, 0], "angle_tol_deg": 0, "min": [marker, 0, 0]}}}),
            "$.defs.a.selector.facing.min[0]: unknown parameter \"missing\"",
        ),
        (
            json!({"op": "bevel_edges", "source": "body", "width": 1, "selector": {"$expr": "1"}}),
            "$.defs.a.selector: numeric parameter cannot replace this scalar type",
        ),
    ] {
        assert_invalid(&json!({"schema_version": 1, "defs": {"a": node}}), expected);
    }
    let declaration = json!({"schema_version": 1, "params": {
        "a": {"type": "int", "default": 1, "description": marker}
    }});
    assert_invalid(
        &declaration,
        "params.a: invalid type: map, expected a string",
    );
}

// Minimal samples omit optional fields. Maximal samples exercise each optional
// field and use the opposite member of each exclusive pair. These are wire
// samples, so unbounded collections get one item and geometry is not evaluated.
fn sample_record(kind: R, variant: Option<&VariantDescriptor>, full: bool, depth: usize) -> Value {
    let descriptor = record(kind);
    let mut object = Map::new();
    if let Discriminator::Internal(tag) = descriptor.discriminator
        && let Some(variant) = variant
    {
        object.insert(tag.name.into(), json!(variant.name));
    }
    if let Some(variant) = variant
        && descriptor.discriminator == Discriminator::External
        && variant.fields.is_empty()
    {
        return json!(variant.name);
    }
    let local = variant.map_or_else(
        || descriptor.untagged_fields.unwrap_or_default(),
        |variant| variant.fields,
    );
    let fields = || descriptor.fields.iter().chain(local);
    for field in fields() {
        if let Some(group) = field.mutual_exclusion_group {
            let mut members = fields().filter(|field| field.mutual_exclusion_group == Some(group));
            let picked = match (group, full) {
                (MutualExclusionGroup::ExactlyOne(_), true) => members.next_back(),
                (MutualExclusionGroup::AtLeastOne(_), true) => Some(field),
                (MutualExclusionGroup::AtMostOne(_), true) => members.next_back(),
                (MutualExclusionGroup::AtMostOne(_), false) => None,
                (_, false) => members.next(),
                (other, true) => panic!("unexpected field group {other:?}"),
            };
            if picked.is_none_or(|picked| picked.name != field.name) {
                continue;
            }
        } else if !field.required && !full {
            continue;
        }
        object.insert(field.name.into(), sample_slot(&field.slot, full, depth));
    }
    Value::Object(object)
}

fn sample_slot(slot: &SlotDescriptor, full: bool, depth: usize) -> Value {
    if let ValueConstraint::UnsignedConstant(value) = slot.constraint {
        return json!(value);
    }
    match slot.shape {
        FieldShape::Null => Value::Null,
        FieldShape::Scalar(width) => sample_scalar(width, slot.constraint, full),
        FieldShape::Enum(tokens) => json!(if full {
            tokens[tokens.len() - 1]
        } else {
            tokens[0]
        }),
        FieldShape::FixedArray { length, element } => {
            Value::Array(vec![sample_slot(element, full, depth); length])
        }
        FieldShape::Array(element) => {
            let (min, max) = match slot.constraint {
                ValueConstraint::ArrayLength { min, max } => (min, max),
                _ => (0, 1),
            };
            // Cap samples for arrays whose schema limit comes from index capacity.
            let count = if full { max.min(min.max(32)) } else { min };
            Value::Array(
                (0..count)
                    .map(|_| sample_slot(element, full, depth))
                    .collect(),
            )
        }
        FieldShape::Map(value) if full => json!({"sample": sample_slot(value, full, depth)}),
        FieldShape::Map(_) => json!({}),
        FieldShape::Record(kind) => {
            let full = full && depth < 4;
            let variants = record(kind).variants;
            let variant = if full {
                variants.iter().max_by_key(|variant| variant.fields.len())
            } else {
                variants.first()
            };
            sample_record(kind, variant, full, depth + 1)
        }
        FieldShape::AnyOf(slots) => sample_slot(&slots[0], full, depth),
        other => panic!("unexpected field shape {other:?}"),
    }
}

fn sample_scalar(width: ScalarWidth, constraint: ValueConstraint, full: bool) -> Value {
    let bound = match constraint {
        ValueConstraint::Number {
            max: Included(value),
            ..
        } if full => Some(value),
        ValueConstraint::Number { min, .. } if !full => Some(match min {
            Included(value) => value.max(1.0),
            Excluded(value) => value.next_up().max(1.0),
            Unbounded => 1.0,
        }),
        _ => None,
    };
    match (width, full) {
        (ScalarWidth::String, _) => json!("sample"),
        (ScalarWidth::Bool, _) => json!(full),
        (ScalarWidth::F64, _) => json!(bound.unwrap_or(if full { f64::MAX } else { 1.0 })),
        (ScalarWidth::F32, _) => json!(if full { f64::from(f32::MAX) } else { 1.0 }),
        (ScalarWidth::U32, true) => json!(bound.map_or(u32::MAX, |value| value as u32)),
        (ScalarWidth::Usize, true) => json!(usize::MAX),
        (ScalarWidth::U64, true) => json!(u64::MAX),
        (ScalarWidth::I64, true) => json!(i64::MAX),
        (_, false) => json!(bound.unwrap_or(1.0) as u64),
        (other, true) => panic!("unexpected scalar width {other:?}"),
    }
}

fn hint_value(hint: DefaultHint) -> Value {
    match hint {
        DefaultHint::Null => Value::Null,
        DefaultHint::Bool(value) => json!(value),
        DefaultHint::Unsigned(value) => json!(value),
        DefaultHint::Float(value) => json!(value),
        DefaultHint::String(value) => json!(value),
        DefaultHint::Vector(value) => json!(value),
        DefaultHint::EmptyArray => json!([]),
        DefaultHint::EmptyObject => json!({}),
        other => panic!("unexpected default hint {other:?}"),
    }
}

fn roundtrip<T: DeserializeOwned + Serialize>(value: Value) -> serde_json::Result<Value> {
    serde_json::to_value(serde_json::from_value::<T>(value)?)
}

fn payload<T: DeserializeOwned + Serialize>(tag: &str, value: Value) -> serde_json::Result<Value> {
    roundtrip::<T>(json!({(tag): value})).map(|mut value| value[tag].take())
}

fn check_wire(kind: R, roundtrip: impl Fn(Value) -> serde_json::Result<Value>) {
    let descriptor = record(kind);
    let variants = std::iter::once(None)
        .filter(|_| descriptor.variants.is_empty() || descriptor.untagged_fields.is_some())
        .chain(descriptor.variants.iter().map(Some));
    for variant in variants {
        let wire_name = variant.map(|variant| variant.name);
        let local = variant.map_or_else(
            || descriptor.untagged_fields.unwrap_or_default(),
            |variant| variant.fields,
        );
        let tag = match descriptor.discriminator {
            Discriminator::Internal(tag) => Some(tag),
            _ => None,
        };
        let fields = || descriptor.fields.iter().chain(local).chain(tag);
        let names: BTreeSet<_> = fields().map(|field| field.name).collect();
        assert_eq!(names.len(), fields().count(), "{kind:?}/{wire_name:?}");
        let min = sample_record(kind, variant, false, 0);
        let max = sample_record(kind, variant, true, 0);
        let min_wire = roundtrip(min.clone())
            .unwrap_or_else(|err| panic!("{kind:?}/{wire_name:?} {min}: {err}"));
        let max_wire = roundtrip(max.clone())
            .unwrap_or_else(|err| panic!("{kind:?}/{wire_name:?} {max}: {err}"));
        assert_eq!(roundtrip(max_wire.clone()).unwrap(), max_wire);
        for wire in [&min_wire, &max_wire] {
            if let Some(object) = wire.as_object() {
                for key in object.keys() {
                    assert!(names.contains(key.as_str()), "{kind:?}/{wire_name:?}.{key}");
                }
            } else {
                assert_eq!(wire.as_str(), wire_name, "{kind:?}");
            }
        }
        for field in fields() {
            let name = field.name;
            if field.required {
                let mut missing = min.clone();
                assert!(missing.as_object_mut().unwrap().remove(name).is_some());
                assert!(
                    roundtrip(missing).is_err(),
                    "{kind:?}/{wire_name:?}.{name} is optional"
                );
            } else if min.get(name).is_none()
                && let Some(hint) = field.default_hint
            {
                let mut defaulted = min.clone();
                defaulted[name] = hint_value(hint);
                assert_eq!(
                    roundtrip(defaulted).unwrap(),
                    min_wire,
                    "{kind:?}/{wire_name:?}.{name} default"
                );
            }
            let mut explicit_null = min.clone();
            explicit_null[name] = Value::Null;
            assert_eq!(
                roundtrip(explicit_null).is_ok(),
                field.nullable,
                "{kind:?}/{wire_name:?}.{name} nullability"
            );
            if let FieldShape::Enum(tokens) = field.slot.shape
                && Some(field) != tag
            {
                for &token in tokens {
                    let mut with_token = min.clone();
                    with_token[name] = json!(token);
                    assert!(
                        roundtrip(with_token).is_ok(),
                        "{kind:?}/{wire_name:?}.{name} = {token}"
                    );
                }
            }
        }
    }
}

#[test]
fn node_ops_are_a_bijection_and_decode_minimal_and_maximal_json() {
    let names: BTreeSet<_> = node_ops().iter().map(|op| op.name).collect();
    assert_eq!(node_ops().len(), 42);
    assert_eq!(names.len(), node_ops().len());
    let Discriminator::Internal(tag) = record(R::Node).discriminator else {
        panic!("missing op tag")
    };
    let FieldShape::Enum(tags) = tag.slot.shape else {
        panic!("op must be a string enum")
    };
    assert!(node_ops().iter().map(|op| op.name).eq(tags.iter().copied()));
    assert!(node_op("unknown").is_none());
    check_wire(R::Node, |value| {
        let def: NodeDef = serde_json::from_value(value.clone())?;
        let op = node_op(value[tag.name].as_str().unwrap()).unwrap();
        assert!(std::ptr::eq(node_op_for_def(&def), op));
        let encoded = serde_json::to_value(def)?;
        assert_eq!(encoded[tag.name], op.name);
        Ok(encoded)
    });
}

#[test]
fn record_descriptors_match_the_wire_fields() {
    let kinds: BTreeSet<_> = record_kinds().iter().collect();
    assert_eq!(kinds.len(), 62);
    for &kind in record_kinds() {
        match kind {
            R::Node => (), // Covered with the operation identity assertions.
            R::FaceFeatureOp => check_wire(kind, roundtrip::<FaceFeatureOp>),
            R::Placement => check_wire(kind, roundtrip::<InstanceNode>),
            R::RigidBody => check_wire(kind, roundtrip::<RigidBodyDef>),
            R::KinematicJoint => check_wire(kind, roundtrip::<JointAuthoringDef>),
            R::JointActuator => check_wire(kind, roundtrip::<JointActuatorDef>),
            R::RevoluteLimits | R::PrismaticLimits => check_wire(kind, roundtrip::<JointLimitsDef>),
            R::RevoluteMimic | R::PrismaticMimic => check_wire(kind, roundtrip::<JointMimicDef>),
            R::CollisionProxyKind => check_wire(kind, roundtrip::<CollisionProxyKind>),
            R::ConvexHull => check_wire(kind, |value| {
                payload::<CollisionProxyKind>("convex_hull", value)
            }),
            R::ConvexDecomposition => check_wire(kind, |value| {
                payload::<CollisionProxyKind>("convex_decomposition", value)
            }),
            R::Transform => check_wire(kind, roundtrip::<TransformDef>),
            R::AxisAlign => check_wire(kind, roundtrip::<AxisAlign>),
            R::Profile => check_wire(kind, roundtrip::<Profile2D>),
            R::Path => check_wire(kind, roundtrip::<PathSpec>),
            R::LoftSection => check_wire(kind, roundtrip::<LoftSection>),
            R::SkeletonHullNode => check_wire(kind, roundtrip::<SkeletonHullNode>),
            R::Deform => check_wire(kind, roundtrip::<DeformKind>),
            R::NormalTransferMode => check_wire(kind, roundtrip::<baozi_model::NormalTransferMode>),
            R::FaceSelector => check_wire(kind, roundtrip::<FaceSelector>),
            R::EdgeSelector => check_wire(kind, roundtrip::<EdgeSelector>),
            R::SelectorBox => check_wire(kind, |value| payload::<FaceSelector>("in_box", value)),
            R::SelectorFacing => check_wire(kind, |value| payload::<FaceSelector>("facing", value)),
            R::SelectorFaceTag => {
                check_wire(kind, |value| payload::<EdgeSelector>("face_tag", value))
            }
            R::SelectorOnSeam => {
                check_wire(kind, |value| payload::<EdgeSelector>("on_seam", value))
            }
            R::Crease => check_wire(kind, roundtrip::<CreaseRule>),
            R::Assertion => check_wire(kind, roundtrip::<SelectorAssertion>),
            R::SocketDef => check_wire(kind, roundtrip::<Socket>),
            R::SocketRef => check_wire(kind, roundtrip::<SocketRef>),
            R::Attach => check_wire(kind, roundtrip::<AttachToParent>),
            R::Cleanup => check_wire(kind, roundtrip::<ExternalCleanupStep>),
            R::Texture => check_wire(kind, roundtrip::<TextureDef>),
            R::TextureSlot => check_wire(kind, roundtrip::<TextureSlotDef>),
            R::HeightSource => check_wire(kind, roundtrip::<HeightSourceDef>),
            R::EdgeWear => check_wire(kind, roundtrip::<EdgeWearSpec>),
            R::CavityAo => check_wire(kind, roundtrip::<CavityAoSpec>),
            R::RoughnessNoise => check_wire(kind, roundtrip::<RoughnessNoiseSpec>),
            R::DecalProjection => check_wire(kind, roundtrip::<DecalProjection>),
            R::DecalPattern => check_wire(kind, roundtrip::<DecalPattern>),
            R::DecalGradient => check_wire(kind, roundtrip::<DecalGradient>),
            R::Material => check_wire(kind, roundtrip::<MaterialDef>),
            R::AlphaMode => check_wire(kind, roundtrip::<AlphaModeDef>),
            R::Skeleton => check_wire(kind, roundtrip::<SkeletonDef>),
            R::Joint => check_wire(kind, roundtrip::<JointDef>),
            R::Skin => check_wire(kind, roundtrip::<SkinBindDef>),
            R::Weights => check_wire(kind, roundtrip::<WeightStrategy>),
            R::WeightStop => check_wire(kind, roundtrip::<WeightStop>),
            R::Animation => check_wire(kind, roundtrip::<AnimationTrackDef>),
            R::TrackValues => check_wire(kind, roundtrip::<TrackValues>),
            R::AxisAngle => check_wire(kind, |value| {
                payload::<TrackValues>("axis_angle_deg", value)
            }),
            R::Euler => check_wire(kind, |value| payload::<TrackValues>("euler_deg", value)),
            R::MorphWeight => {
                check_wire(kind, |value| payload::<TrackValues>("morph_weight", value))
            }
            R::Motion => check_wire(kind, roundtrip::<MotionDef>),
            R::Channel => check_wire(kind, roundtrip::<OscillationChannel>),
            R::Parameter => check_wire(kind, roundtrip::<ParamDecl>),
            R::Recipe => check_wire(kind, roundtrip::<Recipe>),
            R::RecipeTemplate
            | R::TypedParamValue
            | R::CompileProfile
            | R::RootTarget
            | R::ExistingRootTarget => (), // Verified against the edit payload contract below.
            other => panic!("unexpected record kind {other:?}"),
        }
    }
}

#[test]
fn concrete_paths_distinguish_references_tokens_and_numeric_leaves() {
    use BareNameRule::{
        DefRef, EnumToken, MaterialRef, SkeletonRef, TextLiteral, TextureRef, ValueExpr,
    };
    use MarkerPermission::{Disallowed, LeafOnly, ScalarValue, WholeValueStringOnly};
    use SlotPathSegment::{Element, Field};
    let lookup = |kind, variant, name| record(kind).field(variant, name).unwrap().slot;
    let field = |name, variant| Field { name, variant };
    for (kind, variant, field, bare_name) in [
        (R::Node, Some("paint_material"), "material", MaterialRef),
        (R::Node, Some("tag_faces"), "tag", TextLiteral),
        (R::Node, Some("external_part"), "logical_ref", TextLiteral),
        (R::Node, Some("external_solid"), "logical_ref", TextLiteral),
        (R::Node, Some("external_solid"), "node_filter", TextLiteral),
        (R::Placement, None, "name", TextLiteral),
        (R::Placement, None, "material", MaterialRef),
        (R::Placement, None, "source", DefRef),
        (R::Placement, None, "collision", DefRef),
        (R::FaceSelector, None, "tag", TextLiteral),
        (R::FaceSelector, None, "material", ValueExpr),
        (R::SocketDef, None, "name", TextLiteral),
        (R::SocketRef, None, "named", TextLiteral),
        (R::SocketRef, None, "anchor", TextLiteral),
        (R::Skin, None, "skeleton", SkeletonRef),
        (R::TextureSlot, None, "texture", TextureRef),
    ] {
        assert_eq!(
            lookup(kind, variant, field).bare_name,
            bare_name,
            "{kind:?}.{field}"
        );
    }
    assert_eq!(
        lookup(R::FaceSelector, None, "material").shape,
        FieldShape::Scalar(ScalarWidth::U32)
    );
    assert_eq!(
        lookup(R::FaceSelector, None, "area_gt").dimension,
        ValueDimension::AreaSquareMeters
    );
    for (kind, variant, field, marker) in [
        (R::Node, Some("shell"), "direction", Disallowed),
        (R::Node, Some("mirror"), "axis", ScalarValue),
        (R::Node, Some("boolean"), "operation", ScalarValue),
        (R::Node, Some("box"), "op", Disallowed),
        (R::Node, Some("attach_socket"), "child_socket", LeafOnly),
        (R::SocketRef, None, "named", ScalarValue),
        (R::SocketRef, None, "anchor", ScalarValue),
        (R::Parameter, Some("string"), "description", Disallowed),
    ] {
        assert_eq!(
            lookup(kind, variant, field).marker,
            marker,
            "{kind:?}.{field}"
        );
    }
    let recursive = [
        field("selector", Some("bevel_edges")),
        field("or", Some("or")),
        Element(0),
        field("not", Some("not")),
    ];
    let edge = field_for_path(R::Node, &recursive).unwrap().slot();
    assert_eq!(edge.bare_name, EnumToken);
    assert_eq!(edge.marker, WholeValueStringOnly);
    let convex = record(R::EdgeSelector).variant("convex").unwrap();
    assert!(convex.fields.is_empty());

    let mut position = [
        field("defs", None),
        field("name_of_box", None),
        field("size", Some("box")),
        Element(2),
    ];
    let component = field_for_path(R::Recipe, &position).unwrap().slot();
    assert_eq!(component.shape, FieldShape::Scalar(ScalarWidth::F64));
    assert_eq!(component.dimension, ValueDimension::LengthMeters);
    assert_eq!(component.marker, ScalarValue);
    position[3] = Element(3);
    assert!(field_for_path(R::Recipe, &position).is_none());
    let path = [field("node_filter", Some("external_solid"))];
    let Some(PathSlot::Field(filter)) = field_for_path(R::Node, &path) else {
        panic!("missing external solid node filter");
    };
    assert!(filter.nullable);
    let deform = record(R::Deform);
    assert!(deform.field(Some("twist"), "scale_end").is_none());
}

#[test]
fn session_payloads_and_oscillation_dimension_dispatch_use_wire_tags() {
    let amp = record(R::Motion)
        .field(Some("oscillate"), "amplitude")
        .unwrap();
    let dispatch = amp.dimension_dispatch.unwrap();
    assert_eq!(dispatch.sibling_path, ["channel", "kind"]);
    for (tag, dimension) in [
        ("translate", ValueDimension::LengthMeters),
        ("rotate", ValueDimension::AngleDegrees),
        ("scale", ValueDimension::Unitless),
    ] {
        assert!(record(R::Channel).variant(tag).is_some());
        assert_eq!(amp.dimension_with_sibling(Some(tag)), dimension);
    }
    assert_eq!(amp.dimension_with_sibling(None), ValueDimension::Other);
    assert_eq!(
        amp.dimension_with_sibling(Some("unknown")),
        ValueDimension::Other
    );

    let mut template = sample_record(R::RecipeTemplate, None, false, 0);
    let param = sample_record(
        R::Parameter,
        record(R::Parameter).variant("string"),
        false,
        0,
    );
    template["params"] = json!({"sample": param});
    resolve(&template).unwrap();
    let params = record(R::RecipeTemplate).field(None, "params").unwrap();
    let FieldShape::Map(item) = params.slot.shape else {
        panic!("missing parameter map")
    };
    assert_eq!(item.shape, FieldShape::Record(R::Parameter));
    assert!(record(R::Recipe).field(None, "params").is_none());

    let FieldShape::AnyOf(overrides) = parameter_override().shape else {
        panic!("missing override alternatives")
    };
    assert_eq!(overrides.len(), 6);
    for (tag, width) in [
        ("int", ScalarWidth::I64),
        ("uint", ScalarWidth::U64),
        ("float", ScalarWidth::F64),
        ("bool", ScalarWidth::Bool),
        ("string", ScalarWidth::String),
    ] {
        assert!(
            overrides
                .iter()
                .any(|slot| slot.shape == FieldShape::Scalar(width))
        );
        let tagged = record(R::TypedParamValue)
            .field(Some(tag), "value")
            .unwrap();
        assert_eq!(tagged.slot.shape, FieldShape::Scalar(width));
    }
    assert_eq!(overrides[5].shape, FieldShape::Record(R::TypedParamValue));
    let profile: Map<String, Value> = record(R::CompileProfile)
        .fields
        .iter()
        .map(|field| (field.name.into(), hint_value(field.default_hint.unwrap())))
        .collect();
    let expected = json!({"default_engine": "auto", "validate_f32_export_precision": false,
        "smooth_angle_deg": 45.0, "check_coarse_overlap": false, "embed_mating_metadata": false,
        "normal_weighting": "triangle_area"});
    assert_eq!(Value::Object(profile), expected);
    let weighting = record(R::CompileProfile)
        .field(None, "normal_weighting")
        .unwrap();
    assert_eq!(
        weighting.slot.shape,
        FieldShape::Enum(&["triangle_area", "face_weighted"])
    );
    for kind in [R::RootTarget, R::ExistingRootTarget] {
        assert_eq!(
            record(kind).field(None, "index").unwrap().slot.shape,
            FieldShape::Scalar(ScalarWidth::Usize)
        );
        assert_eq!(
            record(kind).field(None, "name").unwrap().slot.shape,
            FieldShape::Scalar(ScalarWidth::String)
        );
        assert_eq!(
            record(kind).variant("append").is_some(),
            kind == R::RootTarget
        );
    }
}

#[test]
fn template_markers_obey_f32_u32_and_usize_bounds() {
    let mut value = json!({
        "schema_version": 1,
        "params": {"segments": {"type": "uint", "default": u32::MAX},
            "count": {"type": "uint", "default": usize::MAX},
            "coordinate": {"type": "float", "default": f64::from(f32::MAX)}},
        "defs": {"body": {"op": "cone", "radius": 1, "height": 1, "segments": {"$param": "segments"}},
            "array": {"op": "array_linear", "source": "body", "count": {"$param": "count"}, "step": [1, 0, 0]}},
        "animations": [{"target": "part", "timestamps": [0], "values": {"translation": [[{"$param": "coordinate"}, 0, 0]]}}]
    });
    let recipe = resolve(&value).unwrap();
    assert!(matches!(
        recipe.defs["body"],
        NodeDef::Cone {
            segments: u32::MAX,
            ..
        }
    ));
    assert!(matches!(
        recipe.defs["array"],
        NodeDef::ArrayLinear {
            count: usize::MAX,
            ..
        }
    ));
    assert_eq!(
        recipe.animations[0].values,
        TrackValues::Translation(vec![[f32::MAX, 0.0, 0.0]])
    );
    for (name, invalid, expected) in [
        (
            "segments",
            json!(u64::from(u32::MAX) + 1),
            "$.defs.body.segments: integer is outside target range",
        ),
        (
            "coordinate",
            json!(1e40),
            "$.animations[0].values.translation[0][0]: float cannot be narrowed to finite f32",
        ),
    ] {
        let mut invalid_case = value.clone();
        invalid_case["params"][name]["default"] = invalid;
        assert_invalid(&invalid_case, expected);
    }
    let expected = if let Some(overflow) = (usize::MAX as u64).checked_add(1) {
        value["params"]["count"]["default"] = json!(overflow);
        "integer is outside target range"
    } else {
        value["defs"]["array"]["count"] = json!({"$expr": "18446744073709551616.0"});
        "expected exact nonnegative integer"
    };
    assert_invalid(&value, &format!("$.defs.array.count: {expected}"));
}

#[test]
fn align_axes_share_a_presence_constraint() {
    let align = node_op("align").unwrap();
    let group = align.field("x").unwrap().mutual_exclusion_group;
    assert!(matches!(group, Some(MutualExclusionGroup::AtLeastOne(_))));
    assert!(
        align
            .fields
            .iter()
            .filter(|field| field.mutual_exclusion_group == group)
            .map(|field| field.name)
            .eq(["x", "y", "z"])
    );
    for axis in ["x", "y", "z"] {
        let field = align.field(axis).unwrap();
        assert_eq!(field.slot.shape, FieldShape::Record(R::AxisAlign));
        assert!(!field.required && field.nullable);
        assert_eq!(field.default_hint, Some(DefaultHint::Null));
    }
}

#[test]
fn fit_bounds_and_simplify_require_exactly_one_non_null_target() {
    for (kind, tag, members) in [
        (R::Node, "fit_bounds", ["target_extent_m", "fit_box_m"]),
        (R::Cleanup, "simplify", ["target_ratio", "target_triangles"]),
    ] {
        let variant = record(kind).variant(tag).unwrap();
        let group = variant.field(members[0]).unwrap().mutual_exclusion_group;
        assert!(matches!(group, Some(MutualExclusionGroup::ExactlyOne(_))));
        assert!(
            variant
                .fields
                .iter()
                .filter(|field| field.mutual_exclusion_group == group)
                .map(|field| field.name)
                .eq(members)
        );
        for member in members {
            let field = variant.field(member).unwrap();
            assert!(
                !field.required && field.nullable && field.default_hint == Some(DefaultHint::Null)
            );
        }
    }
    for (first, second, valid) in [
        (true, false, true),
        (false, true, true),
        (false, false, false),
        (true, true, false),
    ] {
        let cleanup: ExternalCleanupStep = serde_json::from_value(json!({"step": "simplify",
            "target_ratio": first.then_some(0.5), "target_triangles": second.then_some(2)}))
        .unwrap();
        assert_eq!(validate_cleanup_steps(&[cleanup]).is_ok(), valid);

        let recipe = resolve(&json!({
            "schema_version": 1, "defs": {"box": {"op": "box", "size": [1, 1, 1]},
            "fit": {"op": "fit_bounds", "source": "box",
                "target_extent_m": first.then_some(2), "fit_box_m": second.then_some([1, 2, 3])}},
            "roots": [{"source": "fit"}]
        }))
        .unwrap();
        let result = compile_recipe(
            &recipe,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        );
        assert_eq!(result.is_ok(), valid);
    }
}
