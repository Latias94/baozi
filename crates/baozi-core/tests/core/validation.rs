use super::triangle;
use baozi_core::*;

#[test]
fn cancelled_validation_returns_no_proof_and_preserves_legacy_validation() {
    let scene = Scene::new();
    let token = CancellationToken::new();
    let validated = scene.validate_with_cancellation(&token).unwrap();
    assert!(std::ptr::eq(validated.into_inner(), &scene));
    token.cancel();
    assert_eq!(
        scene.validate_with_cancellation(&token).unwrap_err(),
        ValidationError::Cancelled
    );
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn validation_policy_honors_cancellation_in_existing_validators() {
    let scene = Scene::new();
    let token = CancellationToken::new();
    let result = scene.validate_with_policy(&token, |scene| {
        token.cancel();
        assert_eq!(scene.validate(), Err(ValidationError::Cancelled));
        assert_eq!(
            scene.validate_allowing_sparse_morph_conflicts(),
            Err(ValidationError::Cancelled)
        );
        Ok(())
    });
    assert_eq!(result, Err(ValidationError::Cancelled));
    assert_eq!(scene.validate(), Ok(()));
}

fn scene_with_primitive(primitive: Primitive) -> Scene {
    Scene {
        meshes: vec![LogicalMesh::new(vec![primitive])],
        ..Default::default()
    }
}

fn texture_binding(
    role: TextureRole,
    swizzle: TextureChannelSwizzle,
    color_interpretation: ColorInterpretation,
) -> TextureBinding {
    {
        let mut binding = TextureBinding::new(role, TextureId(0));
        binding.blend_op = TextureBlendOp::Replace;
        binding.transform = TextureTransform::IDENTITY;
        binding.uv_set = 0;
        binding.swizzle = swizzle;
        binding.color_interpretation = color_interpretation;
        binding.strength = 1.0;
        binding
    }
}

#[test]
fn material_preserves_nonnegative_ior_and_requires_unit_sheen_color() {
    let mut material = Material::default();
    material.sheen = Some(SheenFactors {
        color: [0.0, 0.5, 1.0],
        roughness: 1.0,
    });
    let mut scene = Scene {
        materials: vec![material],
        ..Default::default()
    };
    for ior in [0.0, 0.5, 1.5] {
        scene.materials[0].ior = Some(ior);
        assert_eq!(scene.validate(), Ok(()));
    }
    for ior in [-1.0, f32::INFINITY, f32::NAN] {
        scene.materials[0].ior = Some(ior);
        assert_eq!(scene.validate(), Err(ValidationError::InvalidMaterial(0)));
    }
    scene.materials[0].ior = Some(0.0);
    for component in [1.0_f32.next_up(), -0.1, f32::NAN] {
        scene.materials[0].sheen.as_mut().unwrap().color[1] = component;
        assert_eq!(scene.validate(), Err(ValidationError::InvalidMaterial(0)));
    }
}

#[test]
fn toon_factors_use_documented_defaults_and_validate_all_parameters() {
    let default = ToonFactors::default();
    assert_eq!(default.shade_color, [1.0; 3]);
    assert_eq!(default.matcap_color, [1.0; 3]);
    assert_eq!(default.rim_color, [0.0; 3]);
    assert_eq!(default.outline_color, [0.0; 3]);
    assert_eq!(default.shading_shift, 0.0);
    assert_eq!(default.shading_toony, 0.9);
    assert_eq!(default.gi_equalization, 0.9);
    assert_eq!(default.rim_fresnel_power, 5.0);
    assert_eq!(default.rim_lift, 0.0);
    assert_eq!(default.rim_lighting_mix, 1.0);
    assert_eq!(default.outline_width_mode, ToonOutlineWidthMode::None);
    assert_eq!(default.outline_width, 0.0);
    assert_eq!(default.outline_lighting_mix, 1.0);
    assert!(!default.transparent_with_z_write);
    assert_eq!(default.render_queue_offset, 0);
    assert!(!default.animates_uvs());
    let valid = {
        let mut toon = ToonFactors::default();
        toon.shade_color = [2.0; 3];
        toon.shading_shift = -1.25;
        toon.shading_toony = 1.0;
        toon.matcap_color = [0.25, 0.5, 1.0];
        toon.rim_color = [2.0; 3];
        toon.rim_fresnel_power = 0.0;
        toon.rim_lift = -1.5;
        toon.outline_width = 0.0;
        toon.outline_color = [2.0; 3];
        toon
    };
    let mut material = Material::default();
    material.shading_model = ShadingModel::Toon;
    material.toon = Some(valid);
    let mut scene = Scene {
        materials: vec![material],
        ..Default::default()
    };
    assert_eq!(scene.validate(), Ok(()));
    for invalid in [
        {
            let mut toon = valid;
            toon.shade_color = [f32::NAN, 0.0, 0.0];
            toon
        },
        {
            let mut toon = valid;
            toon.shading_shift = f32::INFINITY;
            toon
        },
        {
            let mut toon = valid;
            toon.shading_toony = -0.1;
            toon
        },
        {
            let mut toon = valid;
            toon.matcap_color = [-0.1, 0.0, 0.0];
            toon
        },
        {
            let mut toon = valid;
            toon.rim_color = [0.0, -0.1, 0.0];
            toon
        },
        {
            let mut toon = valid;
            toon.rim_fresnel_power = -0.1;
            toon
        },
        {
            let mut toon = valid;
            toon.rim_lift = f32::INFINITY;
            toon
        },
        {
            let mut toon = valid;
            toon.outline_width = -0.1;
            toon
        },
        {
            let mut toon = valid;
            toon.outline_color = [0.0, 0.0, f32::INFINITY];
            toon
        },
        {
            let mut toon = valid;
            toon.gi_equalization = 1.5;
            toon
        },
        {
            let mut toon = valid;
            toon.rim_lighting_mix = -0.1;
            toon
        },
        {
            let mut toon = valid;
            toon.outline_lighting_mix = f32::NAN;
            toon
        },
        {
            let mut toon = valid;
            toon.render_queue_offset = 10;
            toon
        },
        {
            let mut toon = valid;
            toon.uv_animation_scroll_x = f32::INFINITY;
            toon
        },
    ] {
        scene.materials[0].toon = Some(invalid);
        assert_eq!(scene.validate(), Err(ValidationError::InvalidMaterial(0)));
    }
}

#[test]
fn animation_markers_validate_name_time_and_duration() {
    use baozi_core::{AnimationClip, AnimationMarker};

    let mut clip = AnimationClip::new(2.0, Vec::new());
    clip.markers = vec![
        AnimationMarker::new("LeftFootDown", 0.0),
        AnimationMarker::new("HitboxActive", 0.5).with_duration(1.0),
        AnimationMarker::new("EndEvent", 2.0),
    ];
    let mut scene = Scene::default();
    scene.animations.push(clip.clone());
    assert_eq!(scene.validate(), Ok(()));

    for bad_marker in [
        AnimationMarker::new("", 0.5),
        AnimationMarker::new("NegTime", -0.1),
        AnimationMarker::new("PastEnd", 2.1),
        AnimationMarker::new("NanTime", f64::NAN),
        AnimationMarker::new("NegDur", 0.5).with_duration(-0.1),
        AnimationMarker::new("NanDur", 0.5).with_duration(f64::NAN),
        AnimationMarker::new("OverrunsClip", 1.5).with_duration(0.6),
    ] {
        scene.animations[0].markers = vec![bad_marker];
        assert_eq!(scene.validate(), Err(ValidationError::InvalidAnimation(0)));
    }
}

#[cfg(feature = "serde")]
#[test]
fn toon_material_and_shade_color_use_the_canonical_serde_representation() {
    let mut material = Material::default();
    let mut toon = ToonFactors::default();
    toon.shade_color = [0.25, 0.5, 1.0];
    toon.shading_shift = -0.5;
    toon.shading_toony = 0.75;
    material.toon = Some(toon);
    let encoded = serde_json::to_value(&material).unwrap();
    assert_eq!(
        serde_json::from_value::<Material>(encoded).unwrap(),
        material
    );

    let role = serde_json::to_value(TextureRole::ShadeColor).unwrap();
    assert_eq!(role, serde_json::json!("ShadeColor"));
    assert_eq!(
        serde_json::from_value::<TextureRole>(role).unwrap(),
        TextureRole::ShadeColor
    );
}

#[test]
fn material_variant_mappings_check_both_ids_and_are_unique_per_primitive() {
    let mut primitive = triangle();
    primitive.material_variants = vec![
        (MaterialVariantId(0), MaterialId(0)),
        (MaterialVariantId(1), MaterialId(0)),
    ];
    let mut scene = scene_with_primitive(primitive.clone());
    scene.meshes[0].primitives.push(primitive);
    scene.materials = vec![Material::default(); 2];
    scene.material_variants = vec![MaterialVariant::default(); 2];
    assert_eq!(scene.validate(), Ok(()));

    for (mapping, error) in [
        (
            (MaterialVariantId(2), MaterialId(0)),
            ValidationError::InvalidId {
                arena: "material variant",
                id: 2,
            },
        ),
        (
            (MaterialVariantId(1), MaterialId(2)),
            ValidationError::InvalidId {
                arena: "material",
                id: 2,
            },
        ),
        (
            (MaterialVariantId(0), MaterialId(1)),
            ValidationError::DuplicateMaterialVariantMapping(MaterialVariantId(0)),
        ),
    ] {
        scene.meshes[0].primitives[0].material_variants[1] = mapping;
        assert_eq!(scene.validate(), Err(error));
    }
}

#[test]
fn texture_strength_checks_role_specific_ranges() {
    use ColorInterpretation::{Data, SrgbColor};
    use TextureChannelSwizzle as Swizzle;
    use TextureRole::*;

    for (role, swizzle, color, signed) in [
        (Normal, Swizzle::RGB, Data, true),
        (ClearcoatNormal, Swizzle::RGB, Data, true),
        (Height, Swizzle::RED, Data, true),
        (Displacement, Swizzle::RED, Data, true),
        (ShadingShift, Swizzle::RED, Data, true),
        (BaseColor, Swizzle::RGBA, SrgbColor, false),
        (Metallic, Swizzle::RED, Data, false),
        (Emissive, Swizzle::RGB, SrgbColor, false),
        (SheenColor, Swizzle::RGB, SrgbColor, false),
        (SpecularGlossiness, Swizzle::RGBA, SrgbColor, false),
        (Anisotropy, Swizzle::RGB, Data, false),
        (ShadeColor, Swizzle::RGB, SrgbColor, false),
        (Matcap, Swizzle::RGB, SrgbColor, false),
        (Rim, Swizzle::RGB, SrgbColor, false),
        (OutlineWidth, Swizzle::GREEN, Data, false),
        (UvAnimationMask, Swizzle::BLUE, Data, false),
        (DiffuseTransmission, Swizzle::RED, Data, false),
        (DiffuseTransmissionColor, Swizzle::RGB, SrgbColor, false),
    ] {
        let mut material = Material::default();
        material
            .bindings
            .push(texture_binding(role, swizzle, color));
        for (strength, valid) in [
            (0.0, true),
            (2.0, true),
            (-1.0, signed),
            (f32::INFINITY, false),
        ] {
            material.bindings[0].strength = strength;
            assert_eq!(material.is_valid(), valid, "{role:?} strength {strength}");
        }
    }
    let mut material = Material::default();
    material
        .bindings
        .push(texture_binding(Occlusion, Swizzle::RED, Data));
    for (strength, valid) in [(0.0, true), (1.0, true), (-0.1, false), (1.01, false)] {
        material.bindings[0].strength = strength;
        assert_eq!(material.is_valid(), valid, "occlusion strength {strength}");
    }
}

#[test]
fn material_validates_dispersion_and_diffuse_transmission() {
    let mut scene = Scene {
        materials: vec![Material::default()],
        ..Default::default()
    };
    for dispersion in [0.0, 0.25, 2.5] {
        scene.materials[0].dispersion = Some(dispersion);
        assert_eq!(scene.validate(), Ok(()));
    }
    for dispersion in [-0.01, f32::INFINITY, f32::NAN] {
        scene.materials[0].dispersion = Some(dispersion);
        assert_eq!(scene.validate(), Err(ValidationError::InvalidMaterial(0)));
    }
    scene.materials[0].dispersion = Some(0.1);
    scene.materials[0].diffuse_transmission = Some(DiffuseTransmissionFactors::default());
    assert_eq!(scene.validate(), Ok(()));
    for invalid in [
        DiffuseTransmissionFactors::new(-0.01, [1.0; 3]),
        DiffuseTransmissionFactors::new(1.01, [1.0; 3]),
        DiffuseTransmissionFactors::new(f32::NAN, [1.0; 3]),
        DiffuseTransmissionFactors::new(0.5, [-0.1, 0.5, 0.5]),
        DiffuseTransmissionFactors::new(0.5, [0.5, 1.0_f32.next_up(), 0.5]),
        DiffuseTransmissionFactors::new(0.5, [0.5, 0.5, f32::INFINITY]),
    ] {
        scene.materials[0].diffuse_transmission = Some(invalid);
        assert_eq!(scene.validate(), Err(ValidationError::InvalidMaterial(0)));
    }
}

#[test]
fn texture_channel_swizzles_preserve_channel_order() {
    use TextureChannel::*;
    use TextureChannelSwizzle as Swizzle;

    assert_eq!(Swizzle::GREEN.as_slice(), &[Green]);
    assert_eq!(Swizzle::BLUE.as_slice(), &[Blue]);
    assert_eq!(Swizzle::ALPHA.as_slice(), &[Alpha]);
    assert_eq!(Swizzle::BLUE_GREEN.as_slice(), &[Blue, Green]);
}

#[test]
fn texture_bindings_validate_output_lanes_and_color_interpretation() {
    use ColorInterpretation::{Data, LinearColor, SrgbColor};
    use TextureChannelSwizzle as Swizzle;
    use TextureRole::*;

    for (role, swizzle, color, valid) in [
        (BaseColor, Swizzle::RGB, LinearColor, true),
        (BaseColor, Swizzle::RGBA, SrgbColor, true),
        (BaseColor, Swizzle::RGB, Data, false),
        (Emissive, Swizzle::RGBA, SrgbColor, false),
        (SpecularGlossiness, Swizzle::RGB, LinearColor, false),
        (MetallicRoughness, Swizzle::BLUE_GREEN, Data, true),
        (MetallicRoughness, Swizzle::ALPHA, Data, false),
        (MetallicRoughness, Swizzle::BLUE_GREEN, LinearColor, false),
        (Normal, Swizzle::BLUE_GREEN, Data, true),
        (Normal, Swizzle::RGBA, Data, false),
        (Opacity, Swizzle::ALPHA, Data, true),
        (Opacity, Swizzle::ALPHA, SrgbColor, false),
        (ShadeColor, Swizzle::RGB, SrgbColor, true),
        (ShadeColor, Swizzle::RGB, Data, false),
        (Matcap, Swizzle::RGB, LinearColor, true),
        (Matcap, Swizzle::RGBA, LinearColor, false),
        (Rim, Swizzle::RGB, SrgbColor, true),
        (Rim, Swizzle::RED, SrgbColor, false),
        (ShadingShift, Swizzle::RED, Data, true),
        (ShadingShift, Swizzle::RGB, Data, false),
        (ShadingShift, Swizzle::RED, SrgbColor, false),
        (OutlineWidth, Swizzle::GREEN, Data, true),
        (OutlineWidth, Swizzle::RGB, Data, false),
        (OutlineWidth, Swizzle::GREEN, LinearColor, false),
        (UvAnimationMask, Swizzle::BLUE, Data, true),
        (UvAnimationMask, Swizzle::RGB, Data, false),
        (UvAnimationMask, Swizzle::BLUE, LinearColor, false),
    ] {
        assert_eq!(
            texture_binding(role, swizzle, color).is_valid(),
            valid,
            "{role:?} with {swizzle:?} and {color:?}"
        );
    }
    let outline_default = TextureBinding::new(OutlineWidth, TextureId::new(0));
    assert_eq!(outline_default.swizzle, Swizzle::GREEN);
    assert_eq!(outline_default.color_interpretation, Data);
    let uv_mask_default = TextureBinding::new(UvAnimationMask, TextureId::new(0));
    assert_eq!(uv_mask_default.swizzle, Swizzle::BLUE);
    assert_eq!(uv_mask_default.color_interpretation, Data);
    let mut binding = texture_binding(BaseColor, Swizzle::RGBA, SrgbColor);
    binding.transform.rotation = f32::NAN;
    assert!(!binding.is_valid());
}

#[test]
fn texture_transforms_require_only_finite_components() {
    let identity = TextureTransform::IDENTITY;
    assert!(identity.is_valid());
    assert!(
        TextureTransform {
            scale: Vec2::new(-1.0, 0.0),
            ..identity
        }
        .is_valid()
    );
    for transform in [
        TextureTransform {
            offset: Vec2::new(0.0, f32::NAN),
            ..identity
        },
        TextureTransform {
            rotation: f32::INFINITY,
            ..identity
        },
        TextureTransform {
            scale: Vec2::new(f32::NEG_INFINITY, 1.0),
            ..identity
        },
        TextureTransform {
            pivot: Vec2::new(f32::NAN, 0.0),
            ..identity
        },
    ] {
        assert!(!transform.is_valid());
    }
}

#[test]
fn rejects_empty_image_payloads_and_invalid_pixel_byte_counts() {
    let mut scene = Scene {
        images: vec![{
            let mut image = Image::new(ImageData::Pixels {
                width: 2,
                height: 1,
                format: PixelFormat::Rgb8,
                bytes: vec![0; 6].into(),
            });
            image.name = None;
            image.metadata = MetadataMap::new();
            image
        }],
        ..Default::default()
    };
    assert_eq!(scene.validate(), Ok(()));
    for data in [
        ImageData::Encoded {
            bytes: [].into(),
            media_type: None,
            uri: None,
        },
        ImageData::External {
            uri: String::new(),
            media_type: None,
        },
        ImageData::Pixels {
            width: 2,
            height: 1,
            format: PixelFormat::Rgb8,
            bytes: vec![0; 5].into(),
        },
        ImageData::Pixels {
            width: u32::MAX,
            height: u32::MAX,
            format: PixelFormat::Rgba32Float,
            bytes: [].into(),
        },
    ] {
        scene.images[0].data = data;
        assert_eq!(scene.validate(), Err(ValidationError::InvalidImage(0)));
    }
}

#[test]
fn rejects_collinear_scene_axes_and_invalid_unit_scales() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Default::default()
    };
    assert_eq!(scene.validate(), Ok(()));
    scene.space.front_axis = Some(Axis::NegY);
    assert_eq!(scene.validate(), Err(ValidationError::InvalidSpace));
    for scale in [0.0, -1.0, f64::INFINITY, f64::NAN] {
        scene.space = SceneSpace {
            unit_scale_to_meters: Some(scale),
            ..SceneSpace::GLTF
        };
        assert_eq!(scene.validate(), Err(ValidationError::InvalidSpace));
    }
}

