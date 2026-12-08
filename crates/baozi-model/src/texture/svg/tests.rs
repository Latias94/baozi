use super::rasterize;
use crate::budget::{ModelBudget, ModelLedger};
use crate::csg::CsgControl;
use crate::error::ModelErrorKind;

fn pixels(svg: &str, width: u32, height: u32, background: Option<[f32; 4]>) -> Vec<[u8; 4]> {
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    rasterize(
        svg,
        width,
        height,
        background,
        &mut ledger,
        CsgControl::default(),
    )
    .unwrap()
    .data
}

#[test]
fn view_box_transform_and_path_winding_use_top_left_coordinates() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="6" viewBox="10 20 8 6">
        <g transform="translate(11,21) scale(2)" fill="red">
            <path d="m0 0 h3 v2 H0 z M1 0.5 v1 h1 v-1 z"/>
        </g>
    </svg>"#;
    let image = pixels(svg, 8, 6, None);
    let at = |x: usize, y: usize| image[y * 8 + x];
    assert_eq!(at(1, 1), [255, 0, 0, 255]);
    assert_eq!(at(6, 4), [255, 0, 0, 255]);
    assert_eq!(at(3, 2), [0; 4]);
    assert_eq!(at(1, 5), [0; 4]);
    assert_eq!(at(7, 1), [0; 4]);
}

#[test]
fn gradients_use_local_bounds_and_user_space_with_forward_references() {
    let svg = r##"<svg width="8" height="4">
        <g transform="translate(2 0)" style="fill:url(#linear)">
            <rect width="4" height="2"/>
        </g>
        <rect y="2" width="8" height="2" fill="url(#radial)"/>
        <defs>
            <linearGradient id="linear" gradientTransform="translate(.5) scale(.5 1)">
                <stop offset="0" stop-color="#f00"/>
                <stop offset="100%" style="stop-color:rgb(0,0,255)"/>
            </linearGradient>
            <radialGradient id="radial" gradientUnits="userSpaceOnUse" cx="4" cy="3" r="2">
                <stop stop-color="white"/>
                <stop offset="1" stop-color="black"/>
            </radialGradient>
        </defs>
    </svg>"##;
    let image = pixels(svg, 8, 4, None);
    assert_eq!(image[1], [0; 4]);
    assert_eq!(image[3], [255, 0, 0, 255]);
    assert!(image[4][0] > image[4][2]);
    assert!(image[5][0] < image[5][2]);
    assert_eq!(image[16], [0, 0, 0, 255]);
    assert!(image[19][0] > 150);
    assert_eq!(image[19], image[20]);
}

#[test]
fn coverage_and_group_opacity_composite_in_linear_light() {
    let svg = r#"<svg width="3" height="1">
        <g opacity=".5" fill="rgb(255 0 0)">
            <rect x=".5" width="1.5" height="1"/>
            <rect x="1" width="1" height="1"/>
        </g>
    </svg>"#;
    assert_eq!(
        pixels(svg, 3, 1, None),
        [[255, 0, 0, 64], [255, 0, 0, 128], [0; 4]]
    );
    assert_eq!(
        pixels(svg, 3, 1, Some([0.0, 0.0, 1.0, 1.0])),
        [[137, 0, 225, 255], [188, 0, 188, 255], [0, 0, 255, 255]]
    );
}

#[test]
fn curved_path_and_transformed_stroke_keep_coverage_inside_their_bounds() {
    let svg = r#"<svg width="12" height="12">
        <path d="M0 2 Q2 0 4 2 c0 2 -4 2 -4 0 z" transform="translate(2 1) scale(2)"
            fill="lime"/>
        <line x1="0" y1="0" x2="3" y2="0" transform="translate(9 2) rotate(90) scale(2 1)"
            stroke="blue" stroke-width="2"/>
    </svg>"#;
    let image = pixels(svg, 12, 12, None);
    let at = |x: usize, y: usize| image[y * 12 + x];
    assert_eq!(at(5, 5), [0, 255, 0, 255]);
    assert!((1..255).contains(&at(3, 3)[3]));
    assert_eq!(at(9, 6), [0, 0, 255, 255]);
    assert_eq!(at(9, 8), [0; 4]);
    assert_eq!(at(10, 5), [0; 4]);
}

#[test]
fn basic_shapes_hex_alpha_and_stroke_pieces_preserve_coverage() {
    let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
    <svg width="16" height="8">
        <!-- All lengths are in local user units. -->
        <circle cx="2" cy="2" r="2" fill="#0f08"/>
        <ellipse cx="7" cy="2" rx="2" ry="1" fill="rgb(100%,0%,0%)" fill-opacity="50%"/>
        <polygon points="10,0 14,0 14,4 10,4" fill="rgba(0 0 255 / 75%)"/>
        <polyline points="1,5 5,5 5,7" fill="none" stroke="orange" stroke-width="2"
            stroke-linecap="square" stroke-linejoin="miter"/>
        <path d="M8 6 h6 M11 4 v4" fill="none" stroke="#ff000080" stroke-width="2"/>
        <rect width="2" height="2" rx=".5" transform="matrix(1 0 0 1 14 5)" fill="teal"/>
    </svg>"##;
    let image = pixels(svg, 16, 8, None);
    let at = |x: usize, y: usize| image[y * 16 + x];
    assert_eq!(at(2, 2), [0, 255, 0, 136]);
    assert_eq!(at(6, 1), [255, 0, 0, 128]);
    assert_eq!(at(11, 1), [0, 0, 255, 191]);
    assert_eq!(at(0, 5), [255, 165, 0, 255]);
    assert_eq!(at(5, 4), [255, 165, 0, 255]);
    assert_eq!(at(11, 6), [255, 0, 0, 128]);
    assert_eq!(at(15, 6)[..3], [0, 128, 128]);
}

