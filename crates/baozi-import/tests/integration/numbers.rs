use baozi_import::util::number::{parse_f32, parse_f64, parse_i64, parse_u64};

fn assert_parity(token: &str) {
    assert_eq!(
        parse_f32(token).map(f32::to_bits),
        token.parse::<f32>().map(f32::to_bits),
        "f32 {token:?}"
    );
    assert_eq!(
        parse_f64(token).map(f64::to_bits),
        token.parse::<f64>().map(f64::to_bits),
        "f64 {token:?}"
    );
    assert_eq!(parse_i64(token), token.parse::<i64>(), "i64 {token:?}");
    assert_eq!(parse_u64(token), token.parse::<u64>(), "u64 {token:?}");
}

#[test]
fn agrees_on_boundaries_special_values_and_errors() {
    let magnitudes = [
        "",
        ".",
        "0",
        "0000",
        ".0",
        "0.",
        "00.000",
        "0.000000000000000000",
        "0e99999999999999999999",
        "0e-99999999999999999999",
        "1e99999999999999999999",
        "1e-99999999999999999999",
        "999999999",
        "1000000000",
        "16777215",
        "16777216",
        "16777217",
        "9007199254740991",
        "9007199254740992",
        "9007199254740993",
        "999999999999999999",
        "1000000000000000000",
        "9223372036854775807",
        "9223372036854775808",
        "9223372036854775809",
        "18446744073709551615",
        "18446744073709551616",
        "18446744073709551616xy",
        "1844674407370955161xy6",
        "00000000000000000000000000000000000000000000000000000000001",
        "0.0000000001",
        "0.00000000001",
        "0.0000000000000000000001",
        "0.00000000000000000000001",
        "1.000000059604644775390624",
        "1.000000059604644775390625",
        "1.000000059604644775390626",
        "1.00000000000000011102230246251565404236316680908203124",
        "1.00000000000000011102230246251565404236316680908203125",
        "1.00000000000000011102230246251565404236316680908203126",
        "7.006492321624085e-46",
        "7.006492321624086e-46",
        "1.401298464324817e-45",
        "1.1754942106924411e-38",
        "1.1754943508222875e-38",
        "3.4028234663852886e38",
        "3.4028235677973367e38",
        "2.4703282292062327e-324",
        "2.4703282292062328e-324",
        "4.9406564584124654e-324",
        "2.2250738585072011e-308",
        "2.2250738585072014e-308",
        "1.7976931348623157e308",
        "1.7976931348623159e308",
        "inf",
        "iNF",
        "infinity",
        "INFINITY",
        "nan",
        "NaN",
        "NaN(1)",
        "1e",
        "1e+",
        "1e-",
        "1e+2",
        "1E-2",
        "1_000",
        "0xff",
        "0x1p-2",
        " 1",
        "1 ",
        "1\t",
        "\n0",
        "1\0",
        "１２",
        "١2",
        "1\u{a0}",
        "−1",
    ];
    for magnitude in magnitudes {
        for sign in ["", "+", "-"] {
            assert_parity(&format!("{sign}{magnitude}"));
        }
    }
}

#[test]
fn rounds_f32_directly_at_midpoints() {
    for (text, bits) in [
        (".50083127617836", 0x3f00_367b),
        ("0.5000000298023224", 0x3f00_0001),
        ("1.000000059604644775390625", 0x3f80_0000),
        ("1.000000059604644775390626", 0x3f80_0001),
        ("-1.000000059604644775390626", 0xbf80_0001),
        ("16777215.4999999999", 0x4b7f_ffff),
        ("-0.0", 0x8000_0000),
    ] {
        assert_eq!(parse_f32(text).unwrap().to_bits(), bits, "{text}");
        assert_parity(text);
    }
}

#[test]
fn agrees_on_all_short_spellings_from_a_numeric_alphabet() {
    fn visit(buffer: &mut [u8; 4], len: usize) {
        assert_parity(str::from_utf8(&buffer[..len]).unwrap());
        if len < buffer.len() {
            for byte in b"019+-.eE x" {
                buffer[len] = *byte;
                visit(buffer, len + 1);
            }
        }
    }

    visit(&mut [0; 4], 0);
}

#[test]
fn agrees_on_generated_decimals_and_float_bit_patterns() {
    let mut state = 0x8976_b8b3_2e13_f457u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for index in 0..12_000 {
        let word = next();
        let sign = ["", "-", "+"][index % 3];
        let digits = format!("{word:020}");
        let first = index % 21;
        let split = first + (word % (21 - first) as u64) as usize;
        assert_parity(&format!(
            "{sign}{}.{}",
            &digits[first..split],
            &digits[split..]
        ));
        assert_parity(&format!("{sign}{word}"));
        assert_parity(&format!("{sign}{word}e{:+}", (next() % 761) as i64 - 380));
        assert_parity(&format!("{:e}", f32::from_bits(next() as u32)));
        assert_parity(&format!("{:e}", f64::from_bits(next())));
    }
}

#[test]
fn agrees_on_wide_mantissas_and_small_signed_exponents() {
    for (text, bits) in [
        ("+92.4711665743432647", 0x4057_1e27_97d8_f174),
        ("4772800269045623311e-26", 0x3e69_9faf_ce43_8559),
    ] {
        assert_eq!(parse_f64(text).unwrap().to_bits(), bits, "{text}");
        assert_parity(text);
    }
    for digits in [
        "9007199254740991",
        "9007199254740992",
        "9007199254740993",
        "9999999999999999",
        "10000000000000000",
        "5000000298023224",
        "999999999999999999",
        "1000000000000000000",
        "9999999999999999999",
        "10000000000000000000",
    ] {
        for exponent in -29..=23 {
            for sign in ["", "-", "+"] {
                assert_parity(&format!("{sign}{digits}e{exponent:+}"));
                assert_parity(&format!(
                    "{sign}{}.{}E{exponent:+}",
                    &digits[..2],
                    &digits[2..],
                ));
            }
        }
    }
    let mut state = 0xd230_4204_36c1_39fbu64;
    for index in 0..12_000 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let base = 10u64.pow(15 + index % 4);
        let digits = (base + state % (9 * base)).to_string();
        let dot = (state % (digits.len() + 1) as u64) as usize;
        let exponent = ((state >> 32) % 47) as i32 - 27;
        let sign = if index % 2 == 0 { "-" } else { "" };
        assert_parity(&format!("{sign}{digits}e{exponent:+}"));
        assert_parity(&format!("{sign}{}.{}", &digits[..dot], &digits[dot..]));
    }
}

#[test]
fn agrees_on_ascii_characters_in_each_wide_digit_position() {
    let token = *b"1234567890123456789e-12";
    for position in 0..19 {
        for byte in 0..=127 {
            let mut changed = token;
            changed[position] = byte;
            assert_parity(str::from_utf8(&changed).unwrap());
        }
    }
}
