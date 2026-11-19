use std::convert::Infallible;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::SceneValidationLimits;
use crate::appearance::{
    ClearcoatFactors, EmissionFactors, LegacyMaterialFactors, PbrMetallicRoughnessFactors,
    PbrSpecularGlossinessFactors, SheenFactors, TextureChannel, ThicknessFactors,
    TransmissionFactors, validate_material_semantics, validate_texture_binding_semantics,
};
use crate::canonical_scene::store::production::{
    AppearanceAuthoringBatch, AuthoringRange, CanonicalAuthoringControl, ImageAuthoring,
    ImageLocalId, MaterialAuthoring, MaterialBindingAuthoring, ObservedResourceAuthoring,
    ResourceIdentityLocalId, SamplerAuthoring, SamplerLocalId, SessionOpaqueReason,
    TextureAuthoring, TextureLocalId,
};
use crate::extension::ExtensionMediaType;
use crate::image::{MipmapFilter, TexelFilter, TextureAddressMode};
use crate::math::{Color, Vec2, Vec3};
use crate::provenance::ResourceIdentity;

use super::*;

struct AuthoringControl;

impl CanonicalAuthoringControl for AuthoringControl {
    type Error = Infallible;
    type Reservation = u64;

    fn poll(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn run_unit<R>(&mut self, mut action: impl FnMut() -> R) -> Result<R, Self::Error> {
        Ok(action())
    }

    fn reserve_scratch(&mut self, bytes: u64) -> Result<Self::Reservation, Self::Error> {
        Ok(bytes)
    }

    fn validate_scratch(&mut self, _reservation: &Self::Reservation) -> Result<(), Self::Error> {
        Ok(())
    }

    fn resize_scratch(
        &mut self,
        reservation: &mut Self::Reservation,
        required_bytes: u64,
    ) -> Result<(), Self::Error> {
        *reservation = required_bytes;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interrupted(usize);

#[derive(Default)]
struct Control {
    completed: usize,
    byte_completed: usize,
    reject_before: Option<usize>,
    panic_before: Option<usize>,
}

impl Control {
    fn execute<R>(&mut self, byte: bool, action: impl FnOnce() -> R) -> Result<R, Interrupted> {
        if self.reject_before == Some(self.completed) {
            return Err(Interrupted(self.completed));
        }
        if self.panic_before == Some(self.completed) {
            // Avoid panic-hook/output allocations in the partial-buffer allocation probe.
            std::panic::resume_unwind(Box::new(Interrupted(self.completed)));
        }
        let result = action();
        self.completed += 1;
        self.byte_completed += usize::from(byte);
        Ok(result)
    }
}

impl TypedStorageBuildControl for Control {
    type Error = Interrupted;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.execute(false, action)
    }
    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.execute(true, || ())?;
        }
        self.execute(true, action)
    }
}

struct BuiltAppearance {
    rows: AppearanceRows,
    payloads: AppearancePayloads,
}

fn full_factors() -> MaterialFactors {
    let tiny = f32::from_bits(1);
    let metallic =
        PbrMetallicRoughnessFactors::try_new([-0.0, tiny, 0.5], 0.7, -0.0, 0.25).unwrap();
    let specular = PbrSpecularGlossinessFactors::try_new(
        Color::linear_rgba(0.1, 0.2, 0.3, -0.0),
        Vec3::new(tiny, 0.0, -0.0),
        0.75,
    )
    .unwrap();
    let legacy = LegacyMaterialFactors::try_new(
        Vec3::new(-0.0, 0.5, 2.0),
        Vec3::new(3.0, 4.0, 5.0),
        Vec3::new(6.0, 7.0, 8.0),
        Vec3::new(9.0, 10.0, 11.0),
        128.25,
        -0.0,
    )
    .unwrap();
    MaterialFactors::empty()
        .with_emission(EmissionFactors::try_new(Vec3::new(0.0, tiny, -0.0), Some(-0.0)).unwrap())
        .with_pbr_metallic_roughness(Some(metallic))
        .with_pbr_specular_glossiness(Some(specular))
        .with_legacy(Some(legacy))
        .with_clearcoat(Some(ClearcoatFactors::try_new(-0.0, 0.125).unwrap()))
        .with_transmission(Some(TransmissionFactors::try_new(0.75).unwrap()))
        .with_thickness(Some(ThicknessFactors::try_new(3.5).unwrap()))
        .with_sheen(Some(
            SheenFactors::try_new(Vec3::new(5.0, -0.0, tiny), 0.5).unwrap(),
        ))
}

