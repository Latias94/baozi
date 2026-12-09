use std::ops::Bound::{Excluded, Included, Unbounded};

use crate::rig::{default_heat_diffusion, default_heat_iterations, default_max_influences};

use super::BareNameRule::{SkeletonRef, TextureRef};
use super::DefaultHint::{Bool, EmptyArray, EmptyObject, Float, String, Unsigned, Vector};
use super::RecordKind as R;
use super::ValueDimension::AngleDegrees;
use super::physics::{NONNEGATIVE, POSITIVE, RESTITUTION};
use super::slots::*;
use super::{FieldDescriptor, RecordDescriptor, ScalarWidth, SlotDescriptor, VariantDescriptor};

const COLOR: SlotDescriptor = fixed(4, &F32);
const COLOR_A: FieldDescriptor = req("color_a", COLOR);
const COLOR_B: FieldDescriptor = req("color_b", COLOR);
const TILES: FieldDescriptor = req("tiles", fixed(2, &U32));
const AXIS_UV: FieldDescriptor = opt("axis", tokens(&["u", "v"]), String("u"));
const STREAKS: FieldDescriptor = req("streaks", U32);
const SEED: FieldDescriptor = req("seed", U64);
const NOISE_PERIOD: SlotDescriptor = U32.number_range(Included(1.0), Included(256.0));
const THOUSANDTHS: SlotDescriptor = U32.number_range(Included(0.0), Included(1000.0));
const NOISE_SCALE: FieldDescriptor = req("scale", NOISE_PERIOD);
const OCTAVES: FieldDescriptor = req("octaves", U32.number_range(Included(1.0), Included(6.0)));
const PERSISTENCE: FieldDescriptor = req(
    "persistence_bp",
    U32.number_range(Included(100.0), Included(900.0)),
);
const CELLS: FieldDescriptor = req("cells", NOISE_PERIOD);
const JITTER: FieldDescriptor = req("jitter_bp", THOUSANDTHS);
const WIDTH: FieldDescriptor = req("width", U32);
const HEIGHT: FieldDescriptor = req("height", U32);
const REF: FieldDescriptor = req("logical_ref", STRING);

pub(super) static TEXTURE: RecordDescriptor = tagged!(
    "kind", &[],
    "checker" => &[WIDTH, HEIGHT, COLOR_A, COLOR_B, TILES],
    "stripes" => &[WIDTH, HEIGHT, COLOR_A, COLOR_B, req("count", U32), AXIS_UV],
    "grid" => &[WIDTH, HEIGHT, COLOR_A, COLOR_B, TILES, req("line_width", F32)],
    "gradient" => &[WIDTH, HEIGHT, COLOR_A, COLOR_B, AXIS_UV],
    "brushed_metal" => &[WIDTH, HEIGHT, COLOR_A, COLOR_B, STREAKS, SEED],
    "brick" => &[WIDTH, HEIGHT, req("brick_color", COLOR), req("mortar_color", COLOR), TILES, req("mortar_width", F32)],
    "metallic_roughness" => &[WIDTH, HEIGHT, req("occlusion", F32), req("roughness", F32), req("metallic", F32)],
    "normal_map" => &[WIDTH, HEIGHT, req("height_source", rec(R::HeightSource)), opt("strength", F32, Float(1.0))],
    "perlin_fbm" => &[WIDTH, HEIGHT, COLOR_A, COLOR_B, NOISE_SCALE, OCTAVES, PERSISTENCE, SEED],
    "worley_cells" => &[WIDTH, HEIGHT, COLOR_A, COLOR_B, CELLS, JITTER, SEED],
    "external_image" => &[REF],
    "external_svg" => &[REF, WIDTH, HEIGHT, nullable("background", COLOR)],
);

pub(super) static TEXTURE_SLOT: RecordDescriptor = RecordDescriptor::plain(&[
    req("texture", STRING.with_bare_name(TextureRef)),
    opt("uv_set", U32, Unsigned(0)),
    opt("offset", fixed(2, &F32), Vector(&[0.0; 2])),
    opt(
        "rotation_deg",
        numeric(ScalarWidth::F32, AngleDegrees),
        Float(0.0),
    ),
    opt("scale", fixed(2, &F32), Vector(&[1.0; 2])),
]);

pub(super) static HEIGHT_SOURCE: RecordDescriptor = tagged!(
    "kind", &[],
    "sine" => &[req("cycles", fixed(2, &U32))],
    "brushed_metal" => &[STREAKS, SEED],
    "perlin_fbm" => &[NOISE_SCALE, OCTAVES, PERSISTENCE, SEED],
    "worley" => &[CELLS, JITTER, SEED],
    "diamond_knurl" => &[req("cells_u", NOISE_PERIOD), req("cells_v", NOISE_PERIOD), req("depth_bp", THOUSANDTHS)],
);

