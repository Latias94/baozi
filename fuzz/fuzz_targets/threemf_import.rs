#![no_main]

use std::io::Write;

use baozi_fuzz::support::{check_modes, read_3mf};
use libfuzzer_sys::fuzz_target;
use rawzip::ZipArchiveWriter;

const RELATIONSHIPS: &[u8] = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;
const CONTENT_TYPES: &[u8] = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;

fuzz_target!(|data: &[u8]| {
    if data.starts_with(b"PK") {
        check_modes(data, read_3mf);
    } else if data.len() <= 8_192 {
        check_modes(&package_xml(data), read_3mf);
    }
});

fn package_xml(xml: &[u8]) -> Vec<u8> {
    let mut archive = ZipArchiveWriter::new(Vec::new());
    for (path, bytes) in [
        ("_rels/.rels", RELATIONSHIPS),
        ("3D/3dmodel.model", xml),
        ("[Content_Types].xml", CONTENT_TYPES),
    ] {
        let (mut entry, config) = archive.new_file(path).start().unwrap();
        let mut data = config.wrap(&mut entry);
        data.write_all(bytes).unwrap();
        let descriptor = data.finish().unwrap().1;
        entry.finish(descriptor).unwrap();
    }
    archive.finish().unwrap()
}