#[test]
fn rejects_invalid_polygon_faces_and_line_strip_fan_counts() {
    use TopologyKind::*;

    for (topology, corners, polygon_face_sizes) in [
        (Polygons, 3, None),
        (Polygons, 2, Some(vec![2])),
        (Polygons, 4, Some(vec![3, 3])),
        (TriangleStrip, 2, None),
        (TriangleFan, 2, None),
        (LineStrip, 1, None),
        (LineLoop, 1, None),
        (Lines, 3, None),
    ] {
        let mut primitive = Primitive::new(topology, Positions::F32(vec![[0.0; 3]; corners]));
        primitive.polygon_face_sizes = polygon_face_sizes;
        assert_eq!(
            scene_with_primitive(primitive).validate(),
            Err(ValidationError::TopologyMismatch { topology, corners })
        );
    }
}

fn skinned_scene(rows: InfluenceRows) -> Scene {
    let mut primitive = triangle();
    primitive.influences = Some(rows);
    let mut scene = scene_with_primitive(primitive);
    scene.nodes.push({
        let mut node = Node::new();
        node.mesh_instances = vec![MeshInstanceId(0)];
        node
    });
    scene.roots.push(NodeId(0));
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
        instance.instance_transforms = None;
        instance.skin = Some(SkinId(0));
        instance.morph_weights = None;
        instance.metadata = MetadataMap::new();
        instance
    });
    scene
        .skins
        .push(Skin::new(vec![NodeId(0)], vec![Mat4::IDENTITY]));
    scene
}

