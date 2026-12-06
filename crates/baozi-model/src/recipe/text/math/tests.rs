use super::*;

type Unary = fn(f64) -> Result<f64, MathError>;

const ONE: u64 = 0x3ff0_0000_0000_0000;
const NEG_ONE: u64 = 0xbff0_0000_0000_0000;
const HALF: u64 = 0x3fe0_0000_0000_0000;
const NEG_HALF: u64 = 0xbfe0_0000_0000_0000;
const SIN_45: u64 = 0x3fe6_a09e_667f_3bcd;
const NEG_SIN_45: u64 = 0xbfe6_a09e_667f_3bcd;
const COS_30: u64 = 0x3feb_b67a_e858_4caa;
const NEG_COS_30: u64 = 0xbfeb_b67a_e858_4caa;
const TAN_30: u64 = 0x3fe2_79a7_4590_331d;
const NEG_TAN_30: u64 = 0xbfe2_79a7_4590_331d;
const TAN_60: u64 = 0x3ffb_b67a_e858_4caa;
const NEG_TAN_60: u64 = 0xbffb_b67a_e858_4caa;
const ONE_RADIAN: f64 = f64::from_bits(0x404c_a5dc_1a63_c1f8);
const MIN_SUBNORMAL: f64 = f64::from_bits(1);

#[test]
fn conversion_constants_are_frozen() {
    assert_eq!(PI.to_bits(), 0x4009_21fb_5444_2d18);
    assert_eq!(RAD_TO_DEG.to_bits(), ONE_RADIAN.to_bits());
    assert_eq!(DEG_TO_RAD.to_bits(), 0x3f91_df46_a252_9d39);
    assert_eq!(DEG_TO_RAD_HI.to_bits(), 0x3f91_df46_a000_0000);
    assert_eq!(DEG_TO_RAD_LO.to_bits(), 0x3de2_94e9_c8ae_0ec6);
    assert_eq!(
        (DEG_TO_RAD_HI + DEG_TO_RAD_LO).to_bits(),
        DEG_TO_RAD.to_bits()
    );
}

#[test]
fn forward_trig_golden_bits() {
    // Checked against 85-digit Decimal Taylor series on exact binary64 inputs.
    // Tangent divides the two rounded kernels, which can shift its last bit.
    let vectors = [
        (0.0, 0, ONE, 0),
        (-0.0, 0, ONE, 0),
        (30.0, HALF, COS_30, TAN_30),
        (45.0, SIN_45, SIN_45, ONE),
        (60.0, COS_30, HALF, TAN_60),
        (120.0, COS_30, NEG_HALF, NEG_TAN_60),
        (135.0, SIN_45, NEG_SIN_45, NEG_ONE),
        (150.0, HALF, NEG_COS_30, NEG_TAN_30),
        (180.0, 0, NEG_ONE, 0),
        (210.0, NEG_HALF, NEG_COS_30, TAN_30),
        (240.0, NEG_COS_30, NEG_HALF, TAN_60),
        (300.0, NEG_COS_30, HALF, NEG_TAN_60),
        (330.0, NEG_HALF, COS_30, NEG_TAN_30),
        (360.0, 0, ONE, 0),
        (-30.0, NEG_HALF, COS_30, NEG_TAN_30),
        (-45.0, NEG_SIN_45, SIN_45, NEG_ONE),
        (-180.0, 0, NEG_ONE, 0),
        (
            89.999999999,
            ONE,
            0x3db3_30ae_d6d1_16e3,
            0x422a_ae2a_1223_54f2,
        ),
        (-1e-14, 0xbca9_2720_df4a_fd3b, ONE, 0xbca9_2720_df4a_fd3b),
        (
            1e16,
            0xbfef_838b_8c81_1c17,
            0x3fc6_3a1a_7e0b_738a,
            0xc016_af64_8056_a136,
        ),
        (
            -1e16,
            0x3fef_838b_8c81_1c17,
            0x3fc6_3a1a_7e0b_738a,
            0x4016_af64_8056_a136,
        ),
        (1e300, 0, ONE, 0),
        (-1e300, 0, ONE, 0),
        (
            f64::from_bits(0xfe37_e43c_8800_759d), // Next finite value below -1e300.
            0x3fef_0ca9_9f79_ba25,
            0xbfce_f74b_f2e4_b91d,
            0xc010_0b0a_2833_d3c4,
        ),
        (
            ONE_RADIAN,
            0x3fea_ed54_8f09_0cee,
            0x3fe1_4a28_0fb5_068b,
            0x3ff8_eb24_5cbe_e3a7,
        ),
        (
            f64::MAX,
            0x3fe9_3762_53f4_63d1,
            0xbfe3_b37f_b1bd_c939,
            0xbff4_7aa4_13b0_ee1e,
        ),
        (
            -f64::MAX,
            0xbfe9_3762_53f4_63d1,
            0xbfe3_b37f_b1bd_c939,
            0x3ff4_7aa4_13b0_ee1e,
        ),
        (f64::from_bits(10), 0, ONE, 0),
        (f64::from_bits(30), 1, ONE, 1),
        (-f64::from_bits(30), (1 << 63) | 1, ONE, (1 << 63) | 1),
    ];
    for (degrees, sine, cosine, tangent) in vectors {
        assert_eq!(
            sin_deg(degrees).map(f64::to_bits),
            Ok(sine),
            "sin({degrees})"
        );
        assert_eq!(
            cos_deg(degrees).map(f64::to_bits),
            Ok(cosine),
            "cos({degrees})"
        );
        assert_eq!(
            tan_deg(degrees).map(f64::to_bits),
            Ok(tangent),
            "tan({degrees})"
        );
    }
}

