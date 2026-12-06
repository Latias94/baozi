use super::*;

#[test]
fn standalone_contact_preview_respects_the_analysis_memory_budget() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    for (count, z) in [(4_000, 0.0), (1, 0.002)] {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0_f32, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]].into(),
        );
        primitive.indices = Some([0, 1, 2].repeat(count));
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let node = scene.add_root_node(Node::new());
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    Exporter::default()
        .export_to_file(dir.join("triangles.glb"), &scene)
        .unwrap();

    for pose in [&[][..], &["--pose-at", "0"]] {
        let render = |mode, memory| {
            report(
                &run(
                    dir,
                    &[
                        &[
                            "render",
                            "triangles.glb",
                            "triangles.png",
                            "--mode",
                            mode,
                            "--size",
                            "16",
                            "--max-memory-mb",
                            memory,
                            "--json",
                        ][..],
                        pose,
                    ]
                    .concat(),
                ),
                0,
            )
        };
        assert_eq!(
            render("clay", "1")["outputs"][0]["coverage"]["rendered_triangles"],
            4_001
        );
        let roomy = render("contact", "8");
        assert_eq!(
            roomy["outputs"][0]["contacts"]["status_counts"]["near_gap"],
            1
        );
        let tight = render("contact", "1");
        let contacts = &tight["outputs"][0]["contacts"];
        assert_eq!(contacts["status_counts"]["unknown"], 1);
        assert_eq!(contacts["incomplete"], true);
        assert_eq!(contacts["pairs"][0]["unknown_reason"], "budget_exceeded");
    }

    // Larger geometry also fails the preview allocation gate on the same small canvas.
    scene.meshes[0].primitives[0].indices = Some([0, 1, 2].repeat(50_000));
    Exporter::default()
        .export_to_file(dir.join("too-large.glb"), &scene)
        .unwrap();
    let rejected = run(
        dir,
        &[
            "render",
            "too-large.glb",
            "rejected.png",
            "--mode",
            "contact",
            "--size",
            "16",
            "--max-memory-mb",
            "1",
        ],
    );
    assert_exit(&rejected, 1);
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("preview memory_bytes budget exceeded")
    );
    assert!(!dir.join("rejected.png").exists());
}

#[test]
fn renders_shaded_and_contact_pngs_for_build_and_standalone_assets() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut model = mating_boxes(0.001, false);
    model["materials"]["surface"] = json!({
        "metallic_roughness_texture": {"texture": "orm"},
        "normal_texture": {"texture": "normal"},
        "occlusion_texture": {"texture": "orm"}
    });
    model["textures"] = json!({
        "orm": {"kind": "metallic_roughness", "width": 8, "height": 8,
                "metallic": 0.5, "roughness": 0.5, "occlusion": 0.8},
        "normal": {"kind": "normal_map", "width": 8, "height": 8,
                   "height_source": {"kind": "sine", "cycles": [1, 1]}}
    });
    model["roots"][0]["material"] = json!("surface");
    recipe(dir, &model);
    let built = report(
        &build(
            dir,
            "preview.glb",
            &[
                "--lint",
                "--check-contacts",
                "--render",
                "build.png",
                "--mode",
                "shaded,contact",
                "--view",
                "iso",
                "--size",
                "96",
                "--near-gap",
                "0.002",
            ],
        ),
        0,
    );
    assert_eq!(built["renders"][0]["mode"], "shaded");
    assert!(
        built["renders"][0]["coverage"]["textured_triangles"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(
        built["renders"][1]["contacts"]["pairs"][0]["exempted_mating"],
        true
    );
    assert_eq!(built["lint"]["contacts"], built["renders"][1]["contacts"]);
    let narrow = report(
        &build(
            dir,
            "narrow.glb",
            &[
                "--lint",
                "--check-contacts",
                "--render",
                "narrow.png",
                "--mode",
                "contact",
                "--size",
                "96",
                "--near-gap",
                "0.0005",
                "--pose-at",
                "0.5",
                "--dry-run",
            ],
        ),
        0,
    );
    assert_eq!(narrow["lint"]["contacts"]["status_counts"]["disjoint"], 1);
    assert_eq!(
        narrow["renders"][0]["contacts"]["status_counts"]["disjoint"],
        1
    );
    assert_eq!(narrow["lint"]["contacts"], narrow["renders"][0]["contacts"]);

    let rendered = report(
        &run(
            dir,
            &[
                "render",
                "preview.glb",
                "preview.png",
                "--mode",
                "shaded,contact",
                "--view",
                "iso",
                "--size",
                "96",
                "--json",
            ],
        ),
        0,
    );
    assert_eq!(
        rendered["outputs"][1]["contacts"]["pairs"][0]["exempted_mating"],
        false
    );
    let standalone = report(
        &run(
            dir,
            &[
                "lint",
                "preview.glb",
                "--check-contacts",
                "--warn-on-near-gap",
                "--json",
            ],
        ),
        0,
    );
    assert_eq!(standalone["contacts"]["status_counts"]["near_gap"], 1);
    assert!(
        standalone["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["code"] == "contact.near_gap" && finding["severity"] == "warning"
            })
    );
    for prefix in ["build", "preview"] {
        for mode in ["shaded", "contact"] {
            assert!(
                fs::read(dir.join(format!("{prefix}-{mode}.png")))
                    .unwrap()
                    .starts_with(b"\x89PNG\r\n\x1a\n")
            );
        }
    }
}