#[test]
fn rejects_malformed_csr_rows_and_out_of_palette_joint_indices() {
    let rows = InfluenceRows {
        offsets: vec![0, 1, 1, 2],
        joints: vec![0, 0],
        weights: vec![1.0, 1.0],
    };
    let mut scene = skinned_scene(rows.clone());
    assert_eq!(scene.validate(), Ok(()));
    for invalid in [
        InfluenceRows {
            offsets: vec![0, 1, 2],
            ..rows.clone()
        },
        InfluenceRows {
            offsets: vec![1, 1, 1, 2],
            ..rows.clone()
        },
        InfluenceRows {
            offsets: vec![0, 1, 1, 1],
            ..rows.clone()
        },
        InfluenceRows {
            offsets: vec![0, 2, 1, 2],
            ..rows.clone()
        },
        InfluenceRows {
            weights: vec![1.0],
            ..rows.clone()
        },
        InfluenceRows {
            weights: vec![1.0, -0.1],
            ..rows.clone()
        },
        InfluenceRows {
            weights: vec![1.0, f32::NAN],
            ..rows.clone()
        },
        InfluenceRows {
            joints: vec![0, 1],
            ..rows
        },
    ] {
        scene.meshes[0].primitives[0].influences = Some(invalid);
        assert_eq!(scene.validate(), Err(ValidationError::InvalidInfluences));
    }
}

