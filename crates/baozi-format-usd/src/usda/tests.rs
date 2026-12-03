use std::borrow::Cow;
use std::cell::RefCell;
use std::mem::size_of;

use baozi_core::{ProgressCounter, Scene};
use baozi_import::{
    CancellationToken, DecodeBudget, FormatImporter, FormatInfo, ImportContext, ImportError,
    ImportErrorKind, ImportLimits, ImportOptions, Importer,
};

use crate::layer::{Layer, ListOp, MAX_VARIANT_DEPTH, Specifier, Value, field};

use super::{MAX_NESTING, lexer::Lexer, read};

const DECODED_BYTES: &str = "USDA test decoded bytes";

struct ParserTest<F>(F);

impl<F> FormatImporter for ParserTest<F>
where
    F: Fn(&[u8], &DecodeBudget, &ImportContext<'_>) -> Result<(), ImportError>
        + Send
        + Sync
        + 'static,
{
    fn info(&self) -> FormatInfo {
        FormatInfo::new("usda-parser-test", "USDA parser test", &["usda"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let budget = DecodeBudget::new(*ctx.limits(), ctx.budget()).with_resource(DECODED_BYTES);
        self.0(&bytes, &budget, ctx)?;
        Ok(Scene::default())
    }
}

fn run<F>(data: &[u8], options: &ImportOptions, action: F) -> Result<(), ImportError>
where
    ParserTest<F>: FormatImporter,
{
    Importer::default()
        .with_format(ParserTest(action))
        .read_bytes_with("layer.usda", data, options)?;
    Ok(())
}

fn parse<F>(data: &[u8], options: &ImportOptions, check: F) -> Result<(), ImportError>
where
    F: Fn(&Layer<'_>) + Send + Sync + 'static,
{
    run(
        data,
        options,
        move |bytes: &[u8], budget: &DecodeBudget, ctx: &ImportContext<'_>| {
            check(&read(bytes, budget, ctx, &|_| Ok(()))?);
            Ok(())
        },
    )
}

#[test]
fn reads_static_and_animated_specs_in_preorder() {
    let text = br#"#usda 1.0
(
    defaultPrim = "World"
    metersPerUnit = .01
    timeCodesPerSecond = 24
    upAxis = "Z"
)
def Xform "World" (
    kind = "component"
)
{
    uniform token[] xformOpOrder = ["xformOp:translate"]
    double3 xformOp:translate = (-0, 1.0e+1, -2.)
    double3 xformOp:translate.timeSamples = {
        24: None,
        12.5: (0, 1, 9),
        -0: (9, 9, 9),
        12.5: (0, 1, 2),
        0: (0, 0, 0),
    }
    def Mesh "Triangle"
    {
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        uniform token subdivisionScheme = "none"
        texCoord2f[] primvars:st = [(0, 0), (1, 0), (0, 1)] (interpolation = "vertex")
    }
    over "Extra"
    {
        def Scope "Inside" {}
    }
}
class "Schema" {}
"#;
    parse(text, &ImportOptions::default(), |layer| {
        assert_eq!(field(&layer.fields, "upAxis").and_then(Value::text), Some("Z"));
        assert_eq!(field(&layer.fields, "metersPerUnit").and_then(Value::number), Some(0.01));
        assert_eq!(layer.prims.iter().map(|prim| prim.parent).collect::<Vec<_>>(), [None, Some(0), Some(0), Some(2), None]);
        let root = &layer.prims[0];
        assert!(matches!(root.name, Cow::Borrowed("World")));
        assert_eq!(root.type_name, "Xform");
        assert_eq!(layer.prims[2].specifier, Specifier::Over);
        assert_eq!(layer.prims[2].type_name, "");
        assert_eq!(layer.prims[4].specifier, Specifier::Class);

        let offset = root.value("xformOp:translate").and_then(Value::sequence).unwrap();
        assert!(matches!(offset, [Value::Float(zero), Value::Float(10.0), Value::Float(-2.0)] if zero.is_sign_negative()));
        let Some(Value::Dictionary(samples)) = root.value("xformOp:translate.timeSamples") else {
            panic!("missing time samples");
        };
        assert_eq!(samples.len(), 3);
        assert_eq!(samples[0].0.number().unwrap().to_bits(), (-0.0f64).to_bits());
        assert!(matches!(&samples[0].1, Value::Tuple(items) if items[0].number() == Some(0.0)));
        assert!(matches!(&samples[1], (Value::Float(12.5), Value::Tuple(items)) if items[2].number() == Some(2.0)));
        assert!(matches!(samples[2], (Value::Float(24.0), Value::None)));
        let mesh = &layer.prims[1];
        assert_eq!(mesh.value("points").and_then(Value::as_vec3f_slice).unwrap().len(), 3);
        let uv = mesh.property("primvars:st").unwrap();
        assert!(matches!(uv.type_name, Cow::Borrowed("texCoord2f[]")));
        assert_eq!(field(&uv.fields, "interpolation").and_then(Value::text), Some("vertex"));
    }).unwrap();
}

#[test]
fn preserves_arcs_variants_and_property_targets() {
    let text = br#"#usda 1.0
(
    subLayers = [@base.usda@ (offset = 2; scale = 0.5)]
    relocates = {</Old>: </New>}
)
def Material "Mat" (
    prepend references = [@look.usda@</Material>, </Local> (offset = -3), @default.usda@<>]
    payload = None
    prepend variantSets = "look"
    variants = { string look = "light" }
)
{
    token outputs:surface.connect = </Mat/Shader.outputs:surface>
    prepend rel material:binding = [</Mat>]
    rel link.default = <../Target>
    token outputs:preview
    variantSet "look" = {
        "light" {
            string value = "braces {} <!-- are text"
            def Shader "VariantOnly" {}
        }
        "dark" (customData = { string nested = "[}" }) {}
    }
    def Shader "Shader" {}
}
"#;
    parse(text, &ImportOptions::default(), |layer| {
        let sublayers = field(&layer.fields, "subLayers").and_then(Value::sequence).unwrap();
        assert!(matches!(&sublayers[0], Value::Reference(arc) if arc.asset.as_deref() == Some("base.usda") && arc.target.is_none() && arc.offset == 2.0 && arc.scale == 0.5));
        assert!(matches!(field(&layer.fields, "relocates"), Some(Value::Dictionary(rows)) if matches!(&rows[0], (Value::Path(from), Value::Path(to)) if from == "/Old" && to == "/New")));
        assert_eq!(layer.prims.len(), 2);
        let material = &layer.prims[0];
        let references = &material.fields[0];
        assert_eq!(references.operation, Some(ListOp::Prepend));
        let references = references.value.sequence().unwrap();
        assert!(matches!(&references[0], Value::Reference(arc) if arc.asset.as_deref() == Some("look.usda") && arc.target.as_deref() == Some("/Material") && arc.offset == 0.0 && arc.scale == 1.0));
        assert!(matches!(&references[1], Value::Reference(arc) if arc.asset.is_none() && arc.target.as_deref() == Some("/Local") && arc.offset == -3.0));
        assert!(matches!(&references[2], Value::Reference(arc) if arc.asset.as_deref() == Some("default.usda") && arc.target.is_none()));
        assert!(matches!(field(&material.fields, "payload"), Some(Value::None)));
        assert!(matches!(field(&material.fields, "variants"), Some(Value::Dictionary(variants)) if variants[0].1.text() == Some("light")));
        assert_eq!(field(&material.fields, "variantSets").and_then(Value::text), Some("look"));
        let [look] = material.variant_sets.as_slice() else { panic!("missing look set") };
        assert_eq!(look.name, "look");
        let [light, dark] = look.variants.as_slice() else { panic!("missing look variants") };
        assert_eq!((&*light.selection, &*dark.selection), ("light", "dark"));
        assert_eq!(light.layer.prims[1].name, "VariantOnly");
        assert_eq!(light.layer.prims[0].value("value").and_then(Value::text), Some("braces {} <!-- are text"));
        assert!(matches!(field(&dark.layer.prims[0].fields, "customData"), Some(Value::Dictionary(rows))
            if matches!(rows.as_slice(), [(key, value)] if (key.text(), value.text()) == (Some("nested"), Some("[}")))));
        assert!(matches!(material.value("outputs:surface.connect"), Some(Value::Path(target)) if target == "/Mat/Shader.outputs:surface"));
        let binding = material.property("material:binding").unwrap();
        assert_eq!(binding.type_name, "rel");
        assert_eq!(binding.fields[0].name, "targetPaths");
        assert_eq!(binding.fields[0].operation, Some(ListOp::Prepend));
        assert!(binding.value.is_none());
        assert!(matches!(binding.fields[0].value.sequence(), Some([Value::Path(target)]) if target == "/Mat"));
        assert_eq!(material.value("link.default").and_then(Value::text), Some("../Target"));
        assert!(material.property("outputs:preview").unwrap().value.is_none());
    }).unwrap();
}

#[test]
fn decodes_strings_assets_and_typed_dictionary_values() {
    let text = br#"#usda 1.0 # banner
// comment before the layer metadata
(
    customLayerData = {
        bool enabled = YES
        dictionary nested = {
            string "note key" = '''first line
second "line"'''
        }
    }
)
def Scope 'Root' {
    string text = "\303\251\t\"quoted\" and \\"
    /* Block comment between properties. */
    asset image = @@@textures/a\@@@b@@@@
    asset literal = @textures\windows.png@
    bool [ ] flags = [false, 1, 'no']
    token word = "true"
    double point . timeSamples = { 0:inf, 1:nan, 2:-inf }
}
"#;
    parse(text, &ImportOptions::default(), |layer| {
        let Some(Value::Dictionary(data)) = field(&layer.fields, "customLayerData") else { panic!("missing layer dictionary") };
        assert!(matches!(&data[0], (Value::Text(key), Value::Bool(true)) if key == "enabled"));
        assert!(matches!(&data[1].1, Value::Dictionary(dict) if dict[0].1.text() == Some("first line\nsecond \"line\"")));
        let root = &layer.prims[0];
        assert!(matches!(root.value("text"), Some(Value::Text(Cow::Owned(text))) if text == "é\t\"quoted\" and \\"));
        assert!(matches!(root.value("image"), Some(Value::Asset(text)) if text == "textures/a@@@b@"));
        assert!(matches!(root.value("literal"), Some(Value::Asset(Cow::Borrowed(r"textures\windows.png")))));
        assert_eq!(root.property("flags").unwrap().type_name, "bool[]");
        assert!(matches!(root.value("flags").and_then(Value::sequence), Some([Value::Bool(false), Value::Bool(true), Value::Bool(false)])));
        assert!(matches!(root.value("word"), Some(Value::Text(text)) if text == "true"));
        let Some(Value::Dictionary(samples)) = root.value("point.timeSamples") else { panic!("missing time samples") };
        assert_eq!(samples[0].1.number(), Some(f64::INFINITY));
        assert!(samples[1].1.number().unwrap().is_nan());
        assert_eq!(samples[2].1.number(), Some(f64::NEG_INFINITY));
    }).unwrap();
}

#[test]
fn rounds_authored_float_and_half_values_before_widening() {
    let text = br#"#usda 1.0
def "Precision"
{
    point3f[] points = [(0.1, 16777217, -0)]
    half3[] scales.timeSamples = { 2: [(1.0004883, 1.0006, 5.96e-8)] }
    quath rotation = (0.3333, 0, 0, 1)
    half tooBig = 65520
    half tiny = -1e-99
    float tooNegative = -3.5e38
    double unrounded = 0.1
    int integer = 16777217
}
"#;
    parse(text, &ImportOptions::default(), |layer| {
        let prim = &layer.prims[0];
        let [x, y, z] = prim
            .value("points")
            .and_then(Value::as_vec3f_slice)
            .unwrap()[0];
        assert_eq!(f64::from(x), 0.10000000149011612);
        assert_eq!(y, 16777216.0);
        assert_eq!(z.to_bits(), (-0.0f32).to_bits());
        let Some(Value::Dictionary(samples)) = prim.value("scales.timeSamples") else {
            panic!("missing half samples");
        };
        let scale = samples[0].1.as_vec3f_slice().unwrap()[0].map(f64::from);
        assert_eq!(scale, [1.0, 1.0009765625, 5.960464477539063e-8]);
        assert_eq!(
            prim.value("rotation").unwrap().sequence().unwrap()[0].number(),
            Some(0.333251953125)
        );
        assert_eq!(
            prim.value("tooBig").and_then(Value::number),
            Some(f64::INFINITY)
        );
        assert_eq!(
            prim.value("tiny")
                .and_then(Value::number)
                .unwrap()
                .to_bits(),
            (-0.0f64).to_bits()
        );
        assert_eq!(
            prim.value("tooNegative").and_then(Value::number),
            Some(f64::NEG_INFINITY)
        );
        assert_eq!(prim.value("unrounded").and_then(Value::number), Some(0.1));
        assert_eq!(
            prim.value("integer").and_then(Value::integer),
            Some(16777217)
        );
    })
    .unwrap();
}

#[test]
fn packs_declared_array_shapes_and_preserves_generic_fallbacks() {
    let text = br#"#usda 1.0
(
    customLayerData = {
        int [ ] ints = [-2147483648, 2147483647]
        matrix4d[] matrices = [((1, 2, 3, 4), (5, 6, 7, 8), (9, 10, 11, 12), (13, 14, 15, 16))]
    }
)
def Scope "Values" {
    int64[] wide = [-9223372036854775808, +9223372036854775807]
    float[] single = [0.1, -inf]
    double[] doublePrecision = [0.1]
    texCoord2f[] uv = [(0.5, 1,)]
    quatf[] rotations = [(1, 2, 3, 4)]
    color3d[] colors = [(0.1, 0.25, 0.5)]
    int[] empty = []
    int[] mixed = [1, 2, 3, 4, true]
    int[] wideInt = [2147483648]
    float3[] wrongWidth = [(1, 2), (3, 4, 5)]
}
"#;
    parse(text, &ImportOptions::default(), |layer| {
        let Some(Value::Dictionary(data)) = field(&layer.fields, "customLayerData") else {
            panic!("missing customLayerData");
        };
        assert_eq!(data[0].1.as_i32_slice().unwrap(), [i32::MIN, i32::MAX]);
        assert_eq!(
            data[1].1.as_mat4d_slice().unwrap(),
            [std::array::from_fn(|index| (index + 1) as f64)]
        );
        let prim = &layer.prims[0];
        let get = |name| prim.value(name).unwrap();
        assert_eq!(get("wide").as_i64_slice().unwrap(), [i64::MIN, i64::MAX]);
        assert_eq!(
            get("single").as_f32_slice().unwrap(),
            [0.1, f32::NEG_INFINITY]
        );
        assert_eq!(get("doublePrecision").as_f64_slice().unwrap(), [0.1]);
        assert_eq!(get("uv").as_vec2f_slice().unwrap(), [[0.5, 1.0]]);
        assert_eq!(
            get("rotations").as_vec4f_slice().unwrap(),
            [[1.0, 2.0, 3.0, 4.0]]
        );
        assert_eq!(get("colors").as_vec3d_slice().unwrap(), [[0.1, 0.25, 0.5]]);
        assert!(get("empty").as_i32_slice().unwrap().is_empty());
        assert!(
            Value::Array(Vec::new())
                .as_mat4d_slice()
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            get("mixed").sequence().unwrap()[4],
            Value::Bool(true)
        ));
        assert_eq!(
            get("wideInt").sequence().unwrap()[0].integer(),
            Some(2147483648)
        );
        assert_eq!(
            get("wrongWidth").sequence().unwrap()[0]
                .sequence()
                .unwrap()
                .len(),
            2
        );
    })
    .unwrap();
}

#[test]
fn commits_only_retained_array_bytes_after_growth_and_fallback() {
    let source = format!(
        "#usda 1.0\ndef Scope \"Root\" {{ int[] packed = [{}0]; int[] mixed = [1,2,3,4,true] }}",
        "0,".repeat(1024),
    );
    run(
        source.as_bytes(),
        &ImportOptions::default(),
        |bytes: &[u8], budget: &DecodeBudget, ctx: &ImportContext<'_>| {
            let before = ctx.budget().used();
            let layer = read(bytes, budget, ctx, &|_| Ok(()))?;
            let prim = &layer.prims[0];
            let Some(Value::I32Array(packed)) = prim.value("packed") else {
                panic!("missing packed array");
            };
            let Some(Value::Array(mixed)) = prim.value("mixed") else {
                panic!("missing mixed array");
            };
            assert_eq!(packed.len(), 1025);
            assert_eq!(packed.capacity(), packed.len());
            let expected = layer.prims.capacity() * size_of::<crate::layer::Prim<'_>>()
                + prim.properties.capacity() * size_of::<crate::layer::Property<'_>>()
                + packed.capacity() * size_of::<i32>()
                + mixed.capacity() * size_of::<Value<'_>>();
            assert_eq!(ctx.budget().used() - before, expected as u64);
            Ok(())
        },
    )
    .unwrap();

    let prim_bytes = 4 * size_of::<crate::layer::Prim<'_>>() as u64;
    let array_bytes = 9 * size_of::<i32>() as u64;
    let options = ImportOptions::default().with_limits(
        ImportLimits::default()
            .with_max_total_bytes(source.len() as u64 + prim_bytes + array_bytes),
    );
    let error = run(
        source.as_bytes(),
        &options,
        move |bytes: &[u8], budget: &DecodeBudget, ctx: &ImportContext<'_>| {
            let before = ctx.budget().used();
            let error = read(bytes, budget, ctx, &|_| Ok(())).unwrap_err();
            assert_eq!(ctx.budget().used() - before, prim_bytes);
            Err(error)
        },
    )
    .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "OpenUSD decoded bytes",
            ..
        }
    ));
}

