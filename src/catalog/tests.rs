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

#[test]
fn model_clips_preserve_sources_and_do_not_mix_similar_keys() {
    let original = Fixture::new();
    let reference = Fixture::new();
    original.write("Client/version.txt", "36731");
    reference.write(
        GEO,
        json!({
            "ExportedMeshInfos": [{"Name":"o_demo"}, {"Name":"o_demo_A"}, {"Name":"o_empty"}],
            "ExportedEntityInfos": [
                {"Name":"demo", "Mesh":"o_demo", "AnimSet":"a_demo"},
                {"Name":"demo_copy", "Mesh":"o_demo", "AnimSet":"a_demo"},
                {"Name":"other", "Mesh":"o_demo", "AnimSet":"a_missing"}
            ],
            "ExportedAnimInfos": [
                {"Name":"a_demo", "Anims":[{"Name":"wave","Clips":[{"Name":"one","Length":1.5}]}]},
                {"Name":"o_demo_A", "Anims":[{"Name":"idle"}]},
                {"Name":"o_empty","Anims":[]}
            ]
        })
        .to_string(),
    );
    let catalog = build(&original.0, Some(&reference.0)).unwrap();
    let links = |key: &str| {
        &catalog
            .assets
            .iter()
            .find(|a| a.kind == AssetKind::Model && a.key == key)
            .unwrap()
            .references
    };
    assert_eq!(links("o_demo").len(), 2);
    let set = &links("o_demo")[0];
    assert_eq!(set.status, ReferenceStatus::Resolved);
    assert_eq!(set.target_key, "a_demo");
    assert_eq!(
        set.source.pointer.as_deref(),
        Some("/ExportedEntityInfos/0/AnimSet")
    );
    assert_eq!(links("o_demo")[1].status, ReferenceStatus::Missing);
    assert_eq!(links("o_demo_A").len(), 1);
    assert_eq!(links("o_demo_A")[0].target_key, "o_demo_A");
    assert!(links("o_empty").is_empty());
}

/// Kleines unkomprimiertes BPC mit einem texturierten Dreieck. Die
/// IDs sind frei gewählt. Die Materialvariante liegt separat in .high.
fn demo_mesh_bank() -> Vec<u8> {
    fn put(dst: &mut [u8], i: usize, n: u32) {
        dst[i..i + 4].copy_from_slice(&n.to_le_bytes());
    }
    let mut actor = vec![0; 448];
    actor[136..140].copy_from_slice(&[1, 0, 1, 1]);
    for (offset, n) in [
        (24, 240),
        (240, 280),
        (288, 400),
        (320, 416),
        (328, 3),
        (400, 2),
        (432, 5),
    ] {
        put(&mut actor, offset, n);
    }
    let mut vertices = vec![0; 136];
    for (offset, n) in [(52, 3), (56, 136), (112, 20), (128, 4)] {
        put(&mut vertices, offset, n);
    }
    for p in [
        [0f32, 0., 0., 0., 0.],
        [1., 0., 0., 1., 0.],
        [0., 1., 0., 0., 1.],
    ] {
        vertices.extend(p.into_iter().flat_map(f32::to_le_bytes));
    }
    let mut indices = vec![0; 112];
    for (offset, n) in [(64, 112), (104, 3), (108, 2)] {
        put(&mut indices, offset, n);
    }
    indices.extend([0, 0, 1, 0, 2, 0]);
    let mut format = vec![0; 80];
    format[33] = 2;
    format[42] = 3;
    format[48] = 8;
    format[61] = 12;
    format[62] = 2;
    format[68] = 8;
    format[72] = 6;
    let mut material = vec![0; 152];
    material[32] = 112;
    material[84] = 1;
    material[112] = 6;
    put(&mut material, 120, bpc_crc::crc32(b"diffusemap", 0));
    let mut texture = vec![0; 124];
    for offset in [84, 86, 88, 92, 94] {
        texture[offset] = 1;
    }
    texture.extend([30, 20, 10, 255]);
    let entries = [
        (1, 1, actor),
        (29, 2, vertices),
        (30, 3, indices),
        (23, 4, format),
        (36, bpc_crc::crc64(b".high", 5), material),
        (0, 6, texture),
    ];
    let mut pack = vec![0; 40 + 88 * entries.len()];
    put(&mut pack, 0, 0xd4c54ef5);
    pack[4] = 6;
    pack[6] = 64;
    put(&mut pack, 24, 40);
    put(&mut pack, 32, 88 * entries.len() as u32);
    put(&mut pack, 36, entries.len() as u32);
    for (i, (kind, id, mut data)) in entries.into_iter().enumerate() {
        let offset = pack.len() as u32;
        let row = 40 + i * 88;
        put(&mut pack, row, offset);
        pack[row + 24..row + 32].copy_from_slice(&id.to_le_bytes());
        put(&mut pack, row + 36, data.len() as u32);
        pack[row + 68] = kind;
        data[..8].copy_from_slice(&id.to_le_bytes());
        data[17] = kind;
        let size = data.len() as u32;
        put(&mut data, 20, size);
        pack.extend(data);
    }
    let total = pack.len() as u32;
    put(&mut pack, 16, total);
    pack
}

#[test]
fn original_model_loads_live_and_rejects_stale_resources_and_paths() {
    let root = Fixture::new();
    let bank = "Client/Data/demo.bpc";
    root.write("Client/version.txt", "36731");
    let mut bytes = demo_mesh_bank();
    root.write(bank, &bytes);
    let catalog = build(&root.0, None).unwrap();
    let model = catalog
        .assets
        .iter()
        .find(|a| a.kind == AssetKind::Model)
        .unwrap();
    assert_eq!(
        model.references[0].evidence,
        Some(ReferenceEvidence::MeshTextureId)
    );
    let mut data = model.data.clone().unwrap();
    let preview = bpc_mesh::load_model(&root.0, &data).unwrap();
    assert_eq!(preview.parts[0].mesh.indices, [0, 1, 2]);
    assert_eq!(preview.textures[0].rgba, [10, 20, 30, 255]);
    // Bereits ausgewählte Indexzeile zeigt nach einem Dateitausch auf eine andere ID.
    bytes[40 + 5 * 88 + 24] = 99;
    root.write(bank, &bytes);
    let preview = bpc_mesh::load_model(&root.0, &data).unwrap();
    assert!(preview.parts[0].texture.is_none());
    data["parts"][0]["vertex"]["path"] = json!("Client/../Client/Data/demo.bpc");
    assert!(bpc_mesh::load_model(&root.0, &data).is_none());
}