#[test]
fn empty_skin_is_reported_before_its_joint_palette_is_used() {
    let mut scene = skinned_scene(InfluenceRows {
        offsets: vec![0, 1, 2, 3],
        joints: vec![0; 3],
        weights: vec![1.0; 3],
    });
    assert_eq!(scene.validate(), Ok(()));
    scene.skins[0] = Skin::default();
    assert_eq!(scene.validate(), Err(ValidationError::InvalidSkin(0)));
}

fn scene_with_morph(deltas: MorphTargetDeltas) -> Scene {
    let mut primitive = triangle();
    primitive.morph_deltas.push(deltas);
    let mut scene = scene_with_primitive(primitive);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.0);
    scene
}

#[test]
fn morph_normal_deltas_require_vertex_domain_base_normals() {
    let mut scene = scene_with_morph(
        MorphTargetDeltas::default().with_normals(Some(MorphDelta::Dense(vec![[0.0; 3]; 3]))),
    );
    for (domain, count, expected) in [
        (Some(AttributeDomain::Vertex), 3, Ok(())),
        (None, 0, Err(ValidationError::InvalidMorph)),
        (
            Some(AttributeDomain::Corner),
            3,
            Err(ValidationError::InvalidMorph),
        ),
        (
            Some(AttributeDomain::Face),
            1,
            Err(ValidationError::InvalidMorph),
        ),
    ] {
        scene.meshes[0].primitives[0].normals = domain.map(|domain| TypedAttribute {
            domain,
            values: vec![[0.0, 0.0, 1.0]; count],
        });
        assert_eq!(scene.validate(), expected, "base normal domain {domain:?}");
    }
}

