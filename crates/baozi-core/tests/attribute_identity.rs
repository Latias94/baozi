use std::collections::{BTreeSet, HashSet};

use baozi_core::{
    AttributeSemanticRef, CustomAttributeSemantic, NamespacedName, NamespacedNameError,
};

#[test]
fn custom_identity_keeps_literal_source_case_and_punctuation() {
    let names = [
        "source:_TEMPERATURE",
        "source:_temperature",
        "source:Temperature",
        "source:temperature",
        "source:face.texcoord[0]:α/β",
    ];
    let keys: Vec<_> = names
        .map(|name| CustomAttributeSemantic::new(name).unwrap())
        .into();
    assert_eq!(keys.iter().collect::<HashSet<_>>().len(), 5);
    assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), 5);
    for (key, (source, local)) in keys.iter().zip(names.into_iter().zip([
        "_TEMPERATURE",
        "_temperature",
        "Temperature",
        "temperature",
        "face.texcoord[0]:α/β",
    ])) {
        assert_eq!(key.as_str(), source);
        assert_eq!(key.namespace(), "source");
        assert_eq!(key.local_name(), local);
        let read = AttributeSemanticRef::Custom(source);
        assert_eq!(read.namespace(), Some("source"));
        assert_eq!(read.local_name(), Some(local));
    }
    assert_eq!(AttributeSemanticRef::Normal.namespace(), None);
    assert_eq!(AttributeSemanticRef::Normal.local_name(), None);
}

#[test]
fn custom_keys_keep_controlled_namespaces_and_existing_encoded_text_limit() {
    for name in [
        "",
        "Temperature",
        ":Temperature",
        "source:",
        "Source:Temperature",
        "vendor..ext:Temperature",
        "vendor.-ext:Temperature",
        "vendor.ext-:Temperature",
        "vendor/ext:Temperature",
        "source:Temperature\n",
        "source:Temperature\0",
    ] {
        assert!(
            CustomAttributeSemantic::new(name).is_err(),
            "accepted {name:?}"
        );
    }
    assert!(CustomAttributeSemantic::new("vendor.ext:_Temperature").is_ok());
    assert!(CustomAttributeSemantic::new(format!("a:{}", "é".repeat(31))).is_ok());
    assert_eq!(
        CustomAttributeSemantic::new(format!("a:{}x", "é".repeat(31))),
        Err(NamespacedNameError::TooLong { maximum: 64 }),
    );
    for name in [
        "source:_TEMPERATURE",
        "source:Temperature",
        "source:face.texcoord[0]",
        "source:temperature:unit",
    ] {
        assert!(
            NamespacedName::new(name).is_err(),
            "relaxed ordinary ID {name:?}"
        );
    }
    assert!(NamespacedName::new("source:temperature").is_ok());
}
