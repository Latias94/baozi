use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportMode, Importer, MemoryAssetIo};

#[test]
fn referenced_layers_use_their_effective_time_code_rate() {
    let origin = AssetPath::new("root.usda").unwrap();
    let referenced = AssetPath::new("child.usda").unwrap();
    let root = br#"#usda 1.0
(timeCodesPerSecond = 30)
def Xform "Root" (prepend references = @child.usda@) {}
"#;
    for (rate, compatible) in [
        ("", false),
        ("framesPerSecond = 24", false),
        ("framesPerSecond = 30", true),
        ("timeCodesPerSecond = 30\nframesPerSecond = 24", true),
    ] {
        let child =
            format!("#usda 1.0\n(defaultPrim = \"Child\"\n{rate})\ndef Xform \"Child\" {{}}\n");
        let mut io = MemoryAssetIo::new();
        io.insert(origin.clone(), root.as_slice());
        io.insert(referenced.clone(), child.into_bytes());
        let importer = |mode| Importer::default().with_format(UsdImporter).with_mode(mode);
        let strict = importer(ImportMode::Strict).read_asset(&io, &origin);
        assert_eq!(strict.is_ok(), compatible, "{rate:?}: {strict:?}");
        let lenient = importer(ImportMode::Lenient)
            .read_asset(&io, &origin)
            .unwrap();
        assert_eq!(lenient.diagnostics.len(), usize::from(!compatible));
        if !compatible {
            assert_eq!(lenient.diagnostics[0].code, "usd.reference_time");
        }
    }
}