fn with_fixture<T>(action: impl FnOnce(&AppearanceConstruction<'_>) -> T) -> T {
    let image_a = vec![0_u8, 255, 7];
    let resource_bytes = vec![42_u8, 128, 0, 99];
    let image_c = vec![3_u8, 1];
    let png = ExtensionMediaType::new("image/png").unwrap();
    let jpeg = ExtensionMediaType::new("image/jpeg").unwrap();
    let images = [
        ImageAuthoring::encoded(&image_a, Presence::Present(&png)),
        ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent),
        ImageAuthoring::encoded(&image_c, Presence::Present(&jpeg)),
    ];
    let identity = ResourceIdentity::new("fixtures/appearance-build.png").unwrap();
    let resources =
        [
            ObservedResourceAuthoring::session_opaque(&identity, SessionOpaqueReason::CallerLabel)
                .with_snapshot_bytes(&resource_bytes),
        ];
    let sampler = SamplerState::new(
        TexelFilter::Nearest,
        TexelFilter::Linear,
        MipmapFilter::Nearest,
        TextureAddressMode::ClampToBorder,
        TextureAddressMode::ClampToEdge,
        TextureAddressMode::MirroredRepeat,
    );
    let samplers = [
        SamplerAuthoring::new(sampler),
        SamplerAuthoring::implicit_default(),
    ];
    let textures = [
        TextureAuthoring::new(ImageLocalId::new(2), SamplerLocalId::new(1)),
        TextureAuthoring::new(ImageLocalId::new(0), SamplerLocalId::new(0)),
        TextureAuthoring::new(ImageLocalId::new(1), SamplerLocalId::new(0)),
    ];
    let roles = [
        TextureRole::BaseColor,
        TextureRole::Normal,
        TextureRole::Specular,
        TextureRole::Displacement,
    ];
    let uv_sets = [u16::MAX, 0, 3, 17];
    let channels = [
        TextureChannelSwizzle::try_new(&[
            TextureChannel::One,
            TextureChannel::Blue,
            TextureChannel::Red,
            TextureChannel::Alpha,
        ])
        .unwrap(),
        TextureChannelSwizzle::RGB,
        TextureChannelSwizzle::RGB,
        TextureChannelSwizzle::try_new(&[TextureChannel::Zero]).unwrap(),
    ];
    let colors = [
        ColorInterpretation::SrgbColor,
        ColorInterpretation::Data,
        ColorInterpretation::LinearColor,
        ColorInterpretation::Data,
    ];
    let transform = TextureTransform::try_new(
        Vec2::new(-0.0, f32::from_bits(1)),
        -0.0,
        Vec2::new(-2.0, 0.0),
    )
    .unwrap();
    let base_key = TextureSourceKey::try_new("base:α").unwrap();
    let spec_key = TextureSourceKey::try_new("spec").unwrap();
    let keys = [Some(&base_key), None, Some(&spec_key), Some(&base_key)];
    let strengths = [0.75, -2.0, -0.0, -0.0];
    let bindings: [_; 4] = std::array::from_fn(|index| {
        MaterialBindingAuthoring::try_from_semantics(
            TextureLocalId::new([0, 1, 2, 0][index]),
            TextureBindingSemantics::new(
                roles[index],
                uv_sets[index],
                channels[index],
                colors[index],
                if index == 0 {
                    transform
                } else {
                    TextureTransform::IDENTITY
                },
                TextureStrength::try_new(strengths[index]).unwrap(),
                TextureBlendOperation::Replace,
                keys[index],
            ),
        )
        .unwrap()
    });
    let full = full_factors();
    let legacy_only = MaterialFactors::empty().with_legacy(full.legacy());
    let specular_only =
        MaterialFactors::empty().with_pbr_specular_glossiness(full.pbr_specular_glossiness());
    let shadings = [
        ShadingModel::PbrMetallicRoughness,
        ShadingModel::Unlit,
        ShadingModel::Lambert,
        ShadingModel::PbrSpecularGlossiness,
        ShadingModel::Unspecified,
    ];
    let alphas = [
        AlphaMode::mask(-0.0).unwrap(),
        AlphaMode::Blend,
        AlphaMode::Opaque,
        AlphaMode::Opaque,
        AlphaMode::Opaque,
    ];
    let factors = [
        full,
        MaterialFactors::empty(),
        legacy_only,
        specular_only,
        MaterialFactors::empty(),
    ];
    let material_name = String::from("材質");
    let other_name = String::from("α");
    let names = [
        Some(material_name.as_str()),
        Some(""),
        None,
        Some(other_name.as_str()),
        None,
    ];
    let materials: [_; 5] = std::array::from_fn(|index| {
        let mut material = MaterialAuthoring::try_from_semantics(
            [
                AuthoringRange::new(0, 2),
                AuthoringRange::new(2, 0),
                AuthoringRange::new(2, 2),
                AuthoringRange::new(4, 0),
                AuthoringRange::new(4, 0),
            ][index],
            MaterialSemantics::new(shadings[index], alphas[index], index == 0, factors[index]),
        )
        .unwrap();
        if let Some(name) = names[index] {
            material = material.with_name(name);
        }
        material
    });
    let mut control = AuthoringControl;
    let batch = AppearanceConstruction::measure(
        AppearanceAuthoringBatch::new(&images, &samplers, &textures, &bindings, &materials),
        &resources,
        SceneValidationLimits::default(),
        &mut control,
    )
    .unwrap();
    action(&batch)
}