#[test]
fn morph_tangent_deltas_require_vertex_domain_base_tangents() {
    let mut scene = scene_with_morph(MorphTargetDeltas::default().with_tangents(Some(
        MorphDelta::Sparse {
            indices: vec![1],
            values: vec![[0.0, 1.0, 0.0]],
        },
    )));
    for (domain, count, expected) in [
        (Some(AttributeDomain::Vertex), 3, Ok(())),
        (None, 0, Err(ValidationError::InvalidMorph)),
        (
            Some(AttributeDomain::Corner),
            3,
            Err(ValidationError::InvalidMorph),
        ),
        (
            Some(AttributeDomain::Face),
            1,
            Err(ValidationError::InvalidMorph),
        ),
    ] {
        scene.meshes[0].primitives[0].tangents = domain.map(|domain| TangentAttribute {
            domain,
            basis: TangentBasis::SignInW,
            values: vec![[1.0, 0.0, 0.0, 1.0]; count],
        });
        assert_eq!(scene.validate(), expected, "base tangent domain {domain:?}");
    }
}

#[test]
fn rejects_invalid_dense_and_sparse_morph_delta_payloads() {
    let mut scene = scene_with_morph(
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![[0.0; 3]; 3]))),
    );
    assert_eq!(scene.validate(), Ok(()));
    for (indices, count) in [(vec![0], 0), (vec![1, 0], 2), (vec![1, 1], 2), (vec![3], 1)] {
        scene.meshes[0].primitives[0].morph_deltas[0].positions = Some(MorphDelta::Sparse {
            indices,
            values: vec![[0.0; 3]; count],
        });
        assert_eq!(scene.validate(), Err(ValidationError::InvalidMorph));
    }
    scene.meshes[0].primitives[0].morph_deltas[0].positions =
        Some(MorphDelta::Dense(vec![[0.0; 3]; 2]));
    assert_eq!(scene.validate(), Err(ValidationError::InvalidMorph));
    scene.meshes[0].primitives[0].morph_deltas[0].positions =
        Some(MorphDelta::Dense(vec![[0.0, f32::NAN, 0.0]; 3]));
    assert_eq!(
        scene.validate(),
        Err(ValidationError::NonFiniteValue("morph delta"))
    );
}

