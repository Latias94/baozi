use std::path::Path;
use std::process::Command;

use serde_json::Value;

#[test]
fn standard_recipes_pass_the_contact_gate() {
    let temp = tempfile::tempdir().unwrap();
    let recipes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/recipes");
    for name in [
        "reverse_hybrid_camera_body",
        "std_fasteners",
        "std_spur_gear",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
            .current_dir(temp.path())
            .arg("build")
            .arg(recipes.join(format!("{name}.bzi")))
            .args([
                "--dry-run",
                "--lint",
                "--check-contacts",
                "--json",
                "--out",
                "test.glb",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let contacts = &report["lint"]["contacts"];
        assert_eq!(contacts["status_counts"]["intersecting"], 0, "{name}");
        assert_eq!(contacts["status_counts"]["unknown"], 0, "{name}");
        assert_eq!(contacts["incomplete"], false, "{name}");
        if name == "reverse_hybrid_camera_body" {
            assert_eq!(contacts["status_counts"]["contact"], 11);
        }
        assert_eq!(report["written_files"], serde_json::json!([]));
    }
}