fn vec3_bits(value: Vec3) -> [u32; 3] {
    [value.x, value.y, value.z].map(f32::to_bits)
}
fn color_bits(value: Color) -> [u32; 4] {
    [value.r, value.g, value.b, value.a].map(f32::to_bits)
}

fn assert_factor_bits(actual: MaterialFactors, expected: MaterialFactors) {
    assert_eq!(
        vec3_bits(actual.emission().factor()),
        vec3_bits(expected.emission().factor())
    );
    match (
        actual.pbr_metallic_roughness(),
        expected.pbr_metallic_roughness(),
    ) {
        (Some(a), Some(e)) => {
            let (actual_rgb, actual_alpha) = a.base_color();
            let (expected_rgb, expected_alpha) = e.base_color();
            assert_eq!(actual_rgb.map(f32::to_bits), expected_rgb.map(f32::to_bits));
            assert_eq!(actual_alpha.to_bits(), expected_alpha.to_bits());
            assert_eq!(a.metallic().to_bits(), e.metallic().to_bits());
            assert_eq!(a.roughness().to_bits(), e.roughness().to_bits());
        }
        (None, None) => {}
        _ => panic!("metallic factor presence changed"),
    }
    match (
        actual.pbr_specular_glossiness(),
        expected.pbr_specular_glossiness(),
    ) {
        (Some(a), Some(e)) => {
            assert_eq!(color_bits(a.diffuse()), color_bits(e.diffuse()));
            assert_eq!(vec3_bits(a.specular()), vec3_bits(e.specular()));
            assert_eq!(a.glossiness().to_bits(), e.glossiness().to_bits());
        }
        (None, None) => {}
        _ => panic!("specular factor presence changed"),
    }
    match (actual.legacy(), expected.legacy()) {
        (Some(a), Some(e)) => {
            assert_eq!(vec3_bits(a.ambient()), vec3_bits(e.ambient()));
            assert_eq!(vec3_bits(a.diffuse()), vec3_bits(e.diffuse()));
            assert_eq!(vec3_bits(a.specular()), vec3_bits(e.specular()));
            assert_eq!(vec3_bits(a.emissive()), vec3_bits(e.emissive()));
            assert_eq!(a.shininess().to_bits(), e.shininess().to_bits());
            assert_eq!(a.opacity().to_bits(), e.opacity().to_bits());
        }
        (None, None) => {}
        _ => panic!("legacy factor presence changed"),
    }
    assert_eq!(
        actual.emission().strength().map(f32::to_bits),
        expected.emission().strength().map(f32::to_bits)
    );
    assert_eq!(
        actual
            .clearcoat()
            .map(|value| [value.factor(), value.roughness()].map(f32::to_bits)),
        expected
            .clearcoat()
            .map(|value| [value.factor(), value.roughness()].map(f32::to_bits))
    );
    assert_eq!(
        actual.transmission().map(|value| value.factor().to_bits()),
        expected
            .transmission()
            .map(|value| value.factor().to_bits())
    );
    assert_eq!(
        actual.thickness().map(|value| value.thickness().to_bits()),
        expected
            .thickness()
            .map(|value| value.thickness().to_bits())
    );
    assert_eq!(
        actual
            .sheen()
            .map(|value| (vec3_bits(value.color()), value.roughness().to_bits())),
        expected
            .sheen()
            .map(|value| (vec3_bits(value.color()), value.roughness().to_bits()))
    );
}

