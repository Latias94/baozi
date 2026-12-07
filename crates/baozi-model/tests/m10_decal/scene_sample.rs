use baozi_core::{
    AttributeDomain, ImageData, ImageId, Material, Primitive, Scene, TexcoordValues, TextureRole,
    UvOrigin,
};
use baozi_model::math::{Vec3D, cross, dot, length, sub};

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
        let png = StoredPng::read(bytes);
        Some((png.pixel([u, v]), png.size))
    }
}

struct StoredPng {
    size: [usize; 2],
    channels: usize,
    scanlines: Vec<u8>,
}

impl StoredPng {
    // The model encoder writes unfiltered scanlines in stored DEFLATE blocks.
    fn read(bytes: &[u8]) -> Self {
        let bytes = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n").unwrap();
        let (header, rest) = chunk(bytes, b"IHDR");
        let size = [read_u32(header), read_u32(&header[4..])];
        let channels = match &header[8..] {
            [8, 2, 0, 0, 0] => 3,
            [8, 6, 0, 0, 0] => 4,
            _ => panic!("expected RGB or RGBA PNG"),
        };
        let (payload, rest) = chunk(rest, b"IDAT");
        assert!(chunk(rest, b"IEND").1.is_empty());
        let mut blocks = &payload[2..payload.len() - 4];
        let mut scanlines = Vec::new();
        loop {
            let last = blocks[0];
            assert!(last <= 1);
            let len = u16::from_le_bytes(blocks[1..3].try_into().unwrap());
            assert_eq!(len, !u16::from_le_bytes(blocks[3..5].try_into().unwrap()));
            let (block, rest) = blocks[5..].split_at(usize::from(len));
            scanlines.extend_from_slice(block);
            blocks = rest;
            if last == 1 {
                break;
            }
        }
        assert!(blocks.is_empty());
        assert_eq!(scanlines.len(), size[1] * (size[0] * channels + 1));
        Self {
            size,
            channels,
            scanlines,
        }
    }

    fn pixel(&self, uv: [f64; 2]) -> [u8; 4] {
        assert!(
            uv.iter().all(|value| (0.0..1.0).contains(value)),
            "outside the atlas at {uv:?}"
        );
        let [width, height] = self.size;
        let [x, y] = [
            (uv[0] * width as f64) as usize,
            (uv[1] * height as f64) as usize,
        ];
        let row = y * (width * self.channels + 1);
        assert_eq!(self.scanlines[row], 0);
        let start = row + 1 + x * self.channels;
        let mut pixel = [255; 4];
        pixel[..self.channels].copy_from_slice(&self.scanlines[start..start + self.channels]);
        pixel
    }
}

fn read_u32(bytes: &[u8]) -> usize {
    u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize
}

fn chunk<'a>(bytes: &'a [u8], tag: &[u8; 4]) -> (&'a [u8], &'a [u8]) {
    let length = read_u32(bytes);
    assert_eq!(&bytes[4..8], tag);
    (&bytes[8..8 + length], &bytes[12 + length..])
}