#[test]
fn exact_tangent_poles_are_domain_errors() {
    for (degrees, sine) in [
        (90.0, ONE),
        (-90.0, NEG_ONE),
        (270.0, NEG_ONE),
        (9_007_199_254_741_050.0, ONE),
        (-9_007_199_254_741_050.0, NEG_ONE),
    ] {
        assert_eq!(sin_deg(degrees).map(f64::to_bits), Ok(sine));
        assert_eq!(cos_deg(degrees).map(f64::to_bits), Ok(0));
        assert_eq!(
            tan_deg(degrees),
            Err(MathError::DomainError(
                "tan is undefined at odd multiples of 90deg"
            ))
        );
    }
}

#[test]
fn degree_reduction_preserves_fraction_and_sign() {
    let cases = [
        (-0.0, 0, 0),
        (-1e-14, 0, (-1e-14_f64).to_bits()),
        (-MIN_SUBNORMAL, 0, (1 << 63) | 1),
        (45.0, 0, 45.0_f64.to_bits()),
        (45.0_f64.next_up(), 1, 0xc046_7fff_ffff_ffff),
        ((-45.0_f64).next_down(), 3, 0x4046_7fff_ffff_ffff),
        (360.0_f64.next_down(), 0, 0xbd30_0000_0000_0000),
        (-360.0_f64.next_down(), 0, 0x3d30_0000_0000_0000),
        (4_503_599_627_370_495.5, 0, 15.5_f64.to_bits()),
        (9_007_199_254_740_991.0, 0, 31.0_f64.to_bits()),
        (9_007_199_254_740_992.0, 0, 32.0_f64.to_bits()),
        (1e16, 3, 10.0_f64.to_bits()),
        (-1e16, 1, (-10.0_f64).to_bits()),
        (-1e300, 0, 0),
    ];
    for (input, quadrant, residual) in cases {
        assert_eq!(
            reduce_degrees(input).map(|(q, r)| (q, r.to_bits())),
            Ok((quadrant, residual))
        );
    }
}

#[test]
fn integer_degree_reduction_covers_every_large_exponent() {
    let mut scale = 2_u128;
    for power in 1..=971_u64 {
        let exponent_bits = (power + 1075) << 52;
        for fraction in [0, 1, 0x3_abc7_f123_4a90, (1 << 52) - 1] {
            let magnitude = f64::from_bits(exponent_bits | fraction);
            let remainder = ((u128::from((1 << 52) | fraction) * scale) % 360) as u64;
            for (angle, expected) in [
                (magnitude, remainder),
                (-magnitude, (360 - remainder) % 360),
            ] {
                let (quadrant, residual) = reduce_degrees(angle).unwrap();
                assert!(quadrant < 4 && residual.abs() <= 45.0);
                let reduced = f64::from(quadrant) * 90.0 + residual;
                let modulo = if reduced < 0.0 {
                    reduced + 360.0
                } else {
                    reduced
                };
                assert_eq!(modulo, expected as f64, "power {power}, angle {angle}");
            }
        }
        scale = (scale + scale) % 360;
    }
}