#[test]
fn build_owns_resolved_images_and_compact_text_in_source_order_with_exact_work() {
    let (storage, plan, rows_control, payload_control) = with_fixture(|batch| {
        let plan = batch.storage_plan();
        assert_eq!(plan.row_counts(), [3, 2, 3, 4, 5]);
        assert_eq!(plan.payload_counts(), [9, 45]);
        assert_eq!(
            plan.rows_capacities()
                .unwrap()
                .map(|capacity| capacity.desired_capacity()),
            [3, 2, 3, 4, 5]
        );
        assert_eq!(
            plan.payload_capacities()
                .unwrap()
                .map(|capacity| capacity.desired_capacity()),
            [9, 45]
        );
        let mut rows_control = Control::default();
        let mut payload_control = Control::default();
        let mut built = None;
        let observed = allocation_counter::measure(|| {
            built = Some((
                batch.build_rows(&mut rows_control).unwrap(),
                batch.build_payloads(&mut payload_control).unwrap(),
            ));
        });
        let ((rows, row_bytes), (payloads, payload_bytes)) = built.unwrap();
        assert_eq!(
            row_bytes + payload_bytes,
            u64::try_from(observed.bytes_current).unwrap(),
        );
        (
            BuiltAppearance { rows, payloads },
            plan,
            rows_control,
            payload_control,
        )
    });
    // Every authoring buffer, session-resource snapshot, and bounded text value
    // has left scope. The following slices borrow only the new retained value.
    assert_eq!(rows_control.completed, 17);
    assert_eq!(rows_control.byte_completed, 0);
    assert_eq!(payload_control.completed, 66);
    assert_eq!(payload_control.byte_completed, 54);
    assert_eq!(
        payload_control.byte_completed,
        plan.name_bytes() + storage.payloads.image_bytes.len()
    );
    assert_eq!(
        AppearanceStoragePlan::for_storage(&storage.rows, &storage.payloads).unwrap(),
        plan
    );
    assert_eq!(
        storage.payloads.image_bytes,
        [0, 255, 7, 42, 128, 0, 99, 3, 1]
    );
    assert_eq!(storage.rows.images[0].payload, TableRange::new(0, 3));
    assert_eq!(storage.rows.images[1].payload, TableRange::new(3, 4));
    assert_eq!(storage.rows.images[2].payload, TableRange::new(7, 2));
    assert_eq!(
        storage.rows.images[1]
            .payload
            .get(&storage.payloads.image_bytes)
            .unwrap(),
        [42, 128, 0, 99]
    );
    assert_eq!(
        storage.payloads.text,
        "image/pngimage/jpegbase:αspecbase:α材質α".as_bytes()
    );
    assert_eq!(
        storage.rows.images[0]
            .media_type
            .unwrap()
            .get(&storage.payloads.text),
        Some("image/png")
    );
    assert!(storage.rows.images[1].media_type.is_none());
    assert_eq!(
        storage.rows.images[2]
            .media_type
            .unwrap()
            .get(&storage.payloads.text),
        Some("image/jpeg")
    );
    assert_eq!(
        storage.rows.bindings[0].source_key,
        Some(TextRange(TableRange::new(19, 7)))
    );
    assert!(storage.rows.bindings[1].source_key.is_none());
    assert_eq!(
        storage.rows.bindings[2].source_key,
        Some(TextRange(TableRange::new(26, 4)))
    );
    assert_eq!(
        storage.rows.bindings[3].source_key,
        Some(TextRange(TableRange::new(30, 7)))
    );
    assert_eq!(
        storage.rows.materials[0]
            .name
            .unwrap()
            .get(&storage.payloads.text),
        Some("材質")
    );
    assert_eq!(
        storage.rows.materials[1].name,
        Some(TextRange(TableRange::new(43, 0)))
    );
    assert!(storage.rows.materials[2].name.is_none());
    assert_eq!(
        storage.rows.materials[3]
            .name
            .unwrap()
            .get(&storage.payloads.text),
        Some("α")
    );
    assert!(storage.rows.materials[4].name.is_none());
    assert_eq!(
        storage.rows.samplers[0].state,
        SamplerState::new(
            TexelFilter::Nearest,
            TexelFilter::Linear,
            MipmapFilter::Nearest,
            TextureAddressMode::ClampToBorder,
            TextureAddressMode::ClampToEdge,
            TextureAddressMode::MirroredRepeat,
        )
    );
    assert_eq!(
        storage.rows.samplers[1].state,
        SamplerState::CANONICAL_DEFAULT
    );
    assert!(!storage.rows.samplers[0].implicit_default);
    assert!(storage.rows.samplers[1].implicit_default);
    for (row, (image, sampler)) in storage.rows.textures.iter().zip([(2, 1), (0, 0), (1, 0)]) {
        assert_eq!(row.image, StoredImageIndex(image));
        assert_eq!(row.sampler, StoredSamplerIndex(sampler));
    }
    for (row, (texture, role, uv_set, strength, color)) in storage.rows.bindings.iter().zip([
        (
            0,
            TextureRole::BaseColor,
            u16::MAX,
            0.75_f32,
            ColorInterpretation::SrgbColor,
        ),
        (1, TextureRole::Normal, 0, -2.0, ColorInterpretation::Data),
        (
            2,
            TextureRole::Specular,
            3,
            -0.0,
            ColorInterpretation::LinearColor,
        ),
        (
            0,
            TextureRole::Displacement,
            17,
            -0.0,
            ColorInterpretation::Data,
        ),
    ]) {
        assert_eq!(row.texture, StoredTextureIndex(texture));
        assert_eq!(row.role, role);
        assert_eq!(row.uv_set, uv_set);
        assert_eq!(row.strength.get().to_bits(), strength.to_bits());
        assert_eq!(row.color, color);
        assert_eq!(row.blend, TextureBlendOperation::Replace);
    }
    assert_eq!(
        storage.rows.bindings[0].channels.as_slice(),
        [
            TextureChannel::One,
            TextureChannel::Blue,
            TextureChannel::Red,
            TextureChannel::Alpha
        ]
    );
    assert_eq!(
        storage.rows.bindings[3].channels.as_slice(),
        [TextureChannel::Zero]
    );
    let transform = storage.rows.bindings[0].transform;
    assert_eq!(
        [
            transform.offset().x,
            transform.offset().y,
            transform.rotation_radians(),
            transform.scale().x,
            transform.scale().y
        ]
        .map(f32::to_bits),
        [
            (-0.0_f32).to_bits(),
            1,
            (-0.0_f32).to_bits(),
            (-2.0_f32).to_bits(),
            0
        ]
    );
    for (row, (range, shading)) in storage.rows.materials.iter().zip([
        (TableRange::new(0, 2), ShadingModel::PbrMetallicRoughness),
        (TableRange::new(2, 0), ShadingModel::Unlit),
        (TableRange::new(2, 2), ShadingModel::Lambert),
        (TableRange::new(4, 0), ShadingModel::PbrSpecularGlossiness),
        (TableRange::new(4, 0), ShadingModel::Unspecified),
    ]) {
        assert_eq!(row.bindings, range);
        assert_eq!(row.shading, shading);
        assert!(validate_material_semantics(row.semantics()).is_ok());
    }
    assert!(storage.rows.materials[0].double_sided);
    assert!(!storage.rows.materials[1].double_sided);
    assert_eq!(
        storage.rows.materials[0]
            .alpha
            .mask_cutoff()
            .unwrap()
            .to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(storage.rows.materials[1].alpha, AlphaMode::Blend);
    assert_eq!(storage.rows.materials[2].alpha, AlphaMode::Opaque);
    assert_factor_bits(storage.rows.materials[0].factors, full_factors());
    assert_factor_bits(storage.rows.materials[1].factors, MaterialFactors::empty());
    assert_factor_bits(
        storage.rows.materials[2].factors,
        MaterialFactors::empty().with_legacy(full_factors().legacy()),
    );
    assert_factor_bits(
        storage.rows.materials[3].factors,
        MaterialFactors::empty()
            .with_pbr_specular_glossiness(full_factors().pbr_specular_glossiness()),
    );
    for row in &storage.rows.bindings {
        let key = row.source_key.map(|range| {
            TextureSourceKey::try_new(range.get(&storage.payloads.text).unwrap()).unwrap()
        });
        assert!(validate_texture_binding_semantics(row.semantics(key.as_ref())).is_ok());
    }
}

#[test]
fn encoded_payload_uses_bounded_byte_admissions_and_keeps_exact_work() {
    #[derive(Default)]
    struct ByteControl {
        scalar_actions: usize,
        byte_spans: Vec<u16>,
        reject_byte_span: Option<usize>,
    }

    impl TypedStorageBuildControl for ByteControl {
        type Error = Interrupted;

        fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            self.scalar_actions += 1;
            Ok(action())
        }

        fn run_string_units<R>(
            &mut self,
            bytes: u16,
            action: impl FnOnce() -> R,
        ) -> Result<R, Self::Error> {
            if self.reject_byte_span == Some(self.byte_spans.len()) {
                return Err(Interrupted(self.byte_spans.len()));
            }
            self.byte_spans.push(bytes);
            Ok(action())
        }
    }

    let length = baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS * 4 + 1;
    let encoded: Vec<_> = (0..length).map(|index| index as u8).collect();
    let images = [ImageAuthoring::encoded(&encoded, Presence::Absent)];
    let batch = AppearanceConstruction::measure(
        AppearanceAuthoringBatch::new(&images, &[], &[], &[], &[]),
        &[],
        SceneValidationLimits::default(),
        &mut AuthoringControl,
    )
    .unwrap();
    let mut control = ByteControl::default();
    let (payload, _) = batch.build_payloads(&mut control).unwrap();
    assert_eq!(payload.image_bytes, encoded);
    assert_eq!(
        control.scalar_actions, 1,
        "only resolve the image descriptor"
    );
    assert_eq!(control.byte_spans.len(), 5);
    assert_eq!(
        control
            .byte_spans
            .iter()
            .map(|&bytes| usize::from(bytes))
            .sum::<usize>(),
        length
    );
    assert!(control.byte_spans.iter().all(|&bytes| bytes > 0
        && usize::from(bytes) <= baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS));

    let mut denied = ByteControl {
        reject_byte_span: Some(1),
        byte_spans: Vec::with_capacity(5),
        ..ByteControl::default()
    };
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            batch.build_payloads(&mut denied),
            Err(AppearanceStorageBuildError::Storage(
                TypedStorageBuildError::Control(Interrupted(1))
            ))
        ));
    });
    assert_eq!(
        denied.byte_spans,
        [baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS as u16]
    );
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}

