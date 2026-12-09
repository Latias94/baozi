//! Static descriptors for the Recipe v1 wire format and its template slots.
//!
//! Record and variant lookups describe authored JSON. Geometry validation and
//! syntax sugar are handled by their respective consumers.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// Derive the discriminator's enum tokens from the same list as its variants.
macro_rules! tagged {
    ($tag:expr, $common:expr, $($name:expr => $fields:expr),+ $(,)?) => {
        RecordDescriptor::tagged(
            &req($tag, tokens(&[$($name),+]).literal()),
            $common,
            &[$(VariantDescriptor::new($name, $fields)),+],
        )
    };
}

macro_rules! external {
    ($tag:literal, $slot:expr) => {
        VariantDescriptor::new($tag, &[req($tag, $slot)])
    };
}

mod animation;
mod assets;
mod geometry;
mod nodes;
mod payloads;
mod physics;
mod slots;
mod surface;
mod template;

pub use nodes::node_op_for_def;
pub use payloads::parameter_override;

/// Template traversal types retained for the M6 resolver and text diagnostics.
pub(in crate::recipe) use template::{Scalar, Shape};

/// Physical or semantic dimension of a value in its canonical units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValueDimension {
    /// Length in meters.
    LengthMeters,
    /// Angle in degrees.
    AngleDegrees,
    /// Area in square meters.
    AreaSquareMeters,
    /// Time in seconds.
    Seconds,
    /// Dimensionless real number.
    Unitless,
    /// Integer count, index, or seed.
    Count,
    /// String value or enum token.
    Text,
    /// Boolean value.
    Boolean,
    /// Compound value or a scalar without a fixed canonical dimension.
    Other,
}

/// Canonical Rust representation of a scalar leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScalarWidth {
    /// Double-precision float.
    F64,
    /// Single-precision float.
    F32,
    /// Unsigned 32-bit integer.
    U32,
    /// Target-width unsigned integer.
    Usize,
    /// Signed 64-bit integer.
    I64,
    /// Unsigned 64-bit integer.
    U64,
    /// Boolean.
    Bool,
    /// UTF-8 string.
    String,
}

/// JSON shape of a value, with child slots for collections.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum FieldShape {
    /// Only JSON null is accepted.
    Null,
    /// Scalar with a fixed representation.
    Scalar(ScalarWidth),
    /// String drawn from the given wire spellings.
    Enum(&'static [&'static str]),
    /// Array with a fixed number of items.
    FixedArray {
        /// Exact number of items.
        length: usize,
        /// Slot shared by all items.
        element: &'static SlotDescriptor,
    },
    /// Variable-length array with a shared item slot.
    Array(&'static SlotDescriptor),
    /// Object keyed by literal strings, with a shared value slot.
    Map(&'static SlotDescriptor),
    /// Named record whose discriminator and variants are available through [`record`].
    Record(RecordKind),
    /// Value accepted in any of the given shapes.
    AnyOf(&'static [SlotDescriptor]),
}

/// Interpretation of a bare identifier at a concrete `.bzi` slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BareNameRule {
    /// Literal text, including names and asset references without lexical lookup.
    TextLiteral,
    /// Literal enum token.
    EnumToken,
    /// Reference to a named definition.
    DefRef,
    /// Reference to a named material.
    MaterialRef,
    /// Reference to a named skeleton.
    SkeletonRef,
    /// Reference to a named texture.
    TextureRef,
    /// Value expression resolved in its lexical scope.
    ValueExpr,
}

/// Eligibility for a legacy M6 template marker at a concrete value slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MarkerPermission {
    /// This slot is literal.
    Disallowed,
    /// A marker can replace the scalar using its M6 type and width rules.
    ScalarValue,
    /// A marker can replace the whole value using a string parameter.
    WholeValueStringOnly,
    /// Markers must appear in eligible descendant slots.
    LeafOnly,
}