#[test]
fn inverse_trig_golden_bits() {
    let vectors = [
        (1.0, 0x4056_8000_0000_0000, 0),
        (0.5, 0x403e_0000_0000_0000, 0x404e_0000_0000_0000),
        (0.0, 0, 0x4056_8000_0000_0000),
        (-0.0, 0, 0x4056_8000_0000_0000),
        (-0.5, 0xc03e_0000_0000_0000, 0x405e_0000_0000_0000),
        (-1.0, 0xc056_8000_0000_0000, 0x4066_8000_0000_0000),
        (0.25, 0x402c_f47c_7a2c_0560, 0x4052_e170_70ba_7f54),
        (0.75, 0x4048_4b91_80b2_7b47, 0x4044_b46e_7f4d_84b9),
        (
            0.5_f64.next_up(),
            0x403e_0000_0000_0002,
            0x404d_ffff_ffff_ffff,
        ),
        (
            1.0_f64.next_down(),
            0x4056_7fff_fc6b_447d,
            0x3eac_a5dc_1a63_c1f8,
        ),
        (
            (-1.0_f64).next_up(),
            0xc056_7fff_fc6b_447d,
            0x4066_7fff_fe35_a23e,
        ),
        (MIN_SUBNORMAL, 0x39, 0x4056_8000_0000_0000),
    ];
    for (input, asin_bits, acos_bits) in vectors {
        assert_eq!(asin_deg(input).map(f64::to_bits), Ok(asin_bits));
        assert_eq!(acos_deg(input).map(f64::to_bits), Ok(acos_bits));
    }
}

#[test]
fn inverse_trig_is_monotone_across_half_angle_boundary() {
    for center in [0.5_f64, -0.5] {
        let start = center.to_bits() - 128;
        for bits in start..(start + 256) {
            let x = f64::from_bits(bits);
            let next = x.next_up();
            assert!(asin_deg(x).unwrap() <= asin_deg(next).unwrap());
            assert!(acos_deg(x).unwrap() >= acos_deg(next).unwrap());
        }
    }
}

#[test]
fn atan2_golden_bits() {
    let vectors = [
        (0.0, 0.0, 0),
        (-0.0, 0.0, 0),
        (0.0, -0.0, 0),
        (-0.0, -0.0, 0),
        (0.0, 1.0, 0),
        (-0.0, -1.0, 0x4066_8000_0000_0000),
        (1.0, -0.0, 0x4056_8000_0000_0000),
        (-1.0, 0.0, 0xc056_8000_0000_0000),
        (1.0, 1.0, 0x4046_8000_0000_0000),
        (-1.0, 1.0, 0xc046_8000_0000_0000),
        (1.0, -1.0, 0x4060_e000_0000_0000),
        (-1.0, -1.0, 0xc060_e000_0000_0000),
        (1.0, 2.0, 0x403a_90a7_31a6_1dc4),
        (-3.0, -4.0, 0xc061_e429_cc69_8771),
        (MIN_SUBNORMAL, 2.0, 0x1d),
        (-MIN_SUBNORMAL, 3.0, 0x8000_0000_0000_0013),
        (MIN_SUBNORMAL, 1e-8, 0x0000_0001_5582_6bdf),
        (-MIN_SUBNORMAL, f64::MAX, 0),
    ];
    for (y, x, bits) in vectors {
        assert_eq!(
            atan2_deg(y, x).map(f64::to_bits),
            Ok(bits),
            "atan2({y}, {x})"
        );
    }
}