#[test]
fn each_row_action_releases_partial_rows_on_error_and_unwind() {
    with_fixture(|batch| {
        let mut completed = Control::default();
        batch.build_rows(&mut completed).unwrap();
        for before in 0..completed.completed {
            let mut control = Control {
                reject_before: Some(before),
                ..Control::default()
            };
            let allocations = allocation_counter::measure(|| {
                assert!(matches!(batch.build_rows(&mut control),
                    Err(AppearanceStorageBuildError::Storage(TypedStorageBuildError::Control(Interrupted(completed)))) if completed == before));
            });
            assert_eq!(control.completed, before);
            assert_eq!(control.byte_completed, 0);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
            let mut control = Control {
                panic_before: Some(before),
                ..Control::default()
            };
            let allocations = allocation_counter::measure(|| {
                let result = catch_unwind(AssertUnwindSafe(|| batch.build_rows(&mut control)));
                assert!(result.is_err());
                drop(result);
            });
            assert_eq!(control.completed, before);
            assert_eq!(control.byte_completed, 0);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
        }
    });
}

#[test]
fn each_payload_descriptor_byte_and_string_action_releases_buffers_on_error_and_unwind() {
    with_fixture(|batch| {
        let mut completed = Control::default();
        batch.build_payloads(&mut completed).unwrap();
        for before in 0..completed.completed {
            let mut control = Control {
                reject_before: Some(before),
                ..Control::default()
            };
            let allocations = allocation_counter::measure(|| {
                let rows = batch.build_rows(Control::default()).unwrap().0;
                assert!(matches!(batch.build_payloads(&mut control),
                    Err(AppearanceStorageBuildError::Storage(TypedStorageBuildError::Control(Interrupted(completed)))) if completed == before));
                drop(rows);
            });
            assert_eq!(control.completed, before);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
            let mut control = Control {
                panic_before: Some(before),
                ..Control::default()
            };
            let allocations = allocation_counter::measure(|| {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    let rows = batch.build_rows(Control::default()).unwrap().0;
                    let payloads = batch.build_payloads(&mut control).unwrap().0;
                    BuiltAppearance { rows, payloads }
                }));
                assert!(result.is_err());
                drop(result);
            });
            assert_eq!(control.completed, before);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
        }
    });
}

