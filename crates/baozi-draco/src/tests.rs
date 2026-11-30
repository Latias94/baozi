#[allow(dead_code)]
#[path = "../tests/fixtures/mod.rs"]
mod fixtures;

use baozi_format_gltf::{
    DracoAccessorFormat, DracoAccessorRequest, DracoAccessorShape, DracoAttributeRequest,
    DracoComponentType,
};
use baozi_import::{ImportErrorKind, SharedByteBudget};

use super::*;

fn request<'a>(
    compressed: &'a [u8],
    attributes: &'a [DracoAttributeRequest<'a>],
) -> DracoDecodeRequest<'a> {
    DracoDecodeRequest {
        compressed,
        topology: TopologyKind::Triangles,
        vertex_count: 9,
        attributes,
        indices: Some(DracoAccessorRequest {
            format: DracoAccessorFormat {
                shape: DracoAccessorShape::Scalar,
                component_type: DracoComponentType::U8,
                normalized: false,
            },
            count: 15,
            byte_len: 15,
        }),
        max_output_bytes: attributes
            .iter()
            .map(|attribute| attribute.accessor.byte_len)
            .sum::<usize>()
            + 15,
    }
}

const POSITION: DracoAttributeRequest<'static> = DracoAttributeRequest {
    semantic: "POSITION",
    id: 17,
    accessor: DracoAccessorRequest {
        format: DracoAccessorFormat {
            shape: DracoAccessorShape::Vec3,
            component_type: DracoComponentType::F32,
            normalized: false,
        },
        count: 9,
        byte_len: 108,
    },
};

const COLOR: DracoAttributeRequest<'static> = DracoAttributeRequest {
    semantic: "COLOR_0",
    id: 66,
    accessor: DracoAccessorRequest {
        format: DracoAccessorFormat {
            shape: DracoAccessorShape::Vec4,
            component_type: DracoComponentType::U8,
            normalized: true,
        },
        count: 9,
        byte_len: 36,
    },
};

#[test]
fn portable_maps_are_admitted_at_the_shared_peak() {
    for (fixture, compressed, attributes, peak) in [
        (
            "sequential",
            fixtures::sequential(),
            &[COLOR, POSITION][..],
            80_600 + 3 * 9 * 4,
        ),
        (
            "seamed Edgebreaker",
            fixtures::standard(),
            &[POSITION][..],
            89_551 + 3 * 15 * 4,
        ),
    ] {
        let request = request(&compressed, attributes);
        let output = request.max_output_bytes as u64;
        let decode = |maximum| {
            let ledger = SharedByteBudget::new(maximum);
            let _output = ledger.reserve(budget::OUTPUT_BYTES, output).unwrap();
            let temporary = ledger.reserve(budget::WORKING_BYTES, 0).unwrap();
            let result = DracoMeshDecoder::default().decode_with_budget(request, temporary);
            assert_eq!(ledger.used(), output, "{fixture}");
            result
        };
        decode(peak).unwrap();
        let error = decode(peak - 1).expect_err(fixture);
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: budget::WORKING_BYTES,
                    actual,
                    maximum,
                } if *actual == peak && *maximum == peak - 1
            ),
            "{fixture}: {error}"
        );
    }
}

