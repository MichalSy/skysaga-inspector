use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "skysaga-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn write(&self, file: &str, data: impl AsRef<[u8]>) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const GEO: &str = "Bundled/36731/GeoData.json";
const ENTITIES: &str = "Bundled/36731/Entities.json";
const DER_QUEST: &str = "Servers/Alpha10/SkySaga.Game/Data/JobChallenges.json";
const DER_VENDOR: &str = "Servers/Alpha10/SkySaga.Game/Data/QuestVendors.json";

#[test]
fn inventory_and_quest_chain_keep_provenance_and_stable_ids() {
    let original = Fixture::new();
    let reference = Fixture::new();
    original.write("Client/version.txt", b"36731\r\nignored");
    original.write("Client/Data/sample.BPC", b"not a format proof");
    original.write(
        "Client/Data/Entities.json",
        b"do not parse as reference data",
    );
    reference.write(GEO, json!({
        "JobChallenges": [{"Name":"Tee", "Chain":{"NextChallengeInChain":"Fehlt"}, "Awards":{"LootTable":"Gewinn"}}],
        "Adventures": [], "RewardMail": [],
        "Resources":[{"Name":"Tasse", "IsInventoryItem":true, "EntityBlueprint":"Modell"}],
        "LootTables":[{"Name":"Gewinn", "Entries":[{"LootTableOrList":{"LootList":"Tassen"}}]}],
        "LootLists":[{"Name":"Tassen", "Entries":[{"ItemSpec":{"Resource":"Tasse"}}]}],
    }).to_string());
    reference.write(
        ENTITIES,
        json!({"Entities":[{"Name":"Npc"}, {"Name":"Modell"}]}).to_string(),
    );
    reference.write(
        DER_QUEST,
        json!([{"Name": "Tee", "HandInToNpc":"Npc"}]).to_string(),
    );
    reference.write(
        DER_VENDOR,
        json!({"Vendors":[{"Name":"Teeladen", "Entity":"Npc", "Quests":["Tee"]}]}).to_string(),
    );
    let first = build(&original.0, Some(&reference.0)).unwrap();
    let inventory = first
        .assets
        .iter()
        .find(|a| a.kind == AssetKind::Container)
        .unwrap();
    assert_eq!(first.build, Some(REFERENCE_BUILD));
    assert_eq!(inventory.source.kind, SourceKind::Original);
    assert_eq!(inventory.status, AssetStatus::Inventoried);
    assert_eq!(inventory.size_bytes, Some(18));
    assert!(inventory.data.is_none());
    let bundle_quest = first
        .assets
        .iter()
        .find(|a| a.kind == AssetKind::Quest && a.source.kind == SourceKind::ReferenceBundle)
        .unwrap();
    let mut current = bundle_quest;
    for kind in [
        AssetKind::LootTable,
        AssetKind::LootList,
        AssetKind::Item,
        AssetKind::Entity,
    ] {
        let link = current
            .references
            .iter()
            .find(|r| r.target_kind == kind)
            .unwrap();
        assert_eq!(link.status, ReferenceStatus::Resolved);
        assert_eq!(link.source.pointer.as_deref(), Some(link.pointer.as_str()));
        let rel = link
            .pointer
            .strip_prefix(current.source.pointer.as_deref().unwrap())
            .unwrap();
        assert_eq!(
            current.data.as_ref().unwrap().pointer(rel).unwrap(),
            &json!(link.target_key)
        );
        current = first
            .assets
            .iter()
            .find(|a| a.id == link.target_ids[0])
            .unwrap();
        assert_eq!(current.kind, kind);
    }
    assert!(
        bundle_quest
            .references
            .iter()
            .any(|r| r.target_key == "Fehlt" && r.status == ReferenceStatus::Missing)
    );
    let derived_quest = first
        .assets
        .iter()
        .find(|a| a.source.path == DER_QUEST)
        .unwrap();
    assert_eq!(
        derived_quest.references[0].status,
        ReferenceStatus::Resolved
    );
    let vendor = first
        .assets
        .iter()
        .find(|a| a.source.path == DER_VENDOR)
        .unwrap();
    assert_eq!(
        vendor
            .references
            .iter()
            .find(|r| r.target_kind == AssetKind::Quest)
            .unwrap()
            .target_ids,
        [derived_quest.id.clone()]
    );
    reference.write(
        ENTITIES,
        json!({"Entities":[{"Name":"Modell"},{"Name":"Npc"},{"Name":"Npc"}]}).to_string(),
    );
    let second = build(&original.0, Some(&reference.0)).unwrap();
    let reordered = second.assets.iter().find(|a| a.id == current.id).unwrap();
    assert_ne!(current.source.pointer, reordered.source.pointer);
    assert!(
        second
            .assets
            .iter()
            .find(|a| a.id == derived_quest.id)
            .unwrap()
            .references
            .iter()
            .any(|r| r.status == ReferenceStatus::Ambiguous && r.target_ids.len() == 2)
    );
}

#[test]
fn bad_json_limits_and_mismatched_build_do_not_block_inventory() {
    let original = Fixture::new();
    let reference = Fixture::new();
    original.write("version.txt", b"36731");
    original.write("Data/sample.bpc", b"unread payload");
    reference.write(GEO, b"{");
    reference.write(
        ENTITIES,
        json!({ "Entities": [null, {"Name":"StillVisible"}] }).to_string(),
    );
    let result = build(&original.0, Some(&reference.0)).unwrap();
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.source.path == GEO && d.message.contains("JSON"))
    );
    assert!(result.assets.iter().any(|a| a.key == "StillVisible"));
    assert_eq!(
        read_limited(&original.0, "version.txt", 4)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
    original.write("version.txt", b"38328");
    let mismatch = build(&original.0, Some(&reference.0)).unwrap();
    assert_eq!(mismatch.build, Some(38328));
    assert!(
        mismatch
            .assets
            .iter()
            .all(|a| a.source.kind == SourceKind::Original)
    );
    assert!(
        mismatch
            .diagnostics
            .iter()
            .any(|d| d.message.contains("passt nicht"))
    );
}

#[cfg(unix)]
#[test]
fn rejects_links_below_roots() {
    use std::os::unix::fs::symlink;
    let original = Fixture::new();
    let reference = Fixture::new();
    original.write("version.txt", b"36731");
    original.write("Data/sample.bpc", b"unread payload");
    symlink(&original.0, original.0.join("loop")).unwrap();
    symlink(&original.0, reference.0.join("Bundled")).unwrap();
    let result = build(&original.0, Some(&reference.0)).unwrap();
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.source.path == "loop" && d.message.contains("Link"))
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.source.path == GEO && d.message.contains("Link"))
    );
    assert_eq!(result.assets.len(), 2);
}