#[test]
fn hypot_and_sqrt_golden_bits() {
    for (x, y, bits) in [
        (1e250, 1e250, 0x73df_9a8f_2d6a_2bc2),
        (1e-250, 1e-250, 0x0c10_335b_363f_56f1),
        (3.0, 4.0, 0x4014_0000_0000_0000),
        (0.0, 0.0, 0),
        (-0.0, -0.0, 0),
        (MIN_SUBNORMAL, -MIN_SUBNORMAL, 1),
        (f64::MAX, MIN_SUBNORMAL, 0x7fef_ffff_ffff_ffff),
    ] {
        assert_eq!(hypot(x, y).map(f64::to_bits), Ok(bits));
        assert_eq!(hypot(y, x).map(f64::to_bits), Ok(bits));
    }
    assert_eq!(sqrt(-0.0).map(f64::to_bits), Ok(0));
    assert_eq!(sqrt(2.0).map(f64::to_bits), Ok(0x3ff6_a09e_667f_3bcd));
    assert_eq!(
        sqrt(MIN_SUBNORMAL).map(f64::to_bits),
        Ok(0x1e60_0000_0000_0000)
    );
    assert_eq!(
        sqrt(-1.0),
        Err(MathError::DomainError("sqrt input must be nonnegative"))
    );
    assert_eq!(hypot(f64::MAX, -f64::MAX), Err(MathError::NonFinite));
}

#[test]
fn utility_operations_validate_domains_and_zero_signs() {
    assert_eq!(finite(-0.0).map(f64::to_bits), Ok(0));
    assert_eq!(div_f64(-0.0, 1.0).map(f64::to_bits), Ok(0));
    assert_eq!(div_f64(1.0, -0.0), Err(MathError::DivisionByZero));
    assert_eq!(div_f64(f64::MAX, 0.5), Err(MathError::NonFinite));
    assert_eq!(div_f64(5.0, 2.0), Ok(2.5));
    assert_eq!(
        clamp_f64(f64::NAN, 1.0, -1.0),
        Err(MathError::InvalidClampBounds)
    );
    assert_eq!(clamp_f64(-1.0, -0.0, 0.0).map(f64::to_bits), Ok(0));
    assert_eq!(clamp_f64(1.0, -0.0, -0.0).map(f64::to_bits), Ok(0));
    assert_eq!(clamp_f64(-0.0, -1.0, 1.0).map(f64::to_bits), Ok(0));
    assert_eq!(clamp_i64(1, 2, -2), Err(MathError::InvalidClampBounds));
    assert_eq!(clamp_i64(i64::MIN, -5, 5), Ok(-5));
    assert_eq!(clamp_i64(3, -5, 5), Ok(3));
    assert_eq!(clamp_u64(0, 2, 1), Err(MathError::InvalidClampBounds));
    assert_eq!(clamp_u64(u64::MAX, 1, 5), Ok(5));
    assert_eq!(clamp_u64(0, 2, 2), Ok(2));
    assert!(matches!(
        approx_eq(1.0, 1.0, -1.0),
        Err(MathError::DomainError(_))
    ));
    assert_eq!(approx_eq(1.0, 1.25, 0.25), Ok(true));
    assert_eq!(approx_eq(1.0, 1.25, 0.24), Ok(false));
    assert_eq!(approx_eq(-0.0, 0.0, -0.0), Ok(true));
    assert_eq!(approx_eq(-f64::MAX, f64::MAX, f64::MAX), Ok(false));
}

#[test]
fn min_and_max_always_choose_canonical_zero() {
    for (a, b, min, max) in [
        (0.0, -0.0, 0, 0),
        (-0.0, 0.0, 0, 0),
        (-0.0, -0.0, 0, 0),
        (-0.0, MIN_SUBNORMAL, 0, 1),
        (-MIN_SUBNORMAL, 0.0, (1 << 63) | 1, 0),
        (1.0, -1.0, NEG_ONE, ONE),
        (-1.0, 1.0, NEG_ONE, ONE),
    ] {
        assert_eq!(min_f64(a, b).map(f64::to_bits), Ok(min));
        assert_eq!(max_f64(a, b).map(f64::to_bits), Ok(max));
    }
}

#[test]
fn lerp_rounds_the_full_result() {
    let vectors = [
        (1.0, 5.0, 0.25, 0x4000_0000_0000_0000),
        (-1.0, 1.0, 1.5, 0x4000_0000_0000_0000),
        (1.0, -2.0, 1.0 / 3.0, 0x3c90_0000_0000_0000),
        (-f64::MAX, f64::MAX, 0.5, 0),
        (f64::MAX, -f64::MAX, 0.5, 0),
        (f64::MAX, MIN_SUBNORMAL, 1.0, 1),
        (-0.0, 1.0, -0.0, 0),
        (0.0, -MIN_SUBNORMAL, 0.5, 0),
        (0.0, f64::from_bits(3), 0.5, 2),
        (f64::MAX, f64::MAX, f64::MAX, 0x7fef_ffff_ffff_ffff),
    ];
    for (a, b, t, bits) in vectors {
        assert_eq!(lerp(a, b, t).map(f64::to_bits), Ok(bits));
    }
    assert_eq!(lerp(0.0, f64::MAX, 2.0), Err(MathError::NonFinite));
}

