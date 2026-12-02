//! Fits and packs 128-bit UASTC LDR blocks from 4×4 RGBA8 texels.
//!
//! Candidates use uniform decoded byte-space error, including alpha where present.
//! Mip filtering renormalizes normal maps before blocks reach this encoder.

use std::ops::Range;

const MODES_RGB: [Mode; 2] = [
    Mode::new((0x01, 4), EndpointRange::Trit6, 4, Layout::Rgb),
    Mode::new((0x09, 4), EndpointRange::Bits5, 5, Layout::Rgb),
];
const MODES_RGBA: [Mode; 3] = [
    Mode::new((0x06, 3), EndpointRange::Trit6, 3, Layout::RgbaShort),
    Mode::new((0x0d, 5), EndpointRange::Bits8, 2, Layout::Rgba),
    Mode::new((0x00, 2), EndpointRange::Trit4, 2, Layout::RgbaDual),
];

#[derive(Clone, Copy)]
enum Layout {
    Rgb,
    Rgba,
    RgbaShort,
    RgbaDual,
}

#[derive(Clone, Copy)]
struct Mode {
    prefix: (u8, u8),
    range: EndpointRange,
    weight_bits: u8,
    layout: Layout,
}

impl Mode {
    const fn new(prefix: (u8, u8), range: EndpointRange, weight_bits: u8, layout: Layout) -> Self {
        Self {
            prefix,
            range,
            weight_bits,
            layout,
        }
    }

    fn weights(self) -> &'static [u8] {
        match self.weight_bits {
            2 => &[0, 21, 43, 64],
            3 => &[0, 9, 18, 27, 37, 46, 55, 64],
            4 => &[0, 4, 8, 12, 17, 21, 25, 29, 35, 39, 43, 47, 52, 56, 60, 64],
            5 => &[
                0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 34, 36, 38, 40, 42, 44,
                46, 48, 50, 52, 54, 56, 58, 60, 62, 64,
            ],
            _ => unreachable!(),
        }
    }

    fn channels(self) -> usize {
        3 + usize::from(!matches!(self.layout, Layout::Rgb))
    }
}

#[derive(Clone, Copy)]
enum EndpointRange {
    Bits5,
    Bits8,
    Trit4,
    Trit6,
}

impl EndpointRange {
    const fn bits(self) -> u8 {
        match self {
            Self::Bits5 => 5,
            Self::Bits8 => 8,
            Self::Trit4 => 4,
            Self::Trit6 => 6,
        }
    }

    const fn has_trits(self) -> bool {
        matches!(self, Self::Trit4 | Self::Trit6)
    }

    const fn expand(self, code: u8) -> u8 {
        match self {
            Self::Bits5 => (code << 3) | (code >> 2),
            Self::Bits8 => code,
            Self::Trit4 | Self::Trit6 => {
                let trit = code >> self.bits();
                let payload = ((code & ((1 << self.bits()) - 1)) >> 1) as u16;
                let value = match self {
                    Self::Trit4 => ((payload << 6 | payload) + trit as u16 * 22) >> 2,
                    Self::Trit6 => payload * 4 + trit as u16,
                    _ => unreachable!(),
                } as u8;
                if code & 1 == 0 { value } else { 255 - value }
            }
        }
    }

    const fn nearest(self) -> [u8; 256] {
        let mut table = [0; 256];
        let levels = (1_usize << self.bits()) * if self.has_trits() { 3 } else { 1 };
        let mut code = 0;
        while code < levels {
            table[self.expand(code as u8) as usize] = code as u8;
            code += 1;
        }
        let (mut low, mut high) = (0, 1);
        while low < 255 {
            while table[high] == 0 {
                high += 1;
            }
            let mut value = low + 1;
            while value < high {
                table[value] = if value - low <= high - value {
                    table[low]
                } else {
                    table[high]
                };
                value += 1;
            }
            low = high;
            high += 1;
        }
        table
    }

    fn quantize(self, value: u8) -> u8 {
        static BITS5: [u8; 256] = EndpointRange::Bits5.nearest();
        static TRIT4: [u8; 256] = EndpointRange::Trit4.nearest();
        static TRIT6: [u8; 256] = EndpointRange::Trit6.nearest();
        match self {
            Self::Bits5 => BITS5[value as usize],
            Self::Bits8 => value,
            Self::Trit4 => TRIT4[value as usize],
            Self::Trit6 => TRIT6[value as usize],
        }
    }
}