/// Additional value constraints exposed in the operation schema.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ValueConstraint {
    /// The slot uses the limits of its shape and scalar representation.
    None,
    /// One allowed unsigned integer, for example the recipe schema version.
    UnsignedConstant(u64),
    /// Bounds on a numeric leaf, in its canonical units.
    Number {
        /// Lower bound.
        min: std::ops::Bound<f64>,
        /// Upper bound.
        max: std::ops::Bound<f64>,
        /// Whether zero is also allowed outside the interval.
        allow_zero: bool,
    },
    /// Inclusive bounds on the number of elements in a variable-length array.
    ArrayLength {
        /// Minimum item count.
        min: usize,
        /// Maximum item count.
        max: usize,
    },
}

/// Shape and syntax rules shared by a field, array element, or map value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotDescriptor {
    /// Canonical JSON shape.
    pub shape: FieldShape,
    /// Canonical dimension, or fallback when a sibling dispatch has no match.
    pub dimension: ValueDimension,
    /// How to interpret a bare identifier here.
    pub bare_name: BareNameRule,
    /// How a legacy template marker can be used here.
    pub marker: MarkerPermission,
    /// Additional constraints advertised for this value.
    pub constraint: ValueConstraint,
    /// Optional documentation for this value.
    pub description: Option<&'static str>,
    /// Whether a selector name can refer to a local shape inside a `.bzi` part.
    pub(in crate::recipe) resolve_part_shape_name: bool,
    template_shape: Shape,
}

/// Wire default used when an optional field is omitted.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum DefaultHint {
    /// JSON null, representing an absent optional value.
    Null,
    /// Boolean default.
    Bool(bool),
    /// Unsigned integer default.
    Unsigned(u64),
    /// Floating-point default.
    Float(f64),
    /// String or enum token default.
    String(&'static str),
    /// Fixed vector of numeric defaults.
    Vector(&'static [f64]),
    /// Empty array.
    EmptyArray,
    /// Empty object, including a record with its own defaults.
    EmptyObject,
}

/// Presence rule shared by fields in the same record variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum MutualExclusionGroup {
    /// Exactly one field with this group name must have a non-null value.
    ExactlyOne(&'static str),
    /// At least one field with this group name must have a non-null value.
    AtLeastOne(&'static str),
    /// At most one field with this group name may have a non-null value.
    AtMostOne(&'static str),
}

/// Selects a field's dimension using a string value elsewhere in its record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimensionDispatch {
    /// Keys from the current record to the controlling string value.
    pub sibling_path: &'static [&'static str],
    /// Wire spellings of that string and their corresponding dimensions.
    pub cases: &'static [(&'static str, ValueDimension)],
}

/// A named field within a record or an externally tagged variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldDescriptor {
    /// Exact JSON key.
    pub name: &'static str,
    /// Value rules for this field when present.
    pub slot: SlotDescriptor,
    /// Whether the key is required in the wire format.
    pub required: bool,
    /// Whether the field admits explicit JSON null.
    pub nullable: bool,
    /// Default for an omitted field, when specified.
    pub default_hint: Option<DefaultHint>,
    /// Cross-field presence rule, when specified.
    pub mutual_exclusion_group: Option<MutualExclusionGroup>,
    /// Dimension selection using a sibling value, when specified.
    pub dimension_dispatch: Option<DimensionDispatch>,
}

impl FieldDescriptor {
    /// Returns the field dimension using the string found at the dispatch path, if any.
    pub fn dimension_with_sibling(&self, sibling_value: Option<&str>) -> ValueDimension {
        self.dimension_dispatch
            .zip(sibling_value)
            .and_then(|(dispatch, sibling)| {
                dispatch
                    .cases
                    .iter()
                    .find_map(|&(value, dimension)| (value == sibling).then_some(dimension))
            })
            .unwrap_or(self.slot.dimension)
    }
}

