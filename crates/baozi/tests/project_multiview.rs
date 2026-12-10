//! Check projection atlas coverage against the facade's evaluated previews.

#![cfg(all(feature = "postprocess", feature = "eval"))]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::io::Cursor;

use baozi::eval::preview::{PreviewConfig, PreviewMode, PreviewView, render_scene_preview};
use baozi::postprocess::{
    MultiviewViewInput, Pipeline, ProjectMultiviewConfig, ProjectMultiviewPass, ProjectedViewImage,
    ProjectionView,
};
use baozi::scene::ortho_camera::{
    OrthoBasis, OrthoCamera, OrthoRecenter, OrthoView, OrthoViewport,
};
use baozi::scene::{
    AttributeDomain, AuthoredTransform, Axis, ColorInterpretation, GeometryRoleFlags, ImageData,
    LogicalMesh, Material, Node, PbrMetallicRoughness, Primitive, ScenePlacement, TexcoordValues,
    TextureRole, TopologyKind, UvOrigin,
};
use baozi::{Quat, Scene, SceneSpace};

struct View {
    projection: ProjectionView,
    preview: PreviewView,
    ortho: OrthoView,
    size: [u32; 2],
}

const FRONT: View = View {
    projection: ProjectionView::Front,
    preview: PreviewView::Front,
    ortho: OrthoView::Front,
    size: [91, 67],
};
const TOP: View = View {
    projection: ProjectionView::Top,
    preview: PreviewView::Top,
    ortho: OrthoView::Top,
    size: [83, 97],
};
const CARDINAL_VIEWS: [View; 6] = [
    FRONT,
    View {
        projection: ProjectionView::Back,
        preview: PreviewView::Back,
        ortho: OrthoView::Back,
        size: [73, 101],
    },
    View {
        projection: ProjectionView::Left,
        preview: PreviewView::Left,
        ortho: OrthoView::Left,
        size: [103, 77],
    },
    View {
        projection: ProjectionView::Right,
        preview: PreviewView::Right,
        ortho: OrthoView::Right,
        size: [79, 105],
    },
    TOP,
    View {
        projection: ProjectionView::Bottom,
        preview: PreviewView::Bottom,
        ortho: OrthoView::Bottom,
        size: [95, 69],
    },
];

const BACKGROUND_DEPTH: u8 = 0;
const FAR_DEPTH: u8 = 40;
const NEAR_DEPTH: u8 = 255;
const BACKGROUND: [u8; 4] = [1, 253, 7, 255];
const FALLBACK: [u8; 4] = [255, 0, 255, 255];
const FALLBACK_FACTOR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
const PANEL: [[f32; 3]; 3] = [
    [-2.13, -1.17, 0.35],
    [1.92, -0.75, 0.35],
    [-0.72, 1.48, 0.35],
];

#[test]
fn projected_atlas_matches_cardinal_previews_in_authored_scene_spaces() {
    let negative_axes = SceneSpace {
        up_axis: Some(Axis::NegX),
        front_axis: Some(Axis::NegZ),
        unit_scale_to_meters: Some(0.01),
        ..SceneSpace::GLTF
    };
    for space in [
        SceneSpace::GLTF,
        SceneSpace::BLENDER,
        SceneSpace::UNITY,
        negative_axes,
    ] {
        for view in CARDINAL_VIEWS {
            let case = format!("{space}, {}", view.preview.label());
            let mut scene = Scene::new();
            scene.space = space;
            let panel = panel(&mut scene, &view, PANEL, FALLBACK_FACTOR);
            let node = scene.add_root_node(translated([137.25, -248.375, 83.625]));
            scene.add_mesh_instance(node, panel).unwrap();

            let preview = Capture::new(&scene, &view);
            project(
                &mut scene,
                ProjectMultiviewConfig::new().with_view(preview.input(view.projection)),
            );
            let placements = visual_placements(&scene);
            assert_eq!(placements.len(), 1, "{case}");
            let mut samples = Samples::default();
            visit_atlas(&scene, placements[0], |texel| {
                preview.compare(texel, None, &case, &mut samples);
            });
            assert!(samples.projected > 100, "{case}: {samples:?}");
            assert!(samples.silhouette > 0, "{case}: {samples:?}");
            assert!(samples.fallback > 0, "{case}: {samples:?}");
        }
    }
}

