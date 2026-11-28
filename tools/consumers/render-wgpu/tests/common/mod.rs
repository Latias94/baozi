use std::env;
use std::sync::OnceLock;

use baozi::Vec3;
use baozi::scene::{
    AuthoredTransform, Camera, CameraId, CameraProjection, LocalAxes, Node, NodeId, Scene,
};
use baozi_render_wgpu::{AdapterSelector, Backend, Renderer};

pub fn renderer() -> &'static Renderer {
    static RENDERER: OnceLock<Renderer> = OnceLock::new();
    RENDERER.get_or_init(|| {
        let explicit = env::var("BAOZI_GPU_BACKEND")
            .ok()
            .map(|name| name.parse::<Backend>().unwrap());
        let backends = match &explicit {
            Some(backend) => std::slice::from_ref(backend),
            None => Backend::native(),
        };
        let fallback = env::var("BAOZI_GPU_FALLBACK").is_ok_and(|value| value == "1");
        let selector = match (
            env::var("BAOZI_GPU_ADAPTER").ok(),
            env::var("BAOZI_GPU_VENDOR").ok(),
            env::var("BAOZI_GPU_DEVICE").ok(),
        ) {
            (Some(name), Some(vendor), Some(device)) => Some(AdapterSelector {
                name,
                vendor: vendor.parse().unwrap(),
                device: device.parse().unwrap(),
            }),
            (None, None, None) => None,
            _ => panic!(
                "set all three BAOZI_GPU_ADAPTER, BAOZI_GPU_VENDOR and BAOZI_GPU_DEVICE together"
            ),
        };
        let mut errors = Vec::new();
        for &backend in backends {
            match Renderer::new(backend, selector.as_ref(), fallback) {
                Ok(renderer) => return renderer,
                Err(error) => errors.push(error.to_string()),
            }
        }
        panic!(
            "GPU readback requires a native adapter: {}",
            errors.join("; ")
        );
    })
}

pub fn near<const N: usize>(actual: [f32; N], expected: [f32; N], tolerance: f32) {
    for (lane, (actual, expected)) in actual.into_iter().zip(expected).enumerate() {
        assert!(
            (actual - expected).abs() <= tolerance,
            "lane {lane}: {actual} != {expected} (tolerance {tolerance})"
        );
    }
}

pub fn camera(scene: &mut Scene, eye: [f32; 3], axes: LocalAxes, half_extent: f32) -> NodeId {
    let camera = CameraId(scene.cameras.len().try_into().unwrap());
    let node = NodeId(scene.nodes.len().try_into().unwrap());
    scene.cameras.push({
        let mut camera = Camera::new(CameraProjection::Orthographic {
            xmag: half_extent,
            ymag: half_extent,
            znear: 0.1,
            zfar: 50.0,
        });
        camera.local_axes = axes;
        camera
    });
    scene.nodes.push({
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: eye.into(),
            scale: Vec3::ONE,
            rotation: baozi::Quat::IDENTITY,
        };
        node.cameras = vec![camera];
        node
    });
    scene.roots.push(node);
    node
}
