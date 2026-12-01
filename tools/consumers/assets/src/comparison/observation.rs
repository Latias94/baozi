use baozi::{Scene, scene::TopologyKind};
use serde_json::{Value, json};

use super::{DrawReader, Fields, Output, Unsupported, primitives, visit_placements};
use crate::Result;

#[derive(Default)]
struct Bounds<const N: usize>(Option<[[f64; N]; 2]>);

impl<const N: usize> Bounds<N> {
    fn add(&mut self, value: [f64; N]) {
        let bounds = self.0.get_or_insert([value, value]);
        for (lane, value) in value.into_iter().enumerate() {
            bounds[0][lane] = bounds[0][lane].min(value);
            bounds[1][lane] = bounds[1][lane].max(value);
        }
    }
}

#[derive(Default)]
pub(super) struct Observation {
    draws: usize,
    placements: usize,
    tuples: usize,
    bounds: Bounds<3>,
    normal_bounds: Bounds<3>,
    uv0_bounds: Bounds<2>,
    area: f64,
    translation_x_sum: f64,
    triangle: [[f64; 3]; 3],
    nonfinite_placement: bool,
}

impl Observation {
    fn vertex(
        &mut self,
        ordinal: usize,
        triangles: bool,
        position: [f64; 3],
        normal: Option<[f64; 3]>,
        uv: Option<[f64; 2]>,
    ) {
        self.tuples += 1;
        self.bounds.add(position);
        if let Some(normal) = normal {
            self.normal_bounds.add(normal);
        }
        if let Some(uv) = uv {
            self.uv0_bounds.add(uv);
        }
        if triangles {
            self.triangle[ordinal % 3] = position;
            if ordinal % 3 == 2 {
                let [a, b, c] = self.triangle;
                let u = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
                let v = std::array::from_fn::<_, 3, _>(|i| c[i] - a[i]);
                let area = triangle_area(u, v);
                self.area += if area.is_finite() {
                    area
                } else {
                    rescaled_area(u, v)
                };
            }
        }
    }

    fn placement(&mut self, draws: usize, world: [[f64; 4]; 4]) {
        self.placements += draws;
        self.translation_x_sum += world[3][0] * draws as f64;
        self.nonfinite_placement |= world.into_iter().flatten().any(|value| !value.is_finite());
    }

    pub(super) fn json(&self) -> Result<Value> {
        if self.nonfinite_placement || !self.area.is_finite() || !self.translation_x_sum.is_finite()
        {
            return Err(Unsupported("area or placement transform is non-finite").into());
        }
        Ok(
            json!({"draws": self.draws, "placements": self.placements, "tuples": self.tuples,
            "bounds": self.bounds.0, "normal_bounds": self.normal_bounds.0, "uv0_bounds": self.uv0_bounds.0,
            "area": self.area, "translation_x_sum": self.translation_x_sum}),
        )
    }
}

fn triangle_area(u: [f64; 3], v: [f64; 3]) -> f64 {
    let determinant = |left_x: f64, right_y: f64, left_y: f64, right_x: f64| {
        let product = left_y * right_x;
        left_x.mul_add(right_y, -product) + (-left_y).mul_add(right_x, product)
    };
    let cross = [
        determinant(u[1], v[2], u[2], v[1]),
        determinant(u[2], v[0], u[0], v[2]),
        determinant(u[0], v[1], u[1], v[0]),
    ];
    cross[0].hypot(cross[1]).hypot(cross[2]) * 0.5
}

fn rescaled_area(u: [f64; 3], v: [f64; 3]) -> f64 {
    let power_of_two = |edge: [f64; 3]| {
        let magnitude = edge.into_iter().map(f64::abs).fold(0.0, f64::max);
        let exponent = magnitude.to_bits() & f64::INFINITY.to_bits();
        f64::from_bits(exponent.max(1 << 52))
    };
    let (su, sv) = (power_of_two(u), power_of_two(v));
    let (scaled_u, scaled_v) = (u.map(|x| x / su), v.map(|x| x / sv));
    if scaled_u.map(|x| x * su) != u || scaled_v.map(|x| x * sv) != v {
        return f64::NAN;
    }
    // Restore the smaller scale first so that a representable area can stay finite.
    (triangle_area(scaled_u, scaled_v) * su.min(sv)) * su.max(sv)
}

pub(super) fn observe_scene(
    scene: &Scene,
    fields: Fields,
    allow_missing: bool,
) -> Result<Observation> {
    let mut observation = Observation::default();
    for primitive in primitives(scene) {
        let reader = DrawReader::new(primitive, fields, allow_missing)?;
        observation.draws += 1;
        for corner in 0..primitive.corner_count() {
            let vertex = primitive.vertex_index(corner);
            observation.vertex(
                corner,
                primitive.topology == TopologyKind::Triangles,
                primitive.positions.get_f64(vertex),
                reader.attribute(reader.normals, corner, vertex),
                reader.attribute(reader.uv, corner, vertex),
            );
        }
    }
    visit_placements(scene, |draws, world| {
        observation.placement(draws.len(), world)
    });
    Ok(observation)
}

pub(super) fn observe_output(output: &Output) -> Result<Observation> {
    let mut observation = Observation {
        draws: output.draws.len(),
        ..Observation::default()
    };
    for draw in &output.draws {
        for (ordinal, &position) in draw.positions.iter().enumerate() {
            observation.vertex(
                ordinal,
                draw.topology == TopologyKind::Triangles,
                position,
                draw.normals.as_ref().map(|values| values[ordinal]),
                draw.uv0.as_ref().map(|values| values[ordinal]),
            );
        }
    }
    for placement in &output.placements {
        if placement.draw >= output.draws.len() {
            return Err("invalid detached draw reference".into());
        }
        observation.placement(1, placement.world);
    }
    Ok(observation)
}
