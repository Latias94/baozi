use std::collections::HashMap;

use baozi_core::{LogicalMesh, Scene, Vec3};
use baozi_import::{FormatImporter, FormatInfo, ImportErrorKind, ImportLimits, Importer};

use super::*;

struct PrimitiveCase<F>(F);

impl<F> FormatImporter for PrimitiveCase<F>
where
    F: Fn(&ImportContext<'_>) -> Result<Primitive, ImportError> + Send + Sync + 'static,
{
    fn info(&self) -> FormatInfo {
        FormatInfo::new("primitive-test", "Robotics primitive test", &["shape"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let mut scene = Scene::new();
        scene.meshes.push(LogicalMesh::new(vec![(self.0)(ctx)?]));
        Ok(scene)
    }
}

fn run(
    limits: ImportLimits,
    build: impl Fn(&ImportContext<'_>) -> Result<Primitive, ImportError> + Send + Sync + 'static,
) -> Result<Primitive, ImportError> {
    let mut report = Importer::default()
        .with_format(PrimitiveCase(build))
        .with_limits(limits)
        .read_bytes("test.shape", b"")?;
    Ok(report.scene.meshes.pop().unwrap().primitives.pop().unwrap())
}

fn mesh(shape: Shape, segments: u32) -> Primitive {
    run(ImportLimits::default(), move |ctx| {
        let budget = DecodeBudget::new(*ctx.limits(), ctx.budget());
        let (vertices, indices) = shape.counts(segments)?;
        budget.count_geometry(vertices, indices)?;
        let mesh = shape.build(segments, &budget, ctx)?;
        assert_eq!(mesh.positions.len(), vertices);
        assert_eq!(mesh.corner_count(), indices);
        Ok(mesh)
    })
    .unwrap()
}

fn uv_values(mesh: &Primitive) -> &[[f32; 2]] {
    let channel = mesh.texcoord(0).unwrap();
    assert_eq!(channel.domain, AttributeDomain::Corner);
    let TexcoordValues::Vec2(values) = &channel.values else {
        panic!("expected 2D UVs");
    };
    values
}

#[test]
fn closed_shapes_share_edges_and_wind_outward_at_multiple_resolutions() {
    for shape in [
        Shape::Box {
            half_extents: [1.0, 2.0, 3.0],
        },
        Shape::Sphere { radius: 2.0 },
        Shape::Cylinder {
            radius: 1.0,
            half_length: 2.0,
        },
        Shape::Capsule {
            radius: 1.0,
            half_length: 2.0,
        },
        Shape::Ellipsoid {
            radii: [2.0, 1.0, 0.75],
        },
    ] {
        for segments in [3, 5, 16] {
            let primitive = mesh(shape, segments);
            let points = primitive.positions.as_f32().unwrap();
            let indices = primitive.indices.as_ref().unwrap();
            let mut edges = HashMap::<(u32, u32), (usize, i32)>::new();
            for &[a, b, c] in indices.as_chunks::<3>().0 {
                let [pa, pb, pc] = [a, b, c].map(|index| Vec3::from(points[index as usize]));
                let area = (pb - pa).cross(pc - pa);
                assert!(area.dot(pa + pb + pc) > 0.0, "{shape:?}: {a}, {b}, {c}");
                for (from, to) in [(a, b), (b, c), (c, a)] {
                    let edge = edges.entry((from.min(to), from.max(to))).or_default();
                    edge.0 += 1;
                    edge.1 += if from < to { 1 } else { -1 };
                }
            }
            assert!(
                edges.values().all(|incidence| *incidence == (2, 0)),
                "{shape:?}"
            );
            assert_eq!(points.len() + primitive.face_count(), edges.len() + 2);

            let normals = primitive.normals.as_ref().unwrap();
            assert_eq!(normals.values.len(), primitive.domain_len(normals.domain));
            for (i, &normal) in normals.values.iter().enumerate() {
                let normal = Vec3::from(normal);
                let vertex = if normals.domain == AttributeDomain::Corner {
                    indices[i] as usize
                } else {
                    i
                };
                assert!((normal.length() - 1.0).abs() < 1e-6);
                assert!(normal.dot(Vec3::from(points[vertex])) > 0.0);
            }
            let uvs = uv_values(&primitive);
            assert_eq!(uvs.len(), indices.len());
            assert!(
                uvs.iter()
                    .flatten()
                    .all(|value| (0.0..=1.0).contains(value))
            );
        }
    }
}

#[test]
fn uv_seams_and_cylinder_creases_keep_shared_topology() {
    let sphere = mesh(Shape::Sphere { radius: 1.0 }, 9);
    let indices = sphere.indices.as_ref().unwrap();
    let uvs = uv_values(&sphere);
    assert!(uvs.as_chunks::<3>().0.iter().all(|tri| {
        let u = tri.map(|uv| uv[0]);
        u.into_iter().fold(f32::NEG_INFINITY, f32::max)
            - u.into_iter().fold(f32::INFINITY, f32::min)
            <= 1.0 / 9.0 + 1e-6
    }));
    let mut seam_uvs = HashMap::<u32, (bool, bool)>::new();
    for (&vertex, &[u, _]) in indices.iter().zip(uvs) {
        let entry = seam_uvs.entry(vertex).or_default();
        entry.0 |= u == 0.0;
        entry.1 |= u == 1.0;
    }
    assert!(seam_uvs.values().any(|&uvs| uvs == (true, true)));

    let cylinder = mesh(
        Shape::Cylinder {
            radius: 1.0,
            half_length: 2.0,
        },
        9,
    );
    let cap_rim = cylinder
        .positions
        .as_f32()
        .unwrap()
        .iter()
        .position(|p| *p == [1.0, 0.0, 2.0])
        .unwrap();
    let normals = cylinder.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Corner);
    let rim_normals: Vec<_> = cylinder
        .indices
        .as_ref()
        .unwrap()
        .iter()
        .zip(&normals.values)
        .filter_map(|(&index, &normal)| (index as usize == cap_rim).then_some(normal))
        .collect();
    assert!(rim_normals.contains(&[0.0, 0.0, 1.0]));
    assert!(rim_normals.contains(&[1.0, 0.0, 0.0]));
}

#[test]
fn ellipsoid_normals_follow_the_gradient_and_capsules_have_two_hemispheres() {
    let ellipsoid = mesh(
        Shape::Ellipsoid {
            radii: [2.0, 1.5, 0.5],
        },
        13,
    );
    let normals = ellipsoid.normals.unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex);
    for (&[x, y, z], normal) in ellipsoid
        .positions
        .as_f32()
        .unwrap()
        .iter()
        .zip(normals.values)
    {
        let gradient = Vec3::new(x / 4.0, y / 2.25, z / 0.25);
        assert!((Vec3::from(normal) - gradient.normalize_or_zero()).length() < 1e-6);
    }

    let capsule = mesh(
        Shape::Capsule {
            radius: 2.0,
            half_length: 3.0,
        },
        13,
    );
    let points = capsule.positions.as_f32().unwrap();
    assert!(points.contains(&[0.0, 0.0, -5.0]));
    assert!(points.contains(&[0.0, 0.0, 5.0]));
    assert!(points.contains(&[2.0, 0.0, -3.0]));
    assert!(points.contains(&[2.0, 0.0, 3.0]));
    assert_eq!(
        mesh(
            Shape::Capsule {
                radius: 2.0,
                half_length: 0.0
            },
            13
        ),
        mesh(Shape::Sphere { radius: 2.0 }, 13),
    );
    assert_eq!(
        capsule,
        mesh(
            Shape::Capsule {
                radius: 2.0,
                half_length: 3.0
            },
            13
        )
    );
}

#[test]
fn plane_is_a_bounded_upward_quad() {
    let plane = mesh(
        Shape::Plane {
            half_extents: [2.0, 3.0],
        },
        0,
    );
    let positions = plane.positions.as_f32().unwrap();
    assert_eq!(
        positions,
        &[
            [-2.0, -3.0, 0.0],
            [2.0, -3.0, 0.0],
            [2.0, 3.0, 0.0],
            [-2.0, 3.0, 0.0]
        ]
    );
    for &face in plane.indices.as_ref().unwrap().as_chunks::<3>().0 {
        let [a, b, c] = face.map(|index| Vec3::from(positions[index as usize]));
        assert!((b - a).cross(c - a).z > 0.0);
    }
    let normals = plane.normals.unwrap();
    assert_eq!(normals.values, [[0.0, 0.0, 1.0]; 4]);
}

#[test]
fn checks_segment_and_dimension_validity_before_allocation() {
    for shape in [
        Shape::Box {
            half_extents: [f32::NAN, 1.0, 1.0],
        },
        Shape::Sphere { radius: 0.0 },
        Shape::Cylinder {
            radius: 1.0,
            half_length: 0.0,
        },
        Shape::Capsule {
            radius: 1.0,
            half_length: -1.0,
        },
        Shape::Capsule {
            radius: f32::MAX,
            half_length: f32::MAX,
        },
        Shape::Ellipsoid {
            radii: [1.0, f32::INFINITY, 1.0],
        },
        Shape::Plane {
            half_extents: [-1.0, 1.0],
        },
    ] {
        assert!(shape.counts(16).is_err(), "{shape:?}");
    }
    let sphere = Shape::Sphere { radius: 1.0 };
    assert!(sphere.counts(2).is_err());
    assert!(sphere.counts(u32::MAX).is_err());
    assert_eq!(sphere.counts(3).unwrap(), (5, 18));
}

#[test]
fn rejects_surfaces_that_collapse_at_f32_precision() {
    let tiny = f32::from_bits(1);
    for shape in [
        Shape::Sphere { radius: tiny },
        Shape::Ellipsoid {
            radii: [tiny, 1.0, 1.0],
        },
        Shape::Ellipsoid {
            radii: [1.0, tiny, 1.0],
        },
        Shape::Ellipsoid {
            radii: [1.0, 1.0, tiny],
        },
    ] {
        let error = run(ImportLimits::default(), move |ctx| {
            let budget = DecodeBudget::new(*ctx.limits(), ctx.budget());
            shape.build(32, &budget, ctx)
        })
        .err()
        .unwrap_or_else(|| panic!("{shape:?} collapsed without an error"));
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    }
}

#[test]
fn allocations_use_the_byte_budget_and_parent_admits_geometry_once() {
    let plane = Shape::Plane {
        half_extents: [1.0; 2],
    };
    let (vertices, corners) = plane.counts(0).unwrap();
    let bytes = (vertices * 2 * size_of::<[f32; 3]>()
        + corners * (size_of::<u32>() + size_of::<[f32; 2]>())
        + size_of::<TexcoordChannel>()) as u64;
    let limits = ImportLimits::default()
        .with_max_vertices(vertices)
        .with_max_indices(corners);
    let build = move |ctx: &ImportContext<'_>| {
        let shared = ctx.budget();
        let budget = DecodeBudget::new(*ctx.limits(), shared.clone());
        budget.count_geometry(vertices, corners)?;
        let mesh = plane.build(0, &budget, ctx)?;
        assert_eq!(shared.used(), bytes);
        Ok(mesh)
    };
    run(limits.with_max_total_bytes(bytes), build).unwrap();
    let error = run(limits.with_max_total_bytes(bytes - 1), build).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "decoded bytes",
            ..
        }
    ));
}

#[test]
fn cancellation_is_checked_before_allocating() {
    let error = run(ImportLimits::default(), |ctx| {
        let shared = ctx.budget();
        let budget = DecodeBudget::new(*ctx.limits(), shared.clone());
        ctx.cancellation().cancel();
        let result = Shape::Sphere { radius: 1.0 }.build(32, &budget, ctx);
        assert_eq!(shared.used(), 0);
        result
    })
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}
