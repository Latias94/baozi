use baozi_core::ortho_camera::{OrthoBasis, OrthoCamera, OrthoRecenter, OrthoView, OrthoViewport};
use baozi_core::{Axis, SceneSpace, Vec3};

#[test]
fn resolves_canonical_partial_and_negative_scene_bases() {
    for (space, up, front, right, handedness, flip_winding) in [
        (
            SceneSpace::GLTF,
            Axis::PosY,
            Axis::PosZ,
            Vec3::new(1.0, 0.0, 0.0),
            1.0,
            false,
        ),
        (
            SceneSpace::BLENDER,
            Axis::PosZ,
            Axis::NegY,
            Vec3::new(1.0, 0.0, 0.0),
            1.0,
            false,
        ),
        (
            SceneSpace::UNITY,
            Axis::PosY,
            Axis::PosZ,
            Vec3::new(-1.0, 0.0, 0.0),
            -1.0,
            false,
        ),
        (
            SceneSpace {
                up_axis: Some(Axis::NegZ),
                front_axis: Some(Axis::NegY),
                ..SceneSpace::UNKNOWN
            },
            Axis::NegZ,
            Axis::NegY,
            Vec3::new(-1.0, 0.0, 0.0),
            1.0,
            false,
        ),
        (
            SceneSpace {
                front_axis: Some(Axis::PosX),
                ..SceneSpace::UNKNOWN
            },
            Axis::PosY,
            Axis::PosX,
            Vec3::new(0.0, 0.0, -1.0),
            1.0,
            false,
        ),
    ] {
        let basis = OrthoBasis::new(space).unwrap();
        assert_eq!(OrthoBasis::resolve_axes(space), (up, front));
        assert_eq!(basis.up_axis(), up);
        assert_eq!(basis.up(), up.as_vec3());
        assert_eq!(basis.front(), front.as_vec3());
        assert_eq!(basis.right(), right);
        assert_eq!(basis.handedness_sign(), handedness);
        assert_eq!(basis.flip_winding(), flip_winding);
    }

    assert!(
        OrthoBasis::new(SceneSpace {
            up_axis: Some(Axis::PosY),
            front_axis: Some(Axis::NegY),
            ..SceneSpace::UNKNOWN
        })
        .is_err()
    );
}

#[test]
fn recenters_off_origin_and_zero_span_bounds_in_wide_coordinates() {
    let bounds =
        OrthoRecenter::from_bounds([1_000_000_000.0, -7.0, 2.0], [1_000_000_004.0, 3.0, 2.0]);
    assert_eq!(bounds.center(), [1_000_000_002.0, -2.0, 2.0]);
    assert_eq!(bounds.radius(), 5.0);
    assert_eq!(bounds.min(), Vec3::new(-0.4, -1.0, 0.0));
    assert_eq!(bounds.max(), Vec3::new(0.4, 1.0, 0.0));
    assert_eq!(
        bounds.position_f64([1_000_000_004.0, 3.0, 2.0]),
        [0.4, 1.0, 0.0]
    );
    assert_eq!(bounds.position([1_000_000_004.0, 3.0, 2.0]), bounds.max());

    let point = OrthoRecenter::from_bounds([3.0; 3], [3.0; 3]);
    assert_eq!(point.radius(), 1.0);
    assert_eq!(point.position_f64([3.0; 3]), [0.0; 3]);
}

#[test]
fn frames_all_cardinal_views_in_odd_viewports_and_reports_depth_ranges() {
    let bounds = OrthoRecenter::from_bounds([-2.0, -1.0, -4.0], [6.0, 3.0, 2.0]);
    let viewport = OrthoViewport::new(3, 5, 81, 57);
    assert_eq!(
        (
            viewport.x(),
            viewport.y(),
            viewport.width(),
            viewport.height(),
            viewport.right(),
            viewport.bottom(),
        ),
        (3, 5, 81, 57, 84, 62)
    );
    let basis = OrthoBasis::new(SceneSpace::GLTF).unwrap();
    use Axis::{NegX, NegY, NegZ, PosX, PosY, PosZ};
    for (view, toward, up, right, depth_extent, size) in [
        (OrthoView::Front, PosZ, PosY, PosX, 0.75, [2.0, 1.0]),
        (OrthoView::Back, NegZ, PosY, NegX, 0.75, [2.0, 1.0]),
        (OrthoView::Left, NegX, PosY, PosZ, 1.0, [1.5, 1.0]),
        (OrthoView::Right, PosX, PosY, NegZ, 1.0, [1.5, 1.0]),
        (OrthoView::Top, PosY, NegZ, PosX, 0.5, [2.0, 1.5]),
        (OrthoView::Bottom, NegY, PosZ, PosX, 0.5, [2.0, 1.5]),
    ] {
        let toward = toward.as_vec3();
        let up = up.as_vec3();
        let right = right.as_vec3();
        assert_eq!(OrthoCamera::view_axes(view, &basis), (toward, up));
        let camera = OrthoCamera::for_view(view, viewport, &basis, &bounds);
        assert_eq!(camera.viewport(), viewport);
        assert_eq!(camera.toward(), toward);
        assert_eq!(camera.right(), right);
        assert_eq!(camera.up(), up);
        assert_eq!(camera.depth_range(&bounds), [-depth_extent, depth_extent]);
        let scale = 0.88 * (81.0_f64 / size[0]).min(57.0 / size[1]);
        let [x, y] = [43.5, 33.5];
        assert_eq!(camera.origin(), [x, y]);
        assert_eq!(camera.scale(), scale);
        let [half_width, half_height] = size.map(|size| scale * size / 2.0);
        assert_eq!(
            camera.ruler_ranges(),
            [
                [x - half_width, x + half_width],
                [y + half_height, y - half_height]
            ]
        );
        let point = Vec3::new(1.0, 0.5, -1.0);
        let projected = camera.project(point);
        assert_eq!(projected.x(), x + scale * f64::from(right.dot(point)));
        assert_eq!(projected.y(), y - scale * f64::from(up.dot(point)));
        assert_eq!(projected.depth(), -f64::from(toward.dot(point)));
        assert_eq!(
            projected,
            camera.project_f64(point.to_array().map(f64::from))
        );
    }

    let plane = OrthoRecenter::from_bounds([-1.0, 2.0, 5.0], [1.0, 4.0, 5.0]);
    let camera = OrthoCamera::for_view(OrthoView::Front, viewport, &basis, &plane);
    assert_eq!(camera.depth_range(&plane), [0.0, 0.0]);

    let point = OrthoRecenter::from_bounds([3.0; 3], [3.0; 3]);
    let camera = OrthoCamera::for_view(OrthoView::Front, viewport, &basis, &point);
    assert_eq!(camera.scale(), 0.88 * 57.0 / 2.0);
}
