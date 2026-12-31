use skysaga_inspector::{
    AssetKind, SourceKind, build_catalog,
    original_locale::{Locale, OriginalLocales},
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
}