#[test]
fn tangent_handedness_is_exact_only_for_bases_that_encode_it() {
    let mut scene = scene_with_primitive(triangle());
    for (basis, sign, valid) in [
        (TangentBasis::SignInW, 1.0, true),
        (TangentBasis::MikkTSpace(0), -1.0, true),
        (TangentBasis::SignInW, 0.0, false),
        (TangentBasis::MikkTSpace(0), 1.0_f32.next_down(), false),
        (TangentBasis::Unknown, 0.0, true),
    ] {
        scene.meshes[0].primitives[0].tangents = Some(TangentAttribute {
            domain: AttributeDomain::Vertex,
            basis,
            values: vec![[1.0, 0.0, 0.0, sign]; 3],
        });
        let expected = if valid {
            Ok(())
        } else {
            Err(ValidationError::InvalidTangentSign)
        };
        assert_eq!(scene.validate(), expected, "{basis:?} sign {sign}");
    }
}

#[test]
fn custom_attribute_layout_errors_distinguish_name_lanes_and_scalar_count() {
    let mut primitive = triangle();
    let valid = CustomAttribute {
        name: "_TEMPERATURE".to_owned(),
        domain: AttributeDomain::Vertex,
        lanes: 1,
        data: CustomAttributeData::F64(vec![0.0; 3]),
    };
    primitive.custom_attributes.push(valid.clone());
    let mut scene = scene_with_primitive(primitive);
    assert_eq!(scene.validate(), Ok(()));
    scene.meshes[0].primitives[0].custom_attributes[0] = CustomAttribute {
        name: String::new(),
        ..valid.clone()
    };
    assert_eq!(
        scene.validate(),
        Err(ValidationError::EmptyCustomAttributeName)
    );
    scene.meshes[0].primitives[0].custom_attributes[0] = CustomAttribute {
        lanes: 0,
        data: CustomAttributeData::F64(Vec::new()),
        ..valid.clone()
    };
    let error = scene.validate().expect_err("accepted zero attribute lanes");
    assert_eq!(error, ValidationError::ZeroCustomAttributeLanes);
    assert!(error.to_string().contains("lane"), "{error}");
    scene.meshes[0].primitives[0].custom_attributes[0] = CustomAttribute {
        lanes: 2,
        ..valid.clone()
    };
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::AttributeLengthMismatch(error)) if error.expected == 6 && error.actual == 3
    ));
    scene.meshes[0].primitives[0].custom_attributes[0] = CustomAttribute {
        data: CustomAttributeData::F64(vec![0.0, f64::NAN, 0.0]),
        ..valid
    };
    assert_eq!(
        scene.validate(),
        Err(ValidationError::NonFiniteValue("custom attribute"))
    );
}