/// How a record's variant is identified on the wire.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Discriminator {
    /// Plain record with only shared fields.
    None,
    /// String-valued tag field, such as `op`, `kind`, `step`, `mode`, or `type`.
    Internal(&'static FieldDescriptor),
    /// Variant name encoded as an object key or as a string for a unit variant.
    External,
}

/// One variant of a tagged record, including a Recipe v1 node operation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VariantDescriptor {
    /// Exact tag spelling.
    pub name: &'static str,
    /// Variant-specific fields. For an external tag, this is empty for a unit
    /// variant or contains the single field whose key is the tag itself.
    pub fields: &'static [FieldDescriptor],
}

impl VariantDescriptor {
    /// Looks up a variant-specific field by its JSON key.
    pub fn field(&self, name: &str) -> Option<&'static FieldDescriptor> {
        self.fields.iter().find(|field| field.name == name)
    }
}

/// Fields and variant layout of one Recipe v1 record context.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecordDescriptor {
    /// How to select a variant.
    pub discriminator: Discriminator,
    /// Fields shared across the variants, excluding the discriminator field.
    pub fields: &'static [FieldDescriptor],
    /// Tagged variants in canonical registry order.
    pub variants: &'static [VariantDescriptor],
    /// Variant-specific fields for an internal discriminator that may be omitted.
    pub untagged_fields: Option<&'static [FieldDescriptor]>,
}

impl RecordDescriptor {
    /// Looks up the variant with the given wire spelling.
    pub fn variant(&self, name: &str) -> Option<&'static VariantDescriptor> {
        self.variants.iter().find(|variant| variant.name == name)
    }

    /// Looks up a field for the active variant, including its tag and shared fields.
    /// Without a variant, external tags are inferred from the field name and
    /// internal tags expose their tag and shared fields.
    pub fn field(&self, variant: Option<&str>, name: &str) -> Option<&'static FieldDescriptor> {
        let variant = match (variant, self.discriminator) {
            (Some(tag), _) => Some(self.variant(tag)?),
            (None, Discriminator::External) => self.variant(name),
            (None, _) => None,
        };
        if let Discriminator::Internal(tag) = self.discriminator
            && tag.name == name
        {
            return Some(tag);
        }
        let local = variant.map_or_else(|| self.untagged_fields.unwrap_or_default(), |v| v.fields);
        self.fields
            .iter()
            .chain(local)
            .find(|field| field.name == name)
    }
}