#[test]
fn float_rounding_golden_bits() {
    let big = 4_503_599_627_370_496.0;
    let cases: [(f64, [f64; 4]); _] = [
        (0.0, [0.0, 0.0, 0.0, 0.0]),
        (-0.0, [0.0, 0.0, 0.0, 0.0]),
        (MIN_SUBNORMAL, [0.0, 0.0, 1.0, 0.0]),
        (-MIN_SUBNORMAL, [0.0, -1.0, 0.0, 0.0]),
        (f64::MIN_POSITIVE, [0.0, 0.0, 1.0, 0.0]),
        (-f64::MIN_POSITIVE, [0.0, -1.0, 0.0, 0.0]),
        (0.5_f64.next_down(), [0.0, 0.0, 1.0, 0.0]),
        ((-0.5_f64).next_up(), [0.0, -1.0, 0.0, 0.0]),
        (0.5, [0.0, 0.0, 1.0, 1.0]),
        (-0.5, [0.0, -1.0, 0.0, -1.0]),
        (0.5_f64.next_up(), [0.0, 0.0, 1.0, 1.0]),
        ((-0.5_f64).next_down(), [0.0, -1.0, 0.0, -1.0]),
        (1.75, [1.0, 1.0, 2.0, 2.0]),
        (-1.25, [-1.0, -2.0, -1.0, -1.0]),
        (2.5, [2.0, 2.0, 3.0, 3.0]),
        (-2.5, [-2.0, -3.0, -2.0, -3.0]),
        (-42.0, [-42.0; 4]),
        (big - 0.5, [big - 1.0, big - 1.0, big, big]),
        (-big + 0.5, [-big + 1.0, -big, -big + 1.0, -big]),
        (big, [big; 4]),
        (-big, [-big; 4]),
        (f64::MAX, [f64::MAX; 4]),
        (-f64::MAX, [-f64::MAX; 4]),
    ];
    let rounding: [Unary; 4] = [trunc_f64, floor_f64, ceil_f64, round_f64];
    for (input, expected) in cases {
        assert_eq!(
            rounding.map(|op| op(input).unwrap().to_bits()),
            expected.map(f64::to_bits)
        );
    }
}

#[test]
fn nonfinite_operands_and_out_of_domain_inverse_inputs_are_errors() {
    let unary: [Unary; 8] = [
        sin_deg, cos_deg, tan_deg, sqrt, trunc_f64, floor_f64, ceil_f64, round_f64,
    ];
    for input in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY] {
        for op in unary {
            assert_eq!(op(input), Err(MathError::NonFinite));
        }
        assert_eq!(hypot(0.0, input), Err(MathError::NonFinite));
        assert_eq!(atan2_deg(input, 0.0), Err(MathError::NonFinite));
        assert_eq!(atan2_deg(0.0, input), Err(MathError::NonFinite));
        assert_eq!(min_f64(input, 0.0), Err(MathError::NonFinite));
        assert_eq!(max_f64(0.0, input), Err(MathError::NonFinite));
        assert_eq!(clamp_f64(input, -1.0, 1.0), Err(MathError::NonFinite));
        assert_eq!(lerp(0.0, 1.0, input), Err(MathError::NonFinite));
        assert!(matches!(
            approx_eq(0.0, 0.0, input),
            Err(MathError::DomainError(_))
        ));
    }
    assert_eq!(
        clamp_f64(0.0, f64::NEG_INFINITY, 1.0),
        Err(MathError::NonFinite)
    );
    assert_eq!(
        clamp_f64(0.0, -1.0, f64::INFINITY),
        Err(MathError::NonFinite)
    );
    assert_eq!(
        clamp_f64(0.0, f64::INFINITY, 1.0),
        Err(MathError::InvalidClampBounds)
    );
    assert_eq!(
        clamp_f64(0.0, f64::NAN, 1.0),
        Err(MathError::InvalidClampBounds)
    );
    let domain = Err(MathError::DomainError(
        "asin/acos input must be within [-1, 1]; use clamp(x, -1, 1)",
    ));
    for input in [
        1.0_f64.next_up(),
        (-1.0_f64).next_down(),
        f64::NAN,
        f64::NEG_INFINITY,
        f64::INFINITY,
    ] {
        assert_eq!(asin_deg(input), domain);
        assert_eq!(acos_deg(input), domain);
    }
}

