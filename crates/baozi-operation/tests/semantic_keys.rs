//! Stable diagnostic identities remain independent of runtime allocation order.

use baozi_operation::{
    StoreDimensionSemanticId, StoreKeyDomain, StorePhaseSemanticId, StoreSemanticCatalogId,
};
use std::num::{NonZeroU32, NonZeroU64};

fn test_catalog() -> StoreSemanticCatalogId {
    StoreSemanticCatalogId::new(*b"baozi-test-store", NonZeroU32::MIN)
}
fn phase_semantic(local: u64) -> StorePhaseSemanticId {
    StorePhaseSemanticId::new(test_catalog(), NonZeroU64::new(local).unwrap())
}
fn dimension_semantic(local: u64) -> StoreDimensionSemanticId {
    StoreDimensionSemanticId::new(test_catalog(), NonZeroU64::new(local).unwrap())
}

#[test]
fn store_semantic_identity_bytes_are_exact_brand_neutral_big_endian_goldens() {
    let namespace = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    let catalog = StoreSemanticCatalogId::new(
        namespace,
        NonZeroU32::new(0x0102_0304).expect("golden revision is nonzero"),
    );
    let local = NonZeroU64::new(0x0102_0304_0506_0708).expect("golden local id is nonzero");
    let phase = StorePhaseSemanticId::new(catalog, local);
    let dimension = StoreDimensionSemanticId::new(catalog, local);

    assert_eq!(
        catalog.to_canonical_bytes(),
        [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff, 0x01, 0x02, 0x03, 0x04,
        ]
    );
    assert_eq!(
        phase.to_canonical_bytes(),
        [
            0x01, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc,
            0xdd, 0xee, 0xff, 0x01, 0x02, 0x03, 0x04, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
            0x08,
        ]
    );
    assert_eq!(
        dimension.to_canonical_bytes(),
        [
            0x02, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc,
            0xdd, 0xee, 0xff, 0x01, 0x02, 0x03, 0x04, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
            0x08,
        ]
    );

    let first_domain = StoreKeyDomain::try_new(catalog).expect("first runtime authority");
    let second_domain = StoreKeyDomain::try_new(catalog).expect("second runtime authority");
    let first_key = first_domain
        .try_admit_phase(phase)
        .expect("first host admission");
    let second_key = second_domain
        .try_admit_phase(phase)
        .expect("second host admission");
    assert_ne!(first_key, second_key);
    assert_eq!(
        first_domain
            .resolve_phase(first_key)
            .expect("first domain resolves its own key")
            .to_canonical_bytes(),
        second_domain
            .resolve_phase(second_key)
            .expect("second domain resolves its own key")
            .to_canonical_bytes(),
        "the private runtime brand is never part of canonical identity bytes"
    );
    assert_eq!(first_domain.resolve_phase(first_key), Some(phase));
    assert_eq!(second_domain.resolve_phase(second_key), Some(phase));
    assert_eq!(first_domain.resolve_phase(second_key), None);
    assert_eq!(second_domain.resolve_phase(first_key), None);

    let mut changed_namespace = namespace;
    changed_namespace[0] = 0x01;
    let namespace_variant = StoreSemanticCatalogId::new(
        changed_namespace,
        NonZeroU32::new(0x0102_0304).expect("variant revision is nonzero"),
    );
    let revision_variant = StoreSemanticCatalogId::new(
        namespace,
        NonZeroU32::new(0x0102_0305).expect("variant revision is nonzero"),
    );
    let local_variant = StorePhaseSemanticId::new(
        catalog,
        NonZeroU64::new(0x0102_0304_0506_0709).expect("variant local id is nonzero"),
    );
    assert_ne!(
        catalog.to_canonical_bytes(),
        namespace_variant.to_canonical_bytes()
    );
    assert_ne!(
        catalog.to_canonical_bytes(),
        revision_variant.to_canonical_bytes()
    );
    assert_ne!(
        phase.to_canonical_bytes(),
        local_variant.to_canonical_bytes()
    );

    let foreign_catalog = StoreSemanticCatalogId::new(
        *b"foreign-catalog!",
        NonZeroU32::new(1).expect("foreign revision is nonzero"),
    );
    assert!(
        first_domain
            .try_admit_phase(StorePhaseSemanticId::new(
                foreign_catalog,
                NonZeroU64::new(1).expect("foreign phase id is nonzero"),
            ))
            .is_none(),
        "declaring a semantic ID does not grant host admission"
    );
    assert!(
        first_domain
            .try_admit_phase(StorePhaseSemanticId::new(
                revision_variant,
                NonZeroU64::new(1).expect("revision-variant phase id is nonzero"),
            ))
            .is_none(),
        "matching a namespace without its revision does not grant phase admission"
    );
    assert!(
        first_domain
            .try_admit_dimension(StoreDimensionSemanticId::new(
                revision_variant,
                NonZeroU64::new(1).expect("revision-variant dimension id is nonzero"),
            ))
            .is_none(),
        "matching a namespace without its revision does not grant dimension admission"
    );
}

#[test]
fn store_key_domain_resolves_sparse_local_ids_without_a_ledger_catalog() {
    let domain = StoreKeyDomain::try_new(test_catalog()).expect("sparse key domain");
    for local in [1, 7, 0x0102_0304_0506_0708, u64::MAX] {
        let phase = phase_semantic(local);
        let dimension = dimension_semantic(local);
        let phase_key = domain.try_admit_phase(phase).expect("sparse phase key");
        let dimension_key = domain
            .try_admit_dimension(dimension)
            .expect("sparse dimension key");
        assert_eq!(domain.resolve_phase(phase_key), Some(phase));
        assert_eq!(domain.resolve_dimension(dimension_key), Some(dimension));
    }
}
