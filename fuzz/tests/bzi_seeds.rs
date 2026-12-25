#[path = "bzi_support/check.rs"]
mod check;
#[path = "bzi_support/format.rs"]
mod format;
#[path = "bzi_support/input.rs"]
mod input;

#[test]
fn check_seeds_exercise_both_phases_and_recovery() {
    let cases: &[(&[u8], bool)] = &[
        (
            b"bzi 1\nparam x:int=1\nassert x > 0\np=box(1, 2, 3)\nroot {source:p}",
            true,
        ),
        (b"bzi 1\nparam x:int=0\nassert x > 0", false),
        (b"bzi 1\nparams {} + 1", false),
        (b"bzi 1\nparams {}[0]", false),
        (
            b"bzi 1\nif false { let invalid = 10mm + 1 }\nfor i in 0..0 { let bad: bool=1m }",
            false,
        ),
        (b"bzi 1\nbad = &\nparam n:int=2\np=box(1,\n", false),
        (b"bzi 1\np = box($ # before (\n(1 + # )\n2), 2, 3)", true),
        (
            b"bzi 1\np = box {\"si\\u007ae\": [for i in 1..4 { i }]}",
            true,
        ),
    ];
    for (source, valid) in cases {
        let report = check::run(source).unwrap();
        assert_eq!(report.lowered_digest.is_some(), *valid, "{report:#?}");
    }
    assert!(check::run(&[0xff]).is_none());
}

#[test]
fn format_seeds_preserve_anchors_frozen_expressions_and_typed_overrides() {
    let cases: &[&[u8]] = &[
        b"bzi 1",
        b"\xef\xbb\xbfbzi 1\r\np=box(1 # comma\n,2,$(1+\n2)) // suffix",
        b"bzi 1\np=box($ // before (\n(1+# )\n2),2,3)\nroot{source:p}",
        b"bzi 1\nparam n:uint=1\noverride n=uint(8)\nparam x:float=0.0\noverride x=float(-0.0)",
        b"bzi 1\nparam ok:bool=false\nassert ok,\"set ok\"\nif ok{# empty\n}else {}",
        b"bzi 1\nfn f(n:int)->int {n +1}\nfor i in 0..2{b{i}=box(f(i),2,3)}",
        b"bzi 1\nfor i in 1..2{lug{i}2.a=box(1,2,3)}\nroot {source: lug12.a}",
        b"bzi 1\npart measure()->float {local=box(1,1,1); 1.0}\nparam w:float=measure()\nout=box($w,1,1)",
        b"bzi 1\np=box(1,2,,",
    ];
    for source in &cases[..cases.len() - 1] {
        assert!(format::run(source).is_some(), "{source:?}");
    }
    assert!(format::run(cases[cases.len() - 1]).is_none());
    assert!(format::run(&[0xff]).is_none());
}
