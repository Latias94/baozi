use std::sync::Arc;

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, ImageData, PixelFormat, Positions,
    TexcoordValues,
};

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
    let bytes: Arc<[u8]> = Arc::from([10, 20, 30, 40]);
    let encoded = ImageData::Encoded {
        bytes: Arc::clone(&bytes),
        media_type: Some("image/png".into()),
        uri: Some("image.png".into()),
    };
    let pixels = ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: Arc::clone(&bytes),
    };

    for payload in [encoded, pixels] {
        let extracted = payload.into_bytes().unwrap();
        assert!(Arc::ptr_eq(&extracted, &bytes));
        assert_eq!(extracted.as_ref(), [10, 20, 30, 40]);
    }
    assert_eq!(Arc::strong_count(&bytes), 1);
    assert!(
        ImageData::External {
            uri: "image.png".into(),
            media_type: None,
        }
        .into_bytes()
        .is_none()
    );
}
