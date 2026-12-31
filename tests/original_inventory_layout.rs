use skysaga_inspector::{AssetKind, bpc::Archive, bpc_ui, build_catalog};
use std::{collections::BTreeSet, path::PathBuf};

#[test]
#[ignore = "benötigt die lokale Originalinstallation"]
fn inventory_slots_share_one_static_icon_template() {
    let root = PathBuf::from(
        std::env::var_os("SKYSAGA_TEST_ORIGINAL").expect("SKYSAGA_TEST_ORIGINAL setzen"),
    );
    let catalog = build_catalog(&root, None).unwrap();
    let asset = catalog
        .assets
        .iter()
        .find(|a| a.kind == AssetKind::UiLayout && a.key == "ui_inventory_v3")
        .unwrap();
    let row = asset.data.as_ref().unwrap()["row"].as_u64().unwrap() as usize;
    let mut pack = Archive::open(&root.join(&asset.source.path)).unwrap();
    let resource_id = pack.entries[row].resource_id;
    let payload = pack.read_payload(row).unwrap();
    let layout = bpc_ui::parse_prefix(&payload, payload.len(), resource_id).unwrap();
    let section = |tag: &str| {
        let s = layout.sections.iter().find(|s| s.tag == tag).unwrap();
        &payload[s.offset..s.offset + s.size]
    };
    let dstr = section("dSTR");
    let name = |tag: &str, i: usize| {
        let at = word(section(tag), i * 4);
        let raw = &dstr[at..];
        std::str::from_utf8(&raw[..raw.iter().position(|b| *b == 0).unwrap()]).unwrap()
    };
    let items = section("iITM");
    let styles = section("iSTY");
    let params = section("iPAR");
    let values = section("iVAL");
    assert_eq!(items.len(), section("dITM").len() * 8);
    assert_eq!(styles.len(), section("dSTY").len() * 3);
    assert_eq!(params.len(), section("dPAR").len() * 3);
    let mut templates = BTreeSet::new();
    let mut slot_count = 0;
    for (i, item) in items.chunks_exact(32).enumerate() {
        let Some(slot) = name("dITM", i)
            .strip_prefix("InventoryItem")
            .and_then(|s| s.strip_suffix(".icon"))
        else {
            continue;
        };
        if slot.is_empty() || !slot.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        slot_count += 1;
        let offset = word(item, 20);
        let count = word(item, 28);
        let mut ids = Vec::new();
        for j in offset..offset + count {
            if name("dSTY", j) != "Image" {
                continue;
            }
            let style = &styles[j * 12..][..12];
            let start = word(style, 4);
            for k in start..start + word(style, 8) {
                if name("dPAR", k) != "Filename" {
                    continue;
                }
                let param = &params[k * 12..][..12];
                assert_eq!(word(param, 8), 2);
                let offset = word(param, 4) * 4;
                ids.push(u64::from_le_bytes(
                    values[offset..offset + 8].try_into().unwrap(),
                ));
            }
        }
        assert_eq!(ids.len(), 1, "slot {slot}");
        templates.insert(ids[0]);
    }
    assert_eq!(slot_count, 42);
    assert_eq!(templates, BTreeSet::from([0x75a302af6ea6ce77]));
}

fn word(data: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap()) as usize
}
