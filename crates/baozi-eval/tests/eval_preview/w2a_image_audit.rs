use baozi_core::{Image, ImageData, PixelFormat, Scene};
use baozi_eval::audit::{
    AuditConfig, AuditFinding, AuditReport, AuditSeverity, AuditSubject, AuditTarget,
    ImageAuditInput, audit_scene,
};

const MIB: usize = 1024 * 1024;
const GPU_BYTES_1024: usize = 4 * MIB;
const SINGLE_ENCODED: &str = "image.single_byte_budget";
const TOTAL_ENCODED: &str = "image.total_byte_budget";
const SINGLE_GPU: &str = "image.single_gpu_byte_budget";
const TOTAL_GPU: &str = "image.total_gpu_byte_budget";

const PNG_1024: &[u8] = b"\x89PNG\x0d\x0a\x1a\x0a\x00\x00\x00\x0dIHDR\x00\x00\x04\x00\x00\x00\x04\x00\
    \x01\x00\x00\x00\x00Wf\x16.\x00\x00\x00\x96IDATx\xda\xed\xc1\x01\x01\x00\
    \x00\x00\x82 \xff\xafnH@\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xef\x06\x04\x1e\x00\x01\x0d\
    \xde8d\x00\x00\x00\x00IEND\xaeB`\x82";

fn encoded(bytes: &[u8]) -> Image {
    Image::new(ImageData::Encoded {
        bytes: bytes.into(),
        media_type: None,
        uri: None,
    })
}

fn finding<'a>(report: &'a AuditReport, code: &str) -> Option<&'a AuditFinding> {
    let mut findings = report
        .findings
        .iter()
        .filter(|finding| finding.code == code);
    let finding = findings.next();
    assert!(findings.next().is_none(), "duplicate finding {code}");
    finding
}

fn assert_no_image_warnings(report: &AuditReport) {
    let warning = report.findings.iter().find(|finding| {
        finding.code.starts_with("image.") && finding.severity == AuditSeverity::Warning
    });
    assert!(warning.is_none(), "{warning:?}");
}

#[test]
fn compressed_png_at_four_mib_passes_and_ihdr_drives_the_gpu_check() {
    let mut scene = Scene::new();
    scene.add_image(encoded(PNG_1024));

    let config = AuditConfig::default();
    let report = audit_scene(&scene, &config, None, None).unwrap();
    let image = &report.images[0];
    assert_eq!((image.width, image.height), (Some(1024), Some(1024)));
    assert_eq!(image.is_power_of_two, Some(true));
    assert_eq!(image.encoded_bytes, PNG_1024.len());
    assert_eq!(report.metrics.total_image_bytes, PNG_1024.len());
    assert_no_image_warnings(&report);

    let config = config.with_max_single_image_gpu_bytes(GPU_BYTES_1024 - 1);
    let report = audit_scene(&scene, &config, None, None).unwrap();
    let gpu = finding(&report, SINGLE_GPU).unwrap();
    assert_eq!(gpu.severity, AuditSeverity::Warning);
    assert_eq!(gpu.subject, Some(AuditSubject::Image(0)));
    assert_eq!(gpu.metric, Some(GPU_BYTES_1024 as f64));
    assert!(finding(&report, SINGLE_ENCODED).is_none());

    let config = AuditConfig::default().with_max_single_image_bytes(PNG_1024.len() - 1);
    let report = audit_scene(&scene, &config, None, None).unwrap();
    assert!(finding(&report, SINGLE_ENCODED).is_some());
    assert!(finding(&report, SINGLE_GPU).is_none());
}

#[test]
fn per_image_encoded_and_gpu_budgets_can_be_set_independently() {
    let mut scene = Scene::new();
    scene.add_image(encoded(PNG_1024));
    let inputs = [ImageAuditInput::new(24).with_dimensions(2048, 1024)];
    let config = AuditConfig::default().with_max_single_image_bytes(25);
    let report = audit_scene(&scene, &config, Some(&inputs), None).unwrap();
    assert!(finding(&report, SINGLE_ENCODED).is_none());
    assert_eq!(
        finding(&report, SINGLE_GPU).unwrap().metric,
        Some(8_388_608.0)
    );
    assert_eq!(report.images[0].width, Some(2048));
    assert_eq!(report.metrics.total_image_bytes, 24);

    let config = config
        .with_max_single_image_bytes(23)
        .with_max_single_image_gpu_bytes(8 * MIB);
    let report = audit_scene(&scene, &config, Some(&inputs), None).unwrap();
    assert_eq!(finding(&report, SINGLE_ENCODED).unwrap().metric, Some(24.0));
    assert!(finding(&report, SINGLE_GPU).is_none());

    let config = config.with_max_single_image_gpu_bytes(None);
    let report = audit_scene(&scene, &config, Some(&inputs), None).unwrap();
    assert!(finding(&report, SINGLE_ENCODED).is_some());
    assert!(finding(&report, SINGLE_GPU).is_some());
}