#[test]
fn row_and_payload_shapes_preserve_lengths_with_spare_capacity() {
    with_fixture(|batch| {
        let plan = batch.storage_plan();
        let mut storage = BuiltAppearance {
            rows: batch.build_rows(Control::default()).unwrap().0,
            payloads: batch.build_payloads(Control::default()).unwrap().0,
        };
        storage.rows.images.reserve(100);
        storage.rows.materials.reserve(20);
        storage.payloads.image_bytes.reserve(200);
        storage.payloads.text.reserve(400);
        assert_eq!(
            AppearanceStoragePlan::for_storage(&storage.rows, &storage.payloads).unwrap(),
            plan
        );
    });
}

#[test]
fn empty_owners_have_separate_empty_capacities_and_zero_allocations_or_work() {
    let mut authoring = AuthoringControl;
    let batch = AppearanceConstruction::measure(
        AppearanceAuthoringBatch::empty(),
        &[],
        SceneValidationLimits::default(),
        &mut authoring,
    )
    .unwrap();
    let plan = batch.storage_plan();
    assert_eq!(plan.row_counts(), [0; 5]);
    assert_eq!(plan.payload_counts(), [0; 2]);
    assert_eq!(
        plan.rows_capacities()
            .unwrap()
            .map(|capacity| capacity.desired_capacity()),
        [0; 5]
    );
    assert_eq!(
        plan.payload_capacities()
            .unwrap()
            .map(|capacity| capacity.desired_capacity()),
        [0; 2]
    );
    assert_eq!(plan.name_bytes(), 0);
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        let storage = BuiltAppearance {
            rows: batch.build_rows(&mut control).unwrap().0,
            payloads: batch.build_payloads(&mut control).unwrap().0,
        };
        assert!(
            storage.rows.images.is_empty()
                && storage.rows.samplers.is_empty()
                && storage.rows.textures.is_empty()
        );
        assert!(storage.rows.bindings.is_empty() && storage.rows.materials.is_empty());
        assert!(storage.payloads.image_bytes.is_empty() && storage.payloads.text.is_empty());
    });
    assert_eq!(control.completed, 0);
    assert_eq!(control.byte_completed, 0);
    assert_eq!(allocations.count_total, 0);
}

