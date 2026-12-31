use skysaga_inspector::{
    AssetKind, ReferenceStatus, SourceKind,
    bpc::Archive,
    build_catalog,
    original_locale::{Locale, OriginalLocales, text_id},
    quest_content::QuestContentIndex,
};
use std::path::PathBuf;

#[test]
#[ignore = "benötigt die lokale Originalinstallation und C#-Referenz"]
fn reads_quest_texts_in_all_nine_languages() {
    let original = PathBuf::from(
        std::env::var_os("SKYSAGA_TEST_ORIGINAL").expect("SKYSAGA_TEST_ORIGINAL setzen"),
    );
    let reference = PathBuf::from(
        std::env::var_os("SKYSAGA_TEST_REFERENCE").expect("SKYSAGA_TEST_REFERENCE setzen"),
    );
    let catalog = build_catalog(&original, Some(&reference)).unwrap();
    assert_eq!(catalog.build, Some(36731));
    let linked_icons = catalog
        .assets
        .iter()
        .filter(|asset| {
            asset.kind == AssetKind::Item
                && asset
                    .references
                    .iter()
                    .any(|r| r.pointer == "/image/icon" && r.status == ReferenceStatus::Resolved)
        })
        .count();
    assert!(
        linked_icons >= 1220,
        "nur {linked_icons} eindeutige Item-Icons"
    );
    let localized = OriginalLocales::load(&original, &catalog);
    assert_eq!(localized.available().count(), 9);
    let asset = catalog
        .assets
        .iter()
        .find(|a| {
            a.kind == AssetKind::Quest
                && a.source.kind == SourceKind::ReferenceBundle
                && a.key == "Blacksmith_Craft_BalustradeA"
        })
        .unwrap();
    let read = |locale| {
        QuestContentIndex::with_language(&catalog, &localized, locale, None)
            .quest(asset)
            .unwrap()
    };
    for locale in localized.available() {
        let q = read(locale);
        assert!(q.title_localized, "{locale:?}");
        assert!(q.description.is_some(), "{locale:?}");
        assert!(q.title.contains("1"));
        assert!(!q.title.contains('{'));
    }
    assert_ne!(read(Locale::De).title, read(Locale::En).title);
    let balustrade = read(Locale::De);
    let needed = balustrade.required_item.unwrap();
    assert_eq!(
        (needed.key.as_str(), needed.count),
        ("Fence_Stone_A", Some(1))
    );
    assert!(needed.target_id.is_some());
    let coins = balustrade
        .rewards
        .iter()
        .find(|r| r.key == "Coins")
        .unwrap();
    assert_eq!(coins.quantity, Some(200));
    assert!(!coins.boosted);
    let verify_icon = |target_id: &str, key: &str, resource_id: &str| {
        let item = catalog.assets.iter().find(|a| a.id == target_id).unwrap();
        let link = item
            .references
            .iter()
            .find(|r| r.target_kind == AssetKind::BpcTexture && r.pointer == "/image/icon")
            .unwrap();
        assert_eq!(link.status, ReferenceStatus::Resolved);
        assert_eq!(link.target_key, key);
        let icon = catalog
            .assets
            .iter()
            .find(|a| link.target_ids.as_slice() == [a.id.as_str()])
            .unwrap();
        assert_eq!(icon.data.as_ref().unwrap()["resource_id"], resource_id);
    };
    verify_icon(
        coins.target_id.as_deref().unwrap(),
        "t_drop_Coins_icon",
        "D39236A4FBAA149D",
    );
    use skysaga_inspector::ReferenceEvidence;
    for (key, evidence) in [
        ("Coins", ReferenceEvidence::ItemIconResourceName),
        ("Chest_Golden", ReferenceEvidence::ItemIconModelManifest),
        (
            "Armour_Crafter_FactionBoss_A_Torso",
            ReferenceEvidence::ItemIconModelMaskPair,
        ),
    ] {
        let item = catalog
            .assets
            .iter()
            .find(|a| a.kind == AssetKind::Item && a.key == key)
            .unwrap();
        let icon = item
            .references
            .iter()
            .find(|r| r.pointer == "/image/icon")
            .unwrap();
        assert_eq!(icon.evidence, Some(evidence), "{key}");
    }
    for (key, icon, resource_id) in [
        (
            "Chest_Golden",
            "t_devi_chest_blacksmith_major_icon",
            "4D6269A1410EDEED",
        ),
        (
            "Weapon_Arctic_Exile_Axe_0",
            "t_tool_Arctic_Exile_Axe_0_icon",
            "6DF47D4BFB9A359F",
        ),
        (
            "Armour_Arctic_Exile_Heavy_1_Arms",
            "t_gear_Arctic_Exile_Heavy_1_Arms_icon",
            "F42CD4FB374BF342",
        ),
        (
            "Armour_Crafter_FactionBoss_A_Torso",
            "t_gear_Crafter_FactionBoss_A_Torso_icon",
            "4E190DEAD03B4787",
        ),
    ] {
        let item = catalog
            .assets
            .iter()
            .find(|a| a.kind == AssetKind::Item && a.key == key)
            .unwrap();
        verify_icon(&item.id, icon, resource_id);
    }

    let german = QuestContentIndex::with_language(&catalog, &localized, Locale::De, None);
    let collect_iron = catalog
        .assets
        .iter()
        .find(|a| {
            a.kind == AssetKind::Quest
                && a.source.kind == SourceKind::ReferenceBundle
                && a.key == "AQ_Arctic_Mastery_01_Step_03"
        })
        .unwrap();
    let iron = german.quest(collect_iron).unwrap().required_item.unwrap();
    assert_eq!((iron.key.as_str(), iron.count), ("Metal_Ore", Some(10)));
    verify_icon(
        iron.target_id.as_deref().unwrap(),
        "t_drop_Metal_Ore_icon",
        "C3224DC33FB57D7B",
    );
    let arctic = catalog
        .assets
        .iter()
        .find(|a| {
            a.kind == AssetKind::Quest
                && a.source.kind == SourceKind::ReferenceBundle
                && a.key == "AQ_Arctic_Mastery_01_Step_04"
        })
        .unwrap();
    let arctic = german.quest(arctic).unwrap();
    assert!(
        arctic.title.contains("Schwarz") && !arctic.title.contains("{string:"),
        "{}",
        arctic.title
    );
    assert!(
        arctic
            .description
            .as_deref()
            .is_some_and(|text| text.contains("Schwarz") && !text.contains("{string:"))
    );
    let crystal = catalog
        .assets
        .iter()
        .find(|a| a.kind == AssetKind::Item && a.key == "CrystalGem")
        .unwrap();
    let item = german.item(crystal).unwrap();
    verify_icon(&crystal.id, "t_drop_CrystalGem_icon", "FBD9AE5545FA0767");
    assert_eq!(item.name, "Kristall");
    assert_eq!(
        item.name_key.as_deref(),
        Some("RESOURCE_NAME_CrystalGem_NO_MATERIALS")
    );
    assert!(item.lore.is_some());
    let crystal_quest = catalog
        .assets
        .iter()
        .find(|a| {
            a.kind == AssetKind::Quest
                && a.source.kind == SourceKind::ReferenceBundle
                && a.key == "Blacksmith_Find_Resource_Crystal_Rare"
        })
        .unwrap();
    let quest = german.quest(crystal_quest).unwrap();
    assert!(quest.title.contains("Kristall") && quest.title.contains('4'));
    assert!(
        quest
            .description
            .as_deref()
            .is_some_and(|text| text.contains("Kristall"))
    );
    assert!(!quest.title.contains("CrystalGem"));
    // Feste Stellen dienen nur als unabhängige Prüfpunkte, nicht als Laufzeitkonfiguration.
    let mut items = Archive::open(&original.join("Client/Data/ResBank_0001.bpc")).unwrap();
    let mut quests = Archive::open(&original.join("Client/Data/ResBank_0000.bpc")).unwrap();
    let crystal_id = text_id("RESOURCE_NAME_CrystalGem_NO_MATERIALS");
    for (locale, item_table, quest_table) in [
        (Locale::En, 9950, 3251),
        (Locale::De, 63, 3345),
        (Locale::Es, 346, 3347),
        (Locale::Fr, 10679, 3344),
        (Locale::It, 5399, 3252),
        (Locale::Ko, 10009, 3263),
        (Locale::Pl, 736, 3255),
        (Locale::Pt, 694, 3207),
        (Locale::Ro, 64, 3273),
    ] {
        let actual = items
            .read_text(item_table)
            .unwrap()
            .into_iter()
            .find(|row| row.id == crystal_id)
            .unwrap();
        assert_eq!(
            localized.exact(locale, crystal_id),
            Some(actual.text.trim()),
            "Kristall {locale:?}"
        );
        let q = quests.read_text(quest_table).unwrap();
        for row in q.iter().take(6) {
            assert_eq!(
                localized.exact(locale, row.id),
                Some(row.text.trim()),
                "Quest {locale:?}, Zeile {}",
                row.row
            );
        }
    }
    let english = QuestContentIndex::with_language(&catalog, &localized, Locale::En, None);
    let item_count = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Item)
        .filter_map(|a| english.item(a))
        .filter(|item| item.name_localized)
        .count();
    println!(
        "{item_count} Gegenstände mit englischem Originalnamen; {} Sprachtext-IDs",
        localized.ids().count()
    );
    assert!(item_count > 1500);
}
