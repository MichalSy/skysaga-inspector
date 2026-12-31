use skysaga_inspector::quest_content::{Localizations, QuestContentIndex};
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

#[test]
fn demo_loads_media_metadata_and_user_translations() {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/demo");
    let catalog = build_catalog(&demo.join("original"), Some(&demo.join("reference"))).unwrap();
    let find = |kind, key| {
        catalog
            .assets
            .iter()
            .find(|a| a.kind == kind && a.key == key)
            .unwrap()
    };
    assert_eq!(
        find(AssetKind::Model, "DemoModel").data.as_ref().unwrap()["VoxelOccupancy"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(
        find(AssetKind::UiStyle, "DemoPanel")
            .data
            .as_ref()
            .unwrap()
            .as_str()
            .unwrap()
            .contains("#66e1bd")
    );
    let event = find(AssetKind::AudioEvent, "DemoEvent");
    assert_eq!(event.references[0].status, ReferenceStatus::Resolved);
    assert_eq!(event.references[0].target_kind, AssetKind::AudioBank);
    let texts = Localizations::load(&demo.join("translation-de.json")).unwrap();
    let content = QuestContentIndex::with_localizations(&catalog, &texts);
    let quest = catalog
        .assets
        .iter()
        .filter_map(|a| content.quest(a))
        .find(|q| q.title_localized)
        .unwrap();
    assert_eq!(quest.title, "Die erste Lieferung");
    assert!(
        quest
            .rewards
            .iter()
            .any(|r| r.key == "DemoItem" && r.status == ReferenceStatus::Resolved)
    );
    assert_eq!(
        content
            .item(find(AssetKind::Item, "DemoItem"))
            .unwrap()
            .name,
        "Versiegeltes Paket"
    );
}
