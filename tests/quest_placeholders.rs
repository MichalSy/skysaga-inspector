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
fn renders_the_actual_relic_quest_chest_landmark() {
    let original = PathBuf::from(
        std::env::var_os("SKYSAGA_TEST_ORIGINAL").expect("SKYSAGA_TEST_ORIGINAL setzen"),
    );
    let reference = PathBuf::from(
        std::env::var_os("SKYSAGA_TEST_REFERENCE").expect("SKYSAGA_TEST_REFERENCE setzen"),
    );
    let catalog = build_catalog(&original, Some(&reference)).unwrap();
    let locales = OriginalLocales::load(&original, &catalog);
    let controls = catalog
        .assets
        .iter()
        .find(|a| {
            a.kind == AssetKind::Quest
                && a.source.kind == SourceKind::ReferenceBundle
                && a.key == "FTUE_GetArmour_02"
        })
        .unwrap();
    let title = QuestContentIndex::with_language(&catalog, &locales, Locale::De, None)
        .quest(controls)
        .unwrap()
        .title;
    assert_eq!(
        title,
        "Öffne dein Inventar mit ({control: toggle Inventory})"
    );
    let quest = catalog
        .assets
        .iter()
        .find(|a| {
            a.kind == AssetKind::Quest
                && a.source.kind == SourceKind::ReferenceBundle
                && a.key == "Gatherer_Find_Relic_Small_BeaconMountain"
        })
        .unwrap();
    let link = quest
        .references
        .iter()
        .find(|r| r.target_kind == AssetKind::Landmark)
        .unwrap();
    assert_eq!(link.status, ReferenceStatus::Resolved);
    assert_eq!(link.target_key, "FeatureGroup_Secondary_Beacon_Mountain");
    let mut bank = Archive::open(&original.join("Client/Data/ResBank_0000.bpc")).unwrap();
    // Feste Bankzeilen sind nur unabhängige Prüfpunkte, keine Laufzeitkonfiguration.
    for (locale, table) in [(Locale::De, 3342), (Locale::En, 3332)] {
        let expected = bank
            .read_text(table)
            .unwrap()
            .into_iter()
            .find(|row| row.id == text_id("LANDMARK_SECONDARY_BEACON_MOUNTAIN"))
            .unwrap();
        let expected = expected.text.trim();
        assert!(!expected.is_empty());
        let view = QuestContentIndex::with_language(&catalog, &locales, locale, None)
            .quest(quest)
            .unwrap();
        assert!(view.title.ends_with(expected), "{locale:?}: {}", view.title);
        let description = view.description.unwrap();
        assert!(
            description
                .strip_suffix('.')
                .is_some_and(|text| text.ends_with(expected)),
            "{locale:?}: {description}"
        );
        assert!(!view.title.contains("{landmark}"));
        assert!(!description.contains("{landmark}"));
        assert!(!view.english_fallback, "{locale:?}");
    }
}
