use skysaga_inspector::{AssetKind, AssetStatus, ReferenceStatus, build_catalog};
use std::{path::Path, process::Command};

#[test]
fn published_demo_has_a_resolved_quest_chain() {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/demo");
    let catalog = build_catalog(&demo.join("original"), Some(&demo.join("reference"))).unwrap();
    assert_eq!(catalog.build, Some(36731));
    assert!(catalog.assets.iter().any(|asset| {
        asset.kind == AssetKind::Container
            && asset.status == AssetStatus::Inventoried
            && asset.data.is_none()
    }));
    let chain = [
        ("DemoQuest", "DemoReward"),
        ("DemoReward", "DemoList"),
        ("DemoList", "DemoItem"),
        ("DemoItem", "DemoEntity"),
    ];
    for (from, to) in chain {
        assert!(
            catalog
                .assets
                .iter()
                .filter(|asset| asset.key == from)
                .any(|asset| {
                    asset.references.iter().any(|reference| {
                        reference.target_key == to && reference.status == ReferenceStatus::Resolved
                    })
                }),
            "missing link: {from} -> {to}"
        );
    }
}

#[test]
fn cli_emits_parseable_json() {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/demo");
    let result = Command::new(env!("CARGO_BIN_EXE_skysaga-inspector"))
        .arg("--original")
        .arg(demo.join("original"))
        .arg("--reference")
        .arg(demo.join("reference"))
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(output["build"], 36731);
    assert!(
        output["assets"]
            .as_array()
            .is_some_and(|assets| !assets.is_empty())
    );
}