#[test]
fn view_box_aspect_ratio_and_even_odd_fill() {
    let svg = r#"<svg viewBox="0 0 4 2">
        <path fill-rule="evenodd" d="M0 0H4V2H0Z M1 0.5H3V1.5H1Z"/>
    </svg>"#;
    let image = pixels(svg, 8, 8, None);
    assert_eq!(image[0], [0; 4]);
    assert_eq!(image[2 * 8], [0, 0, 0, 255]);
    assert_eq!(image[3 * 8 + 2], [0; 4]);
    assert_eq!(image[7 * 8 + 7], [0; 4]);
    let stretched =
        r#"<svg viewBox="0 0 4 2" preserveAspectRatio="none"><rect width="4" height="2"/></svg>"#;
    assert!(
        pixels(stretched, 8, 8, None)
            .into_iter()
            .all(|p| p == [0, 0, 0, 255])
    );
}

#[test]
fn fully_offscreen_groups_do_not_multiply_raster_work() {
    let mut with_offscreen = String::from("<svg width='32' height='32'>");
    for _ in 0..128 {
        with_offscreen.push_str(
            "<g opacity='.5' transform='translate(100 20)'><rect width='10' height='10'/></g>",
        );
    }
    with_offscreen.push_str("<rect width='32' height='32' fill='lime'/></svg>");
    let visible_only =
        "<svg width='32' height='32'><rect width='32' height='32' fill='lime'/></svg>";
    let render = |text: &str| {
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let pixels = rasterize(text, 32, 32, None, &mut ledger, CsgControl::default()).unwrap();
        (pixels.data, ledger.usage().bake_compute_units)
    };
    assert_eq!(render(visible_only), render(&with_offscreen));
}

#[test]
fn malformed_documents_and_external_resources_are_invalid_recipes() {
    let cases = [
        (
            r#"<!DOCTYPE svg SYSTEM "file:///tmp/example"><svg/>"#,
            "DOCTYPE",
        ),
        (r#"<svg><rect fill="&color;"/></svg>"#, "entity"),
        (
            r#"<svg><image href="https://example.com/example.png"/></svg>"#,
            "image",
        ),
        (
            r#"<svg><rect fill="url(https://example.com/a)" style="fill:red"/></svg>"#,
            "URL",
        ),
        (
            r#"<svg><defs><linearGradient id="g" href="other.svg#g"/></defs></svg>"#,
            "href",
        ),
        (
            r#"<?xml-stylesheet href="other.css"?><svg/>"#,
            "processing instruction",
        ),
        ("<svg><g></svg>", "closing"),
        ("<svg><path d='M0 0 L 1,'/></svg>", "number"),
        ("<svg><rect width='10'", "truncated"),
        ("<svg><g id='x'/><rect id='x'/></svg>", "duplicate id"),
        ("<svg><!-- \u{0} --></svg>", "XML character"),
    ];
    for (svg, expected) in cases {
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let Err(error) = rasterize(svg, 4, 4, None, &mut ledger, CsgControl::default()) else {
            panic!("accepted {svg}");
        };
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains(expected), "{svg}: {error}");
        assert_eq!(ledger.usage().memory_bytes, 0);
        assert_eq!(ledger.usage().texture_bytes, 0);
    }
}

#[test]
fn depth_work_and_cancellation_fail_with_their_ledger_errors() {
    let control = CsgControl::default();
    let mut shallow = ModelLedger::new(&ModelBudget {
        max_depth: 2,
        ..ModelBudget::default()
    });
    let mut tight = ModelLedger::new(&ModelBudget {
        max_total_texture_bytes: 16_384,
        ..ModelBudget::default()
    });
    tight
        .charge_bake_work(tight.max_bake_compute_units() - 2_000)
        .unwrap();
    let mut small_scratch = ModelLedger::new(&ModelBudget {
        max_total_texture_bytes: 4_096,
        ..ModelBudget::default()
    });
    let cases = [
        ("<svg><g><g/></g></svg>", &mut shallow),
        ("<svg><rect width='32' height='32'/></svg>", &mut tight),
        (
            "<svg><rect width='32' height='32'/></svg>",
            &mut small_scratch,
        ),
    ];
    for (svg, ledger) in cases {
        let Err(error) = rasterize(svg, 32, 32, None, ledger, control) else {
            panic!("exceeded a budget with {svg}");
        };
        assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
        assert_eq!(ledger.usage().memory_bytes, 0);
        assert_eq!(ledger.usage().texture_bytes, 0);
    }

    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let rendered = rasterize(
        "<svg><rect width='32' height='32'/></svg>",
        32,
        32,
        None,
        &mut ledger,
        control,
    )
    .unwrap();
    assert_eq!(ledger.usage().memory_bytes, 4_096);
    assert_eq!(ledger.usage().texture_bytes, 4_096);
    assert!(ledger.usage().peak_texture_bytes > 4_096);
    rendered.discard(&mut ledger);
    assert_eq!(ledger.usage().memory_bytes, 0);
    assert_eq!(ledger.usage().texture_bytes, 0);

    let cancel = baozi_core::CancellationToken::new();
    cancel.cancel();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let Err(error) = rasterize(
        "<svg/>",
        1,
        1,
        None,
        &mut ledger,
        CsgControl {
            cancel: Some(&cancel),
            deadline: None,
        },
    ) else {
        panic!("rasterization ignored cancellation");
    };
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
}
