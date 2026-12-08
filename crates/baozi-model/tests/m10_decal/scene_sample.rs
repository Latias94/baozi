use baozi_core::{
    AttributeDomain, ImageData, ImageId, Material, Primitive, Scene, TexcoordValues, TextureRole,
    UvOrigin,
};
use baozi_model::math::{Vec3D, cross, dot, length, sub};

#[path = "../../src/texture/png/test_decode.rs"]
pub(super) mod png;

pub(super) struct SurfacePoint<'a> {
    scene: &'a Scene,
    primitive: &'a Primitive,
    corners: [usize; 3],
    weights: [f64; 3],
}

impl<'a> SurfacePoint<'a> {
    pub(super) fn locate(scene: &'a Scene, node_name: &str, point: Vec3D) -> Self {
        let node = scene
            .nodes
            .iter()
            .find(|node| node.name.as_deref() == Some(node_name))
            .unwrap();
        let [instance] = node.mesh_instances.as_slice() else {
            panic!("expected one mesh instance on {node_name}");
        };
        for primitive in &scene[scene[*instance].mesh].primitives {
            for face in 0..primitive.face_count() {
                let corners = primitive.triangle_corners(face).unwrap();
                let [a, b, c] =
                    corners.map(|i| primitive.positions.get_f64(primitive.vertex_index(i)));
                let ab = sub(b, a);
                let ac = sub(c, a);
                let ap = sub(point, a);
                let normal = cross(ab, ac);
                if dot(ap, normal).abs() > 1e-6 * length(normal) {
                    continue;
                }
                let squared_area = dot(normal, normal);
                let wb = dot(cross(ap, ac), normal) / squared_area;
                let wc = dot(cross(ab, ap), normal) / squared_area;
                let weights = [1.0 - wb - wc, wb, wc];
                if weights.iter().all(|&w| w >= -1e-6) {
                    return Self {
                        scene,
                        primitive,
                        corners,
                        weights,
                    };
                }
            }
        }
        panic!("no delivered triangle at {point:?} on {node_name}");
    }

    pub(super) fn material(&self) -> &'a Material {
        &self.scene[self.primitive.material.unwrap()]
    }

    pub(super) fn image(&self, role: TextureRole) -> Option<ImageId> {
        let binding = self.material().binding(role)?;
        Some(self.scene[binding.texture].image)
    }

    pub(super) fn texture(&self, role: TextureRole) -> Option<([u8; 4], [usize; 2])> {
        let binding = self.material().binding(role)?;
        let image = &self.scene[self.scene[binding.texture].image];
        let ImageData::Encoded {
            bytes,
            media_type,
            uri,
        } = &image.data
        else {
            panic!("expected an embedded encoded image");
        };
        assert_eq!(media_type.as_deref(), Some("image/png"));
        assert!(uri.is_none());

        let channel = self.primitive.texcoord(binding.uv_set).unwrap();
        let TexcoordValues::Vec2(values) = &channel.values else {
            panic!("expected two-component texture coordinates");
        };
        let uv = self.corners.map(|corner| {
            let index = match channel.domain {
                AttributeDomain::Corner => corner,
                AttributeDomain::Vertex => self.primitive.vertex_index(corner),
                _ => panic!("expected corner or vertex texture coordinates"),
            };
            values[index].map(f64::from)
        });
        let [u, mut v] = std::array::from_fn(|axis| dot(uv.map(|value| value[axis]), self.weights));
        if self.scene.space.uv_origin == Some(UvOrigin::BottomLeft) {
            v = 1.0 - v;
        }
        assert!(
            [u, v].iter().all(|value| (0.0..1.0).contains(value)),
            "outside the atlas at ({u}, {v})"
        );
        let png = png::decode_png(bytes).expect("valid generated atlas PNG");
        let x = (u * png.width as f64) as usize;
        let y = (v * png.height as f64) as usize;
        Some((png.pixel(x, y), [png.width, png.height]))
    }
}