macro_rules! records {
    ($($(#[$doc:meta])* $kind:ident => $descriptor:path),+ $(,)?) => {
        /// A named record context in Recipe v1 or a session edit payload.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[non_exhaustive]
        pub enum RecordKind {
            $($(#[$doc])* $kind),+
        }

        /// Returns all record contexts described by the metadata.
        pub const fn record_kinds() -> &'static [RecordKind] {
            &[$(RecordKind::$kind),+]
        }

        /// Returns the static descriptor for a record context.
        pub const fn record(kind: RecordKind) -> &'static RecordDescriptor {
            match kind {
                $(RecordKind::$kind => &$descriptor),+
            }
        }
    };
}

records! {
    /// Reusable definition selected by `op`.
    Node => nodes::NODE,
    /// Placed instance, including its children.
    Placement => geometry::PLACEMENT,
    /// Properties of a simulated link.
    RigidBody => physics::RIGID_BODY,
    /// Connection to a parent link, selected by motion kind.
    KinematicJoint => physics::KINEMATIC_JOINT,
    /// Actuator command, gains, and limits.
    JointActuator => physics::JOINT_ACTUATOR,
    /// Revolute bounds authored in degrees.
    RevoluteLimits => physics::REVOLUTE_LIMITS,
    /// Prismatic bounds authored in meters.
    PrismaticLimits => physics::PRISMATIC_LIMITS,
    /// Coupling with an angular offset in degrees.
    RevoluteMimic => physics::REVOLUTE_MIMIC,
    /// Coupling with a linear offset in meters.
    PrismaticMimic => physics::PRISMATIC_MIMIC,
    /// Collision proxy representation.
    CollisionProxyKind => physics::COLLISION_PROXY_KIND,
    /// Convex hull vertex limit.
    ConvexHull => physics::CONVEX_HULL,
    /// Limits on recursive convex decomposition.
    ConvexDecomposition => physics::CONVEX_DECOMPOSITION,
    /// Translation, rotation, and scale.
    Transform => geometry::TRANSFORM,
    /// A source bounds anchor, target bounds anchor, and offset along one axis.
    AxisAlign => geometry::AXIS_ALIGN,
    /// Two-dimensional sketch and its holes.
    Profile => geometry::PROFILE,
    /// Profile extrusion and Boolean operation on a face workplane.
    FaceFeatureOp => geometry::FACE_FEATURE_OP,
    /// Three-dimensional sweep path.
    Path => geometry::PATH,
    /// One placed section of a loft.
    LoftSection => geometry::LOFT_SECTION,
    /// One joint of a skeleton hull and its optional parent ID.
    SkeletonHullNode => geometry::SKELETON_HULL_NODE,
    /// Spatial deformation selected by `kind`.
    Deform => geometry::DEFORM,
    /// Analytical or mesh shading normal projection selected by `kind`.
    NormalTransferMode => geometry::NORMAL_TRANSFER_MODE,
    /// Recursive predicate over logical faces.
    FaceSelector => geometry::FACE_SELECTOR,
    /// Recursive predicate over logical edges.
    EdgeSelector => geometry::EDGE_SELECTOR,
    /// Payload of the `in_box` face selector.
    SelectorBox => geometry::SELECTOR_BOX,
    /// Payload of the `facing` face selector.
    SelectorFacing => geometry::SELECTOR_FACING,
    /// Payload of the `face_tag` edge selector.
    SelectorFaceTag => geometry::SELECTOR_FACE_TAG,
    /// Payload of the `on_seam` edge selector.
    SelectorOnSeam => geometry::SELECTOR_ON_SEAM,
    /// Edge predicate and initial sharpness for a crease.
    Crease => geometry::CREASE,
    /// Required cardinality of a selection.
    Assertion => geometry::ASSERTION,
    /// Named local attachment frame.
    SocketDef => geometry::SOCKET_DEF,
    /// Named socket or built-in bounds anchor.
    SocketRef => geometry::SOCKET_REF,
    /// Placement attachment selected by `kind`.
    Attach => geometry::ATTACH,
    /// External cleanup operation selected by `step`.
    Cleanup => geometry::CLEANUP,
    /// Procedural texture selected by `kind`.
    Texture => assets::TEXTURE,
    /// Texture reference and UV transform.
    TextureSlot => assets::TEXTURE_SLOT,
    /// Height pattern selected by `kind`.
    HeightSource => assets::HEIGHT_SOURCE,
    /// Convex edge-wear parameters.
    EdgeWear => surface::EDGE_WEAR,
    /// Cavity dirt and ambient occlusion parameters.
    CavityAo => surface::CAVITY_AO,
    /// Periodic roughness variation.
    RoughnessNoise => surface::ROUGHNESS_NOISE,
    /// Geometric decal projector selected by `kind`.
    DecalProjection => surface::DECAL_PROJECTION,
    /// Decal pattern selected by `kind`.
    DecalPattern => surface::DECAL_PATTERN,
    /// Sketch paint gradient selected by `kind`.
    DecalGradient => surface::DECAL_GRADIENT,
    /// Metallic-roughness material.
    Material => assets::MATERIAL,
    /// Alpha coverage and blending selected by `mode`.
    AlphaMode => assets::ALPHA_MODE,
    /// Named forest of joints.
    Skeleton => assets::SKELETON,
    /// Named joint and its rest transform.
    Joint => assets::JOINT,
    /// Recipe skeleton or live external skin reference and weight assignment strategy.
    Skin => assets::SKIN,
    /// Weight assignment selected by `kind`.
    Weights => assets::WEIGHTS,
    /// A joint's coordinate along a weight gradient.
    WeightStop => assets::WEIGHT_STOP,
    /// Keyed TRS or morph weight animation track.
    Animation => animation::ANIMATION,
    /// Samples for one animated property.
    TrackValues => animation::TRACK_VALUES,
    /// Rotation samples around a fixed axis.
    AxisAngle => animation::AXIS_ANGLE,
    /// Euler rotation samples in a declared order.
    Euler => animation::EULER,
    /// Samples for one named morph weight.
    MorphWeight => animation::MORPH_WEIGHT,
    /// Procedural motion selected by `kind`.
    Motion => animation::MOTION,
    /// Oscillation channel selected by `kind`.
    Channel => animation::CHANNEL,
    /// Template parameter declaration selected by `type`.
    Parameter => payloads::PARAMETER,
    /// Top-level canonical Recipe v1 object.
    Recipe => payloads::RECIPE,
    /// Top-level JSON template with optional parameter declarations.
    RecipeTemplate => payloads::RECIPE_TEMPLATE,
    /// Explicitly typed session parameter override selected by `kind`.
    TypedParamValue => payloads::TYPED_PARAM_VALUE,
    /// Session compile options.
    CompileProfile => payloads::COMPILE_PROFILE,
    /// Root target for an insertion or replacement edit.
    RootTarget => payloads::ROOT_TARGET,
    /// Root target for a removal edit.
    ExistingRootTarget => payloads::EXISTING_ROOT_TARGET,
}

/// Returns all canonical Recipe v1 node operations in registry order.
pub const fn node_ops() -> &'static [VariantDescriptor] {
    record(RecordKind::Node).variants
}

/// Looks up a canonical node operation by its `op` string.
pub fn node_op(name: &str) -> Option<&'static VariantDescriptor> {
    record(RecordKind::Node).variant(name)
}

