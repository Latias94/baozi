use std::io::{self, Write};
use std::num::NonZeroU64;

use baozi_core::Scene;
use baozi_export::{CancellationToken, ExportErrorKind, ExportOptions};
use baozi_import::{AssetHandle, AssetIo, AssetPath, ImportLimits, ZipAssetIo};
use rawzip::{CompressionMethod, ZipArchive, extra_fields::ExtraFieldId};

use crate::tests::{probe, with_context};

fn package<const N: usize>(root: &[u8], files: [(&'static str, &'static [u8]); N]) -> Vec<u8> {
    let root = root.to_vec();
    probe(move |ctx, writer| super::write(&root, &files, ctx, writer))
        .export_to_bytes("fixture.usdz", &Scene::default())
        .unwrap()
        .0
}

#[test]
fn stores_exact_payloads_in_aligned_descriptor_free_local_records() {
    let root = b"PXR-USDC test payload with embedded PK\x07\x08";
    let files: [(&str, &[u8]); 3] = [
        ("textures/paint.png", b"paint"),
        ("textures/z.png", b""),
        ("textures/蓝.png", b"blue"),
    ];
    let bytes = package(root, files);
    let validated =
        ZipAssetIo::from_bytes(bytes.as_slice().into(), &ImportLimits::default()).unwrap();
    let first = validated
        .aligned_stored_root(NonZeroU64::new(64).unwrap())
        .unwrap();
    assert_eq!(first.as_str(), "scene.usdc");

    let zip = ZipArchive::from_slice(&bytes).unwrap();
    let mut entries = zip.entries();
    let mut next_header = 0;
    for (name, payload) in std::iter::once(("scene.usdc", root.as_slice())).chain(files) {
        let record = entries.next_entry().unwrap().unwrap();
        let entry = zip.get_entry(record.wayfinder()).unwrap();
        let local = entry.local_header();
        let (start, end) = entry.compressed_data_range();
        assert_eq!(record.file_path().as_ref(), name.as_bytes());
        assert_eq!(record.local_header_offset(), next_header);
        assert_eq!(record.compression_method(), CompressionMethod::STORE);
        assert!(!record.flags().is_encrypted());
        assert!(!record.flags().has_data_descriptor());
        assert_eq!(local.flags(), record.flags());
        assert_eq!(local.compressed_size_hint(), payload.len() as u64);
        assert_eq!(local.uncompressed_size_hint(), payload.len() as u64);
        assert_eq!(start % 64, 0);
        assert!(record.extra_fields().next().is_none());
        for (id, padding) in local.extra_fields() {
            assert_eq!(id, ExtraFieldId::new(0x1986));
            assert!(padding.iter().all(|&byte| byte == 0));
        }
        let AssetHandle::Bytes(actual) = validated.open(&AssetPath::new(name).unwrap()).unwrap()
        else {
            panic!("expected a stored ZIP member");
        };
        assert_eq!(actual.as_ref(), payload);
        next_header = end;
    }
    assert!(entries.next_entry().unwrap().is_none());
    assert_eq!(next_header, zip.directory_offset());
}

#[test]
fn aligns_every_remainder_including_when_no_extra_field_is_needed() {
    for length in 1..=64 {
        let files: [(&str, &[u8]); 1] = [("textures/paint.png", b"data")];
        let bytes = package(&[0; 64][..length], files);
        let zip = ZipArchive::from_slice(&bytes).unwrap();
        let record = zip.entries().nth(1).unwrap().unwrap();
        let entry = zip.get_entry(record.wayfinder()).unwrap();
        let (start, _) = entry.compressed_data_range();
        let expected_min = record.local_header_offset() + 30 + files[0].0.len() as u64;
        let needed = (64 - expected_min % 64) % 64;
        let expected = expected_min + needed + if (1..4).contains(&needed) { 64 } else { 0 };
        assert_eq!(start, expected, "root length {length}");
        assert_eq!(
            entry.local_header().extra_fields().count(),
            usize::from(needed != 0)
        );
    }
}

#[test]
fn sorts_sidecars_independently_of_the_supplied_order() {
    let mut files: [(&str, &[u8]); 2] = [("z.png", b"last"), ("a.png", b"first")];
    let first = package(b"root", files);
    files.reverse();
    assert!(
        first == package(b"root", files),
        "member order changed the archive"
    );
    let zip = ZipArchive::from_slice(&first).unwrap();
    let paths: Vec<_> = zip
        .entries()
        .map(|record| record.unwrap().file_path().as_ref().to_vec())
        .collect();
    assert_eq!(paths, [b"scene.usdc".as_slice(), b"a.png", b"z.png"]);
}