#[test]
fn absent_and_empty_names_still_require_payload_descriptor_actions_without_allocating() {
    let material = MaterialAuthoring::try_from_semantics(
        AuthoringRange::new(0, 0),
        MaterialSemantics::new(
            ShadingModel::Unspecified,
            AlphaMode::Opaque,
            false,
            MaterialFactors::empty(),
        ),
    )
    .unwrap();
    let materials = [material, material.with_name(""), material];
    let batch = AppearanceConstruction::measure(
        AppearanceAuthoringBatch::new(&[], &[], &[], &[], &materials),
        &[],
        SceneValidationLimits::default(),
        &mut AuthoringControl,
    )
    .unwrap();
    let plan = batch.storage_plan();
    assert_eq!(plan.name_bytes(), 0);
    let mut rows_control = Control::default();
    let rows = batch.build_rows(&mut rows_control).unwrap().0;
    assert_eq!(rows.materials[0].name, None);
    assert_eq!(
        rows.materials[1].name,
        Some(TextRange(TableRange::new(0, 0)))
    );
    assert_eq!(rows.materials[2].name, None);
    assert_eq!(rows_control.completed, 3);
    assert_eq!(rows_control.byte_completed, 0);

    let mut payload_control = Control::default();
    let allocations = allocation_counter::measure(|| {
        let payloads = batch.build_payloads(&mut payload_control).unwrap().0;
        assert!(payloads.image_bytes.is_empty());
        assert!(payloads.text.is_empty());
        assert_eq!(
            AppearanceStoragePlan::for_storage(&rows, &payloads).unwrap(),
            plan
        );
    });
    assert_eq!(payload_control.completed, 3);
    assert_eq!(payload_control.byte_completed, 0);
    assert_eq!(allocations.count_total, 0);

    for before in 0..3 {
        let mut control = Control {
            reject_before: Some(before),
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            assert!(matches!(batch.build_payloads(&mut control),
                Err(AppearanceStorageBuildError::Storage(TypedStorageBuildError::Control(Interrupted(completed)))) if completed == before));
        });
        assert_eq!(control.completed, before);
        assert_eq!(control.byte_completed, 0);
        assert_eq!(allocations.count_total, 0);
    }
}

#[test]
fn checked_shape_describes_capacity_without_an_independent_build_entry() {
    assert!(
        std::mem::size_of::<AppearanceStoragePlan>() < std::mem::size_of::<[CapacityPlan; 7]>()
    );
    assert!(matches!(
        AppearanceStoragePlan::for_shape([u64::from(u32::MAX) + 1, 0, 0, 0, 0], [0; 2]),
        Err(StorePlanError::SizeOverflow)
    ));
    assert!(AppearanceStoragePlan::for_shape([0; 5], [u64::MAX; 2]).is_err());
}
