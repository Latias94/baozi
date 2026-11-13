use super::super::schema::{Text, mesh};
use crate::json_syntax::tests::inspect_admission;
use crate::source_map::{SourceEntityId, SourceEntityKind, SourcePayloadKind, SourcePayloadSite};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn streamed_declarations_keep_exact_integers_defaults_and_borrowed_text() -> TestResult {
    inspect_admission(
        br#"{
        "asset":{"version":"2.0"},
        "buffers":[{"byteLength":9007199254740993.0,"uri":"mesh.bin"}],
        "nodes":[{"name":"borrowed"},{"name":"escaped\u0020name"}],
        "meshes":[{"primitives":[{"attributes":{"TEXCOORD_0":0,"POSITION":0}}]}],
        "accessors":[{"count":0,"componentType":5126,"type":"VEC3","min":[1,true,3]}]
    }"#,
        |ctx, _, declarations| {
            let tables = &declarations.tables;
            assert_eq!(tables.buffers[0].byte_length, 9007199254740993);
            assert!(matches!(
                tables.nodes[0].name,
                Some(Text::Borrowed("borrowed"))
            ));
            assert!(matches!(tables.nodes[1].name, Some(Text::Decoded(_))));
            assert_eq!(
                tables.nodes[1].name.as_ref().unwrap().as_str(),
                "escaped name"
            );
            assert_eq!(tables.nodes[0].translation, [0.; 3]);
            assert_eq!(tables.nodes[0].rotation, [0., 0., 0., 1.]);
            assert_eq!(tables.nodes[0].scale, [1.; 3]);
            assert_eq!(tables.accessors[0].min.as_ref().unwrap().len, 0);
            let primitive = &tables.meshes[0].primitives[0];
            assert_eq!(primitive.attributes.len(), 2);
            assert!(
                primitive
                    .attributes
                    .contains_key(&mesh::Semantic::Positions)
            );
            let range = tables.nodes[0].source_range.raw_range();
            assert_eq!(
                &ctx.primary_bytes()[range.start as usize..range.end as usize],
                br#"{"name":"borrowed"}"#
            );
        },
    )
}

#[test]
fn local_payload_issues_preserve_following_sources_and_opaque_grammar() -> TestResult {
    inspect_admission(br#"{
        "asset":{"version":"2.0"},
        "extensions":{"KHR_lights_punctual":{"lights":[
            {"name":"omitted\u0020name","type":"point","intensity":-1},
            {"type":17,"extras":{"after":"bad type"},"spot":{"unknown":true}}
        ]}},
        "nodes":[{"extensions":{"KHR_lights_punctual":{"light":"invalid","extras":3}}}],
        "materials":[{"extensions":{
            "KHR_materials_emissive_strength":{"emissiveStrength":-1,"extras":{"after":"bad factor"}},
            "KHR_materials_clearcoat":{"clearcoatFactor":2,"clearcoatTexture":{"index":0,"extras":4}},
            "KHR_materials_sheen":{"sheenColorFactor":[0,0.5,1]}
        }}]
    }"#, |ctx, payloads, declarations| {
        let tables = &declarations.tables;
        let light = tables.lights[0].value.as_ref().ok().unwrap();
        assert!(light.name.unwrap().escaped);
        assert_eq!(light.name.unwrap().content, br#"omitted\u0020name"#);
        assert_eq!(light.intensity, -1.);
        assert!(tables.lights[1].value.is_err());
        assert!(tables.nodes[0].punctual_light.as_ref().unwrap().value.is_err());
        let material = &tables.materials[0];
        let strength = material.emissive_strength.as_ref().unwrap();
        assert!(strength.value.is_err());
        let range = strength.source_range.raw_range();
        assert_eq!(&ctx.primary_bytes()[range.start as usize..range.end as usize], br#"{"emissiveStrength":-1,"extras":{"after":"bad factor"}}"#);
        assert!(material.clearcoat.as_ref().unwrap().value.is_err());
        assert_eq!(material.sheen.as_ref().unwrap().value.as_ref().ok().unwrap().color, [0.,0.5,1.]);
        let owner = SourceEntityId { kind: SourceEntityKind::Material, parent_index: None, source_index: 0 };
        let extras = payloads.payloads_for(owner).iter().find(|payload| payload.site == SourcePayloadSite::ClearcoatTexture && payload.kind == SourcePayloadKind::Extras).unwrap();
        let range = extras.value_range.raw_range();
        assert_eq!(&ctx.primary_bytes()[range.start as usize..range.end as usize], b"4");
    })
}

#[test]
fn oversized_bounds_stay_unsuitable_without_converting_their_numbers() -> TestResult {
    inspect_admission(
        br#"{
        "asset":{"version":"2.0"},
        "accessors":[{"count":0,"componentType":5126,"type":"VEC3",
            "min":[1e999,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]}]
    }"#,
        |_, _, declarations| {
            assert_eq!(
                declarations.tables.accessors[0].min.as_ref().unwrap().len,
                0
            );
        },
    )
}
