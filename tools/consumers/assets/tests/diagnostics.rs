use std::{
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_distinguishes_import_and_postprocess_limits_without_repeating_sources() {
    let fixture = Fixture(std::env::temp_dir().join(format!(
        "baozi-diagnostics-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    )));
    std::fs::create_dir(&fixture.0).unwrap();
    std::fs::write(
        fixture.0.join("quad.obj"),
        b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 1\nf 1 2 3 4\n",
    )
    .unwrap();
    for flag in [
        "--max-work-units",
        "--postprocess-actions",
        "--postprocess-bytes",
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_baozi-asset-consumer"))
            .arg(&fixture.0)
            .args([
                "quad.obj",
                "--assume-standard-space",
                "--normal-intent",
                "flat",
                flag,
                "1",
            ])
            .output()
            .unwrap();
        assert!(!result.status.success());
        let diagnostic = String::from_utf8(result.stderr).unwrap();
        if flag == "--max-work-units" {
            assert!(!diagnostic.contains("postprocess budgets:"), "{diagnostic}");
        } else {
            assert!(diagnostic.contains("postprocess budgets:"), "{diagnostic}");
            assert!(
                diagnostic.contains("--postprocess-actions or --postprocess-bytes"),
                "{diagnostic}"
            );
            assert!(!diagnostic.contains("--max-work-units"), "{diagnostic}");
        }
        let messages: Vec<_> = diagnostic
            .lines()
            .filter_map(|line| {
                line.strip_prefix("asset processing failed: ")
                    .or_else(|| line.strip_prefix("caused by: "))
            })
            .collect();
        for (index, message) in messages.iter().enumerate() {
            assert!(
                !messages[..index]
                    .iter()
                    .any(|previous| previous.contains(message)),
                "{diagnostic}"
            );
        }
    }
}