#[test]
fn bounds_require_nonempty_positions() {
    let primitive = Primitive::new(TopologyKind::Points, Positions::F32(Vec::new()));
    let mut scene = scene_with_primitive(primitive);
    assert_eq!(scene.validate(), Ok(()));
    scene.meshes[0].primitives[0].bounds = Some(Aabb {
        min: Vec3::ZERO,
        max: Vec3::ONE,
    });
    assert_eq!(scene.validate(), Err(ValidationError::InvalidBounds));
    scene.meshes[0].primitives[0].positions = Positions::F32(vec![[0.0; 3]]);
    assert_eq!(scene.validate(), Ok(()));
}

fn scene_with_channel(channel: AnimationChannel) -> Scene {
    Scene {
        roots: vec![NodeId(0)],
        nodes: vec![Node::default()],
        animations: vec![AnimationClip::new(1.0, vec![channel])],
        ..Default::default()
    }
}

#[test]
fn slerp_accepts_quaternion_samples_but_not_vector_samples() {
    let mut scene = scene_with_channel({
        let mut channel = AnimationChannel::new(
            AnimationTarget::NodeTranslation(NodeId(0)),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
        );
        channel.extrapolation = AnimationExtrapolation::Clamp;
        channel
    });
    assert_eq!(scene.validate(), Ok(()));
    scene.animations[0].channels[0].interpolation = AnimationInterpolation::Slerp;
    assert_eq!(scene.validate(), Err(ValidationError::InvalidAnimation(0)));

    let channel = &mut scene.animations[0].channels[0];
    let samples = vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]];
    channel.target = AnimationTarget::Pointer("/custom/rotation".to_owned());
    channel.values = AnimationValues::Vec4(samples.clone());
    assert_eq!(scene.validate(), Err(ValidationError::InvalidAnimation(0)));
    let channel = &mut scene.animations[0].channels[0];
    channel.target = AnimationTarget::NodeRotation(NodeId(0));
    channel.values = AnimationValues::Quat(samples);
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn cubic_quaternion_channels_require_three_values_per_key_and_unit_samples() {
    let mut samples = vec![
        [0.0; 4],
        [0.0, 0.0, 0.0, 1.0],
        [2.0, 0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0; 4],
    ];
    let mut scene = scene_with_channel({
        let mut channel = AnimationChannel::new(
            AnimationTarget::NodeRotation(NodeId(0)),
            AnimationInterpolation::CubicSpline,
            vec![0.0, 1.0],
            AnimationValues::Quat(samples.clone()),
        );
        channel.extrapolation = AnimationExtrapolation::Clamp;
        channel
    });
    assert_eq!(scene.validate(), Ok(()));
    scene.animations[0].channels[0].values = AnimationValues::Quat(samples[..5].to_vec());
    assert_eq!(scene.validate(), Err(ValidationError::InvalidAnimation(0)));
    samples[4] = [0.0; 4];
    scene.animations[0].channels[0].values = AnimationValues::Quat(samples);
    assert_eq!(scene.validate(), Err(ValidationError::InvalidAnimation(0)));
}