pub(super) fn encode(pixels: &[[u8; 4]; 16]) -> [u8; 16] {
    let first = pixels[0];
    if pixels.iter().all(|pixel| *pixel == first) {
        return solid(first);
    }

    let modes: &[Mode] = if pixels.iter().all(|pixel| pixel[3] == 255) {
        &MODES_RGB
    } else {
        &MODES_RGBA
    };
    let channels = modes[0].channels();
    let seed = projected_endpoints(pixels, 0..channels);
    let mut candidates = modes.iter().copied().map(|mode| {
        let (color, alpha) = if matches!(mode.layout, Layout::RgbaDual) {
            // The dual plane lets alpha select weights independently of RGB.
            (
                Plane::fit(pixels, mode, 0..3, projected_endpoints(pixels, 0..3)),
                Some(Plane::fit(
                    pixels,
                    mode,
                    3..4,
                    projected_endpoints(pixels, 3..4),
                )),
            )
        } else {
            (Plane::fit(pixels, mode, 0..channels, seed), None)
        };
        Candidate { mode, color, alpha }
    });
    let mut best = candidates.next().unwrap();
    // Break ties by mode order so equal-scoring candidates yield stable bytes.
    while best.error() != 0 {
        let Some(next) = candidates.next() else { break };
        if next.error() < best.error() {
            best = next;
        }
    }
    best.pack()
}

fn projected_endpoints(pixels: &[[u8; 4]; 16], channels: Range<usize>) -> [[f64; 2]; 4] {
    let mean: [f64; 4] = std::array::from_fn(|ch| {
        f64::from(pixels.iter().map(|pixel| u16::from(pixel[ch])).sum::<u16>()) / 16.0
    });
    let centered = pixels.map(|pixel| std::array::from_fn(|ch| f64::from(pixel[ch]) - mean[ch]));
    let mut covariance = [[0.0; 4]; 4];
    for point in &centered {
        for row in channels.clone() {
            for column in channels.clone() {
                covariance[row][column] += point[row] * point[column];
            }
        }
    }
    let pivot = channels
        .max_by(|&left, &right| covariance[left][left].total_cmp(&covariance[right][right]))
        .unwrap();
    if covariance[pivot][pivot] == 0.0 {
        return mean.map(|value| [value; 2]);
    }

    // Seed the endpoint pair at the extremes of an approximate principal axis.
    let mut axis = [0.0; 4];
    axis[pivot] = 1.0;
    for _ in 0..6 {
        let next = covariance.map(|row| dot(row, axis));
        let scale = next.iter().fold(0.0_f64, |max, value| max.max(value.abs()));
        axis = next.map(|value| value / scale);
    }
    let scale = dot(axis, axis).recip();
    let projection = centered.map(|point| dot(point, axis));
    let min = projection.into_iter().fold(f64::INFINITY, f64::min);
    let max = projection.into_iter().fold(f64::NEG_INFINITY, f64::max);
    let axis = axis.map(|value| value * scale);
    std::array::from_fn(|ch| [mean[ch] + axis[ch] * min, mean[ch] + axis[ch] * max])
}

fn dot(lhs: [f64; 4], rhs: [f64; 4]) -> f64 {
    lhs.into_iter().zip(rhs).map(|(lhs, rhs)| lhs * rhs).sum()
}

struct Plane {
    endpoints: [[u8; 2]; 4],
    indices: [u8; 16],
    error: u32,
}

impl Plane {
    fn fit(
        pixels: &[[u8; 4]; 16],
        mode: Mode,
        channels: Range<usize>,
        seed: [[f64; 2]; 4],
    ) -> Self {
        let weights = mode.weights();
        let evaluate = |seed: [[f64; 2]; 4]| {
            // Score the palette a decoder actually reconstructs, after endpoint quantization.
            let endpoints =
                seed.map(|pair| pair.map(|value| mode.range.quantize(value.round() as u8)));
            let expanded = endpoints.map(|pair| pair.map(|code| mode.range.expand(code)));
            let mut palette = [[0u8; 4]; 32];
            for (color, &weight) in palette.iter_mut().zip(weights) {
                *color = expanded.map(|pair| interpolate(pair, weight));
            }
            let mut error = 0;
            let indices = pixels.map(|pixel| {
                let distances = palette[..weights.len()]
                    .iter()
                    .map(|color| squared_error(&pixel[channels.clone()], &color[channels.clone()]));
                let (index, distance) = best_index(distances);
                error += distance;
                index
            });
            Self {
                endpoints,
                indices,
                error,
            }
        };
        let mut best = evaluate(seed);
        for _ in 0..2 {
            if best.error == 0 {
                break;
            }
            let Some(refined) = refine(pixels, weights, &best.indices) else {
                break;
            };
            let trial = evaluate(refined);
            if trial.error >= best.error {
                break;
            }
            best = trial;
        }
        // The anchor texel omits its high weight bit. Swapping endpoints and
        // complementing the indices preserves the decoded texels while making it fit.
        if best.indices[0] as usize >= weights.len() / 2 {
            for pair in &mut best.endpoints[channels] {
                pair.swap(0, 1);
            }
            best.indices = best.indices.map(|index| (weights.len() - 1) as u8 - index);
        }
        best
    }
}

