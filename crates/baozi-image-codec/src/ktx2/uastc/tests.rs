use super::encode;

const UNQUANT_48: [u8; 48] = [
    0, 255, 16, 239, 32, 223, 48, 207, 65, 190, 81, 174, 97, 158, 113, 142, 5, 250, 21, 234, 38,
    217, 54, 201, 70, 185, 86, 169, 103, 152, 119, 136, 11, 244, 27, 228, 43, 212, 59, 196, 76,
    179, 92, 163, 108, 147, 124, 131,
];
const UNQUANT_192: [u8; 192] = [
    0, 255, 4, 251, 8, 247, 12, 243, 16, 239, 20, 235, 24, 231, 28, 227, 32, 223, 36, 219, 40, 215,
    44, 211, 48, 207, 52, 203, 56, 199, 60, 195, 64, 191, 68, 187, 72, 183, 76, 179, 80, 175, 84,
    171, 88, 167, 92, 163, 96, 159, 100, 155, 104, 151, 108, 147, 112, 143, 116, 139, 120, 135,
    124, 131, 1, 254, 5, 250, 9, 246, 13, 242, 17, 238, 21, 234, 25, 230, 29, 226, 33, 222, 37,
    218, 41, 214, 45, 210, 49, 206, 53, 202, 57, 198, 61, 194, 65, 190, 69, 186, 73, 182, 77, 178,
    81, 174, 85, 170, 89, 166, 93, 162, 97, 158, 101, 154, 105, 150, 109, 146, 113, 142, 117, 138,
    121, 134, 125, 130, 2, 253, 6, 249, 10, 245, 14, 241, 18, 237, 22, 233, 26, 229, 30, 225, 34,
    221, 38, 217, 42, 213, 46, 209, 50, 205, 54, 201, 58, 197, 62, 193, 66, 189, 70, 185, 74, 181,
    78, 177, 82, 173, 86, 169, 90, 165, 94, 161, 98, 157, 102, 153, 106, 149, 110, 145, 114, 141,
    118, 137, 122, 133, 126, 129,
];
const WEIGHT_2: [u8; 4] = [0, 21, 43, 64];
const WEIGHT_3: [u8; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
const WEIGHT_4: [u8; 16] = [0, 4, 8, 12, 17, 21, 25, 29, 35, 39, 43, 47, 52, 56, 60, 64];
const WEIGHT_5: [u8; 32] = [
    0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 34, 36, 38, 40, 42, 44, 46, 48, 50,
    52, 54, 56, 58, 60, 62, 64,
];

struct Reader<'a> {
    bytes: &'a [u8; 16],
    bit: usize,
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> u8 {
        let mut result = 0;
        for shift in 0..count {
            result |= (self.bytes[self.bit / 8] >> (self.bit % 8) & 1) << shift;
            self.bit += 1;
        }
        result
    }

    fn check_padding(&mut self) {
        while self.bit < 128 {
            assert_eq!(self.take(1), 0);
        }
    }
}

struct Reconstruction {
    mode: u8,
    pixels: [[u8; 4]; 16],
    eac: Option<(u8, u8)>,
}

