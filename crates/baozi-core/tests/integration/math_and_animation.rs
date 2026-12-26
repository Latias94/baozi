use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationTarget, AnimationValues, EulerOrder, Mat4, NodeId, Quat, Vec3,
};

#[test]
fn transpose_swaps_rows_and_columns() {
    let matrix = Mat4::from_cols_array_2d([
        [1.0, 2.0, 3.0, 4.0],
        [5.0, 6.0, 7.0, 8.0],
        [9.0, 10.0, 11.0, 12.0],
        [13.0, 14.0, 15.0, 16.0],
    ]);
    let transposed = matrix.transpose();
    assert_eq!(
        transposed.to_cols_array_2d(),
        [
            [1.0, 5.0, 9.0, 13.0],
            [2.0, 6.0, 10.0, 14.0],
            [3.0, 7.0, 11.0, 15.0],
            [4.0, 8.0, 12.0, 16.0],
        ]
    );
    assert_eq!(transposed.transpose(), matrix);
}

#[test]
fn trs_decomposability_checks_affinity_and_scale_invariant_orthogonality() {
    let rotation = EulerOrder::Xyz.to_quat([0.25, -0.5, 1.0]);
    for scale in [
        [-2.0, 3.0, 4.0],
        [-2.0, 0.0, 4.0],
        [0.0, 0.0, 4.0],
        [0.0; 3],
        [1_000.0; 3],
        [10_000.0; 3],
    ] {
        assert!(Mat4::from_trs(Vec3::ONE, rotation, scale.into()).is_trs_decomposable());
    }
    let mut matrix = Mat4::IDENTITY;
    matrix.columns[1][0] = 0.5e-6;
    assert!(matrix.is_trs_decomposable());
    matrix.columns[0][0] = 100.0;
    assert!(matrix.is_trs_decomposable());
    matrix.columns[1][0] = 2.0e-6;
    assert!(!matrix.is_trs_decomposable());
    matrix.columns[2] = [0.0; 4];
    assert!(!matrix.is_trs_decomposable());

    matrix = Mat4::IDENTITY;
    matrix.columns[0][3] = 0.5;
    assert!(!matrix.is_trs_decomposable());
    matrix = Mat4::IDENTITY;
    matrix.columns[3][0] = f32::INFINITY;
    assert!(!matrix.is_trs_decomposable());
}

#[test]
fn sheared_cofactor_is_column_major_and_reflection_preserves_the_normal_sign() {
    let mut matrix = Mat4::from_cols_array_2d([
        [2.0, 0.0, 0.0, 0.0],
        [3.0, 4.0, 0.0, 0.0],
        [5.0, 6.0, 8.0, 0.0],
        [11.0, 13.0, 17.0, 1.0],
    ]);
    assert_eq!(matrix.determinant3x3_f64(), 64.0);
    let cofactor = [[32.0, -24.0, -2.0], [0.0, 16.0, -12.0], [0.0, 0.0, 8.0]];
    assert_eq!(matrix.normal_cofactor_f64(), cofactor);

    let normal = matrix.transform_normal_f64([2.0, 0.0, 0.0]).unwrap();
    let [x, y, z]: [f64; 3] = normal;
    assert!(x > 0.0);
    assert!((x * x + y * y + z * z - 1.0).abs() < 1e-15);
    assert!((3.0 * x + 4.0 * y).abs() < 1e-14);
    assert!((5.0 * x + 6.0 * y + 8.0 * z).abs() < 1e-14);

    matrix.columns[0][0] = -2.0;
    assert_eq!(matrix.determinant3x3_f64(), -64.0);
    assert_eq!(
        matrix.normal_cofactor_f64(),
        [[32.0, -24.0, -2.0], [0.0, -16.0, 12.0], [0.0, 0.0, -8.0]]
    );
    assert_eq!(
        matrix.transform_normal_f64([2.0, 0.0, 0.0]),
        Some(normal.map(|part| -part))
    );
    assert_eq!(
        matrix.transform_normal(Vec3::new(0.0, 0.0, 5.0)),
        Some(Vec3::new(0.0, 0.0, 1.0))
    );
}