fn refine(pixels: &[[u8; 4]; 16], weights: &[u8], indices: &[u8; 16]) -> Option<[[f64; 2]; 4]> {
    let mut low_square = 0.0;
    let mut high_square = 0.0;
    let mut cross = 0.0;
    let mut rhs = [[0.0; 2]; 4];
    for (pixel, &index) in pixels.iter().zip(indices) {
        let high = f64::from(weights[index as usize]);
        let low = 64.0 - high;
        low_square += low * low;
        high_square += high * high;
        cross += low * high;
        for (pair, &value) in rhs.iter_mut().zip(pixel) {
            pair[0] += low * f64::from(value);
            pair[1] += high * f64::from(value);
        }
    }
    let determinant = low_square * high_square - cross * cross;
    // A single distinct selector makes the two-endpoint least-squares fit singular.
    (determinant > 0.0).then(|| {
        rhs.map(|[low, high]| {
            [
                64.0 * (low * high_square - high * cross) / determinant,
                64.0 * (high * low_square - low * cross) / determinant,
            ]
        })
    })
}

fn interpolate(pair: [u8; 2], weight: u8) -> u8 {
    let [low, high] = pair.map(|endpoint| u32::from(endpoint) * 257);
    let weight = u32::from(weight);
    ((low * (64 - weight) + high * weight + 32) >> 14) as u8
}

fn squared_error(source: &[u8], target: &[u8]) -> u32 {
    source
        .iter()
        .zip(target)
        .map(|(&lhs, &rhs)| u32::from(lhs.abs_diff(rhs)).pow(2))
        .sum()
}

fn best_index(errors: impl Iterator<Item = u32>) -> (u8, u32) {
    let (index, error) = errors.enumerate().min_by_key(|&(_, error)| error).unwrap();
    (index as u8, error)
}

struct Candidate {
    mode: Mode,
    color: Plane,
    alpha: Option<Plane>,
}

impl Candidate {
    fn error(&self) -> u32 {
        self.color.error + self.alpha.as_ref().map_or(0, |alpha| alpha.error)
    }

    fn pack(self) -> [u8; 16] {
        let Mode {
            prefix,
            range,
            weight_bits,
            layout,
        } = self.mode;
        let channels = self.mode.channels();
        let weights = self.mode.weights();
        let mut endpoints = self.color.endpoints;
        if let Some(alpha) = &self.alpha {
            endpoints[3] = alpha.endpoints[3];
        }
        let expanded = endpoints.map(|pair| pair.map(|code| range.expand(code)));
        // Derive ETC1/EAC transcode hints from the reconstructed UASTC texels.
        let alpha = self.alpha.as_ref().unwrap_or(&self.color);
        let pixels = std::array::from_fn(|index| {
            let primary = self.color.indices[index];
            let indices = [primary, primary, primary, alpha.indices[index]];
            let mut pixel = [255; 4];
            for ch in 0..channels {
                pixel[ch] = interpolate(expanded[ch], weights[indices[ch] as usize]);
            }
            pixel
        });
        let extended_etc = matches!(layout, Layout::Rgb | Layout::Rgba);
        let (flip, [table0, table1]) = etc1_hints(&pixels, extended_etc);
        let mut writer = Bits::default();
        writer.put(prefix.0, prefix.1);
        writer.put(0, if extended_etc { 2 } else { 1 });
        writer.put(u8::from(flip), 1);
        writer.put(0, 1);
        writer.put(table0, 3);
        writer.put(table1, 3);
        if extended_etc {
            writer.put(13, 5);
        }
        if channels == 4 {
            let (table, multiplier) = eac_hints(&pixels);
            writer.put(table, 4);
            writer.put(multiplier, 4);
        }
        if self.alpha.is_some() {
            writer.put(3, 2);
        }
        write_endpoints(&mut writer, range, &endpoints[..channels]);
        for (index, &primary) in self.color.indices.iter().enumerate() {
            let width = weight_bits - u8::from(index == 0);
            writer.put(primary, width);
            if let Some(alpha) = &self.alpha {
                writer.put(alpha.indices[index], width);
            }
        }
        writer.word.to_le_bytes()
    }
}

fn write_endpoints(writer: &mut Bits, range: EndpointRange, pairs: &[[u8; 2]]) {
    let bits = range.bits();
    let endpoints = pairs.as_flattened();
    if range.has_trits() {
        // Pack the base-three endpoint digits separately from the binary low bits.
        let trits = |group: &[u8]| {
            group
                .iter()
                .rev()
                .fold(0, |packed, endpoint| packed * 3 + (endpoint >> bits))
        };
        writer.put(trits(&endpoints[..5]), 8);
        writer.put(
            trits(&endpoints[5..]),
            if endpoints.len() == 6 { 2 } else { 5 },
        );
    }
    let mask = u8::MAX >> (8 - bits);
    for endpoint in endpoints {
        writer.put(endpoint & mask, bits);
    }
}