#[test]
fn keeps_local_preorder_and_authored_variant_metadata() {
    let text = br#"#usda 1.0
def Xform "Root" (
    kind = "component"
    variants = { string style = "chosen" }
    prepend variantSets = ["style"]
)
{
    variantSet "style" = {
        "other" {
            def Scope "Unselected" {}
        }
        "chosen" {
            double3 xformOp:translate = (1, 2, 3)
            uniform token[] xformOpOrder = ["xformOp:translate"]
            def Xform "VariantChild"
            {
                def Scope "Nested" {}
            }
        }
    }
    def Xform "LocalChild"
    {
        def Scope "LocalNested" {}
    }
}
def Scope "Next" {}
"#;
    parse(text, &ImportOptions::default(), |layer| {
        assert_eq!(
            layer
                .prims
                .iter()
                .map(|p| (p.name.as_ref(), p.parent))
                .collect::<Vec<_>>(),
            [
                ("Root", None),
                ("LocalChild", Some(0)),
                ("LocalNested", Some(1)),
                ("Next", None),
            ]
        );
        let root = &layer.prims[0];
        assert!(root.value("xformOp:translate").is_none());
        assert_eq!(root.fields[0].name, "kind");
        assert!(matches!(
            field(&root.fields, "variants"),
            Some(Value::Dictionary(entries))
                if matches!(entries.as_slice(), [(name, value)]
                    if (name.text(), value.text()) == (Some("style"), Some("chosen")))
        ));
        assert_eq!(root.fields[2].operation, Some(ListOp::Prepend));
        let [style] = root.variant_sets.as_slice() else {
            panic!("missing style set");
        };
        assert_eq!(style.name, "style");
        let [other, chosen] = style.variants.as_slice() else {
            panic!("missing style variants");
        };
        assert_eq!((&*other.selection, &*chosen.selection), ("other", "chosen"));
        assert_eq!(other.layer.prims[1].name, "Unselected");
        assert_eq!(other.layer.prims[1].parent, Some(0));
        let [opinion, child, nested] = chosen.layer.prims.as_slice() else {
            panic!("missing chosen variant subtree");
        };
        assert_eq!(opinion.specifier, Specifier::Over);
        assert!(opinion.name.is_empty() && opinion.type_name.is_empty());
        assert_eq!(opinion.parent, None);
        assert!(opinion.value("xformOp:translate").is_some());
        assert_eq!((&*child.name, child.parent), ("VariantChild", Some(0)));
        assert_eq!((&*nested.name, nested.parent), ("Nested", Some(1)));
    })
    .unwrap();
}

