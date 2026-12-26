use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, ImageData, MetadataValue, PixelFormat,
    Positions, SharedBytes, TexcoordValues,
};

#[test]
fn matrix_metadata_keeps_the_common_value_slot_compact() {
    assert!(size_of::<MetadataValue>() <= 32);
}

#[test]
fn shared_bytes_move_unique_storage_without_reallocation() {
    let mut source = Vec::with_capacity(32);
    source.extend_from_slice(b"pixels");
    let allocation = source.as_ptr();
    let shared = SharedBytes::from(source);
    assert_eq!(shared.as_ptr(), allocation);
    let handle = shared.clone().try_into_vec().unwrap_err();
    assert!(shared.ptr_eq(&handle));
    let copied = handle.into_vec();
    assert_eq!(copied, b"pixels");
    assert_ne!(copied.as_ptr(), allocation);
    let moved = shared.into_vec();
    assert_eq!(moved.as_ptr(), allocation);
    assert_eq!(moved.capacity(), 32);
}

#[test]
fn moves_position_allocations_when_the_precision_matches() {
    let mut single = Vec::with_capacity(8);
    single.push([1.25_f32, -2.0, 3.0]);
    let (pointer, capacity) = (single.as_ptr(), single.capacity());
    let single = Positions::F32(single).into_f32_vec();
    assert_eq!((single.as_ptr(), single.capacity()), (pointer, capacity));
    assert_eq!(single, [[1.25, -2.0, 3.0]]);

    let mut double = Vec::with_capacity(8);
    double.push([1.25_f64, -2.0, 3.0]);
    let (pointer, capacity) = (double.as_ptr(), double.capacity());
    let double = Positions::F64(double).into_f64_vec();
    assert_eq!((double.as_ptr(), double.capacity()), (pointer, capacity));
    assert_eq!(double, [[1.25, -2.0, 3.0]]);
}

#[test]
fn converts_position_precision_using_standard_casts() {
    let narrowed = Positions::F64(vec![[1.0 + 2.0_f64.powi(-25), -0.0, f64::MAX]]).into_f32_vec();
    assert_eq!(
        narrowed[0].map(f32::to_bits),
        [
            1.0_f32.to_bits(),
            (-0.0_f32).to_bits(),
            f32::INFINITY.to_bits(),
        ]
    );

    let widened = Positions::F32(vec![[16_777_216.0, -0.0, 0.125]]).into_f64_vec();
    assert_eq!(
        widened[0].map(f64::to_bits),
        [
            16_777_216.0_f64.to_bits(),
            (-0.0_f64).to_bits(),
            0.125_f64.to_bits(),
        ]
    );
}

#[test]
fn takes_matching_texture_coordinates_without_losing_mismatched_streams() {
    let pairs = vec![[0.25, 0.75]];
    let pointer = pairs.as_ptr();
    let mismatched = TexcoordValues::Vec2(pairs).into_vec3().unwrap_err();
    let pairs = mismatched.into_vec2().unwrap();
    assert_eq!(pairs.as_ptr(), pointer);
    assert_eq!(pairs, [[0.25, 0.75]]);

    let triples = vec![[0.25, 0.75, -2.0]];
    let pointer = triples.as_ptr();
    let mismatched = TexcoordValues::Vec3(triples).into_vec2().unwrap_err();
    let triples = mismatched.into_vec3().unwrap();
    assert_eq!(triples.as_ptr(), pointer);
    assert_eq!(triples, [[0.25, 0.75, -2.0]]);
}

#[test]
fn moves_authored_rgba_without_changing_its_color_space() {
    let authored = vec![[0.5, 0.25, 0.75, 0.125]];
    let pointer = authored.as_ptr();
    let channel = ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::SrgbColor,
        authored,
    );
    let rgba = channel.into_rgba_f32();
    assert_eq!(rgba.as_ptr(), pointer);
    assert_eq!(rgba, [[0.5, 0.25, 0.75, 0.125]]);
}

#[test]
fn moves_the_arc_for_both_image_payloads_and_returns_none_for_external_images() {
    let bytes: SharedBytes = SharedBytes::from([10, 20, 30, 40]);
    let encoded = ImageData::Encoded {
        bytes: bytes.clone(),
        media_type: Some("image/png".into()),
        uri: Some("image.png".into()),
    };
    let pixels = ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: bytes.clone(),
    };

    for payload in [encoded, pixels] {
        let extracted = payload.into_bytes().unwrap();
        assert!(SharedBytes::ptr_eq(&extracted, &bytes));
        assert_eq!(extracted.as_ref(), [10, 20, 30, 40]);
    }
    assert_eq!(bytes.try_into_vec().unwrap(), [10, 20, 30, 40]);
    assert!(
        ImageData::External {
            uri: "image.png".into(),
            media_type: None,
        }
        .into_bytes()
        .is_none()
    );
}