/// One step through a record or collection to a concrete value slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotPathSegment<'a> {
    /// Field in the current record, or key in a string-keyed map.
    Field {
        /// Field or map key.
        name: &'a str,
        /// Active tag of the containing record, when known.
        variant: Option<&'a str>,
    },
    /// Zero-based element index.
    Element(usize),
}

/// The value reached by a concrete path through the metadata.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum PathSlot {
    /// Named record field, with its presence and nullability rules.
    Field(&'static FieldDescriptor),
    /// Array element or string-keyed map value.
    Item(&'static SlotDescriptor),
}

impl PathSlot {
    /// Returns the value rules at this path.
    pub const fn slot(self) -> &'static SlotDescriptor {
        match self {
            Self::Field(field) => &field.slot,
            Self::Item(slot) => slot,
        }
    }
}

/// Looks up a slot by its field and element path, starting at a record.
///
/// The path provides the active internal tag at each tagged record. Fixed-size
/// arrays check the index against their declared length. Collection membership
/// and active tags in a particular recipe are checked by the caller.
pub fn field_for_path(kind: RecordKind, path: &[SlotPathSegment<'_>]) -> Option<PathSlot> {
    use SlotPathSegment::{Element, Field};

    let (Field { name, variant }, rest) = path.split_first()? else {
        return None;
    };
    let mut slot = PathSlot::Field(record(kind).field(*variant, name)?);
    for segment in rest {
        slot = match (slot.slot().shape, segment) {
            (FieldShape::Record(kind), Field { name, variant }) => {
                PathSlot::Field(record(kind).field(*variant, name)?)
            }
            (FieldShape::Map(item), Field { variant: None, .. })
            | (FieldShape::Array(item), Element(_)) => PathSlot::Item(item),
            (FieldShape::FixedArray { length, element }, Element(index)) if *index < length => {
                PathSlot::Item(element)
            }
            _ => return None,
        };
    }
    Some(slot)
}