#[test]
fn singular_cofactor_retains_surviving_normals() {
    let mut matrix = Mat4::from_cols_array_2d([
        [1.0, 0.0, 1.0, 0.0],
        [0.0, 1.0, 2.0, 0.0],
        [0.0; 4],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    assert_eq!(matrix.determinant3x3_f64(), 0.0);
    assert_eq!(
        matrix.normal_cofactor_f64(),
        [[0.0; 3], [0.0; 3], [-1.0, -2.0, 1.0]]
    );
    let normal = matrix
        .transform_normal_f64([f64::MAX, 0.0, f64::from_bits(1)])
        .unwrap();
    for (actual, expected) in normal.into_iter().zip([-1.0, -2.0, 1.0]) {
        assert!((actual - expected / 6.0_f64.sqrt()).abs() < 1e-15);
    }
    assert_eq!(matrix.transform_normal_f64([1.0, 0.0, 0.0]), None);

    matrix.columns[1] = [0.0; 4];
    assert_eq!(matrix.normal_cofactor_f64(), [[0.0; 3]; 3]);
    assert_eq!(matrix.transform_normal_f64([0.0, 0.0, 1.0]), None);

    let matrix = Mat4::from_cols_array_2d([
        [7.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [7.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    assert_eq!(matrix.transform_normal_f64([1.0, 2.0, 3.0]), None);
    assert_eq!(
        matrix.transform_normal_f64([f64::MAX, 1.0, f64::MAX]),
        Some([0.0, 0.0, -1.0])
    );
}

#[test]
fn determinant_distinguishes_reflection_and_rank_loss_after_cancellation() {
    let mut matrix = Mat4::from_cols_array_2d([
        [4_000_000.0, 3_999_999.0, 3_000_000.0, 0.0],
        [4_000_001.0, 4_000_000.0, 5_000_000.0, 0.0],
        [8_000_001.0, 7_999_999.0, 8_000_000.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    // The third column is the sum of the first two, plus an offset along Z.
    // The Z component of the cross product of the first two columns is exactly one.
    for offset in [-1.0, 0.0, 1.0] {
        matrix.columns[2][2] = 8_000_000.0 + offset;
        assert_eq!(matrix.determinant3x3_f64(), f64::from(offset));
        let [x, _, _] = matrix.transform_normal_f64([0.0, 0.0, 1.0]).unwrap();
        assert_eq!(x < 0.0, offset < 0.0);
    }
}

#[test]
fn normal_transform_handles_extreme_lengths_and_rejects_invalid_directions() {
    let mut matrix = Mat4::from_trs(Vec3::ZERO, Quat::IDENTITY, [4.0, 0.25, 2.0].into());
    assert_eq!(
        matrix.transform_normal_f64([0.0, f64::MAX, 0.0]),
        Some([0.0, 1.0, 0.0])
    );
    assert_eq!(
        matrix.transform_normal_f64([f64::from_bits(1), 0.0, 0.0]),
        Some([1.0, 0.0, 0.0])
    );
    assert_eq!(matrix.transform_normal(Vec3::ZERO), None);
    for invalid in [f64::NAN, f64::INFINITY] {
        assert_eq!(matrix.transform_normal_f64([1.0, invalid, 0.0]), None);
    }
    matrix.columns[0][0] = f32::NAN;
    assert_eq!(matrix.transform_normal_f64([0.0, 0.0, 1.0]), None);
}

#[test]
fn euler_orders_match_intrinsic_axis_rotations() {
    let angles = [0.4, -0.9, 1.1];
    let vector = [1.0, 2.0, -3.0];
    for (order, axes) in [
        (EulerOrder::Xyz, [0, 1, 2]),
        (EulerOrder::Xzy, [0, 2, 1]),
        (EulerOrder::Yxz, [1, 0, 2]),
        (EulerOrder::Yzx, [1, 2, 0]),
        (EulerOrder::Zxy, [2, 0, 1]),
        (EulerOrder::Zyx, [2, 1, 0]),
    ] {
        // Apply the principal-axis matrices to the column vector from right to left.
        let expected = axes.into_iter().rev().fold(vector, |mut vector, axis| {
            let (sin, cos) = f64::from(angles[axis]).sin_cos();
            let i = (axis + 1) % 3;
            let j = (axis + 2) % 3;
            let (a, b) = (vector[i], vector[j]);
            vector[i] = cos * a - sin * b;
            vector[j] = sin * a + cos * b;
            vector
        });
        let rotation = order.to_quat(angles);
        assert!((rotation.length() - 1.0).abs() <= f32::EPSILON);
        let matrix = Mat4::from_trs(Vec3::ZERO, rotation, Vec3::ONE);
        let actual = matrix.transform_point3_f64(vector);
        assert!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 2e-7),
            "{order:?}: got {actual:?}, expected {expected:?}"
        );
    }
}

#[test]
fn euler_conversion_narrows_after_composing() {
    let tiny = f32::from_bits(1);
    let rotation = EulerOrder::Xyz.to_quat([tiny, tiny, std::f32::consts::FRAC_PI_2]);
    assert_eq!(rotation.x, tiny);
}

#[test]
fn animation_constructors_preserve_authored_data_and_default_to_clamp() {
    let target = AnimationTarget::NodeScale(NodeId::new(3));
    let values = AnimationValues::Vec3(vec![[1.0; 3], [2.0; 3]]);
    let channel = AnimationChannel::new(
        target.clone(),
        AnimationInterpolation::Linear,
        vec![0.25, 0.5],
        values.clone(),
    );
    assert_eq!(channel.target, target);
    assert_eq!(channel.interpolation, AnimationInterpolation::Linear);
    assert_eq!(channel.extrapolation, AnimationExtrapolation::Clamp);
    assert_eq!(channel.timestamps, [0.25, 0.5]);
    assert_eq!(channel.values, values);

    let clip = AnimationClip::new(1.5, vec![channel.clone()]);
    assert_eq!(clip.duration, 1.5);
    assert_eq!(clip.channels, [channel]);
    assert_eq!(clip.name, None);
    assert!(clip.metadata.is_empty());
}