#[test]
fn camera_and_light_attachments_may_be_shared_but_not_repeated_on_one_node() {
    let mut scene = Scene {
        cameras: vec![Camera::default(); 2],
        lights: vec![Light::default(); 2],
        nodes: vec![
            {
                let mut node = Node::new();
                node.cameras = vec![CameraId(0), CameraId(1)];
                node.lights = vec![LightId(0), LightId(1)];
                node
            },
            {
                let mut node = Node::new();
                node.cameras = vec![CameraId(0)];
                node.lights = vec![LightId(0)];
                node
            },
        ],
        roots: vec![NodeId(0), NodeId(1)],
        ..Default::default()
    };
    assert_eq!(scene.validate(), Ok(()));
    scene.nodes[0].cameras.push(CameraId(0));
    let camera = scene.validate();
    scene.nodes[0].cameras.pop();
    scene.nodes[0].lights.push(LightId(0));
    let light = scene.validate();
    assert_eq!(
        camera,
        Err(ValidationError::DuplicateCameraAttachment {
            node: NodeId(0),
            camera: CameraId(0),
        })
    );
    assert_eq!(
        light,
        Err(ValidationError::DuplicateLightAttachment {
            node: NodeId(0),
            light: LightId(0),
        })
    );
}

#[test]
fn rejects_invalid_light_ranges_cones_and_area_dimensions() {
    for kind in [
        LightKind::Point { range: Some(0.0) },
        LightKind::Spot {
            range: None,
            inner_cone_angle: 0.5,
            outer_cone_angle: 0.25,
        },
        LightKind::Area {
            width: 0.0,
            height: 1.0,
        },
    ] {
        let scene = Scene {
            lights: vec![{
                let mut light = Light::default();
                light.kind = kind;
                light
            }],
            ..Default::default()
        };
        assert_eq!(scene.validate(), Err(ValidationError::InvalidLight(0)));
    }
}

#[test]
fn rejects_invalid_clip_planes_and_orthographic_extents() {
    for projection in [
        CameraProjection::Perspective {
            yfov: 0.75,
            aspect_ratio: None,
            znear: 1.0,
            zfar: Some(1.0),
        },
        CameraProjection::Orthographic {
            xmag: 1.0,
            ymag: 0.0,
            znear: 0.0,
            zfar: 1.0,
        },
    ] {
        let scene = Scene {
            cameras: vec![Camera::new(projection)],
            ..Default::default()
        };
        assert_eq!(scene.validate(), Err(ValidationError::InvalidCamera(0)));
    }
}