#[derive(Default)]
struct Bits {
    word: u128,
    used: u8,
}

impl Bits {
    fn put(&mut self, value: u8, width: u8) {
        debug_assert!(self.used + width <= 128);
        debug_assert!(u16::from(value) < (1 << width));
        self.word |= u128::from(value) << self.used;
        self.used += width;
    }
}

const ETC1_MODIFIERS: [[i16; 4]; 8] = [
    [-8, -2, 2, 8],
    [-17, -5, 5, 17],
    [-29, -9, 9, 29],
    [-42, -13, 13, 42],
    [-60, -18, 18, 60],
    [-80, -24, 24, 80],
    [-106, -33, 33, 106],
    [-183, -47, 47, 183],
];

fn solid(color: [u8; 4]) -> [u8; 16] {
    let mut best = (u32::MAX, 0, 0, [0; 3]);
    for (table, modifiers) in ETC1_MODIFIERS.iter().enumerate() {
        for (selector, &modifier) in modifiers.iter().enumerate() {
            let bases: [u8; 3] = std::array::from_fn(|ch| {
                EndpointRange::Bits5.quantize((i16::from(color[ch]) - modifier).clamp(0, 255) as u8)
            });
            let decoded = bases.map(|base| {
                (i16::from(EndpointRange::Bits5.expand(base)) + modifier).clamp(0, 255) as u8
            });
            let error = squared_error(&color[..3], &decoded);
            if error < best.0 {
                best = (error, table as u8, selector as u8, bases);
            }
        }
    }
    let mut writer = Bits::default();
    writer.put(0x17, 5);
    for component in color {
        writer.put(component, 8);
    }
    writer.put(1, 1);
    writer.put(best.1, 3);
    writer.put(best.2, 2);
    for base in best.3 {
        writer.put(base, 5);
    }
    writer.word.to_le_bytes()
}

fn etc1_hints(pixels: &[[u8; 4]; 16], biased: bool) -> (bool, [u8; 2]) {
    let candidate = |flip| {
        [0, 1].map(|side| {
            let subset: [[u8; 4]; 8] = std::array::from_fn(|index| {
                pixels[if flip {
                    side * 8 + index
                } else {
                    index / 2 * 4 + side * 2 + index % 2
                }]
            });
            let base: [i16; 3] = std::array::from_fn(|ch| {
                let sum: i16 = subset.iter().map(|pixel| i16::from(pixel[ch])).sum();
                let quantized = (i32::from(sum) * 15 + 1020) / 2040;
                (if biased {
                    quantized.clamp(1, 14)
                } else {
                    quantized
                }) as i16
                    * 17
            });
            best_index(ETC1_MODIFIERS.iter().map(|modifiers| {
                let colors = modifiers
                    .map(|modifier| base.map(|value| (value + modifier).clamp(0, 255) as u8));
                subset
                    .iter()
                    .map(|pixel| {
                        colors
                            .iter()
                            .map(|color| squared_error(&pixel[..3], color))
                            .min()
                            .unwrap()
                    })
                    .sum()
            }))
        })
    };
    let vertical = candidate(false);
    let horizontal = candidate(true);
    if horizontal[0].1 + horizontal[1].1 < vertical[0].1 + vertical[1].1 {
        (true, horizontal.map(|(table, _)| table))
    } else {
        (false, vertical.map(|(table, _)| table))
    }
}

fn eac_hints(pixels: &[[u8; 4]; 16]) -> (u8, u8) {
    let values = pixels.map(|pixel| i16::from(pixel[3]));
    let min = values.into_iter().min().unwrap();
    let span = values.into_iter().max().unwrap() - min;
    if span == 0 {
        return (13, 1);
    }
    let mut best = (u32::MAX, 13, 1);
    for (table, offsets) in [
        (0, [-3, -6, -9, -15, 2, 5, 8, 14]),
        (13, [-1, -2, -3, -10, 0, 1, 2, 9]),
    ] {
        let range = offsets[7] - offsets[3];
        let base = min + (span * -offsets[3] + range / 2) / range;
        let guess = (span / range).clamp(1, 15);
        for multiplier in guess..=(guess + 1).min(15) {
            let palette = offsets.map(|offset| (base + offset * multiplier).clamp(0, 255));
            let error: u32 = values
                .iter()
                .map(|&alpha| {
                    palette
                        .iter()
                        .map(|&value| u32::from(alpha.abs_diff(value)).pow(2))
                        .min()
                        .unwrap()
                })
                .sum();
            if error < best.0 {
                best = (error, table, multiplier as u8);
            }
        }
    }
    (best.1, best.2)
}

#[cfg(test)]
#[path = "uastc/tests.rs"]
mod tests;
