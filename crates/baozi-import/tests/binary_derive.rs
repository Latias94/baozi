#![cfg(feature = "binary-derive")]

use baozi_import::util::{BinaryRead, binary::BinaryReader};
use baozi_import::{CancellationToken, ImportErrorKind, SharedByteBudget};

#[derive(Debug, PartialEq, BinaryRead)]
struct Point {
    coordinates: [i16; 2],
}

#[derive(Debug, PartialEq, BinaryRead)]
#[baozi(crate = baozi_import, magic = b"AR", endian = "be")]
struct Archive {
    #[baozi(assert = version == 0x1234)]
    version: u16,
    #[baozi(skip = 1)]
    padding: (),
    #[baozi(endian = "le")]
    subtype: u16,
    #[baozi(fixed_str = 4, encoding = "gbk")]
    name: String,
    #[baozi(fixed_str = 2, encoding = "shift_jis")]
    region: String,
    #[baozi(fixed_str = 2)]
    tag: String,
    limit: u8,
    count: i8,
    #[baozi(count = count, max = usize::from(limit) + 1)]
    points: Vec<Point>,
    #[baozi(assert = footer == version)]
    footer: u16,
}

const ARCHIVE: &[u8] =
    b"AR\x12\x34\xff\x78\x56\xd7\xf9\0x\x82\xa0Q\0\x01\x02\0\x10\xff\xfe\0\x20\0\x30\x12\x34";

#[test]
fn mixed_endian_records_are_decoded_in_order_and_restore_the_callers_endian() {
    let mut reader = BinaryReader::new(ARCHIVE);
    assert_eq!(
        Archive::read_from(&mut reader).unwrap(),
        Archive {
            version: 0x1234,
            padding: (),
            subtype: 0x5678,
            name: "座".into(),
            region: "あ".into(),
            tag: "Q".into(),
            limit: 1,
            count: 2,
            points: vec![
                Point {
                    coordinates: [16, -2],
                },
                Point {
                    coordinates: [32, 48],
                },
            ],
            footer: 0x1234,
        }
    );
    assert!(reader.is_empty());
    let mut reader = BinaryReader::new(b"AR\0\0\x12\x34");
    let error = Archive::read_from(&mut reader).unwrap_err();
    assert_eq!(error.location().unwrap().byte_span, Some(2..4));
    assert_eq!(u16::read_from(&mut reader).unwrap(), 0x3412);
}

#[test]
fn reports_absolute_spans_for_magic_truncation_and_malformed_fixed_text() {
    let mut reader = BinaryReader::new(b"_NO");
    reader.skip(1).unwrap();
    let mut nested = reader.sub_reader(2).unwrap();
    let error = Archive::read_from(&mut nested).unwrap_err();
    assert_eq!(error.location().unwrap().byte_span, Some(1..3));

    let mut bad = ARCHIVE.to_vec();
    bad[7..11].copy_from_slice(b"\x81\0..");
    let error = Archive::read_from(&mut BinaryReader::new(&bad)).unwrap_err();
    assert_eq!(error.location().unwrap().byte_span, Some(7..11));

    let error = Archive::read_from(&mut BinaryReader::new(&ARCHIVE[..8])).unwrap_err();
    assert_eq!(error.location().unwrap().byte_span, Some(7..11));
}

#[derive(Debug, BinaryRead)]
struct Records {
    count: i8,
    #[baozi(count = count, max = 2)]
    rows: Vec<[u32; 2]>,
}

#[test]
fn arrays_enforce_count_and_shared_budget_before_reading() {
    let mut reader = BinaryReader::new(&[3]);
    let error = Records::read_from(&mut reader).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            actual: 3,
            maximum: 2,
            ..
        }
    ));
    let error = Records::read_from(&mut BinaryReader::new(&[255])).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));

    let budget = SharedByteBudget::new(15);
    let cancel = CancellationToken::new();
    let bytes = [2, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0];
    let mut reader = BinaryReader::new(&bytes).with_budget(budget.clone(), cancel.clone());
    let error = Records::read_from(&mut reader).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            actual: 16,
            maximum: 15,
            ..
        }
    ));
    assert_eq!(reader.position(), 1);
    assert_eq!(budget.used(), 0);

    let budget = SharedByteBudget::new(16);
    let mut reader = BinaryReader::new(&bytes[..9]).with_budget(budget.clone(), cancel.clone());
    assert!(Records::read_from(&mut reader).is_err());
    assert_eq!(reader.position(), 1);
    assert_eq!(budget.used(), 0);

    let mut reader = BinaryReader::new(&bytes).with_budget(budget.clone(), cancel);
    let records = Records::read_from(&mut reader).unwrap();
    assert_eq!(records.count, 2);
    assert_eq!(records.rows, [[1, 2], [3, 4]]);
    assert_eq!(budget.used(), 16);
}

#[test]
fn managed_readers_share_the_parent_controls_and_observe_cancellation() {
    let budget = SharedByteBudget::new(1);
    let cancel = CancellationToken::new();
    let mut reader = BinaryReader::new(ARCHIVE).with_budget(budget.clone(), cancel.clone());
    let mut nested = reader.sub_reader(ARCHIVE.len()).unwrap();
    assert!(matches!(
        Archive::read_from(&mut nested).unwrap_err().kind(),
        ImportErrorKind::LimitExceeded { maximum: 1, .. }
    ));
    assert_eq!(budget.used(), 0);
    cancel.cancel();
    let mut reader = BinaryReader::new(ARCHIVE).with_budget(budget, cancel);
    assert!(matches!(
        Archive::read_from(&mut reader).unwrap_err().kind(),
        ImportErrorKind::Cancelled
    ));
    assert_eq!(reader.position(), 0);
}