#[test]
fn projection_fit_matches_visible_hierarchies_and_local_placements() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = panel(&mut scene, &FRONT, PANEL, FALLBACK_FACTOR);

    let mut root = Node::new();
    root.transform = trs([29.25, -48.5, 17.75], [1.8, 0.7, 1.25]);
    let root = scene.add_root_node(root);
    let mut child = Node::new();
    child.transform = trs([1.0, -2.0, 0.75], [0.9, 1.3, 0.8]);
    let child = scene.add_child_node(root, child).unwrap();
    let batch = scene.add_mesh_instance(child, mesh).unwrap();
    scene[batch].instance_transforms = Some(vec![
        trs([-2.55, 0.2, 0.0], [0.7, 1.0, 1.0]),
        trs([2.8, 1.15, 0.0], [1.0, 0.55, 1.0]),
    ]);

    // Each excluded record would noticeably change the fit if treated as a placement.
    let mut hidden = translated([1_200.0, 4_100.0, 300.0]);
    hidden.visible = false;
    let hidden = scene.add_root_node(hidden);
    let hidden_child = scene.add_child_node(hidden, Node::new()).unwrap();
    scene.add_mesh_instance(hidden_child, mesh).unwrap();
    let collider = scene.add_root_node(translated([-3_000.0, 600.0, 800.0]));
    let collider = scene.add_mesh_instance(collider, mesh).unwrap();
    scene[collider].collision_role = GeometryRoleFlags::COLLIDER_ONLY;
    let empty = scene.add_root_node(translated([5_000.0, -2_000.0, 900.0]));
    let empty = scene.add_mesh_instance(empty, mesh).unwrap();
    scene[empty].instance_transforms = Some(Vec::new());

    let preview = Capture::new(&scene, &FRONT);
    project(
        &mut scene,
        ProjectMultiviewConfig::new().with_view(preview.input(FRONT.projection)),
    );

    let placements = visual_placements(&scene);
    assert_eq!(placements.len(), 2);
    for (index, placement) in placements.into_iter().enumerate() {
        let case = format!("visible placement {index}");
        let mut samples = Samples::default();
        visit_atlas(&scene, placement, |texel| {
            preview.compare(texel, None, &case, &mut samples);
        });
        assert!(samples.projected > 30, "{case}: {samples:?}");
        assert!(samples.silhouette > 0, "{case}: {samples:?}");
    }
}

#[test]
fn projected_views_follow_depth_winners_and_keep_occluded_albedo() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let rear = panel(
        &mut scene,
        &FRONT,
        [[-2.9, -1.9, -1.0], [2.6, -1.5, -1.0], [-0.6, 1.7, -1.0]],
        FALLBACK_FACTOR,
    );
    let blocker = panel(
        &mut scene,
        &FRONT,
        [[-0.9, -0.8, 1.0], [1.55, -0.7, 1.0], [0.2, 1.2, 1.0]],
        FALLBACK_FACTOR,
    );
    let roof = panel(
        &mut scene,
        &TOP,
        [[-1.7, -0.85, 2.0], [1.6, -0.7, 2.0], [0.4, 0.85, 2.0]],
        FALLBACK_FACTOR,
    );
    let root = scene.add_root_node(Node::new());
    for mesh in [rear, blocker, roof] {
        scene.add_mesh_instance(root, mesh).unwrap();
    }

    // The roof is edge-on in Front, and both front-facing triangles are edge-on in Top.
    let front = Capture::new(&scene, &FRONT);
    let top = Capture::new(&scene, &TOP);
    project(
        &mut scene,
        ProjectMultiviewConfig::new().with_views(vec![
            front.input(FRONT.projection),
            top.input(TOP.projection),
        ]),
    );

    let placements = visual_placements(&scene);
    assert_eq!(placements.len(), 3);
    let [mut rear_samples, mut blocker_samples, mut roof_samples] =
        std::array::from_fn(|_| Samples::default());
    for placement in placements {
        visit_atlas(&scene, placement, |texel| {
            let [_, y, z] = texel.world;
            if y > 1.9 {
                top.compare(texel, Some(NEAR_DEPTH), "roof", &mut roof_samples);
            } else if z < 0.0 {
                front.compare(texel, Some(FAR_DEPTH), "rear", &mut rear_samples);
            } else {
                front.compare(texel, Some(NEAR_DEPTH), "blocker", &mut blocker_samples);
            }
        });
    }
    for samples in [&rear_samples, &blocker_samples, &roof_samples] {
        assert!(samples.projected > 30, "{samples:?}");
    }
    assert!(rear_samples.fallback > 30, "{rear_samples:?}");
}