#[test]
fn unrequested_maps_and_exclusive_groups_use_relative_headroom() {
    let [shared, ..] = fixtures::single_connectivity();
    let normal = DracoAttributeRequest {
        semantic: "NORMAL",
        id: 33,
        ..POSITION
    };
    let texcoord = DracoAttributeRequest {
        semantic: "TEXCOORD_0",
        id: 42,
        accessor: DracoAccessorRequest {
            format: DracoAccessorFormat {
                shape: DracoAccessorShape::Vec2,
                ..POSITION.accessor.format
            },
            byte_len: 72,
            ..POSITION.accessor
        },
    };
    for (fixture, compressed, attributes, estimate) in [
        (
            "sequential",
            fixtures::sequential(),
            &[COLOR, POSITION][..],
            208_062 + 2 * 9 * 4,
        ),
        (
            "seamed Edgebreaker",
            fixtures::standard(),
            &[POSITION][..],
            216_924 + 2 * 15 * 4 + 3 * (256 + 15 * 48),
        ),
        (
            "shared Edgebreaker group",
            shared,
            &[POSITION][..],
            201_842 + 2 * 9 * 4,
        ),
        (
            "only requested Edgebreaker groups",
            fixtures::standard(),
            &[COLOR, normal, POSITION, texcoord][..],
            0,
        ),
    ] {
        let request = request(&compressed, attributes);
        let output = request.max_output_bytes as u64;
        let limit = (256 << 10) + 16 * output;
        let decode = |headroom| {
            let mut meter = budget::Budget::new(1 << 20, u64::MAX, None);
            meter.output(output).unwrap();
            meter.unrequested(limit - headroom).unwrap();
            DracoMeshDecoder::run(request, &mut meter)
        };
        decode(estimate).unwrap();
        let Some(too_small) = estimate.checked_sub(1) else {
            continue;
        };
        let error = decode(too_small).expect_err(fixture);
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: "Draco unrequested attribute bytes",
                    actual,
                    maximum,
                } if *actual == limit + 1 && *maximum == limit
            ),
            "{fixture}: {error}"
        );
    }
}

#[test]
fn decoder_drops_scratch_on_success_and_limit_failure() {
    let compressed = fixtures::raw();
    let request = request(&compressed, &[POSITION]);
    let ledger = SharedByteBudget::new(64 << 10);
    ledger.reserve(budget::OUTPUT_BYTES, 123).unwrap().commit();
    let decoder = DracoMeshDecoder::default();
    let output = decoder
        .decode_with_budget(request, ledger.reserve(budget::WORKING_BYTES, 0).unwrap())
        .unwrap();
    assert_eq!(output.indices.unwrap().bytes.len(), 15);
    assert_eq!(ledger.used(), 123);

    let peer = ledger.reserve("peer", (64 << 10) - 2048).unwrap();
    let before = ledger.used();
    let error = decoder
        .decode_with_budget(request, ledger.reserve(budget::WORKING_BYTES, 0).unwrap())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: budget::WORKING_BYTES,
            maximum: 65536,
            ..
        }
    ));
    assert_eq!(ledger.used(), before);
    drop(peer);
    assert_eq!(ledger.used(), 123);
}

#[test]
fn work_leases_refund_unused_units_but_charge_the_operation() {
    let compressed = fixtures::raw();
    let request = request(&compressed, &[POSITION]);
    let mut meter = budget::Budget::new(64 << 10, u64::MAX, None);
    DracoMeshDecoder::run(request, &mut meter).unwrap();
    let units = meter.work_used();
    let available = units + units / 2;
    let decoder = ImportDecoder {
        decoder: DracoMeshDecoder::with_work_limits(64 << 10, units + 1),
        remaining_work: AtomicU64::new(available),
    };
    assert_eq!(decoder.parallel_work_capacity(), 1);
    assert!(decoder.decode(request).is_ok());
    assert_eq!(decoder.parallel_work_capacity(), 0);
    let remaining = decoder.remaining_work.load(Ordering::Relaxed);
    assert_eq!(remaining, available - units);
    let error = decoder.decode(request).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: budget::WORK_UNITS,
            maximum,
            ..
        } if *maximum == remaining
    ));
}

#[test]
fn import_limits_set_zero_work_and_cap_working_bytes() {
    let compressed = fixtures::raw();
    let request = request(&compressed, &[POSITION]);
    let decoder = DracoMeshDecoder::for_import(ImportLimits {
        max_total_bytes: 0,
        ..Default::default()
    });
    assert_eq!(decoder.working_memory_limit(), 0);
    assert_eq!(decoder.parallel_work_capacity(), 0);
    let error = decoder.decode(request).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: budget::WORK_UNITS,
            maximum: 0,
            ..
        }
    ));
    let decoder = DracoMeshDecoder::for_import(ImportLimits {
        max_total_bytes: 1024,
        ..Default::default()
    });
    assert_eq!(decoder.working_memory_limit(), 1024);
}