#[test]
fn checked_integer_arithmetic_reports_overflow() {
    let overflow = Err(MathError::IntegerOverflow);
    assert_eq!(checked_add_i64(i64::MAX, 1), overflow);
    assert_eq!(checked_sub_i64(i64::MIN, 1), overflow);
    assert_eq!(checked_mul_i64(i64::MIN, -1), overflow);
    assert_eq!(checked_neg_i64(i64::MIN), overflow);
    assert_eq!(checked_abs_i64(i64::MIN), overflow);
    assert_eq!(
        checked_add_u64(u64::MAX, 1),
        Err(MathError::IntegerOverflow)
    );
    assert_eq!(checked_sub_u64(0, 1), Err(MathError::IntegerOverflow));
    assert_eq!(
        checked_mul_u64(u64::MAX, 2),
        Err(MathError::IntegerOverflow)
    );
    assert_eq!(checked_neg_u64(1), Err(MathError::IntegerOverflow));

    assert_eq!(checked_add_i64(i64::MIN, 1), Ok(i64::MIN + 1));
    assert_eq!(checked_sub_i64(i64::MAX, 1), Ok(i64::MAX - 1));
    assert_eq!(checked_mul_i64(i64::MIN, 1), Ok(i64::MIN));
    assert_eq!(checked_neg_i64(-42), Ok(42));
    assert_eq!(checked_abs_i64(-42), Ok(42));
    assert_eq!(checked_add_u64(0, u64::MAX), Ok(u64::MAX));
    assert_eq!(checked_sub_u64(u64::MAX, u64::MAX), Ok(0));
    assert_eq!(checked_mul_u64(u64::MAX, 1), Ok(u64::MAX));
    assert_eq!(checked_neg_u64(0), Ok(0));
}

#[test]
fn integer_rounding_and_exact_promotions_check_destination_range() {
    assert_eq!(floor_i64(-2.25), Ok(-3));
    assert_eq!(ceil_i64(-2.25), Ok(-2));
    assert_eq!(round_i64(-2.5), Ok(-3));
    for round in [floor_i64, ceil_i64, round_i64] {
        assert_eq!(round(i64::MIN as f64), Ok(i64::MIN));
        assert_eq!(
            round((i64::MIN as f64).next_down()),
            Err(MathError::IntegerOverflow)
        );
        assert_eq!(round(-(i64::MIN as f64)), Err(MathError::IntegerOverflow));
        assert_eq!(round((-(i64::MIN as f64)).next_down()), Ok(i64::MAX - 1023));
        assert_eq!(round(f64::NAN), Err(MathError::NonFinite));
    }
    for result in [
        exact_i64_to_f64(9_007_199_254_740_994),
        exact_u64_to_f64(9_007_199_254_740_994),
    ] {
        assert_eq!(result.map(f64::to_bits), Ok(0x4340_0000_0000_0001));
    }
    let inexact = Err(MathError::InexactIntToFloat);
    assert_eq!(exact_i64_to_f64(9_007_199_254_740_993), inexact);
    assert_eq!(exact_i64_to_f64(-9_007_199_254_740_993), inexact);
    assert_eq!(exact_u64_to_f64(9_007_199_254_740_993), inexact);
    assert_eq!(exact_i64_to_f64(i64::MAX), inexact);
    assert_eq!(exact_u64_to_f64(u64::MAX), inexact);
    assert_eq!(
        exact_i64_to_f64(i64::MIN).map(f64::to_bits),
        Ok(0xc3e0_0000_0000_0000)
    );
    assert_eq!(
        exact_u64_to_f64(u64::MAX - 2047).map(f64::to_bits),
        Ok(0x43ef_ffff_ffff_ffff)
    );
}
