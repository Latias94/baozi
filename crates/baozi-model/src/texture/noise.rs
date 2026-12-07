use std::f64::consts::FRAC_1_SQRT_2;

/// Samples periodic Perlin fractal noise in `[0, 1]` at finite UV coordinates.
///
/// The validated base period (`1..=256`) doubles for each octave (`1..=6`).
/// `persistence_bp` sets the multiplier between octave amplitudes in thousandths (`100..=900`).
pub(crate) fn perlin_fbm(
    u: f64,
    v: f64,
    scale: u32,
    octaves: u32,
    persistence_bp: u32,
    seed: u64,
) -> f64 {
    let u = u.rem_euclid(1.0);
    let v = v.rem_euclid(1.0);
    let persistence = f64::from(persistence_bp) / 1000.0;
    let mut amplitude = 1.0;
    let mut weight = 0.0;
    let mut sum = 0.0;
    for octave in 0..octaves {
        let period = (scale << octave) as i32;
        let octave_seed = splitmix64(seed, u64::from(octave));
        sum += amplitude * perlin(u, v, period, octave_seed);
        weight += amplitude;
        amplitude *= persistence;
    }
    (0.5 + FRAC_1_SQRT_2 * (sum / weight)).clamp(0.0, 1.0)
}

fn perlin(u: f64, v: f64, period: i32, seed: u64) -> f64 {
    let (x, dx) = lattice_coordinate(u, period);
    let (y, dy) = lattice_coordinate(v, period);
    let u_weight = fade(dx);
    let [low, high] = [y, y + 1].map(|row| {
        let offset = dy - f64::from(row - y);
        let left = gradient(lattice_hash(x, row, period, seed), dx, offset);
        let right = gradient(lattice_hash(x + 1, row, period, seed), dx - 1.0, offset);
        lerp(left, right, u_weight)
    });
    lerp(low, high, fade(dy))
}

fn gradient(hash: u64, dx: f64, dy: f64) -> f64 {
    const DIAGONAL: f64 = FRAC_1_SQRT_2;
    const DIRECTIONS: [[f64; 2]; 8] = [
        [1.0, 0.0],
        [-1.0, 0.0],
        [0.0, 1.0],
        [0.0, -1.0],
        [DIAGONAL, DIAGONAL],
        [-DIAGONAL, DIAGONAL],
        [DIAGONAL, -DIAGONAL],
        [-DIAGONAL, -DIAGONAL],
    ];
    let [gx, gy] = DIRECTIONS[(hash & 7) as usize];
    gx * dx + gy * dy
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (6.0 * t - 15.0) + 10.0)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Samples toroidal nearest-feature distance, capped at one cell.
pub(super) fn worley(u: f64, v: f64, cells: u32, jitter_bp: u32, seed: u64) -> f64 {
    let period = cells as i32;
    let (x, dx) = lattice_coordinate(u.rem_euclid(1.0), period);
    let (y, dy) = lattice_coordinate(v.rem_euclid(1.0), period);
    let jitter = f64::from(jitter_bp) / 1000.0;
    let feature = |random: u32| 0.5 + (f64::from(random) / 4_294_967_296.0 - 0.5) * jitter;
    // Only cells in this neighborhood can contribute a distance below the cap.
    let mut nearest: f64 = 1.0;
    for row in -1..=1 {
        for column in -1..=1 {
            let hash = lattice_hash(x + column, y + row, period, seed);
            let du = f64::from(column) + feature(hash as u32) - dx;
            let dv = f64::from(row) + feature((hash >> 32) as u32) - dy;
            nearest = nearest.min(du * du + dv * dv);
        }
    }
    nearest.sqrt()
}

/// Samples diamond peaks between two crossed sets of grooves.
pub(super) fn diamond_knurl(u: f64, v: f64, cells_u: u32, cells_v: u32, depth_bp: u32) -> f64 {
    let u = u.rem_euclid(1.0) * f64::from(cells_u);
    let v = v.rem_euclid(1.0) * f64::from(cells_v);
    let ridge = |phase: f64| 1.0 - (2.0 * phase.rem_euclid(1.0) - 1.0).abs();
    ridge(u + v).min(ridge(u - v)) * (f64::from(depth_bp) / 1000.0)
}

fn lattice_coordinate(uv: f64, period: i32) -> (i32, f64) {
    let position = uv * f64::from(period);
    let cell = position.floor();
    (cell as i32, position - cell)
}

fn lattice_hash(x: i32, y: i32, period: i32, seed: u64) -> u64 {
    let x = x.rem_euclid(period) as u64;
    let y = y.rem_euclid(period) as u64;
    splitmix64(seed, (y << 32) | x)
}

/// Mixes a seed and integer stream index into a deterministic random word.
pub(super) fn splitmix64(seed: u64, index: u64) -> u64 {
    let mut value = seed.wrapping_add(index.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}
