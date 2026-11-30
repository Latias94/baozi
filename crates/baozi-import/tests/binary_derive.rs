#![cfg(feature = "binary-derive")]

use baozi_import::util::{BinaryRead, binary::BinaryReader, text::TextEncoding};
use baozi_import::{CancellationToken, ImportError, ImportErrorKind, SharedByteBudget};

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
    assert_eq!(reader.position(), 0);
    assert_eq!(u16::read_from(&mut reader).unwrap(), 0x5241);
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
    assert_eq!(reader.position(), 0);
    assert_eq!(budget.used(), 0);

    let budget = SharedByteBudget::new(16);
    let mut reader = BinaryReader::new(&bytes[..9]).with_budget(budget.clone(), cancel.clone());
    assert!(Records::read_from(&mut reader).is_err());
    assert_eq!(reader.position(), 0);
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

#[derive(Debug, BinaryRead)]
struct NamedEntry {
    #[baozi(fixed_str = 3)]
    name: String,
}

#[test]
fn explicit_array_controls_reach_derived_entries() {
    let storage = size_of::<NamedEntry>() as u64;
    let budget = SharedByteBudget::new(storage + 2);
    let cancel = CancellationToken::new();
    let mut reader = BinaryReader::new(b"_abc");
    reader.skip(1).unwrap();
    let error = reader
        .read_vec_bounded(1, 1, &budget, &cancel, NamedEntry::read_from)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "binary string",
            actual,
            maximum,
        } if *actual == storage + 3 && *maximum == storage + 2
    ));
    assert_eq!((reader.position(), budget.used()), (1, 0));

    let budget = SharedByteBudget::new(storage + 3);
    let mut reader =
        BinaryReader::new(b"abc").with_budget(SharedByteBudget::new(0), CancellationToken::new());
    let error = reader
        .read_vec_bounded(1, 1, &budget, &cancel, |entry| {
            cancel.cancel();
            let error = NamedEntry::read_from(entry).unwrap_err();
            assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
            Err::<NamedEntry, _>(error)
        })
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!((reader.position(), budget.used()), (0, 0));
}

#[test]
fn a_late_assertion_releases_all_bytes_owned_by_the_failed_record() {
    let mut bytes = ARCHIVE.to_vec();
    let footer = bytes.len() - 2;
    bytes[footer] = 0;
    let budget = SharedByteBudget::new(128);
    let prior = budget.reserve("prior import", 7).unwrap();
    let mut reader =
        BinaryReader::new(&bytes).with_budget(budget.clone(), CancellationToken::new());

    let error = Archive::read_from(&mut reader).unwrap_err();
    assert_eq!(
        error.location().unwrap().byte_span,
        Some(footer..bytes.len())
    );
    assert_eq!((reader.position(), budget.used()), (0, 7));
    drop(prior);
    assert_eq!(budget.used(), 0);
}

#[test]
fn a_truncated_array_rolls_back_successful_entries_but_not_a_peer() {
    let budget = SharedByteBudget::new(128);
    let cancel = CancellationToken::new();
    let mut reader = BinaryReader::new(b"_abcde").with_budget(budget.clone(), cancel.clone());
    reader.skip(1).unwrap();
    let error = reader
        .read_vec_bounded(2, 2, &budget, &cancel, |element| {
            let entry = NamedEntry::read_from(element)?;
            assert_eq!(entry.name, "abc");
            std::thread::scope(|scope| {
                scope
                    .spawn(|| budget.reserve("parallel import", 7).unwrap().commit())
                    .join()
                    .unwrap();
            });
            Ok(entry)
        })
        .unwrap_err();
    assert_eq!(error.location().unwrap().byte_span, Some(4..7));
    assert_eq!((reader.position(), budget.used()), (1, 7));
}

#[test]
fn failed_fixed_strings_do_not_advance_the_cursor_or_keep_a_charge() {
    for (bytes, encoding, limit) in [
        (&b"_\xff\0"[..], TextEncoding::Utf8, 0),
        (&b"_\x81\0"[..], TextEncoding::Gbk, 16),
    ] {
        let budget = SharedByteBudget::new(limit);
        let mut reader =
            BinaryReader::new(bytes).with_budget(budget.clone(), CancellationToken::new());
        reader.skip(1).unwrap();
        let error = reader.read_fixed_string(2, encoding).unwrap_err();
        assert_eq!(error.location().unwrap().byte_span, Some(1..3));
        assert_eq!((reader.position(), budget.used()), (1, 0));
        assert_eq!(reader.read_slice(2).unwrap(), &bytes[1..]);
    }
}