#[test]
fn validates_unselected_variant_bodies() {
    let text = br#"#usda 1.0
def "Root" (
    variants = { string style = "chosen" }
    prepend variantSets = "style"
) {
    variantSet "style" = {
        "chosen" {}
        "other" { int[] indices = [1 2] }
    }
}
"#;
    let error = parse(text, &ImportOptions::default(), |_| {}).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    let span = error.location().unwrap().byte_span.as_ref().unwrap();
    assert_eq!(&text[span.clone()], b"2");
}

#[test]
fn counts_variant_roots_and_children_across_all_branches() {
    let text = br#"#usda 1.0
def "Root" {
    variantSet "empty" = {}
    variantSet "style" = {
        "first" { def Scope "Child" {} }
        "second" { def Scope "Child" {} }
    }
}
def Scope "Sibling" {}
"#;
    let limits = ImportLimits::default().with_max_nodes(5);
    let options = ImportOptions::default().with_limits(limits);
    let error = parse(text, &options, |_| {}).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "USDA prims",
            maximum: 5,
            actual: 6,
        }
    ));
    let options = options.with_limits(limits.with_max_nodes(6));
    parse(text, &options, |_| {}).unwrap();
}

#[test]
fn keeps_overlapping_local_and_variant_opinions() {
    for local in [
        "def Scope \"Child\" {}",
        "float value = 7",
        "reorder nameChildren = [\"Child\"]",
    ] {
        let text = format!(
            r#"#usda 1.0
def "Root" (
    add variantSets = "style"
    variants = {{ string style = "chosen" }}
)
{{
    variantSet "style" = {{
        "chosen" {{
            float value.timeSamples = {{ 1: 1 }}
            def Scope "Child" {{}}
            def Scope "VariantOnly" {{}}
        }}
    }}
    {local}
}}
"#
        );
        parse(text.as_bytes(), &ImportOptions::default(), |layer| {
            let root = &layer.prims[0];
            assert!(field(&root.fields, "variants").is_some());
            assert!(root.value("value.timeSamples").is_none());
            assert!(layer.prims.iter().all(|prim| prim.name != "VariantOnly"));
            let style = &root.variant_sets[0];
            assert_eq!(style.name, "style");
            let branch = &style.variants[0];
            assert_eq!(branch.selection, "chosen");
            assert!(branch.layer.prims[0].value("value.timeSamples").is_some());
            assert_eq!(&*branch.layer.prims[1].name, "Child");
            assert_eq!(&*branch.layer.prims[2].name, "VariantOnly");
        })
        .unwrap();
    }
}