fn trs(translation: [f32; 3], scale: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: translation.into(),
        rotation: Quat::IDENTITY,
        scale: scale.into(),
    }
}

fn translated(translation: [f32; 3]) -> Node {
    let mut node = Node::new();
    node.transform = trs(translation, [1.0; 3]);
    node
}

fn panel(
    scene: &mut Scene,
    view: &View,
    corners: [[f32; 3]; 3],
    base_color: [f32; 4],
) -> baozi::scene::MeshId {
    let basis = OrthoBasis::new(scene.space).unwrap();
    let (toward, up) = OrthoCamera::view_axes(view.ortho, &basis);
    let right = up.cross(toward) * basis.handedness_sign();
    let mut positions = corners.map(|[x, y, z]| (right * x + up * y + toward * z).to_array());
    if (right.cross(up).dot(toward) < 0.0) ^ basis.flip_winding() {
        positions.swap(1, 2);
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.to_vec().into());
    primitive.material = Some(scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness {
            base_color,
            ..Default::default()
        },
    )));
    scene.add_mesh(LogicalMesh::new(vec![primitive]))
}

fn project(scene: &mut Scene, config: ProjectMultiviewConfig) {
    let config = config.with_resolution(128).with_dilation_px(0);
    Pipeline::new()
        .with(ProjectMultiviewPass::new(config))
        .run(scene)
        .unwrap();
}

fn visual_placements(scene: &Scene) -> Vec<ScenePlacement> {
    let worlds = scene.compute_world_transforms();
    let visibility = scene.compute_effective_visibility();
    scene
        .placements(&worlds)
        .filter(|placement| {
            visibility[placement.node.unwrap().index()]
                && scene[placement.instance.unwrap()]
                    .collision_role
                    .is_visual()
        })
        .collect()
}

struct Capture {
    camera: OrthoCamera,
    bounds: OrthoRecenter,
    size: [u32; 2],
    depth: Vec<u8>,
    input_rgba: Vec<u8>,
}

#[derive(Debug, Default)]
struct Samples {
    projected: usize,
    silhouette: usize,
    fallback: usize,
}