#[test]
fn rejects_invalid_and_reserved_paths_before_writing() {
    with_context(&ExportOptions::new(), |ctx| {
        for name in [
            "",
            "/paint.png",
            "\\paint.png",
            "textures\\paint.png",
            "textures//paint.png",
            "./paint.png",
            "textures/../paint.png",
            "textures/./paint.png",
            "textures/",
            "C:paint.png",
            "paint\0.png",
            "paint\n.png",
            "package.usdz[paint.png]",
            "scene.usdc",
            "SCENE.USDC",
            "scene.usdc/paint.png",
        ] {
            let mut output = Vec::new();
            let error = super::write(b"root", &[(name, b"image")], ctx, &mut output).unwrap_err();
            assert!(
                matches!(error.kind(), ExportErrorKind::InvalidData(_)),
                "{name:?}: {error}"
            );
            assert!(output.is_empty(), "{name:?}");
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn rejects_duplicates_and_file_directory_collisions_before_writing() {
    with_context(&ExportOptions::new(), |ctx| {
        for name in ["textures/a.png", "textures/a.png/nested.png"] {
            let mut output = Vec::new();
            let files: [(&str, &[u8]); 3] = [
                ("textures/a.png", b"one"),
                ("textures/a.png-other.png", b"other"),
                (name, b"two"),
            ];
            let error = super::write(b"root", &files, ctx, &mut output).unwrap_err();
            assert!(
                matches!(error.kind(), ExportErrorKind::InvalidData(_)),
                "{error}"
            );
            assert!(output.is_empty());
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn rejects_overlong_names_and_the_zip64_entry_count_before_writing() {
    with_context(&ExportOptions::new(), |ctx| {
        let name = "界".repeat(usize::from(u16::MAX) / 3 + 1);
        let mut output = Vec::new();
        let error = super::write(b"root", &[(&name, b"payload")], ctx, &mut output).unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
        assert!(output.is_empty());

        let count = usize::from(u16::MAX) - 1;
        let files = vec![("paint.png", b"".as_slice()); count];
        let error = super::write(b"root", &files, ctx, &mut output).unwrap_err();
        assert!(error.to_string().contains("member count"), "{error}");
        assert!(output.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn checks_zip32_member_and_aggregate_sizes_without_allocating_payloads() {
    let mut layout = super::Layout::default();
    let limit = u64::from(u32::MAX);
    assert!(layout.place(10, limit).is_err());
    assert!(layout.place(10, u64::MAX).is_err());

    let overhead = 64 + 46 + 10 + 22;
    assert!(layout.place(10, limit - overhead + 1).is_err());
    assert!(layout.place(10, limit - overhead).is_ok());
    assert!(layout.place(5, 0).is_err());
}

struct ShortWriter(Vec<u8>);

impl Write for ShortWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = bytes.len().min(3);
        self.0.extend_from_slice(&bytes[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn supports_non_seekable_short_writes() {
    let files: [(&str, &[u8]); 1] = [("paint.png", b"image")];
    let expected = package(b"root", files);
    with_context(&ExportOptions::new(), move |ctx| {
        let mut writer = ShortWriter(Vec::new());
        super::write(b"root", &files, ctx, &mut writer)?;
        assert_eq!(writer.0, expected);
        Ok(())
    })
    .unwrap();
}

struct CancellingWriter<'a> {
    token: &'a CancellationToken,
    written: usize,
}

impl Write for CancellingWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.written += bytes.len();
        if self.written > 64 {
            self.token.cancel();
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn reports_cancellation_before_output_and_stops_during_a_large_payload() {
    let token = CancellationToken::new();
    let options = ExportOptions::default().with_cancellation(token.clone());
    let error = with_context(&options, move |ctx| {
        let mut writer = CancellingWriter {
            token: &token,
            written: 0,
        };
        let root = vec![7; 256 * 1024];
        let error = super::write(&root, &[], ctx, &mut writer).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::Cancelled),
            "{error}"
        );
        assert!(
            (65..root.len()).contains(&writer.written),
            "{}",
            writer.written
        );

        writer.written = 0;
        let error = super::write(&root, &[], ctx, &mut writer).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::Cancelled),
            "{error}"
        );
        assert_eq!(writer.written, 0);
        Err(error)
    })
    .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
}