fn decode(bytes: &[u8; 16]) -> Reconstruction {
    let mode = match bytes[0] {
        first if first & 0x03 == 0 => 11,
        first if first & 0x07 == 0x06 => 12,
        first if first & 0x0f == 0x01 => 0,
        first if first & 0x0f == 0x09 => 18,
        first if first & 0x1f == 0x0d => 14,
        first if first & 0x1f == 0x17 => 8,
        first => panic!("unexpected mode prefix {first:#010b}"),
    };
    if mode == 8 {
        let mut reader = Reader { bytes, bit: 5 };
        let pixel = std::array::from_fn(|_| reader.take(8));
        let differential = reader.take(1) != 0;
        reader.take(3);
        reader.take(2);
        for _ in 0..3 {
            assert!(reader.take(5) < if differential { 32 } else { 16 });
        }
        reader.check_padding();
        return Reconstruction {
            mode,
            pixels: [pixel; 16],
            eac: None,
        };
    }
    let (endpoint_start, endpoint_bits, channels, weight_bits, weights, eac_start): (
        _,
        _,
        _,
        _,
        &[u8],
        _,
    ) = match mode {
        0 => (19, 6, 3, 4, &WEIGHT_4, None),
        11 => (21, 4, 4, 2, &WEIGHT_2, Some(11)),
        12 => (20, 6, 4, 3, &WEIGHT_3, Some(12)),
        14 => (28, 8, 4, 2, &WEIGHT_2, Some(20)),
        18 => (19, 5, 3, 5, &WEIGHT_5, None),
        _ => unreachable!(),
    };
    let eac = eac_start.map(|bit| {
        let mut reader = Reader { bytes, bit };
        let table = reader.take(4);
        let multiplier = reader.take(4);
        assert_ne!(multiplier, 0);
        (table, multiplier)
    });
    let separate_channel = (mode == 11).then(|| Reader { bytes, bit: 19 }.take(2));
    let mut reader = Reader {
        bytes,
        bit: endpoint_start,
    };
    let mut trits = [0u8; 8];
    if matches!(mode, 0 | 11 | 12) {
        let first_group = reader.take(8);
        let second_group = reader.take(if channels == 3 { 2 } else { 5 });
        assert!(first_group < 243);
        assert!(second_group < if channels == 3 { 3 } else { 27 });
        for (index, divisor) in [1, 3, 9, 27, 81].into_iter().enumerate() {
            trits[index] = first_group / divisor % 3;
        }
        for (index, divisor) in [1, 3, 9].into_iter().enumerate() {
            trits[5 + index] = second_group / divisor % 3;
        }
    }

    let mut endpoints = [255; 8];
    for entry in 0..channels * 2 {
        let bits = reader.take(endpoint_bits);
        let code = ((trits[entry] as usize) << endpoint_bits) + bits as usize;
        endpoints[entry] = match mode {
            0 | 12 => UNQUANT_192[code],
            11 => UNQUANT_48[code],
            14 => bits,
            18 => (bits << 3) | (bits >> 2),
            _ => unreachable!(),
        };
    }
    let pixels = std::array::from_fn(|index| {
        let width = weight_bits - usize::from(index == 0);
        let primary = weights[reader.take(width) as usize];
        let secondary = separate_channel.map(|_| weights[reader.take(width) as usize]);
        std::array::from_fn(|channel| {
            let weight = if separate_channel == Some(channel as u8) {
                secondary.unwrap()
            } else {
                primary
            };
            interpolate(endpoints[2 * channel], endpoints[2 * channel + 1], weight)
        })
    });
    reader.check_padding();
    Reconstruction { mode, pixels, eac }
}

fn interpolate(low: u8, high: u8, weight: u8) -> u8 {
    let low = u32::from(low) * 257;
    let high = u32::from(high) * 257;
    let weight = u32::from(weight);
    (((low * (64 - weight) + high * weight + 32) / 64) / 256) as u8
}

fn assert_quality(source: &[[u8; 4]; 16], decoded: &[[u8; 4]; 16], rmse_limit: f64, psnr_min: f64) {
    let sse: i32 = source
        .iter()
        .flatten()
        .zip(decoded.iter().flatten())
        .map(|(&input, &output)| (i32::from(input) - i32::from(output)).pow(2))
        .sum();
    let rmse = (f64::from(sse) / 64.0).sqrt();
    let psnr = 20.0 * (255.0 / rmse).log10();
    assert!(
        rmse <= rmse_limit && psnr >= psnr_min,
        "reconstruction RMSE {rmse:.3} and PSNR {psnr:.2} dB"
    );
}

#[test]
fn solid_preserves_all_channels() {
    for color in [[0, 0, 0, 0], [17, 132, 238, 73], [255, 255, 255, 255]] {
        let source = [color; 16];
        let decoded = decode(&encode(&source));
        assert_eq!(decoded.mode, 8);
        assert_eq!(decoded.pixels, source);
    }
}

