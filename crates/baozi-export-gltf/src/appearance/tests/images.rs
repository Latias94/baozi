use super::*;

#[test]
fn strict_gltf_accepts_jpeg_marker_orders_and_checks_scan_and_padding() {
    // A 1x1 grayscale JFIF generated with cjpeg -grayscale -optimize.
    let jpeg = STANDARD
        .decode(concat!(
            "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8U",
            "HRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA",
            "/8QAFAABAAAAAAAAAAAAAAAAAAAAAP/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AP//Z",
        ))
        .unwrap();
    let body = jpeg.strip_suffix(b"\xff\xd9").unwrap();
    let after_jfif = &body[20..];
    let soi = &body[..2];
    let tables_first = [soi, after_jfif].concat();
    let exif_first = [
        soi,
        b"\xff\xe1\x00\x16Exif\0\0II\x2a\0\x08\0\0\0\0\0\0\0\0\0",
        after_jfif,
    ]
    .concat();
    let comment_first = [soi, b"\xff\xfe\x00\x06note", after_jfif].concat();
    let stuffed_before_scan = [soi, b"\xff\x00\x00\x02", &body[2..]].concat();
    let restart_before_scan = [soi, b"\xff\xd0\x00\x02", &body[2..]].concat();
    let sos = body
        .windows(2)
        .position(|marker| marker == b"\xff\xda")
        .unwrap();
    let scan_header = &body[..body.len() - 1]; // This fixture has one scan data byte.
    let mut wrong_sos_length = body.to_vec();
    wrong_sos_length[sos + 3] -= 1;
    let marker_fill_only = [scan_header, b"\xff"].concat();
    let cases: &[(&str, &[u8], &[u8], bool)] = &[
        ("no padding", body, b"", true),
        ("tables first", &tables_first, b"", true),
        ("Exif first", &exif_first, b"", true),
        ("comment first", &comment_first, b"", true),
        ("stuffed byte before scan", &stuffed_before_scan, b"", false),
        (
            "restart marker before scan",
            &restart_before_scan,
            b"",
            false,
        ),
        ("one zero", body, b"\0", true),
        ("two zeros", body, b"\0\0", true),
        ("three zeros", body, b"\0\0\0", true),
        ("four zeros", body, b"\0\0\0\0", false),
        ("nonzero tail", body, b"\0\x01\0", false),
        ("missing SOS", &body[..sos], b"", false),
        (
            "truncated SOS",
            &scan_header[..scan_header.len() - 1],
            b"",
            false,
        ),
        ("wrong SOS length", &wrong_sos_length, b"", false),
        ("empty scan", scan_header, b"", false),
        ("only marker fill after SOS", &marker_fill_only, b"", false),
    ];

    let mut scene = texture_scene();
    let exporter = exporter().with_mode(ExportMode::Strict);
    for &(case, body, tail, accepted) in cases {
        let input = [body, b"\xff\xd9", tail].concat();
        scene.images[0].data = ImageData::Encoded {
            bytes: input.as_slice().into(),
            media_type: Some("image/jpeg".into()),
            uri: None,
        };
        let result = exporter.export_to_bytes("appearance.gltf", &scene);
        if accepted {
            let (bytes, report) = result.unwrap_or_else(|error| panic!("{case}: {error}"));
            let doc: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(report.diagnostics.is_empty(), "{case}");
            assert_eq!(doc["images"][0]["mimeType"], "image/jpeg", "{case}");
            assert_eq!(doc["images"][0]["bufferView"], 0, "{case}");
            assert_eq!(doc["bufferViews"][0]["byteOffset"], 0, "{case}");
            assert_eq!(doc["bufferViews"][0]["byteLength"], input.len(), "{case}");
            let uri = doc["buffers"][0]["uri"].as_str().unwrap();
            let exported = STANDARD.decode(uri.split_once(',').unwrap().1).unwrap();
            assert_eq!(exported, input, "{case}");
        } else {
            let error = result.expect_err(case);
            assert!(
                matches!(
                    error.kind(),
                    ExportErrorKind::UnsupportedFeature {
                        code: "gltf.image",
                        ..
                    }
                ),
                "{case}: {error}"
            );
        }
    }
}

#[test]
fn strict_gltf_accepts_up_to_three_png_alignment_bytes() {
    let mut scene = texture_scene();
    let mut png = STANDARD.decode(PNG).unwrap();
    let exporter = exporter().with_mode(ExportMode::Strict);

    for padding in 0..=4 {
        scene.images[0].data = ImageData::Encoded {
            bytes: png.as_slice().into(),
            media_type: Some("image/png".into()),
            uri: None,
        };
        let result = exporter.export_to_bytes("appearance.gltf", &scene);
        if padding == 4 {
            assert!(matches!(
                result.unwrap_err().kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "gltf.image",
                    ..
                }
            ));
        } else {
            let (bytes, report) = result.unwrap();
            assert!(report.diagnostics.is_empty());
            let doc: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(doc["images"][0]["mimeType"], "image/png");
            assert_eq!(doc["bufferViews"][0]["byteLength"], png.len());
            let uri = doc["buffers"][0]["uri"].as_str().unwrap();
            assert_eq!(
                STANDARD.decode(uri.split_once(',').unwrap().1).unwrap(),
                png
            );
        }
        png.push(0);
    }
}