impl Capture {
    fn new(scene: &Scene, view: &View) -> Self {
        let [width, height] = view.size;
        let config = PreviewConfig::single(view.preview)
            .with_width(width)
            .with_height(height)
            .with_show_grid(false)
            .with_show_overlay(false)
            .with_highlight_backfaces(false);
        let depth =
            render_scene_preview(scene, &config.with_mode(PreviewMode::Depth), None).unwrap();
        let albedo =
            render_scene_preview(scene, &config.with_mode(PreviewMode::Albedo), None).unwrap();
        let report = depth.report.coverage;
        let bounds = OrthoRecenter::from_bounds(
            report.framed_bounds_min.unwrap(),
            report.framed_bounds_max.unwrap(),
        );
        let basis = OrthoBasis::new(scene.space).unwrap();
        let camera = OrthoCamera::for_view(
            view.ortho,
            OrthoViewport::new(0, 0, width as usize, height as usize),
            &basis,
            &bounds,
        );
        let depth: Vec<u8> = depth
            .image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| px[0])
            .collect();
        assert_eq!(
            depth
                .iter()
                .filter(|&&gray| gray != BACKGROUND_DEPTH)
                .count(),
            report.covered_pixel_count,
        );
        assert!(report.covered_pixel_count > 100);
        assert_eq!(
            report.covered_pixel_count,
            albedo.report.coverage.covered_pixel_count
        );
        let mut input_rgba = Vec::with_capacity(albedo.image.rgba.len());
        for (index, (&gray, albedo)) in depth
            .iter()
            .zip(albedo.image.rgba.as_chunks::<4>().0)
            .enumerate()
        {
            // Encode the source pixel coordinates and retain the observed albedo's blue channel.
            // An opaque, distinct background lets the projection's own coverage decide what paints.
            let pixel = if gray == BACKGROUND_DEPTH {
                BACKGROUND
            } else {
                let x = index % width as usize;
                let y = index / width as usize;
                [
                    u8::try_from(24 + 2 * x).unwrap(),
                    u8::try_from(19 + 2 * y).unwrap(),
                    albedo[2],
                    255,
                ]
            };
            input_rgba.extend(pixel);
        }
        Self {
            camera,
            bounds,
            size: view.size,
            depth,
            input_rgba,
        }
    }

    fn input(&self, view: ProjectionView) -> MultiviewViewInput {
        let [width, height] = self.size;
        let image =
            ProjectedViewImage::from_rgba8(width, height, self.input_rgba.clone().into()).unwrap();
        MultiviewViewInput::new(view, image)
    }

    fn compare(
        &self,
        texel: AtlasTexel,
        expected_depth: Option<u8>,
        case: &str,
        samples: &mut Samples,
    ) {
        let screen = self.camera.project(self.bounds.position(texel.world));
        let x = screen.x().floor() as i32;
        let y = screen.y().floor() as i32;
        let [width, height] = self.size.map(|v| v as i32);
        let source = |x: i32, y: i32| {
            ((0..width).contains(&x) && (0..height).contains(&y)).then(|| (y * width + x) as usize)
        };
        let covered = |i: usize| {
            expected_depth.map_or(self.depth[i] != BACKGROUND_DEPTH, |depth| {
                self.depth[i] == depth
            })
        };
        if source(x, y).is_none_or(|i| !covered(i)) {
            assert_eq!(
                texel.rgba, FALLBACK,
                "{case}: uncovered or occluded atlas texel {:?}",
                texel.xy
            );
            samples.fallback += 1;
            return;
        }

        // The depth preview determines which interpolation taps cover this surface.
        let offset = [screen.x() - 0.5, screen.y() - 0.5];
        let [left, top] = offset.map(|v| v.floor() as i32);
        let [u, v] = std::array::from_fn(|i| offset[i] - offset[i].floor());
        let mut rgb = [0.0; 3];
        let mut sum = 0.0;
        for (row, wy) in [(top, 1.0 - v), (top + 1, v)] {
            for (col, wx) in [(left, 1.0 - u), (left + 1, u)] {
                let Some(index) = source(col, row).filter(|&i| covered(i)) else {
                    continue;
                };
                let w = wx * wy;
                for (dst, &lane) in rgb.iter_mut().zip(&self.input_rgba[index * 4..][..3]) {
                    let linear =
                        ColorInterpretation::srgb_to_linear_channel(f32::from(lane) / 255.0);
                    *dst += w * f64::from(linear);
                }
                sum += w;
            }
        }
        let expected = rgb.map(|linear| {
            (ColorInterpretation::linear_to_srgb_channel((linear / sum) as f32) * 255.0).round()
                as u8
        });
        assert!(
            texel.rgba[..3]
                .iter()
                .zip(expected)
                .all(|(&got, want)| got.abs_diff(want) <= 1)
                && texel.rgba[3] == 255,
            "{case}: atlas {:?} at ({:.5}, {:.5}) has {:?}, expected {expected:?}",
            texel.xy,
            screen.x(),
            screen.y(),
            texel.rgba,
        );
        samples.projected += 1;
        if sum < 1.0 - 1e-8 {
            samples.silhouette += 1;
        }
    }
}

#[derive(Clone, Copy)]
struct AtlasTexel {
    xy: [u32; 2],
    world: [f64; 3],
    rgba: [u8; 4],
}

