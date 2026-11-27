use baozi_import::ImportError;

use super::{Filter, invalid};

pub(super) fn apply(output: &mut [u8], stride: usize, filter: Filter) -> Result<(), ImportError> {
    match filter {
        Filter::None => Ok(()),
        Filter::Octahedral if stride == 4 => {
            for row in output.as_chunks_mut::<4>().0 {
                let [x, y, one] = [row[0], row[1], row[2]].map(|byte| i32::from(byte as i8));
                let xyz = octahedral(x, y, one, f64::from(i8::MAX))?;
                for (byte, value) in row.iter_mut().zip(xyz) {
                    *byte = value as i8 as u8;
                }
            }
            Ok(())
        }
        Filter::Octahedral => {
            for row in output.as_chunks_mut::<8>().0 {
                let xyz = octahedral(
                    short(row, 0),
                    short(row, 1),
                    short(row, 2),
                    f64::from(i16::MAX),
                )?;
                for (bytes, value) in row.as_chunks_mut::<2>().0.iter_mut().zip(xyz) {
                    *bytes = value.to_le_bytes();
                }
            }
            Ok(())
        }
        Filter::Quaternion => {
            for row in output.as_chunks_mut::<8>().0 {
                quaternion(row)?;
            }
            Ok(())
        }
        Filter::Exponential => {
            for word in output.as_chunks_mut::<4>().0 {
                exponential(word)?;
            }
            Ok(())
        }
    }
}

fn short(row: &[u8; 8], component: usize) -> i32 {
    let offset = component * 2;
    i32::from(i16::from_le_bytes([row[offset], row[offset + 1]]))
}

fn valid_snorm_max(value: i32) -> bool {
    value > 0 && (value & (value + 1)) == 0
}

fn octahedral(mut x: i32, mut y: i32, one: i32, output_max: f64) -> Result<[i16; 3], ImportError> {
    if !valid_snorm_max(one) || x.abs() > one || y.abs() > one {
        return Err(invalid("invalid OCTAHEDRAL components"));
    }
    let z = one - x.abs() - y.abs();
    if z < 0 {
        x += if x < 0 { -z } else { z };
        y += if y < 0 { -z } else { z };
    }
    let [x, y, z] = [x, y, z].map(f64::from);
    let scale = output_max / (x * x + y * y + z * z).sqrt();
    Ok([x, y, z].map(|value| (value * scale).round() as i16))
}

fn quaternion(row: &mut [u8; 8]) -> Result<(), ImportError> {
    let tag = short(row, 3);
    let one = tag | 3;
    let stored = [short(row, 0), short(row, 1), short(row, 2)];
    if one < 7 || !valid_snorm_max(one) || stored.iter().any(|value| value.abs() > one) {
        return Err(invalid("invalid QUATERNION components"));
    }
    let scale = std::f64::consts::FRAC_1_SQRT_2 / f64::from(one);
    let [x, y, z] = stored.map(|value| f64::from(value) * scale);
    let omitted = (1.0 - (x * x + y * y + z * z)).max(0.0).sqrt();
    let max_component = (tag & 3) as usize;
    for (component, value) in [omitted, x, y, z].into_iter().enumerate() {
        let offset = ((component + max_component) % 4) * 2;
        let quantized = (value * f64::from(i16::MAX)).round() as i16;
        row[offset..offset + 2].copy_from_slice(&quantized.to_le_bytes());
    }
    Ok(())
}

/// The reference encoder clamps the shared exponent before subtracting up to 23
/// mantissa bits. This can emit exponents down to -123, even for all-zero lanes.
fn exponential(word: &mut [u8; 4]) -> Result<(), ImportError> {
    let packed = i32::from_le_bytes(*word);
    let exponent = packed >> 24;
    let mantissa = (packed << 8) >> 8;
    if !(-123..=100).contains(&exponent) {
        return Err(invalid("EXPONENTIAL exponent is out of range"));
    }
    let factor = f32::from_bits(((exponent + 127) as u32) << 23);
    *word = (factor * mantissa as f32).to_le_bytes();
    Ok(())
}