#[test]
fn solid_etc1_hint_reconstructs_a_close_rgb_color() {
    let magnitudes = [
        [2, 8],
        [5, 17],
        [9, 29],
        [13, 42],
        [18, 60],
        [24, 80],
        [33, 106],
        [47, 183],
    ];
    for color in [[0, 255, 7, 255], [17, 132, 238, 73], [253, 11, 159, 0]] {
        let bytes = encode(&[color; 16]);
        let mut reader = Reader {
            bytes: &bytes,
            bit: 37,
        };
        let differential = reader.take(1) != 0;
        let [small, large] = magnitudes[reader.take(3) as usize];
        let offset = [-large, -small, small, large][reader.take(2) as usize];
        let mut error = 0;
        for original in &color[..3] {
            let base = i32::from(reader.take(5));
            let expanded = if differential {
                (base << 3) | (base >> 2)
            } else {
                base * 17
            };
            let decoded = (expanded + offset).clamp(0, 255);
            error += (i32::from(*original) - decoded).pow(2);
        }
        assert!(error <= 3 * 4 * 4, "ETC1 solid color SSE {error}");
    }
}

#[test]
fn rgb_selects_the_better_endpoint_and_weight_range() {
    let finer_endpoints = std::array::from_fn(|index| {
        let weight = WEIGHT_4[index];
        [
            interpolate(1, 254, weight),
            interpolate(17, 231, weight),
            interpolate(247, 4, weight),
            255,
        ]
    });
    let finer_weights = [0, 2, 3, 5, 6, 9, 11, 14, 17, 18, 20, 22, 25, 27, 28, 31].map(|index| {
        let weight = WEIGHT_5[index];
        [
            interpolate(0, 255, weight),
            interpolate(33, 239, weight),
            interpolate(247, 49, weight),
            255,
        ]
    });
    for (source, mode) in [(finer_endpoints, 0), (finer_weights, 18)] {
        for source in [source, std::array::from_fn(|index| source[15 - index])] {
            let decoded = decode(&encode(&source));
            assert_eq!(decoded.mode, mode);
            assert_quality(&source, &decoded.pixels, 3.0, 38.0);
            assert!(decoded.pixels.iter().all(|pixel| pixel[3] == 255));
        }
    }
}

#[test]
fn colored_alpha_gradient_retains_rgb_and_alpha() {
    let source = std::array::from_fn(|index| {
        let step = index as u8;
        [
            20 + 14 * step + index as u8 / 4 * 3,
            48 + 8 * step + step % 3 * 7,
            223 - 12 * step,
            21 + 13 * step,
        ]
    });
    let decoded = decode(&encode(&source));
    assert_eq!(decoded.mode, 12);
    assert_quality(&source, &decoded.pixels, 9.0, 29.0);
}

#[test]
fn dual_plane_fits_alpha_independently_of_rgb() {
    let source = std::array::from_fn(|index| {
        let weight = WEIGHT_2[index % 4];
        [
            interpolate(16, 239, weight),
            interpolate(43, 212, weight),
            interpolate(228, 21, weight),
            interpolate(5, 250, WEIGHT_2[3 - index / 4]),
        ]
    });
    let decoded = decode(&encode(&source));
    assert_eq!(decoded.mode, 11);
    assert_eq!(decoded.pixels, source);
}

#[test]
fn full_endpoint_precision_and_constant_alpha_hint() {
    let source = std::array::from_fn(|index| {
        if index % 2 == 0 {
            [0, 2, 3, 94]
        } else {
            [255, 230, 240, 94]
        }
    });
    let decoded = decode(&encode(&source));
    assert_eq!(decoded.mode, 14);
    assert_eq!(decoded.pixels, source);
    assert_eq!(decoded.eac, Some((13, 1)));
}

#[test]
fn diverse_blocks_are_deterministic_and_structurally_valid() {
    let mut state = 0x8ab9_d4c3_u32;
    for opaque in [false, true] {
        for _ in 0..64 {
            let source = std::array::from_fn(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let [red, green, blue, alpha] = state.to_le_bytes();
                [red, green, blue, if opaque { 255 } else { alpha }]
            });
            let first = encode(&source);
            assert_eq!(first, encode(&source));
            let decoded = decode(&first);
            assert_eq!(decoded.eac.is_none(), opaque);
        }
    }
}
