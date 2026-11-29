use baozi_import::{
    CustomPropertiesOptions, DecodeBudget, ImportErrorKind, ImportLimits, ImportOptions,
    SharedByteBudget,
};

#[test]
fn custom_property_selection_is_opt_in_and_matches_source_prefixes() {
    assert!(!CustomPropertiesOptions::default().captures("studio:state"));
    assert!(CustomPropertiesOptions::CaptureAll.captures("studio:state"));
    let options = ImportOptions::new().with_option(CustomPropertiesOptions::PrefixAllowlist(vec![
        "studio:".into(),
        "render/".into(),
    ]));
    let selection = options.option::<CustomPropertiesOptions>().unwrap();
    assert!(selection.captures("studio:state"));
    assert!(selection.captures("render/pass"));
    assert!(!selection.captures("studio"));
    assert!(!selection.captures("Render/pass"));
}

#[test]
fn custom_property_caps_share_the_import_ledger_and_failed_charges_keep_capacity() {
    let limits = ImportLimits {
        max_custom_properties: 2,
        max_custom_property_bytes: 512,
        ..ImportLimits::default()
    };
    let bytes = SharedByteBudget::new(512);
    let budget = DecodeBudget::new(limits, bytes.clone());
    let other = bytes.reserve("decoded geometry", 384).unwrap();
    let oversized = budget.charge_custom_property(9, 512).unwrap_err();
    assert!(matches!(
        oversized.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "custom property bytes",
            ..
        }
    ));
    let over_total = budget.charge_custom_property(9, 128).unwrap_err();
    assert!(matches!(
        over_total.kind(),
        ImportErrorKind::LimitExceeded { .. }
    ));
    assert_eq!(bytes.used(), 384);
    drop(other);

    budget.charge_custom_property(9, 128).unwrap();
    assert!(bytes.used() >= 137);
    budget.charge_custom_property(2, 0).unwrap();
    let over_count = budget.charge_custom_property(1, 0).unwrap_err();
    assert!(matches!(
        over_count.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "custom properties",
            actual: 3,
            maximum: 2
        }
    ));
}