#[test]
fn bounds_variant_and_prim_nesting() {
    let text =
        b"#usda 1.0\ndef \"Root\" { variantSet \"style\" = { \"first\" { def \"Child\" {} } } }";
    let options = ImportOptions::default().with_limits(ImportLimits::default().with_max_depth(2));
    let error = parse(text, &options, |_| {}).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "USDA prim depth",
            actual: 3,
            maximum: 2,
        }
    ));

    let depth = MAX_VARIANT_DEPTH + 1;
    let text = format!(
        "#usda 1.0\ndef \"Root\" {{ {}{} }}",
        "variantSet \"style\" = { \"first\" { ".repeat(depth),
        "} } ".repeat(depth),
    );
    let error = parse(text.as_bytes(), &ImportOptions::default(), |_| {}).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "USDA variant nesting",
            actual,
            maximum,
        } if *actual == depth as u64 && *maximum == MAX_VARIANT_DEPTH as u64
    ));
}

#[test]
fn handles_multibyte_text_at_a_scan_boundary() {
    let prefix = "\u{feff}#usda 1.0\ndef Scope \"Root\" {\n string long = \"";
    let text = "a".repeat(4095 - prefix.len()) + "雪" + &"b".repeat(5000);
    let source = format!("{prefix}{text}\"\n}}\n");
    parse(source.as_bytes(), &ImportOptions::default(), move |layer| {
        assert_eq!(
            layer.prims[0].value("long").and_then(Value::text),
            Some(text.as_str())
        );
    })
    .unwrap();
}

