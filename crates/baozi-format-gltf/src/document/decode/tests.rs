use super::{Decoder, SourceMember};
use crate::{GltfFailure, GltfFailureCode};
use baozi_import::authoring::FormatId;
use baozi_import::{
    CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format, FormatDescriptor,
    FormatFailureDetailValue, FormatSelection, ImportCause, ImportConfigOverlay, ImportDimension,
    ImportFailure, ImportOperationControl, ImportRequest, ImportRequestLayer, ImportTerminalCause,
    ImportTerminalFailureClass, LedgerCause, NoFormatOptions, OptionCompileError,
    OptionCompileLimits, ParseContext, ParseResult, Probe, ReadConfidence, ReadHint,
    RegistryBuildLimits, RegistryBuildScope, RegistryBuilder, ResourceLimits,
    ResourceLimitsOverlay, ScopeAbortCause,
};
use baozi_io::AssetPath;
use baozi_operation::CounterClass;
use std::error::Error;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const ESCAPED_NAME: &[u8] = br#"{"na\u006de":0}"#;
const MEMBER_TAGS: &[u8] = r#"{
    "na\u006de":0,
    "nameSuffix":1,
    "Name":2,
    "name\u00e9":3,
    "namé":4,
    "namexxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx":5,
    "":6,
    "foo":7,
    "bar":8,
    "byteOffse\u0074":9,
    "children":[{"name":"child","uri":"asset.bin","scene":0,"attributes":{"POSITION":0,"_CUSTOM":1}},{"Name":false},"tail",[]],
    "bufferViews":[],
    "vendor":{"scene":0}
}"#
.as_bytes();
const PROJECTION_KEYS: &[u8] = br#"{
    "na\u006de":0,
    "_0":0,"_1":0,"_2":0,"_3":0,"_4":0,"_5":0,"_6":0,"_7":0,"_8":0,"_9":0,
    "_10":0,"_11":0,"_12":0,"_13":0,"_14":0,"_15":0,"_16":0,"_17":0,"_18":0,"_19":0,
    "_20":0,"_21":0,"_22":0,"_23":0,"_24":0,"_25":0,"_26":0,"_27":0,"_28":0,"_29":0,
    "_30":0,"_31":0,"_32":0,"_33":0,"_34":0,"_35":0,"_36":0,"_37":0,"_38":0,"_39":0,
    "_40":0,"_41":0,"_42":0,"_43":0,"_44":0,"_45":0,"_46":0,"_47":0,"_48":0,"_49":0,
    "_50":0,"_51":0,"_52":0,"_53":0,"_54":0,"_55":0,"_56":0,"_57":0,"_58":0,"_59":0,
    "_60":0,"_61":0,"_62":0,"_63":0,"_64":0,
    "byteOffse\u0074":9
}"#;
const OPAQUE_RANGES: &[u8] = br#"{
    "vendorObjects" : [{"value":1},{"value":1},{"value":1}],
    "extras" : {"nodes":[{}],"text":"\u4e2d"},
    "extensions" : {"VENDOR_payload":{"nodes":[{}],"extras":[{"value":2}]}},
    "nodes":[{"translation":[1,2,3],"extras":[{"value":3}]}],
    "materials":[{
        "normalTexture":{"index":0,"extensions":{"KHR_texture_transform":{"offset":[1,2],"scale":[2,3]}}},
        "extensions":{"KHR_materials_sheen":{"sheenColorFactor":[0.25,0.5,0.75],"sheenRoughnessFactor":0.5}}
    }]
}"#;
const INSPECTION_COMPLETED: &str = "repeated field lookup inspection completed";

#[derive(Clone, Copy)]
enum LookupCase {
    Repeated(usize),
    MemberTags,
    Projection(usize),
    OpaqueRanges(bool),
}

#[derive(Default)]
struct LookupObservation {
    completed_queries: AtomicUsize,
}

struct InspectFieldLookups {
    observation: Arc<LookupObservation>,
    case: LookupCase,
}