const SLOT: SlotDescriptor = rec(R::TextureSlot);
pub(super) static MATERIAL: RecordDescriptor = RecordDescriptor::plain(&[
    opt("base_color", COLOR, Vector(&[1.0; 4])),
    opt("metallic", F32, Float(0.0)),
    opt("roughness", F32, Float(1.0)),
    opt("emissive", fixed(3, &F32), Vector(&[0.0; 3])),
    opt("double_sided", BOOL, Bool(false)),
    nullable("unlit", BOOL),
    nullable("alpha_mode", rec(R::AlphaMode)),
    nullable("emissive_strength", F32),
    nullable("ior", F32),
    nullable("transmission", F32),
    nullable("clearcoat", F32),
    nullable("clearcoat_roughness", F32),
    nullable("normal_scale", F32),
    nullable("occlusion_strength", F32),
    nullable("base_color_texture", SLOT),
    nullable("metallic_roughness_texture", SLOT),
    nullable("normal_texture", SLOT),
    nullable("emissive_texture", SLOT),
    nullable("occlusion_texture", SLOT),
    nullable("density_kg_m3", POSITIVE),
    nullable("static_friction", NONNEGATIVE),
    nullable("dynamic_friction", NONNEGATIVE),
    nullable(
        "torsional_friction",
        NONNEGATIVE.with_description("Resistance to twisting about the contact normal"),
    ),
    nullable(
        "rolling_friction",
        NONNEGATIVE.with_description("Resistance to rolling about the contact tangent axes"),
    ),
    nullable("restitution", RESTITUTION),
]);

pub(super) static ALPHA_MODE: RecordDescriptor = tagged!(
    "mode", &[],
    "opaque" => &[],
    "mask" => &[opt("cutoff", F32, Float(0.5))],
    "blend" => &[],
);

pub(super) static SKELETON: RecordDescriptor =
    RecordDescriptor::plain(&[req("joints", array(&rec(R::Joint)))]);

pub(super) static JOINT: RecordDescriptor = RecordDescriptor::plain(&[
    req("name", STRING),
    nullable("parent", STRING),
    opt("transform", rec(R::Transform), EmptyObject),
]);

pub(super) static SKIN: RecordDescriptor = RecordDescriptor::plain(&[
    nullable("skeleton", STRING.with_bare_name(SkeletonRef)).exactly_one("skin_source"),
    nullable(
        "from_placement",
        STRING.with_description("Placement providing a live external skin"),
    )
    .exactly_one("skin_source"),
    nullable(
        "skin_index",
        USIZE.with_description(
            "Zero-based skin ordinal for a placement containing multiple external skins",
        ),
    ),
    req("weights", rec(R::Weights)),
]);

pub(super) static WEIGHTS: RecordDescriptor = tagged!(
    "kind", &[],
    "rigid" => &[req("joint", STRING)],
    "axis_gradient" => &[
        req("axis", VEC3),
        req("stops", array(&rec(R::WeightStop))),
        opt("smoothstep", BOOL, Bool(false)),
    ],
    "bone_proximity" => &[
        req("falloff", F64),
        req("max_influences", USIZE),
        opt("allowed_bones", array(&STRING), EmptyArray),
    ],
    "bone_heat" => &[
        INFLUENCE_LIMIT,
        opt("diffusion", POSITIVE.with_description("Higher diffusion stiffness smooths joint transitions"),
            Float(default_heat_diffusion())),
        opt("max_iterations", U32.number_range(Included(16.0), Included(512.0)),
            Unsigned(default_heat_iterations() as u64)),
        opt("allowed_bones", array(&STRING), EmptyArray),
    ],
    "transfer" => &[
        req("source", STRING.with_description("Skinned placement sharing the target joint palette")),
        INFLUENCE_LIMIT,
        nullable("max_distance", METERS.number_range(Excluded(0.0), Unbounded)),
        opt("source_regions", array(&STRING).with_description("External mesh or node names, or procedural face tags"), EmptyArray),
    ],
    "by_face_tag" => &[req("rules", map(&STRING)), req("fallback_joint", STRING)],
);

const INFLUENCE_LIMIT: FieldDescriptor = opt(
    "max_influences",
    USIZE.number_range(Included(1.0), Included(4.0)),
    Unsigned(default_max_influences() as u64),
);

pub(super) static WEIGHT_STOP: RecordDescriptor =
    RecordDescriptor::plain(&[req("coord", METERS), req("joint", STRING)]);