#[test]
fn legacy_raises_can_be_overridden_by_explicit_gpu_limits() {
    let mut scene = Scene::new();
    scene.add_image(encoded(PNG_1024));
    let inputs = [ImageAuditInput::new(1).with_dimensions(4096, 2048)];
    let config = AuditConfig::for_target(AuditTarget::Web)
        .with_max_texture_dimension(4096)
        .with_max_single_image_bytes(32 * MIB)
        .with_max_total_image_bytes(32 * MIB);
    let report = audit_scene(&scene, &config, Some(&inputs), None).unwrap();
    assert_no_image_warnings(&report);

    let config = config
        .with_max_single_image_gpu_bytes(GPU_BYTES_1024)
        .with_max_total_image_gpu_bytes(16 * MIB);
    let report = audit_scene(&scene, &config, Some(&inputs), None).unwrap();
    assert!(finding(&report, SINGLE_GPU).is_some());
    assert!(finding(&report, TOTAL_GPU).is_some());
    assert!(finding(&report, SINGLE_ENCODED).is_none());
    assert!(finding(&report, TOTAL_ENCODED).is_none());
}

#[test]
fn incomplete_dimensions_and_ktx2_do_not_contribute_to_the_gpu_budget() {
    let mut scene = Scene::new();
    scene.add_image(encoded(b"\xabKTX 20\xbb\r\n\x1a\n"));
    scene.add_image(encoded(b"unknown dimensions"));
    scene.add_image(encoded(b"zero dimensions"));
    scene.add_image(encoded(&PNG_1024[..24]));
    let mut incomplete = ImageAuditInput::new(5);
    incomplete.width = Some(2048);
    let inputs = [
        ImageAuditInput::new(12).with_dimensions(2048, 2048),
        incomplete,
        ImageAuditInput::new(7).with_dimensions(2048, 0),
    ];
    let config = AuditConfig::default()
        .with_max_single_image_gpu_bytes(0)
        .with_max_total_image_gpu_bytes(0);
    let report = audit_scene(&scene, &config, Some(&inputs), None).unwrap();
    assert!(report.images[0].is_ktx2);
    assert_eq!(report.images[1].height, None);
    assert_eq!(
        (report.images[3].width, report.images[3].height),
        (None, None)
    );
    assert_eq!(report.metrics.total_image_bytes, 48);
    assert!(finding(&report, SINGLE_GPU).is_none());
    assert!(finding(&report, TOTAL_GPU).is_none());
}

#[test]
fn aggregate_gpu_limits_are_inclusive_and_target_specific() {
    for (target, limit) in [(AuditTarget::Web, 16 * MIB), (AuditTarget::None, 64 * MIB)] {
        let mut scene = Scene::new();
        let png_count = limit / GPU_BYTES_1024;
        for _ in 0..png_count {
            scene.add_image(encoded(PNG_1024));
        }
        let config = AuditConfig::for_target(target);
        let report = audit_scene(&scene, &config, None, None).unwrap();
        assert_no_image_warnings(&report);

        scene.add_image(Image::new(ImageData::Pixels {
            width: 1,
            height: 1,
            format: PixelFormat::R8,
            bytes: [0].into(),
        }));
        let report = audit_scene(&scene, &config, None, None).unwrap();
        let gpu = finding(&report, TOTAL_GPU).unwrap();
        assert_eq!(gpu.severity, AuditSeverity::Warning);
        assert_eq!(gpu.metric, Some((limit + 4) as f64));
        assert_eq!(gpu.subject, None);
        assert!(finding(&report, SINGLE_GPU).is_none());
        assert!(finding(&report, TOTAL_ENCODED).is_none());
        let encoded_bytes = png_count * PNG_1024.len() + 1;
        assert_eq!(report.metrics.total_image_bytes, encoded_bytes);

        let config = config
            .with_max_total_image_gpu_bytes(limit + 4)
            .with_max_total_image_bytes(encoded_bytes - 1);
        let report = audit_scene(&scene, &config, None, None).unwrap();
        assert!(finding(&report, TOTAL_GPU).is_none());
        assert_eq!(
            finding(&report, TOTAL_ENCODED).unwrap().metric,
            Some(encoded_bytes as f64)
        );
    }
}

#[test]
fn large_image_and_combined_byte_counts_are_compared_without_overflow() {
    let mut scene = Scene::new();
    scene.add_image(encoded(PNG_1024));
    scene.add_image(encoded(PNG_1024));
    let inputs = [
        ImageAuditInput::new(usize::MAX).with_dimensions(u32::MAX, u32::MAX),
        ImageAuditInput::new(1).with_dimensions(1, 1),
    ];
    let config = AuditConfig::default()
        .with_max_single_image_bytes(usize::MAX)
        .with_max_total_image_bytes(usize::MAX);
    let report = audit_scene(&scene, &config, Some(&inputs), None).unwrap();
    assert_eq!(report.metrics.total_image_bytes, usize::MAX);
    assert!(finding(&report, SINGLE_ENCODED).is_none());
    assert!(finding(&report, TOTAL_ENCODED).is_some());
    let gpu_bytes = u128::from(u32::MAX).pow(2) * 4;
    for (code, bytes) in [(SINGLE_GPU, gpu_bytes), (TOTAL_GPU, gpu_bytes + 4)] {
        let gpu = finding(&report, code).unwrap();
        assert!(gpu.message.contains(&bytes.to_string()), "{gpu:?}");
    }
}