impl Format for InspectFieldLookups {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        Self::Options::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        crate::format_descriptor()
    }

    fn detect(
        &self,
        _: &Probe<'_>,
        _: &ReadHint,
        _: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(&self, _: &Self::Options, context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        let (bytes, _, source_map, index) = crate::admission::admit(context)?.into_parts();
        let decoder = Decoder {
            bytes,
            index: &index,
        };

        match self.case {
            LookupCase::Repeated(queries) => {
                assert_eq!(bytes, ESCAPED_NAME);
                for _ in 0..queries {
                    assert_eq!(decoder.field(0, SourceMember::Name, context)?, Some(1));
                    self.observation
                        .completed_queries
                        .fetch_add(1, Ordering::SeqCst);
                }
            }
            LookupCase::MemberTags => {
                assert_eq!(bytes, MEMBER_TAGS);
                assert_eq!(decoder.value(0).member, None);
                assert_eq!(source_map.entities().len(), 1);
                let expected = [
                    (r#""na\u006de""#, Some(SourceMember::Name)),
                    (r#""nameSuffix""#, None),
                    (r#""Name""#, None),
                    (r#""name\u00e9""#, None),
                    (r#""namé""#, None),
                    (
                        r#""namexxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx""#,
                        None,
                    ),
                    (r#""""#, None),
                    (r#""foo""#, None),
                    (r#""bar""#, None),
                    (r#""byteOffse\u0074""#, Some(SourceMember::ByteOffset)),
                    (r#""children""#, Some(SourceMember::Children)),
                    (r#""bufferViews""#, Some(SourceMember::BufferViews)),
                    (r#""vendor""#, None),
                ];
                assert_eq!(decoder.value(0).child_count, expected.len());
                for (id, (raw, member)) in decoder.children(0).zip(expected) {
                    let value = decoder.value(id);
                    assert_eq!(value.member, member, "{raw}");
                    assert_eq!(&bytes[value.key_start..value.key_end], raw.as_bytes());
                }
                assert_eq!(decoder.field(0, SourceMember::Name, context)?, Some(1));
                assert_eq!(
                    decoder.field(0, SourceMember::ByteOffset, context)?,
                    Some(10)
                );
                assert_eq!(decoder.field(0, SourceMember::Version, context)?, None);

                let array = decoder.field(0, SourceMember::Children, context)?.unwrap();
                assert_eq!(decoder.value(array).child_count, 4);
                for id in decoder.children(array) {
                    let value = decoder.value(id);
                    assert_eq!(value.member, None);
                    assert_eq!((value.key_start, value.key_end), (0, 0));
                }
                let object = decoder.value(array).first_child.unwrap();
                let name = decoder.field(object, SourceMember::Name, context)?.unwrap();
                let uri = decoder.field(object, SourceMember::Uri, context)?.unwrap();
                assert_eq!(decoder.value(name).member, Some(SourceMember::Name));
                assert_eq!(decoder.value(uri).member, Some(SourceMember::Uri));
                let scene = decoder
                    .field(object, SourceMember::Scene, context)?
                    .unwrap();
                assert_eq!(decoder.value(scene).member, Some(SourceMember::Scene));
                let attributes = decoder
                    .field(object, SourceMember::Attributes, context)?
                    .unwrap();
                let mut semantics = decoder.children(attributes);
                assert_eq!(decoder.value(attributes).child_count, 2);
                assert!(matches!(
                    decoder.semantic(semantics.next().unwrap(), context)?,
                    crate::document::schema::mesh::Semantic::Positions
                ));
                assert!(matches!(
                    decoder.semantic(semantics.next().unwrap(), context)?,
                    crate::document::schema::mesh::Semantic::Custom(_)
                ));
                let vendor = decoder.value(decoder.children(0).last().unwrap());
                assert_eq!(&bytes[vendor.start..vendor.end], br#"{"scene":0}"#);
                assert_eq!(vendor.first_child, None);
                assert_eq!(vendor.child_count, 0);
            }
            LookupCase::Projection(queries) => {
                assert_eq!(bytes, PROJECTION_KEYS);
                for _ in 0..queries {
                    assert_eq!(
                        decoder.fields(
                            0,
                            [
                                SourceMember::Name,
                                SourceMember::ByteOffset,
                                SourceMember::Version
                            ],
                            context,
                        )?,
                        [Some(1), Some(67), None],
                    );
                    self.observation
                        .completed_queries
                        .fetch_add(1, Ordering::SeqCst);
                }
            }
            LookupCase::OpaqueRanges(_) => {
                assert!(bytes.starts_with(OPAQUE_RANGES));
                // The full value tree has 47 rows; only 31 have consumers outside opaque values.
                assert_eq!(index.values.len(), 31);
                assert_eq!(decoder.value(0).child_count, 5);
                assert_eq!(source_map.entities().len(), 3);
                assert_eq!(source_map.payloads().len(), 8);
                let vendor = decoder.children(0).next().unwrap();
                assert_eq!(decoder.value(vendor).member, None);
                assert_eq!(
                    &bytes[decoder.value(vendor).key_start..decoder.value(vendor).key_end],
                    br#""vendorObjects""#,
                );
                let extras = decoder.field(0, SourceMember::Extras, context)?.unwrap();
                assert_eq!(decoder.value(vendor).next_sibling, Some(extras));
                let extensions = decoder
                    .field(0, SourceMember::Extensions, context)?
                    .unwrap();
                assert_eq!(decoder.value(extensions).child_count, 1);
                let extension = decoder.children(extensions).next().unwrap();
                let nodes = decoder.field(0, SourceMember::Nodes, context)?.unwrap();
                let node = decoder.children(nodes).next().unwrap();
                let translation = decoder
                    .field(node, SourceMember::Translation, context)?
                    .unwrap();
                assert_eq!(decoder.fixed::<3>(translation, context)?, [1., 2., 3.]);
                let node_extras = decoder.field(node, SourceMember::Extras, context)?.unwrap();
                let raw_base = if context.primary_bytes().starts_with(b"glTF") {
                    20
                } else {
                    0
                };
                for (id, expected, kind) in [
                    (
                        vendor,
                        br#"[{"value":1},{"value":1},{"value":1}]"#.as_slice(),
                        crate::json_syntax::ValueKind::Array,
                    ),
                    (
                        extras,
                        br#"{"nodes":[{}],"text":"\u4e2d"}"#.as_slice(),
                        crate::json_syntax::ValueKind::Object,
                    ),
                    (
                        extension,
                        br#"{"nodes":[{}],"extras":[{"value":2}]}"#.as_slice(),
                        crate::json_syntax::ValueKind::Object,
                    ),
                    (
                        node_extras,
                        br#"[{"value":3}]"#.as_slice(),
                        crate::json_syntax::ValueKind::Array,
                    ),
                ] {
                    let value = decoder.value(id);
                    assert!(value.kind == kind);
                    assert_eq!(&bytes[value.start..value.end], expected);
                    assert_eq!(value.first_child, None);
                    assert_eq!(value.child_count, 0);
                    assert_eq!(decoder.children(id).count(), 0);
                    let payload = source_map.payloads().iter().find(|payload| {
                        payload.value_range.byte_offset == (raw_base + value.start) as u64
                    });
                    if id == vendor {
                        assert!(payload.is_none());
                    } else {
                        let range = payload.unwrap().value_range;
                        assert_eq!(range.byte_length, expected.len() as u64);
                        let start = range.byte_offset as usize;
                        assert_eq!(
                            &context.primary_bytes()[start..start + expected.len()],
                            expected,
                        );
                    }
                }
                let materials = decoder.field(0, SourceMember::Materials, context)?.unwrap();
                let material =
                    decoder.material(decoder.children(materials).next().unwrap(), context)?;
                // Exercise the same retained IDs used by deferred extension decoding.
                let sheen = decoder.sheen(material.sheen.unwrap(), context)?;
                assert_eq!(sheen.color, [0.25, 0.5, 0.75]);
                assert_eq!(sheen.roughness, 0.5);
                let texture = material.normal_texture.unwrap();
                let transform = decoder.transform(texture.transform.unwrap(), context)?;
                assert_eq!(transform.offset, [1., 2.]);
                assert_eq!(transform.scale, [2., 3.]);
            }
        }
        Err(context.format_failure(GltfFailure::internal(INSPECTION_COMPLETED)))
    }
}

fn inspect_field_lookups(
    limits: ResourceLimits,
    observation: Arc<LookupObservation>,
    case: LookupCase,
) -> Result<ImportFailure, Box<dyn Error>> {
    let bytes = match case {
        LookupCase::Repeated(_) => ESCAPED_NAME,
        LookupCase::MemberTags => MEMBER_TAGS,
        LookupCase::Projection(_) => PROJECTION_KEYS,
        LookupCase::OpaqueRanges(_) => OPAQUE_RANGES,
    };
    let encoded = matches!(case, LookupCase::OpaqueRanges(true)).then(|| {
        let json_length = (bytes.len() + 3) & !3;
        let mut encoded = Vec::new();
        encoded.extend_from_slice(b"glTF");
        encoded.extend_from_slice(&2_u32.to_le_bytes());
        encoded.extend_from_slice(&u32::try_from(20 + json_length).unwrap().to_le_bytes());
        encoded.extend_from_slice(&u32::try_from(json_length).unwrap().to_le_bytes());
        encoded.extend_from_slice(b"JSON");
        encoded.extend_from_slice(bytes);
        encoded.resize(20 + json_length, b' ');
        encoded
    });
    let document = encoded.as_deref().unwrap_or(bytes);
    let mut registry = RegistryBuilder::new();
    registry.register(InspectFieldLookups { observation, case })?;
    let request = registry.freeze(RegistryBuildLimits::default())?.plan(
        &ImportRequest::from_layers(
            ImportRequestLayer::default(),
            ImportRequestLayer::new(
                ImportConfigOverlay::default()
                    .with_resource_limits(ResourceLimitsOverlay::from_limits(limits))
                    .with_format_selection(FormatSelection::Forced(FormatId::new(
                        crate::FORMAT_ID,
                    )?)),
            ),
        ),
        OptionCompileLimits::default(),
    )?;
    let failure = request
        .read_bytes(
            AssetPath::new(if encoded.is_some() {
                "field-ranges.glb"
            } else {
                "repeated-field.gltf"
            })?,
            document,
            ImportOperationControl::default(),
        )
        .expect_err("field lookup inspection stops before scene construction")
        .into_operation_failure()?;
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    Ok(failure)
}

#[test]
fn repeated_escaped_field_lookup_preserves_attempted_limit_and_consumed_prefix()
-> Result<(), Box<dyn Error>> {
    let calibration = Arc::new(LookupObservation::default());
    let reference = inspect_field_lookups(
        ResourceLimits::default(),
        Arc::clone(&calibration),
        LookupCase::Repeated(2),
    )?;
    assert_eq!(calibration.completed_queries.load(Ordering::SeqCst), 2);
    let ImportCause::Format(envelope) = reference.cause() else {
        panic!(
            "expected the completed lookup inspection, got {:?}",
            reference.cause()
        );
    };
    assert_eq!(envelope.format().as_str(), crate::FORMAT_ID);
    assert_eq!(envelope.code(), GltfFailureCode::InternalInvariant.as_str());
    assert!(envelope.details().iter().any(|detail| {
        detail.key() == "reason"
            && matches!(detail.value(), FormatFailureDetailValue::String(reason)
                if reason.as_str() == INSPECTION_COMPLETED)
    }));

    let baseline = inspect_field_lookups(
        ResourceLimits::default(),
        Arc::new(LookupObservation::default()),
        LookupCase::Repeated(0),
    )?
    .ledger()
    .dimension(ImportDimension::WorkUnits)
    .unwrap()
    .attempted();
    let lookup_work = (reference
        .ledger()
        .dimension(ImportDimension::WorkUnits)
        .unwrap()
        .attempted()
        - baseline)
        / 2;
    assert_eq!(lookup_work, br#""na\u006de""#.len() as u64);
    let limit = baseline + lookup_work;
    let limited = Arc::new(LookupObservation::default());
    let mut lookup_limits = ResourceLimits::default();
    lookup_limits.max_work_units = limit;
    let failure =
        inspect_field_lookups(lookup_limits, Arc::clone(&limited), LookupCase::Repeated(2))?;
    assert_eq!(limited.completed_queries.load(Ordering::SeqCst), 1);
    let _work = failure
        .ledger()
        .dimension(ImportDimension::WorkUnits)
        .expect("the actual import ledger contains WorkUnits");

    let ImportCause::Scope(abort) = failure.cause() else {
        panic!(
            "expected the second lookup's admission limit, got {:?}",
            failure.cause()
        );
    };
    assert!(matches!(
        abort.cause(),
        ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: ImportDimension::WorkUnits,
            value,
            limit: actual_limit,
        }) if *value > *actual_limit && *actual_limit == limit
    ));
    let ImportTerminalCause::Failure(terminal) = failure.ledger().terminal_cause() else {
        panic!("the rejected lookup must retain a failure terminal");
    };
    assert_eq!(terminal.class(), ImportTerminalFailureClass::Ledger);
    Ok(())
}

#[test]
fn member_tags_preserve_key_ranges_order_unknowns_and_array_element_absence()
-> Result<(), Box<dyn Error>> {
    let failure = inspect_field_lookups(
        ResourceLimits::default(),
        Arc::new(LookupObservation::default()),
        LookupCase::MemberTags,
    )?;
    let ImportCause::Format(envelope) = failure.cause() else {
        panic!(
            "expected completed member-tag inspection, got {:?}",
            failure.cause()
        );
    };
    assert_eq!(envelope.code(), GltfFailureCode::InternalInvariant.as_str());
    assert!(envelope.details().iter().any(|detail| {
        detail.key() == "reason"
            && matches!(detail.value(), FormatFailureDetailValue::String(reason)
                if reason.as_str() == INSPECTION_COMPLETED)
    }));
    Ok(())
}

#[test]
fn opaque_values_keep_exact_ranges_without_descendant_index_rows() -> Result<(), Box<dyn Error>> {
    for is_glb in [false, true] {
        let failure = inspect_field_lookups(
            ResourceLimits::default(),
            Arc::new(LookupObservation::default()),
            LookupCase::OpaqueRanges(is_glb),
        )?;
        assert_eq!(
            failure
                .ledger()
                .dimension(ImportDimension::Records)
                .unwrap()
                .attempted(),
            29,
            "all raw containers still contribute records despite index elision",
        );
        let ImportCause::Format(envelope) = failure.cause() else {
            panic!(
                "expected completed opaque-range inspection, got {:?}",
                failure.cause()
            );
        };
        assert_eq!(envelope.code(), GltfFailureCode::InternalInvariant.as_str());
        assert!(envelope.details().iter().any(|detail| {
            detail.key() == "reason"
                && matches!(detail.value(), FormatFailureDetailValue::String(reason)
                    if reason.as_str() == INSPECTION_COMPLETED)
        }));
    }
    Ok(())
}

#[test]
fn declaration_projection_keeps_unknown_members_in_the_work_guard() -> Result<(), Box<dyn Error>> {
    let observed = Arc::new(LookupObservation::default());
    let complete = inspect_field_lookups(
        ResourceLimits::default(),
        Arc::clone(&observed),
        LookupCase::Projection(1),
    )?;
    assert_eq!(observed.completed_queries.load(Ordering::SeqCst), 1);
    let admitted = inspect_field_lookups(
        ResourceLimits::default(),
        Arc::new(LookupObservation::default()),
        LookupCase::Projection(0),
    )?;
    let before = admitted
        .ledger()
        .dimension(ImportDimension::WorkUnits)
        .unwrap()
        .attempted();
    let after = complete
        .ledger()
        .dimension(ImportDimension::WorkUnits)
        .unwrap()
        .attempted();
    assert!(after > before);

    let mut limits = ResourceLimits::default();
    limits.max_work_units = after - 1;
    let observed = Arc::new(LookupObservation::default());
    let denied = inspect_field_lookups(limits, Arc::clone(&observed), LookupCase::Projection(1))?;
    assert_eq!(observed.completed_queries.load(Ordering::SeqCst), 0);
    let ImportTerminalCause::Failure(terminal) = denied.ledger().terminal_cause() else {
        panic!("a denied declaration projection must retain its ledger failure");
    };
    assert_eq!(terminal.class(), ImportTerminalFailureClass::Ledger);
    assert_eq!(denied.ledger().current_live_bytes(), 0);
    assert!(
        denied
            .ledger()
            .dimension(ImportDimension::WorkUnits)
            .unwrap()
            .attempted()
            > after - 1
    );
    Ok(())
}