fn visit_atlas(scene: &Scene, placement: ScenePlacement, mut visit: impl FnMut(AtlasTexel)) {
    for primitive in &scene[placement.mesh].primitives {
        let material = &scene[primitive.material.unwrap()];
        let binding = material
            .bindings
            .iter()
            .find(|binding| binding.role == TextureRole::BaseColor)
            .expect("projected base-color binding");
        let (size, pixels) = decode_rgba(&scene[scene[binding.texture].image].data);
        let channel = primitive.texcoord(binding.uv_set).unwrap();
        let TexcoordValues::Vec2(uv) = &channel.values else {
            panic!("expected a two-component atlas UV set");
        };
        for face in 0..primitive.face_count() {
            let corners = primitive.triangle_corners(face).unwrap();
            let vertices = corners.map(|corner| primitive.vertex_index(corner));
            let uv = std::array::from_fn(|i| {
                let index = match channel.domain {
                    AttributeDomain::Vertex => vertices[i],
                    AttributeDomain::Corner => corners[i],
                    _ => panic!("expected vertex or corner atlas UVs"),
                };
                let [u, mut v] = binding
                    .transform
                    .apply(uv[index].into())
                    .to_array()
                    .map(f64::from);
                if scene.space.uv_origin == Some(UvOrigin::BottomLeft) {
                    v = 1.0 - v;
                }
                [u, v]
            });
            let positions = vertices.map(|i| {
                placement
                    .transform
                    .transform_point3_f64(primitive.positions.get_f64(i))
            });
            let [width, height] = size;
            for y in 0..height {
                for x in 0..width {
                    let uv_center = [
                        (f64::from(x) + 0.5) / f64::from(width),
                        (f64::from(y) + 0.5) / f64::from(height),
                    ];
                    let weights = barycentrics(uv, uv_center);
                    if weights.iter().any(|&weight| weight <= 1e-6) {
                        continue;
                    }
                    let world = std::array::from_fn(|axis| {
                        weights[0] * positions[0][axis]
                            + weights[1] * positions[1][axis]
                            + weights[2] * positions[2][axis]
                    });
                    visit(AtlasTexel {
                        xy: [x, y],
                        world,
                        rgba: rgba_at(&pixels, (y * width + x) as usize),
                    });
                }
            }
        }
    }
}

fn barycentrics([a, b, c]: [[f64; 2]; 3], point: [f64; 2]) -> [f64; 3] {
    let offset = |[x, y]: [f64; 2]| [x - a[0], y - a[1]];
    let cross = |[ax, ay]: [f64; 2], [bx, by]: [f64; 2]| ax * by - ay * bx;
    let (ab, ac, ap) = (offset(b), offset(c), offset(point));
    let determinant = cross(ab, ac);
    assert!(determinant.abs() > 1e-10, "degenerate atlas triangle");
    let b = cross(ap, ac) / determinant;
    let c = cross(ab, ap) / determinant;
    [1.0 - b - c, b, c]
}

fn rgba_at(rgba: &[u8], index: usize) -> [u8; 4] {
    rgba[index * 4..][..4].try_into().unwrap()
}

fn decode_rgba(data: &ImageData) -> ([u32; 2], Vec<u8>) {
    match data {
        ImageData::Pixels {
            width,
            height,
            format,
            bytes,
        } => ([*width, *height], format.expand_to_rgba8(bytes).unwrap()),
        ImageData::Encoded { bytes, .. } => {
            let mut decoder = png::Decoder::new(Cursor::new(bytes.as_ref()));
            decoder.set_transformations(png::Transformations::normalize_to_color8());
            let mut reader = decoder.read_info().unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut pixels).unwrap();
            pixels.truncate(info.buffer_size());
            let rgba = match info.color_type {
                png::ColorType::Rgba => pixels,
                png::ColorType::Rgb => pixels
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
                    .collect(),
                other => panic!("expected an RGB or RGBA atlas, got {other:?}"),
            };
            ([info.width, info.height], rgba)
        }
        _ => panic!("expected embedded atlas pixels"),
    }
}
