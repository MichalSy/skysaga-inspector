use skysaga_inspector::{AssetKind, bpc::Archive, bpc_texture, build_catalog};
use std::path::PathBuf;

#[test]
#[ignore = "benötigt die lokale Originalinstallation"]
fn original_textures_are_discovered_named_and_decoded() {
    let root = PathBuf::from(
        std::env::var_os("SKYSAGA_TEST_ORIGINAL").expect("SKYSAGA_TEST_ORIGINAL setzen"),
    );
    let catalog = build_catalog(&root, None).unwrap();
    assert_eq!(catalog.build, Some(36731));
    let textures: Vec<_> = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::BpcTexture)
        .collect();
    assert_eq!(textures.len(), 11426);
    let mask = textures
        .iter()
        .find(|a| a.name == "t_drop_CrystalGem_icon_mask")
        .unwrap();
    assert!(mask.source.path.ends_with("ResBank_0015.bpc"));
    assert_eq!(mask.key, "t_drop_CrystalGem_icon_mask");
    let mut id_only = 0;
    for texture in &textures {
        if texture.data.as_ref().unwrap()["name"].is_null() {
            let id = texture.data.as_ref().unwrap()["resource_id"]
                .as_str()
                .unwrap();
            assert_eq!(texture.key, format!("0x{id}"));
            assert_eq!(texture.name, texture.key);
            id_only += 1;
        }
    }
    assert!(id_only > 0);
    let layouts: Vec<_> = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::UiLayout)
        .collect();
    assert_eq!(layouts.len(), 214);
    let inventory = layouts
        .iter()
        .find(|a| a.name == "ui_vault_mmo_v3")
        .unwrap();
    assert!(!inventory.references.is_empty());
    for linked in &inventory.references {
        assert_eq!(linked.target_kind, AssetKind::BpcTexture);
        assert_eq!(
            linked.evidence,
            Some(skysaga_inspector::ReferenceEvidence::UiTextureIdValueMatch)
        );
        assert!(linked.pointer.contains("/iVAL/"));
        let target = textures
            .iter()
            .find(|a| linked.target_ids.as_slice() == [a.id.as_str()])
            .unwrap();
        assert!(
            target.data.as_ref().unwrap()["ui_layouts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|name| name == "ui_vault_mmo_v3")
        );
    }
    let ui_images = textures
        .iter()
        .filter(|a| {
            a.data
                .as_ref()
                .is_some_and(|d| d.get("ui_layouts").is_some())
        })
        .count();
    assert!(ui_images > 500);
    println!(
        "{} UI-Layouts und {ui_images} eindeutig zugeordnete UI-Bilder",
        layouts.len()
    );
    let picks = [
        ("ResBank_0000.bpc", 0, 640, 360, 1),
        ("ResBank_0000.bpc", 4, 256, 256, 19),
        ("ResBank_0001.bpc", 1868, 16, 16, 21),
        ("ResBank_0015.bpc", 6, 128, 128, 23),
        ("ResBank_0015.bpc", 122, 128, 128, 23),
    ];
    for (bank, row, w, h, format) in picks {
        let mut archive = Archive::open(&root.join("Client/Data").join(bank)).unwrap();
        assert_eq!(archive.entries[row].kind(), 0);
        let mut prefix = [0; 124];
        archive.read_prefix(row, &mut prefix).unwrap();
        assert_eq!(bpc_texture::metadata(&prefix).unwrap().format, format);
        let image = bpc_texture::decode(&archive.read_payload(row).unwrap()).unwrap();
        assert_eq!(
            (image.width, image.height, image.rgba.len()),
            (w, h, (w * h * 4) as usize)
        );
        assert!(image.rgba.windows(4).any(|p| p[0] != p[1] || p[1] != p[2]));
    }
    println!(
        "{} sichtbare Originaltexturen im lokalen Katalog",
        textures.len()
    );
}