#[test]
fn rejects_malformed_text_at_a_source_span() {
    for data in [
        &b"#usda 1.1\n"[..],
        b"#usda 1.0\n# invalid comment byte: \xff\n",
        b"#usda 1.0\n/* missing end",
        b"#usda 1.0\ndef Xform \"broken\" { string a = \"\"\"missing end }",
        b"#usda 1.0\ndef Mesh \"broken\" { int[] a = [1 2] }",
        b"#usda 1.0\ndef Scope \"broken\" { int64[] a = [-9223372036854775809] }",
        b"#usda 1.0\ndef Xform \"broken\" { double x = 1e+ }",
        b"#usda 1.0\ndef Xform \"broken\" { rel a = </Broken[> }",
        b"#usda 1.0\ndef Xform \"broken\" { double x.timeSamples = { nan: 0 } }",
        b"#usda 1.0\ndef Xform \"broken\" { variantSet \"a\" = { \"b\" { string t = [\"x\" } } }",
    ] {
        let error = parse(data, &ImportOptions::default(), |_| {}).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
            "{error}"
        );
        let span = error.location().unwrap().byte_span.as_ref().unwrap();
        assert!(span.end <= data.len(), "{error}");
    }
}

#[test]
fn enforces_prim_value_and_allocation_limits() {
    let prims = b"#usda 1.0\ndef Xform \"Root\" {\n def Xform \"Child\" {}\n}\n";
    for (limits, resource) in [
        (ImportLimits::default().with_max_depth(1), "USDA prim depth"),
        (ImportLimits::default().with_max_nodes(1), "USDA prims"),
        (
            ImportLimits::default().with_max_total_bytes(prims.len() as u64 + 1),
            DECODED_BYTES,
        ),
    ] {
        let error =
            parse(prims, &ImportOptions::default().with_limits(limits), |_| {}).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: actual, .. } if *actual == resource),
            "{error}"
        );
    }

    let deep_value = format!(
        "#usda 1.0\ndef Scope \"Root\" {{\n int[] value = {}1{}\n}}\n",
        "[".repeat(MAX_NESTING + 1),
        "]".repeat(MAX_NESTING + 1)
    );
    let error = parse(deep_value.as_bytes(), &ImportOptions::default(), |_| {}).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "USDA value nesting",
            ..
        }
    ));

    let escaped = format!("#usda 1.0\n(\"{}\")\n", "\\n".repeat(5000));
    let options = ImportOptions::default()
        .with_limits(ImportLimits::default().with_max_total_bytes(escaped.len() as u64 + 1));
    let error = parse(escaped.as_bytes(), &options, |_| {}).unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: DECODED_BYTES, actual, .. } if *actual == (escaped.len() + 10000) as u64)
    );
}

#[test]
fn polls_cancellation_within_long_token_scans() {
    let source = format!(
        "#usda 1.0\ndef /*{}*/ Scope \"Root\" {{}}\n",
        "x".repeat(64 * 1024)
    );
    let cancellation = CancellationToken::default();
    let options = ImportOptions::default().with_cancellation(cancellation.clone());
    let error = run(
        source.as_bytes(),
        &options,
        move |bytes: &[u8], budget: &DecodeBudget, ctx: &ImportContext<'_>| {
            let progress = RefCell::new(ProgressCounter::new(bytes.len() as u64, 4096, 20));
            let mut lex = Lexer::new(bytes, budget, ctx, &progress, &|_| Ok(()))?;
            let first = lex.next()?;
            assert_eq!(lex.raw(first), b"def");
            cancellation.cancel();
            let Err(error) = lex.next() else {
                panic!("lexer returned a token after cancelling a long scan");
            };
            Err(error)
        },
    )
    .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}