#[test]
fn derive_accepts_control_flow_and_closures_in_attribute_expressions() {
    #[derive(Debug, BinaryRead)]
    struct Table {
        #[baozi(assert = (1..=4).contains(&count))]
        count: u8,
        #[baozi(skip = [0_usize, 1].into_iter().find(|&width| width > 0).unwrap())]
        padding: (),
        #[baozi(fixed_str = if count == 2 { 3_usize } else { 1 })]
        label: String,
        #[baozi(count = count, max = match label.as_str() { "abc" => 4_usize, _ => 1 })]
        values: Vec<u8>,
    }

    let mut reader = BinaryReader::new(b"\x02!abc\x07\x08");
    let record = Table::read_from(&mut reader).unwrap();
    assert_eq!((record.count, record.padding), (2, ()));
    assert_eq!(record.label, "abc");
    assert_eq!(record.values, [7, 8]);
    assert!(reader.is_empty());
}

#[test]
fn derive_infers_only_the_bounds_required_by_each_field() {
    #[derive(Debug, BinaryRead)]
    struct Table<Element, Padding, const WIDTH: usize> {
        count: u8,
        #[baozi(count = count, max = 2)]
        entries: Vec<Element>,
        values: [Element; WIDTH],
        #[baozi(skip = 1)]
        padding: Padding,
    }

    #[derive(Debug, Default, PartialEq)]
    struct Padding;

    let mut reader = BinaryReader::new(b"\x01\x07\x08\x09!");
    let table = Table::<u8, Padding, 2>::read_from(&mut reader).unwrap();
    assert_eq!(table.count, 1);
    assert_eq!(table.entries, [7]);
    assert_eq!(table.values, [8, 9]);
    assert_eq!(table.padding, Padding);
    assert!(reader.is_empty());
}

#[test]
fn derive_infers_binary_read_for_nested_generic_fields() {
    #[derive(Clone, Copy, Debug, Default, PartialEq, BinaryRead)]
    struct Inner<Value> {
        value: Value,
    }

    #[derive(BinaryRead)]
    struct Table<First, Entry, Value, const WIDTH: usize> {
        first: Inner<First>,
        count: u8,
        #[baozi(count = count, max = 2)]
        entries: Vec<Inner<Entry>>,
        values: [Inner<Value>; WIDTH],
        #[baozi(skip = WIDTH)]
        padding: [u8; WIDTH],
    }

    let mut reader = BinaryReader::new(b"\x06\x01\x07\x08\x09!!");
    let table = Table::<u8, u8, u8, 2>::read_from(&mut reader).unwrap();
    assert_eq!(table.first.value, 6);
    assert_eq!(table.count, 1);
    assert_eq!(table.entries, [Inner { value: 7 }]);
    assert_eq!(table.values.map(|entry| entry.value), [8, 9]);
    assert_eq!(table.padding, [0, 0]);
    assert!(reader.is_empty());
}

#[test]
fn derived_public_record_can_skip_a_private_concrete_field() {
    mod consumer {
        #![deny(private_bounds)]

        use super::BinaryRead;

        #[derive(Default)]
        struct Padding(u8);

        #[derive(BinaryRead)]
        pub struct Record<Value> {
            #[baozi(skip = 1)]
            padding: Padding,
            pub value: Value,
        }

        impl<Value> Record<Value> {
            pub fn padding(&self) -> u8 {
                self.padding.0
            }
        }
    }

    let mut reader = BinaryReader::new(b"!\x07");
    let record = consumer::Record::<u8>::read_from(&mut reader).unwrap();
    assert_eq!((record.padding(), record.value), (0, 7));
    assert!(reader.is_empty());
}

#[test]
fn skipped_associated_fields_keep_the_default_bound() {
    trait Layout {
        type Padding;
    }

    #[derive(BinaryRead)]
    struct Record<Value> {
        #[baozi(skip = 1)]
        padding: <Self as Layout>::Padding,
        value: Value,
    }

    impl<Value> Layout for Record<Value> {
        type Padding = Value;
    }

    let mut reader = BinaryReader::new(b"!\x07");
    let record = Record::<u8>::read_from(&mut reader).unwrap();
    assert_eq!((record.padding, record.value), (0, 7));
    assert!(reader.is_empty());
}

mod qualified_recursion {
    use super::BinaryRead;

    #[derive(BinaryRead)]
    pub(super) struct Branch<Value> {
        pub(super) value: Value,
        pub(super) count: u8,
        #[baozi(count = count, max = 1)]
        pub(super) children: Vec<self::Branch<Value>>,
    }
}

#[test]
fn recursive_records_stop_at_the_configured_depth_without_consuming_input() {
    #[derive(Debug, BinaryRead)]
    struct Branch<Value> {
        value: Value,
        count: u8,
        #[baozi(count = count, max = 1)]
        children: Vec<Self>,
    }

    let budget = SharedByteBudget::new(128);
    let mut reader = BinaryReader::new(b"_a\x01b\x01c\0")
        .with_max_depth(3)
        .with_budget(budget.clone(), CancellationToken::new());
    reader.skip(1).unwrap();
    let error = Branch::<u8>::read_from(&mut reader).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "binary nesting depth",
            actual: 4,
            maximum: 3,
        }
    ));
    assert_eq!((reader.position(), budget.used()), (1, 0));

    let mut reader = BinaryReader::new(b"a\x01b\0").with_max_depth(3);
    let branch = Branch::<u8>::read_from(&mut reader).unwrap();
    assert_eq!((branch.value, branch.count), (b'a', 1));
    assert_eq!(branch.children[0].value, b'b');
    assert!(branch.children[0].children.is_empty());
    assert!(reader.is_empty());

    let mut reader = BinaryReader::new(b"a\x01b\0").with_max_depth(3);
    let branch = qualified_recursion::Branch::<u8>::read_from(&mut reader).unwrap();
    assert_eq!(usize::from(branch.count), branch.children.len());
    assert_eq!((branch.value, branch.children[0].value), (b'a', b'b'));
    assert!(reader.is_empty());
}

#[test]
fn a_caught_inner_failure_keeps_only_the_enclosing_scopes_charges() {
    let array_charge = size_of::<NamedEntry>() as u64 + 3;
    for fail_after_recovery in [false, true] {
        let primary = SharedByteBudget::new(16);
        let secondary = SharedByteBudget::new(128);
        let cancel = CancellationToken::new();
        let mut reader = BinaryReader::new(b"abcXYZ").with_budget(primary.clone(), cancel.clone());
        let parsed = reader.read_record(|record| {
            let name = NamedEntry::read_from(record)?;
            let error = record
                .read_vec_bounded(2, 2, &secondary, &cancel, |entry| {
                    NamedEntry::read_from(&mut entry.sub_reader(3)?)
                })
                .unwrap_err();
            assert_eq!(error.location().unwrap().byte_span, Some(6..9));
            assert_eq!(
                (record.position(), primary.used(), secondary.used()),
                (3, 3, 0)
            );
            let entries = record.read_vec_bounded(1, 1, &secondary, &cancel, |entry| {
                NamedEntry::read_from(&mut entry.sub_reader(3)?)
            })?;
            assert_eq!(
                (record.position(), primary.used(), secondary.used()),
                (6, 3, array_charge)
            );
            if fail_after_recovery {
                return Err(ImportError::invalid_data("invalid trailing record data"));
            }
            Ok((name, entries))
        });
        if fail_after_recovery {
            assert!(parsed.is_err());
            assert_eq!(
                (reader.position(), primary.used(), secondary.used()),
                (0, 0, 0)
            );
        } else {
            let (name, entries) = parsed.unwrap();
            assert_eq!(
                (name.name.as_str(), entries[0].name.as_str()),
                ("abc", "XYZ")
            );
            assert_eq!(
                (reader.position(), primary.used(), secondary.used()),
                (6, 3, array_charge)
            );
        }
    }
}
